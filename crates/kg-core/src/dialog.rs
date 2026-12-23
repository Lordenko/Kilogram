//! Вибір файла людиною й сайт для браузера: портал в окремому процесі.
//!
//! Портал упізнає того, хто просить, за `/proc/<pid>/root`, а в ядра цей шлях закритий:
//! `PR_SET_DUMPABLE(0)` береже ключі від сусідніх процесів (інваріант 3). Послабити його хоч на
//! мить ядро не може, тож просить інший процес — той самий бінарник, але свіжий образ, у якому
//! ключів ніколи не було. Живе він один діалог.
//!
//! Прохання йде каналом, а не аргументами: ім'я файла вигадала чужа людина, а
//! `/proc/<pid>/cmdline` читають усі.
//!
//! - Ядро → дитина: байт виду, заголовок (для сайту — адреса) і — для збереження — ім'я; перед кожним рядком — його
//!   довжина, `u16` LE. Далі ядро мовчить: кінець потоку означає «діалог більше не потрібен».
//! - Дитина → ядро: байт відповіді, для вибраного — ще й кількість шляхів і самі вони, кожен із NUL
//!   у кінці. Кінець без повної відповіді — не вийшло; чому саме, людині не поможе.

use std::ffi::OsString;
use std::io::{ErrorKind, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::ExitCode;

use kg_platform_linux::{
    Child, ChildCommand, FileChoice, FileDialog, FileRequest, Sandbox, enter_child, ipc_pair,
    safe_file_name, session_bus,
};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::process::{DumpableBehavior, set_dumpable_behavior};

#[cfg(feature = "dev")]
use crate::process::dev;
use crate::tongue::Tongue;
use crate::ui::Lost;

/// Аргумент, за яким бінарник стає процесом діалогу.
pub(crate) const ARGUMENT: &str = "--file-dialog";

const OPEN: u8 = 1;
const SAVE: u8 = 2;
const OPEN_MANY: u8 = 3;
const LINK: u8 = 4;
const CHOSEN: u8 = 1;
const CANCELLED: u8 = 2;
const TOO_MANY: u8 = 3;
const OPENED: u8 = 4;

/// Найдовший рядок прохання: адреса, а заголовки й імена коротші.
const TEXT_MAX: usize = kg_ipc::URL_MAX;
/// Найдовший шлях: `PATH_MAX` рахує й кінцевий NUL.
const PATH_LIMIT: usize = 4095;

/// Більше файлів за раз не надіслати: стільки вміщає альбом.
pub(crate) const PATHS_MAX: usize = kg_ipc::PICKS_MAX;
/// Найдовша відповідь: два байти й шляхи, кожен зі своїм NUL.
const ANSWER_MAX: usize = 2 + PATHS_MAX * (PATH_LIMIT + 1);

/// Чого хочемо.
pub(crate) enum Want<'a> {
    /// Файл, щоб надіслати; `many` — чи можна кілька.
    Open { many: bool },
    /// Файл дизайну. Заголовок свій: зламаний UI не сміє видати одне за інше.
    Design,
    /// Місце, куди записати; `name` — що запропонувати, хоч би хто це ім'я вигадав.
    Save { name: &'a str },
    /// Сайт, який треба відкрити.
    Link { url: &'a str },
}

/// Чим скінчилось.
#[derive(PartialEq, Eq)]
pub(crate) enum Choice {
    /// Абсолютні шляхи: від одного до [`PATHS_MAX`].
    Chosen(Vec<PathBuf>),
    Cancelled,
    /// Сайт відкрито.
    Opened,
    /// Вибрано більше, ніж можна.
    TooMany,
    /// Порталу немає, він відмовив чи процес зник.
    Failed,
}

/// Діалог на екрані.
pub(crate) struct Dialog {
    child: Child,
    answer: Answer,
}

impl Dialog {
    /// Лише з головного потоку (пастка 1 зони `kg-platform-linux`).
    pub(crate) fn open(want: &Want<'_>) -> Result<Self, Lost> {
        let (child, mut socket) = ask_portal(ARGUMENT)?;
        // Кілобайт у порожній буфер свіжого сокета влазить завжди.
        socket
            .write_all(&request(want, &Titles::of(Tongue::ours())))
            .map_err(|_| Lost)?;
        Ok(Self {
            child,
            answer: Answer::from(socket),
        })
    }

    /// `None` — людина ще вибирає. Не блокує ніколи. Відповідь — одна: далі діалог лишається
    /// тільки вбити.
    pub(crate) fn next(&mut self) -> Option<Choice> {
        self.answer.next()
    }

    /// Стає читабельним, коли є відповідь або процес зник.
    pub(crate) fn socket(&self) -> BorrowedFd<'_> {
        self.answer.socket.as_fd()
    }

    /// Убиває процес, не чекаючи: збирає його викликач (`AUDIT.md` D30). Вікно закриє портал, коли
    /// побачить, що того, хто просив, уже немає.
    pub(crate) fn kill(self) -> Child {
        // Як в `Ui::kill`: помилка — лише «такого pidfd немає», а він наш.
        let _ = self.child.signal_kill();
        self.child
    }
}

/// Свіжий образ цього бінарника, якому портал відповість, і неблокувальний канал до нього.
pub(crate) fn ask_portal(argument: &str) -> Result<(Child, UnixStream), Lost> {
    let (ours, theirs) = ipc_pair().map_err(|_| Lost)?;
    let socket = UnixStream::from(ours);
    socket.set_nonblocking(true).map_err(|_| Lost)?;
    let sandbox = Sandbox::dialog(&bus()).map_err(|_| Lost)?;
    // Той самий файл, що вже працює, а не те, що тепер лежить за його шляхом. Середовище порожнє:
    // усе потрібне — у проханні.
    let command = ChildCommand::new("/proc/self/exe").arg(argument);
    #[cfg(feature = "dev")]
    let command = command.env(
        std::env::vars_os()
            .filter(|(name, _)| name == dev::SESSION_BUS)
            .collect(),
    );
    let child = command.sandbox(sandbox).spawn(theirs).map_err(|_| Lost)?;
    Ok((child, socket))
}

/// Відповідь дитини, що приходить частинами.
struct Answer {
    socket: UnixStream,
    read: Vec<u8>,
}

impl From<UnixStream> for Answer {
    fn from(socket: UnixStream) -> Self {
        let read = Vec::new();
        Self { socket, read }
    }
}

impl Answer {
    fn next(&mut self) -> Option<Choice> {
        let mut part = [0; 1024];
        // Довше — не відповідь, і читати далі нема чого.
        while self.read.len() <= ANSWER_MAX {
            match self.socket.read(&mut part) {
                Ok(0) => return Some(choice(&self.read)),
                Ok(n) => self.read.extend_from_slice(part.get(..n)?),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => return None,
                Err(_) => break,
            }
        }
        Some(Choice::Failed)
    }
}

fn choice(answer: &[u8]) -> Choice {
    match answer {
        [CANCELLED] => Choice::Cancelled,
        [TOO_MANY] => Choice::TooMany,
        [OPENED] => Choice::Opened,
        [CHOSEN, count, paths @ ..] => {
            let paths = chosen(*count, paths);
            paths.map_or(Choice::Failed, Choice::Chosen)
        }
        _ => Choice::Failed,
    }
}

/// Рівно `count` шляхів, кожен зі своїм NUL у кінці: обірвана відповідь не стане коротшою.
fn chosen(count: u8, paths: &[u8]) -> Option<Vec<PathBuf>> {
    let paths = paths.strip_suffix(&[0])?.split(|byte| *byte == 0);
    let paths = paths.map(|path| is_path(path).then(|| OsString::from_vec(path.to_vec()).into()));
    let paths = paths.collect::<Option<Vec<_>>>()?;
    (paths.len() == usize::from(count) && paths.len() <= PATHS_MAX).then_some(paths)
}

/// Відповідь ядру про вибране людиною.
fn chosen_answer(paths: &[PathBuf]) -> Vec<u8> {
    let count = u8::try_from(paths.len()).ok();
    let Some(count) = count.filter(|count| usize::from(*count) <= PATHS_MAX) else {
        return vec![TOO_MANY];
    };
    let mut answer = vec![CHOSEN, count];
    for path in paths {
        answer.extend_from_slice(path.as_os_str().as_bytes());
        answer.push(0);
    }
    answer
}

fn is_path(path: &[u8]) -> bool {
    path.starts_with(b"/") && path.len() <= PATH_LIMIT && !path.contains(&0)
}

/// Заголовки вікна мовою людини.
struct Titles {
    open: &'static str,
    design: &'static str,
    open_many: &'static str,
    save: &'static str,
}

impl Titles {
    const fn of(tongue: Tongue) -> Self {
        let (open, design, open_many, save) = match tongue {
            Tongue::Uk => (
                "Виберіть файл",
                "Виберіть файл дизайну",
                "Виберіть файли",
                "Зберегти файл",
            ),
            Tongue::Ru => (
                "Выберите файл",
                "Выберите файл дизайна",
                "Выберите файлы",
                "Сохранить файл",
            ),
            Tongue::En => (
                "Choose a file",
                "Choose a design file",
                "Choose files",
                "Save the file",
            ),
        };
        Self {
            open,
            design,
            open_many,
            save,
        }
    }
}

fn request(want: &Want<'_>, titles: &Titles) -> Vec<u8> {
    let mut out = Vec::new();
    let mut text = |text: &str| {
        // Заголовки короткі, а ім'я обрізає `safe_file_name`.
        let len = u16::try_from(text.len()).unwrap_or(u16::MAX);
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(text.as_bytes());
    };
    let kind = match want {
        Want::Open { many: false } => {
            text(titles.open);
            OPEN
        }
        Want::Design => {
            text(titles.design);
            OPEN
        }
        Want::Open { many: true } => {
            text(titles.open_many);
            OPEN_MANY
        }
        Want::Save { name } => {
            text(titles.save);
            text(&safe_file_name(name));
            SAVE
        }
        Want::Link { url } => {
            text(url);
            LINK
        }
    };
    out.insert(0, kind);
    out
}

/// Процес діалогу. Запущений не ядром — мовчки код 2: людині тут робити нічого.
pub(crate) fn serve() -> ExitCode {
    let Ok(core) = enter_child() else {
        return ExitCode::from(2);
    };
    match ask(core.into()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(Lost) => ExitCode::FAILURE,
    }
}

fn ask(mut core: UnixStream) -> Result<(), Lost> {
    // Інакше у списку процесів було б «exe».
    rustix::thread::set_name(c"kilogram-dialog").map_err(|_| Lost)?;
    let mut kind = [0];
    core.read_exact(&mut kind).map_err(|_| Lost)?;
    let title = text(&mut core)?;
    let name = match kind {
        [OPEN | OPEN_MANY | LINK] => None,
        [SAVE] => Some(text(&mut core)?),
        _ => return Err(Lost),
    };
    // Адресу ядро вже перевірило; тут — щоб помилка в ньому не відкрила файл чи чужу програму.
    let starts = |scheme: &str| {
        let start = title.get(..scheme.len());
        start.is_some_and(|start| start.eq_ignore_ascii_case(scheme))
    };
    let site = starts("https://") || starts("http://");
    if kind == [LINK] && !site {
        return Err(Lost);
    }
    let request = match &name {
        None if kind == [LINK] => FileRequest::Link { url: &title },
        None => FileRequest::Open {
            title: &title,
            many: kind == [OPEN_MANY],
        },
        Some(name) => FileRequest::Save {
            title: &title,
            name,
        },
    };
    // Без цього портал відмовить: `/proc/<pid>/root` незагартованого процесу він прочитає, а
    // нашого — ні. Відкривати тут нічого: образ свіжий, ключів і листування в ньому не було, а
    // канал дає лише назвати файл — те саме, що може й підставний портал на шині користувача.
    // Дампа на диск однаково не буде: `RLIMIT_CORE = 1` лишається.
    set_dumpable_behavior(DumpableBehavior::Dumpable).map_err(|_| Lost)?;
    let mut dialog = FileDialog::open_at(&bus(), &request).map_err(|_| Lost)?;
    let answer = loop {
        match dialog.poll().map_err(|_| Lost)? {
            Some(FileChoice::Chosen(paths)) => break chosen_answer(&paths),
            Some(FileChoice::Cancelled) => break vec![CANCELLED],
            Some(FileChoice::Opened) => break vec![OPENED],
            None => wait(&dialog, &core)?,
        }
    };
    // Обірваної на півслові відповіді ядро за вибране не візьме: у ній сказано, скільки шляхів.
    core.write_all(&answer).map_err(|_| Lost)
}

/// Чекає на портал; ядро закрило канал чи сказало зайве — [`Lost`], і діалог закриває `Drop`.
fn wait(dialog: &FileDialog, core: &UnixStream) -> Result<(), Lost> {
    let mut fds = [
        PollFd::new(core, PollFlags::IN),
        PollFd::new(dialog, PollFlags::IN),
    ];
    // Прочитане, але не оброблене, дескриптор уже не покаже.
    let timeout = dialog.has_buffered().then(Timespec::default);
    match poll(&mut fds, timeout.as_ref()) {
        Ok(_) | Err(rustix::io::Errno::INTR) => {}
        Err(_) => return Err(Lost),
    }
    let [core, _] = &fds;
    if core.revents().is_empty() {
        Ok(())
    } else {
        Err(Lost)
    }
}

/// Рядок прохання.
fn text(core: &mut UnixStream) -> Result<String, Lost> {
    let mut len = [0; 2];
    core.read_exact(&mut len).map_err(|_| Lost)?;
    let len = usize::from(u16::from_le_bytes(len));
    if len > TEXT_MAX {
        return Err(Lost);
    }
    let mut text = vec![0; len];
    core.read_exact(&mut text).map_err(|_| Lost)?;
    String::from_utf8(text).map_err(|_| Lost)
}

/// Шина, на якій портал: її знають обидва процеси — ядро дозволяє дитині саме цей сокет.
/// Сесійна шина користувача.
pub(crate) fn bus() -> PathBuf {
    #[cfg(feature = "dev")]
    if let Some(path) = std::env::var_os(dev::SESSION_BUS) {
        return path.into();
    }
    session_bus()
}

/// Діалог для живої перевірки (`tests/dialog.rs`): справжній запуск, лише без ядра довкола.
#[cfg(feature = "dev")]
pub struct Trial(Dialog);

#[cfg(feature = "dev")]
impl Trial {
    /// `save` — запропоноване ім'я; `None` — вибрати, що прочитати: `many` — чи можна кілька.
    #[must_use]
    pub fn open(save: Option<&str>, many: bool) -> Option<Self> {
        let want = save.map_or(Want::Open { many }, |name| Want::Save { name });
        Dialog::open(&want).ok().map(Self)
    }

    /// Процес діалогу.
    #[must_use]
    pub fn pid(&self) -> u32 {
        self.0.child.id()
    }

    /// Чекає на відповідь, вбиває процес і збирає його.
    ///
    /// # Errors
    /// Файла не вибрано: `false` — людина скасувала, `true` — не вийшло.
    pub fn finish(mut self) -> Result<Vec<PathBuf>, bool> {
        let choice = loop {
            if let Some(choice) = self.0.next() {
                break choice;
            }
            let _ = poll(&mut [PollFd::new(&self.0.socket(), PollFlags::IN)], None);
        };
        let _ = self.0.kill().wait();
        match choice {
            Choice::Chosen(paths) => Ok(paths),
            Choice::Cancelled => Err(false),
            Choice::TooMany | Choice::Opened | Choice::Failed => Err(true),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Що ядро зрозуміє з відповіді `parts`, після якої канал закрито.
    fn answered(parts: &[&[u8]]) -> Option<Choice> {
        let (ours, theirs) = ipc_pair().unwrap();
        let (ours, mut theirs) = (UnixStream::from(ours), UnixStream::from(theirs));
        ours.set_nonblocking(true).unwrap();
        let mut answer = Answer::from(ours);
        for part in parts {
            theirs.write_all(part).unwrap();
            // Без кінця потоку відповіді ще немає — хіба що вона вже завелика.
            if let Some(early) = answer.next() {
                return Some(early);
            }
        }
        drop(theirs);
        answer.next()
    }

    #[test]
    fn answers_are_read_to_the_end() {
        let chosen = |paths: &[&str]| {
            let paths = paths.iter().map(PathBuf::from);
            Some(Choice::Chosen(paths.collect()))
        };
        assert!(answered(&[&[CHOSEN, 1], b"/a", b" b\0"]) == chosen(&["/a b"]));
        assert!(answered(&[&[CHOSEN, 1, b'/', 0xff, 0]]) != Some(Choice::Failed));
        assert!(answered(&[&[CHOSEN, 2], b"/b\0", b"/a\0"]) == chosen(&["/b", "/a"]));
        assert!(answered(&[&[CANCELLED]]) == Some(Choice::Cancelled));
        assert!(answered(&[&[OPENED]]) == Some(Choice::Opened));
        assert!(answered(&[&[TOO_MANY]]) == Some(Choice::TooMany));
        let longest = format!("/{}", "a".repeat(PATH_LIMIT - 1));
        let all = [longest.as_str(); PATHS_MAX];
        let paths: Vec<_> = all.iter().map(PathBuf::from).collect();
        let answer = chosen_answer(&paths);
        assert_eq!(answer.len(), ANSWER_MAX);
        // Канал сокета менший за таку відповідь: читають її частинами.
        assert!(choice(&answer) == Choice::Chosen(paths.clone()));
        assert!(chosen_answer(&[paths, vec!["/x".into()]].concat()) == [TOO_MANY]);
    }

    #[test]
    fn anything_else_is_a_failure() {
        let long = [b"\x01\x01/".as_slice(), &[b'a'; PATH_LIMIT], &[0]].concat();
        let endless = vec![b'/'; 64 * 1024];
        let many = [[CHOSEN, 11].as_slice(), &b"/a\0".repeat(11)].concat();
        let broken: [&[&[u8]]; 17] = [
            &[],
            &[&[0]],
            &[&[5]],
            &[&[OPENED], b"/a"],
            &[&[CANCELLED, CANCELLED]],
            &[&[TOO_MANY, 0]],
            &[&[CHOSEN]],
            &[&[CHOSEN, 0]],
            &[&[CHOSEN, 1]],
            &[&[CHOSEN, 1], b"a/b\0"],
            &[&[CHOSEN, 1], b"/a"],
            &[&[CHOSEN, 1], b"/a\0/b\0"],
            &[&[CHOSEN, 2], b"/a\0/b"],
            &[&[CHOSEN, 2], b"/a\0"],
            &[&many],
            &[&long],
            &[&endless],
        ];
        for parts in broken {
            assert!(answered(parts) == Some(Choice::Failed));
        }
    }

    #[test]
    fn requests_carry_a_clean_name() {
        let titles = Titles::of(Tongue::En);
        let saved = request(
            &Want::Save {
                name: "../\u{202E}a",
            },
            &titles,
        );
        assert_eq!(saved, b"\x02\x0d\0Save the file\x01\0a");
        let opened = request(&Want::Open { many: false }, &titles);
        assert_eq!(opened, b"\x01\x0d\0Choose a file");
        let design = request(&Want::Design, &titles);
        assert_eq!(design, b"\x01\x14\0Choose a design file");
        let opened = request(&Want::Open { many: true }, &titles);
        assert_eq!(opened, b"\x03\x0c\0Choose files");
        let long = "a".repeat(100_000);
        assert!(request(&Want::Save { name: &long }, &titles).len() < TEXT_MAX);
        let link = request(&Want::Link { url: "https://a.b" }, &titles);
        assert_eq!(link, b"\x04\x0b\0https://a.b");
    }

    #[test]
    fn titles_follow_the_first_locale_that_is_set() {
        let open = |all: &str, messages: &str, lang: &str| {
            Titles::of(Tongue::of([all, messages, lang].map(Into::into))).open
        };
        assert_eq!(open("", "", "uk_UA.UTF-8"), "Виберіть файл");
        assert_eq!(open("", "ru", "uk_UA.UTF-8"), "Выберите файл");
        assert_eq!(open("C.UTF-8", "ru", "uk"), "Choose a file");
        assert_eq!(open("", "", ""), "Choose a file");
        assert_eq!(open("", "", "ukr"), "Choose a file");
    }
}
