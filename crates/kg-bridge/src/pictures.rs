//! Картинки: складає шматки, які дало ядро, декодує їх в окремому потоці й віддає Dart пікселі.
//! Стиснутих байтів Dart не бачить: декодери Flutter — на C++ (інваріант 10, `AUDIT.md` D66).
//!
//! Одноразове до Dart не доходить і пікселями: кадр лишається тут, а малює його `Texture`
//! ([`once`](crate::once), інваріант 15).

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use kg_ipc::{FileAsk, FileNews, FileTrouble, PART_MAX, PHOTO_MAX, PictureOf, ToCore};
use kg_media::{Limits, MediaError, Picture};

use crate::api::{
    FileTroubleWhy, FromCore, MovedInfo, MovingInfo, OnceInfo, PickedInfo, PictureInfo, PictureKind,
};
use crate::client::{EMPTY, send};
use crate::frb_generated::StreamSink;
use crate::once;

/// Найдовша сторона картинки в чаті й на весь екран.
const SMALL: u32 = 960;
const FULL: u32 = 2560;
/// Якість фото, яке надсилаємо: далі файл росте, а різниці не видно.
const QUALITY: u8 = 87;
/// Довша за стільки ширин картинка — не фото: сервер її не прийме.
const RATIO: u32 = 20;

static JOBS: OnceLock<mpsc::Sender<Job>> = OnceLock::new();
/// Які розміри чекає Dart: ядро про них не знає.
static WANTED: Mutex<BTreeMap<(i64, i64), Wanted>> = Mutex::new(BTreeMap::new());

#[derive(Clone, Copy, Default)]
struct Wanted {
    small: bool,
    full: bool,
}

enum Job {
    Picture(Raw),
    Once {
        chat: i64,
        id: i64,
        seconds: u32,
    },
    CloseOnce,
    Unpick,
    SendPhoto {
        chat: i64,
        reply: i64,
        text: String,
        once: bool,
    },
}

/// Стиснута картинка, ціла чи поки ні.
struct Raw {
    of: PictureOf,
    chat: i64,
    id: i64,
    total: usize,
    bytes: Vec<u8>,
}

/// Просить картинку повідомлення.
pub(crate) fn show(chat: i64, id: i64, full: bool) {
    let mut all = WANTED.lock().unwrap_or_else(PoisonError::into_inner);
    let wanted = all.entry((chat, id)).or_default();
    wanted.small |= !full;
    wanted.full |= full;
    drop(all);
    send(&ToCore::File(FileAsk::Show { chat, id }));
}

fn wanted(chat: i64, id: i64) -> Wanted {
    let mut all = WANTED.lock().unwrap_or_else(PoisonError::into_inner);
    all.remove(&(chat, id)).unwrap_or_default()
}

pub(crate) fn close_once() {
    // Одразу: наступний кадр — уже без нього, хоч би чим був зайнятий потік.
    once::clear();
    job(Job::CloseOnce);
}

/// Вибраного більше не треба.
pub(crate) fn unpick() {
    job(Job::Unpick);
}

/// `false` — підпис задовгий.
pub(crate) fn send_photo(chat: i64, reply: i64, text: String, once: bool) -> bool {
    let ask = photo(chat, reply, &text, once, (1, 1));
    if ToCore::File(ask).frame().is_err() {
        return false;
    }
    job(Job::SendPhoto {
        chat,
        reply,
        text,
        once,
    });
    true
}

const fn photo(
    chat: i64,
    reply: i64,
    text: &str,
    once: bool,
    (width, height): (u32, u32),
) -> FileAsk<'_> {
    FileAsk::SendPhoto {
        chat,
        reply,
        width,
        height,
        once,
        text,
    }
}

fn job(job: Job) {
    if let Some(jobs) = JOBS.get() {
        let _ = jobs.send(job);
    }
}

/// Те, що каже ядро про файли. Живе в потоці читання.
pub(crate) struct Pictures {
    sink: StreamSink<FromCore>,
    /// Картинки, що ще приходять: повідомлення й вибраного файла — навперемін.
    parts: Vec<Raw>,
}

impl Pictures {
    pub(crate) fn start(sink: &StreamSink<FromCore>) -> Self {
        let (jobs, inbox) = mpsc::channel();
        let worker = Worker {
            sink: sink.clone(),
            picked: None,
            shown: None,
        };
        let thread = std::thread::Builder::new().name("kg-pictures".into());
        // Не запустився — картинок не буде, а решта працює.
        if thread.spawn(move || worker.run(&inbox)).is_ok() {
            let _ = JOBS.set(jobs);
        }
        Self {
            sink: sink.clone(),
            parts: Vec::new(),
        }
    }

    pub(crate) fn hear(&mut self, news: FileNews) {
        let mut event = EMPTY;
        match news {
            FileNews::Picture {
                of,
                chat,
                id,
                offset,
                total,
                data,
            } => return self.part(of, (chat, id), (offset, total), data),
            FileNews::NoPicture { of, chat, id, why } => {
                self.parts.retain(|raw| raw.of != of);
                if of == PictureOf::Once {
                    event.once = Some(once_over(chat, id, Some(trouble(why))));
                } else {
                    let wanted = wanted(chat, id);
                    event.picture = Some(no_picture(of, (chat, id), wanted.full, why));
                }
            }
            FileNews::Once { chat, id, seconds } => {
                return job(Job::Once { chat, id, seconds });
            }
            FileNews::Moving {
                chat,
                id,
                done,
                total,
            } => {
                event.moving = Some(MovingInfo {
                    chat,
                    id,
                    done: size(done),
                    total: size(total),
                });
            }
            FileNews::Moved { chat, id, trouble } => {
                event.moved = Some(MovedInfo {
                    chat,
                    id,
                    trouble: trouble.map(self::trouble),
                });
            }
            FileNews::Picked {
                name,
                size,
                picture,
            } => {
                let size = self::size(size);
                event.picked = Some(PickedInfo {
                    name,
                    size,
                    picture,
                });
            }
            FileNews::NotPicked(why) => event.not_picked = Some(trouble(why)),
        }
        let _ = self.sink.add(event);
    }

    fn part(
        &mut self,
        of: PictureOf,
        (chat, id): (i64, i64),
        (offset, total): (u32, u32),
        data: Vec<u8>,
    ) {
        let number = |n: u32| usize::try_from(n).unwrap_or(usize::MAX);
        if offset == 0 {
            self.parts.retain(|raw| raw.of != of);
            self.parts.push(Raw {
                of,
                chat,
                id,
                total: number(total),
                bytes: Vec::with_capacity(number(total)),
            });
        }
        let mine = |raw: &Raw| (raw.of, raw.chat, raw.id) == (of, chat, id);
        let Some(place) = self.parts.iter().position(mine) else {
            return;
        };
        let done = self.parts.get_mut(place).is_some_and(|raw| {
            if raw.bytes.len() == number(offset) {
                raw.bytes.extend(data);
            }
            raw.bytes.len() >= raw.total
        });
        if done {
            job(Job::Picture(self.parts.swap_remove(place)));
        }
    }
}

/// Потік декодування. Кожен декодер — під `catch_unwind`: паніка на чужій картинці — це картинка,
/// якої не видно, а не зниклий застосунок. Тому міст збирається профілем `ui`.
struct Worker {
    sink: StreamSink<FromCore>,
    /// Вибране фото: чекає, доки його надішлють.
    picked: Option<Picture>,
    /// Одноразове на екрані: чат, повідомлення, скільки секунд і до якого часу.
    shown: Option<Shown>,
}

struct Shown {
    chat: i64,
    id: i64,
    seconds: u32,
    until: Option<Instant>,
}

impl Worker {
    fn run(mut self, jobs: &mpsc::Receiver<Job>) {
        loop {
            let until = self.shown.as_ref().and_then(|shown| shown.until);
            let job = match until {
                None => jobs.recv().map_err(|_| RecvTimeoutError::Disconnected),
                Some(at) => jobs.recv_timeout(at.saturating_duration_since(Instant::now())),
            };
            match job {
                Ok(job) => self.perform(job),
                Err(RecvTimeoutError::Timeout) => self.close_once(),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn perform(&mut self, job: Job) {
        match job {
            Job::Picture(raw) => self.picture(&raw),
            Job::Once { chat, id, seconds } => {
                self.shown = Some(Shown {
                    chat,
                    id,
                    seconds,
                    until: None,
                });
            }
            Job::CloseOnce => self.close_once(),
            Job::Unpick => self.picked = None,
            Job::SendPhoto {
                chat,
                reply,
                text,
                once,
            } => {
                let picked = self.picked.take();
                if picked
                    .and_then(|p| send_picked(&p, chat, reply, &text, once))
                    .is_none()
                {
                    let trouble = Some(FileTroubleWhy::Unreadable);
                    let id = 0;
                    self.tell(|event| event.moved = Some(MovedInfo { chat, id, trouble }));
                }
            }
        }
    }

    fn tell(&self, fill: impl FnOnce(&mut FromCore)) {
        let mut event = EMPTY;
        fill(&mut event);
        let _ = self.sink.add(event);
    }

    fn picture(&mut self, raw: &Raw) {
        let (of, chat, id) = (raw.of, raw.chat, raw.id);
        let wanted = match of {
            PictureOf::Message => wanted(chat, id),
            PictureOf::Once | PictureOf::Picked => Wanted::default(),
        };
        let limits = match of {
            PictureOf::Picked => Limits::PICKED,
            PictureOf::Message | PictureOf::Once => Limits::RECEIVED,
        };
        let Ok(picture) = decode(&raw.bytes, &limits) else {
            let why = FileTrouble::Unreadable;
            if of == PictureOf::Once {
                return self.close_once();
            }
            return self.tell(|event| {
                event.picture = Some(no_picture(of, (chat, id), wanted.full, why));
            });
        };
        let picture = picture.fit(FULL);
        let give = |picture: Picture, full| {
            self.tell(|event| event.picture = Some(pixels(of, (chat, id), full, picture)));
        };
        match of {
            PictureOf::Once => {
                let Some(shown) = &mut self.shown else {
                    return;
                };
                // Час іде від показу, а не від завантаження.
                let seconds = shown.seconds;
                let pause = Duration::from_secs(seconds.into());
                shown.until = (seconds != u32::MAX)
                    .then(|| Instant::now().checked_add(pause))
                    .flatten();
                let (width, height) = (picture.width(), picture.height());
                once::set(picture);
                self.tell(|event| {
                    event.once = Some(OnceInfo {
                        chat,
                        id,
                        open: true,
                        seconds: (seconds != u32::MAX).then_some(seconds),
                        width,
                        height,
                        trouble: None,
                    });
                });
            }
            PictureOf::Message => {
                if wanted.full {
                    give(picture.clone(), true);
                }
                if wanted.small || !wanted.full {
                    give(picture.fit(SMALL), false);
                }
            }
            PictureOf::Picked => {
                let (long, short) = (
                    picture.width().max(picture.height()),
                    picture.width().min(picture.height()),
                );
                if long > short.saturating_mul(RATIO) {
                    let why = FileTrouble::Unreadable;
                    let none = no_picture(of, (chat, id), false, why);
                    return self.tell(|event| event.picture = Some(none));
                }
                give(picture.clone().fit(SMALL), false);
                self.picked = Some(picture);
            }
        }
    }

    fn close_once(&mut self) {
        once::clear();
        let Some(Shown { chat, id, .. }) = self.shown.take() else {
            return;
        };
        send(&ToCore::File(FileAsk::CloseOnce));
        self.tell(|event| event.once = Some(once_over(chat, id, None)));
    }
}

/// `None` — не стиснулось чи завелике.
fn send_picked(picture: &Picture, chat: i64, reply: i64, text: &str, once: bool) -> Option<()> {
    let jpeg = catch_unwind(AssertUnwindSafe(|| picture.to_jpeg(QUALITY)));
    let jpeg = jpeg.ok()?.ok()?;
    if u32::try_from(jpeg.len()).ok()? > PHOTO_MAX {
        return None;
    }
    for part in jpeg.chunks(PART_MAX) {
        send(&ToCore::File(FileAsk::PhotoPart(part)));
    }
    let sides = (picture.width(), picture.height());
    let ask = photo(chat, reply, text, once, sides);
    send(&ToCore::File(ask)).then_some(())
}

fn decode(bytes: &[u8], limits: &Limits) -> Result<Picture, MediaError> {
    let decoded = catch_unwind(AssertUnwindSafe(|| kg_media::decode(bytes, limits)));
    decoded.unwrap_or(Err(MediaError::Damaged))
}

/// Мініатюра з повідомлення: ширина, висота й пікселі; порожньо — її немає.
pub(crate) fn tiny(stripped: &[u8]) -> (u32, u32, Vec<u8>) {
    let picture = kg_media::tiny(stripped).and_then(|jpeg| decode(&jpeg, &Limits::RECEIVED).ok());
    picture.map_or((0, 0, Vec::new()), |picture| {
        (picture.width(), picture.height(), picture.into_rgba())
    })
}

fn pixels(of: PictureOf, (chat, id): (i64, i64), full: bool, picture: Picture) -> PictureInfo {
    PictureInfo {
        of: kind(of),
        chat,
        id,
        full,
        width: picture.width(),
        height: picture.height(),
        rgba: picture.into_rgba(),
        trouble: None,
    }
}

fn no_picture(of: PictureOf, (chat, id): (i64, i64), full: bool, why: FileTrouble) -> PictureInfo {
    PictureInfo {
        of: kind(of),
        chat,
        id,
        full,
        width: 0,
        height: 0,
        rgba: Vec::new(),
        trouble: Some(trouble(why)),
    }
}

const fn once_over(chat: i64, id: i64, trouble: Option<FileTroubleWhy>) -> OnceInfo {
    OnceInfo {
        chat,
        id,
        open: false,
        seconds: None,
        width: 0,
        height: 0,
        trouble,
    }
}

const fn kind(of: PictureOf) -> PictureKind {
    match of {
        PictureOf::Message | PictureOf::Once => PictureKind::Message,
        PictureOf::Picked => PictureKind::Picked,
    }
}

/// Dart має лише знакові 64 біти.
pub(crate) fn size(size: u64) -> i64 {
    i64::try_from(size).unwrap_or(i64::MAX)
}

const fn trouble(from: FileTrouble) -> FileTroubleWhy {
    match from {
        FileTrouble::Cancelled => FileTroubleWhy::Cancelled,
        FileTrouble::Gone => FileTroubleWhy::Gone,
        FileTrouble::Forbidden => FileTroubleWhy::Forbidden,
        FileTrouble::NoSpace => FileTroubleWhy::NoSpace,
        FileTrouble::TooLarge => FileTroubleWhy::TooLarge,
        FileTrouble::Empty => FileTroubleWhy::Empty,
        FileTrouble::Unreadable => FileTroubleWhy::Unreadable,
        FileTrouble::Changed => FileTroubleWhy::Changed,
        FileTrouble::Busy => FileTroubleWhy::Busy,
        FileTrouble::NoDialog => FileTroubleWhy::NoDialog,
        FileTrouble::Failed => FileTroubleWhy::Failed,
    }
}
