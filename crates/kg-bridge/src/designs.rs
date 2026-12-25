//! Дизайн: розбір і перевірка файла в UI-процесі, де ключів немає (інваріанти 10, 14 і 17), і
//! пікселі його зображень. Dart отримує лише перевірене — плаский список чисел.
//!
//! Усе чуже — під `catch_unwind`: паніка на файлі від нейронки мусить бути відмовою, а не зниклим
//! вікном, тобто заблокованим профілем (`AUDIT.md` D104).

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Mutex, OnceLock, PoisonError};

use kg_ipc::{LookAsk, LookNews, ToCore};
use kg_theme::{Problem, encode, extract, read};

use crate::api::{
    DesignInfo, DesignKind, DesignPicture, DesignProblem, DesignShown, DesignState, FromCore,
    LockLook,
};
use crate::client::{EMPTY, send};
use crate::frb_generated::StreamSink;
use crate::pictures::trouble;

const _: () = assert!(kg_theme::FILE_MAX == kg_ipc::DESIGN_MAX);
const _: () = assert!(kg_theme::LOCK_LEN == kg_ipc::LOCK_LOOK_LEN);

/// Дизайн, який нічого не міняє в контрастному.
const CONTRAST: &str = r#"{"kilogram_design": 1, "name": "Contrast", "base": "contrast"}"#;

static SINK: OnceLock<StreamSink<FromCore>> = OnceLock::new();
/// Перевіряється один файл за раз: пам'ять під зображення — теж одна.
static CHECK: Mutex<()> = Mutex::new(());

pub(crate) fn start(sink: &StreamSink<FromCore>) {
    let _ = SINK.set(sink.clone());
}

/// Те, що ядро каже про дизайн, крім вибору теми.
pub(crate) fn hear(news: LookNews, event: &mut FromCore) {
    match news {
        LookNews::Design {
            state,
            left_ms,
            text,
        } => {
            // У потоці читання, а не поруч: екран профілю йде слідом, і спершу він блимнув би
            // стандартним. Прийняте колись перевіряється швидко: межі — ті самі.
            event.design = Some(DesignShown {
                state: match state {
                    kg_ipc::DesignState::Kept => DesignState::Kept,
                    kg_ipc::DesignState::Trial => DesignState::Trial,
                    kg_ipc::DesignState::Paused => DesignState::Paused,
                },
                left_ms,
                design: match state {
                    _ if text.is_empty() => standard(),
                    // З ним уже падало вікно, і міг упасти саме розбір: не чіпаємо, доки людина
                    // не попросить спробувати ще раз.
                    kg_ipc::DesignState::Paused => DesignInfo {
                        kind: kind(&text),
                        ..refused(text, Vec::new())
                    },
                    _ => examine(text),
                },
            });
        }
        // Не текст — порожнє: розбір скаже, що це не дизайн.
        LookNews::Picked(bytes) => check(String::from_utf8(bytes).unwrap_or_default()),
        LookNews::NotPicked(why) => event.design_not_picked = Some(trouble(why)),
        LookNews::Lock(record) => event.lock_look = Some(lock_look(record)),
        LookNews::Theme(_) | LookNews::SystemDark(_) => {}
    }
}

/// Файл лежав відкритим, тож непридатний — те саме, що його немає.
fn lock_look(record: Vec<u8>) -> LockLook {
    let design = catch_unwind(AssertUnwindSafe(|| kg_theme::lock_design(&record)));
    match design {
        Ok(Some(design)) => LockLook {
            cells: encode(&design),
            record,
        },
        _ => LockLook {
            record: Vec::new(),
            cells: Vec::new(),
        },
    }
}

/// Перевіряє текст, який дала людина. Відповідь — `design_checked`.
pub(crate) fn check(answer: String) {
    let work = move || {
        let info = {
            let text = catch_unwind(AssertUnwindSafe(|| extract(&answer).to_owned()));
            drop(answer);
            examine(text.unwrap_or_default())
        };
        tell(info);
    };
    let thread = std::thread::Builder::new().name("kg-design".into());
    if thread.spawn(work).is_err() {
        tell(refused(String::new(), Vec::new()));
    }
}

fn tell(info: DesignInfo) {
    if let Some(sink) = SINK.get() {
        let event = FromCore {
            design_checked: Some(info),
            ..EMPTY
        };
        let _ = sink.add(event);
    }
}

fn standard() -> DesignInfo {
    DesignInfo {
        kind: DesignKind::Standard,
        ..refused(String::new(), Vec::new())
    }
}

fn examine(text: String) -> DesignInfo {
    let _one = CHECK.lock().unwrap_or_else(PoisonError::into_inner);
    let done = catch_unwind(AssertUnwindSafe(|| accept(&text)));
    match done {
        Ok(Ok(info)) => DesignInfo { text, ..info },
        Ok(Err(problems)) => refused(text, problems),
        Err(_) => refused(text, Vec::new()),
    }
}

fn kind(text: &str) -> DesignKind {
    if text == CONTRAST {
        DesignKind::Contrast
    } else {
        DesignKind::Own
    }
}

fn accept(text: &str) -> Result<DesignInfo, Vec<Problem>> {
    let (design, problems) = read(text);
    let Some(design) = design else {
        return Err(problems);
    };
    let mut pictures = Vec::with_capacity(design.images.len());
    for image in &design.images {
        // Той самий файл щойно вже декодовано: перевірка тримає лише стиснуте.
        let Ok(picture) = kg_media::decode(&image.bytes, &kg_media::Limits::RECEIVED) else {
            return Err(problems);
        };
        pictures.push(DesignPicture {
            width: picture.width(),
            height: picture.height(),
            pixels: picture.into_rgba(),
        });
    }
    Ok(DesignInfo {
        kind: kind(text),
        cells: encode(&design),
        pictures,
        name: design.name,
        text: String::new(),
        retry: String::new(),
        problems: problems.iter().map(shown).collect(),
    })
}

fn refused(text: String, problems: Vec<Problem>) -> DesignInfo {
    let errors: Vec<_> = problems.into_iter().filter(|p| !p.warning).collect();
    DesignInfo {
        kind: DesignKind::Own,
        name: String::new(),
        text,
        cells: Vec::new(),
        pictures: Vec::new(),
        retry: kg_theme::retry(&errors),
        problems: errors.iter().map(shown).collect(),
    }
}

fn shown(problem: &Problem) -> DesignProblem {
    DesignProblem {
        pointer: problem.pointer.clone(),
        line: problem.line,
        expected: problem.expected.clone(),
        got: problem.got.clone(),
    }
}

/// Вбудований дизайн проби не потребує: його перевірено до збірки.
pub(crate) fn use_contrast() {
    send(&ToCore::Look(LookAsk::Use(CONTRAST)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_contrast_design_is_accepted_and_known() {
        let info = examine(CONTRAST.to_owned());
        assert!(info.kind == DesignKind::Contrast && !info.cells.is_empty());
        assert!(info.problems.is_empty());
    }

    #[test]
    fn a_refusal_has_no_cells_and_says_what_to_fix() {
        let info = examine("{\"kilogram_design\": 1, \"name\": \"T\", \"x\": 1}".to_owned());
        assert!(info.cells.is_empty() && info.problems.len() == 1);
        assert!(info.retry.contains("- /x"));
        // Порожнє від людини — теж відмова, а не стандартний дизайн.
        let info = examine(String::new());
        assert!(info.kind == DesignKind::Own && info.problems.len() == 1);
        assert!(standard().kind == DesignKind::Standard && standard().problems.is_empty());
    }

    #[test]
    fn a_spoiled_lock_look_is_the_standard_one() {
        let design = examine(CONTRAST.to_owned());
        let record = kg_theme::lock_colors(&design.cells, None);
        let shown = lock_look(record.clone());
        assert!(shown.record == record && !shown.cells.is_empty());
        for spoiled in [Vec::new(), vec![0; record.len()], vec![1; record.len()]] {
            let shown = lock_look(spoiled);
            assert!(shown.record.is_empty() && shown.cells.is_empty());
        }
    }

    #[test]
    fn pictures_come_as_pixels() {
        let file = include_str!("../../../fuzz/seeds/design/picture.json");
        let info = examine(file.to_owned());
        let [picture] = info.pictures.as_slice() else {
            panic!("{}", info.retry);
        };
        assert_eq!((picture.width, picture.height), (16, 16));
        assert_eq!(picture.pixels.len(), 16 * 16 * 4);
    }
}
