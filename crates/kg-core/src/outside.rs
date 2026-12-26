//! Потік файлів людини: читає те, що вона вибрала надіслати, і пише те, що вона зберігає.
//!
//! Диск під вибраним шляхом може бути мережевий чи FUSE і не відповісти ніколи, тож торкається
//! його лише цей потік, а головний тільки чекає на поштову скриньку. Шлях сюди приходить від
//! порталу (`dialog`), тобто від людини, а не від UI.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, ErrorKind, Write};
use std::ops::Range;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::fs::{FileExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use kg_crypto::{Entropy, OsEntropy, wipe_call_stack};
use rustix::fs::{AtFlags, Mode, OFlags, open, openat, renameat, unlinkat};
use rustix::io::Errno;

use crate::mailbox::{Inbox, Outbox, mailbox};
use crate::process::Fatal;
use crate::seat::Seat;

/// Найбільший файл, який приймає Telegram: 4000 частин по 512 КіБ.
const SIZE_MAX: u64 = 4000 * 512 * 1024;

/// Ім'я скопійованої картинки: справжнього в неї немає.
const COPIED: &str = "image.png";

/// Доручення. На кожне, крім [`Errand::Close`] й [`Errand::Abandon`], — рівно одна [`Outcome`].
/// Відкритих у кожного акаунта: на читання — по одному на кожне місце у вибраному, на запис — один,
/// і новий кидає попередній. Чужих він не чіпає: надсилання й збереження тривають і тоді, коли на
/// екрані вже інший акаунт.
pub(crate) enum Errand {
    /// Відкрити, щоб читати: це файл номер `place` серед вибраних.
    Open { place: u8, path: PathBuf },
    /// Те саме, але файла немає: це скопійована картинка, і на диск вона не лягає (інваріант 1).
    Hold { place: u8, bytes: Vec<u8> },
    /// Прочитати `len` байтів відкритого, починаючи з `from`; за кінцем файла — менше.
    Read { place: u8, from: u64, len: usize },
    /// Прочитати ці місця відкритого й дописати їх до `bytes`: відео збирається з частин
    /// (`AUDIT.md` S148).
    Gather {
        place: u8,
        bytes: Vec<u8>,
        ranges: Vec<Range<u64>>,
    },
    /// Прочитати весь файл, не довший за `most`. Відкритих для читання не чіпає.
    Take { path: PathBuf, most: usize },
    /// Почати писати; під вибраним іменем файл з'явиться лише з [`Errand::Finish`].
    Create(PathBuf),
    /// Дописати в кінець.
    Write(Vec<u8>),
    /// Записане — під вибране ім'я, замість того, що там було: про заміну спитав портал.
    Finish,
    /// Кинути все, що читали.
    Close,
    /// Кинути те, що писали, і видалити недописане.
    Abandon,
}

/// Що вийшло. Після [`Outcome::Failed`] того файла вже не відкрито.
pub(crate) enum Outcome {
    /// Ім'я — для показу, без шляху.
    Opened {
        name: String,
        size: u64,
    },
    Read(Vec<u8>),
    Created,
    Written,
    Finished,
    Failed(Trouble),
}

/// Чому не вийшло: рівно стільки, щоб людина знала, що робити.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Trouble {
    /// Каталог, пристрій, канал.
    NotAFile,
    Empty,
    TooLarge,
    NoSpace,
    /// Файл змінили, поки ми його читали: надіслане було б сумішшю двох версій.
    Changed,
    Failed,
}

impl From<io::Error> for Trouble {
    fn from(e: io::Error) -> Self {
        match e.raw_os_error().map(Errno::from_raw_os_error) {
            Some(Errno::NOSPC | Errno::DQUOT) => Self::NoSpace,
            // Сокет не відкривається взагалі.
            Some(Errno::NXIO) => Self::NotAFile,
            _ => Self::Failed,
        }
    }
}

impl From<Errno> for Trouble {
    fn from(e: Errno) -> Self {
        io::Error::from(e).into()
    }
}

/// Чия робота і її номер.
type Job = (Seat, u32);

/// Ручка головного потоку.
pub(crate) struct Outside {
    errands: mpsc::Sender<(Job, Errand)>,
    outcomes: Inbox<(Job, Outcome)>,
}

impl Outside {
    pub(crate) fn start() -> Result<Self, Fatal> {
        let (errands, inbox) = mpsc::channel();
        let (outbox, outcomes) = mailbox()?;
        std::thread::Builder::new()
            .name("kg-outside".into())
            .spawn(move || run(&inbox, &outbox))?;
        Ok(Self { errands, outcomes })
    }

    /// `job` повертається з відповіддю. Зниклий потік покаже [`Self::next`].
    pub(crate) fn send(&self, job: Job, errand: Errand) {
        let _ = self.errands.send((job, errand));
    }

    /// Наступна відповідь; `None` — поки немає.
    pub(crate) fn next(&self) -> Result<Option<(Job, Outcome)>, Fatal> {
        self.outcomes.next().map_err(|_| Fatal::Outside)
    }

    /// Стає читабельним, коли є відповідь.
    pub(crate) fn ready(&self) -> BorrowedFd<'_> {
        self.outcomes.as_fd()
    }

    /// Кидає відкрите й чекає, доки потік прибере недописане, але не довше за `limit`: вихід чи
    /// свіжий образ зупинили б його раніше, і шматок файла лишився б на диску. Доручення, які ще
    /// в черзі, потік спершу доробить.
    pub(crate) fn stop(self, limit: Duration) {
        drop(self.errands);
        self.outcomes.drain(limit);
    }
}

/// Відкрите одним акаунтом.
#[derive(Default)]
struct Worker {
    /// Відкриті всі, доки їх не надіслано: під тим самим шляхом потім міг би лежати інший файл.
    sources: BTreeMap<u8, Source>,
    draft: Option<Draft>,
}

fn run(inbox: &mpsc::Receiver<(Job, Errand)>, outbox: &Outbox<(Job, Outcome)>) {
    let mut open: BTreeMap<Seat, Worker> = BTreeMap::new();
    while let Ok((job, errand)) = inbox.recv() {
        let worker = open.entry(job.0).or_default();
        let outcome = worker.perform(errand);
        if worker.sources.is_empty() && worker.draft.is_none() {
            open.remove(&job.0);
        }
        // Кадри бібліотек лишають на стеку те, що бачили (`AUDIT.md` S8).
        wipe_call_stack();
        if let Some(outcome) = outcome {
            outbox.send((job, outcome));
        }
    }
}

impl Worker {
    #[inline(never)]
    fn perform(&mut self, errand: Errand) -> Option<Outcome> {
        let done = match errand {
            Errand::Open { place, path } => {
                self.sources.remove(&place);
                self.open(place, &path)
            }
            Errand::Hold { place, bytes } => {
                let size = bytes.len() as u64;
                self.sources.insert(place, Source::Held(bytes));
                Ok(Outcome::Opened {
                    name: COPIED.into(),
                    size,
                })
            }
            Errand::Read { place, from, len } => self.read(place, |source| source.read(from, len)),
            Errand::Gather {
                place,
                bytes,
                ranges,
            } => self.read(place, |source| source.gather(bytes, &ranges)),
            Errand::Take { path, most } => {
                Source::open(&path).and_then(|source| match usize::try_from(source.size()) {
                    Ok(size) if size <= most => source.read(0, size).map(Outcome::Read),
                    _ => Err(Trouble::TooLarge),
                })
            }
            Errand::Create(path) => {
                self.draft = None;
                Draft::new(&path).map(|draft| {
                    self.draft = Some(draft);
                    Outcome::Created
                })
            }
            Errand::Write(bytes) => self.write(&bytes),
            Errand::Finish => {
                let draft = self.draft.take().ok_or(Trouble::Failed);
                draft.and_then(Draft::finish).map(|()| Outcome::Finished)
            }
            Errand::Close => {
                self.sources.clear();
                return None;
            }
            Errand::Abandon => {
                self.draft = None;
                return None;
            }
        };
        Some(done.unwrap_or_else(Outcome::Failed))
    }

    fn open(&mut self, place: u8, path: &Path) -> Result<Outcome, Trouble> {
        let source = Source::open(path)?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let outcome = Outcome::Opened {
            name: crate::net::line(&name),
            size: source.size(),
        };
        self.sources.insert(place, source);
        Ok(outcome)
    }

    /// Невдалий файл не повертається на місце: читати чи дописувати його далі нема сенсу.
    fn read(
        &mut self,
        place: u8,
        read: impl FnOnce(&Source) -> Result<Vec<u8>, Trouble>,
    ) -> Result<Outcome, Trouble> {
        let source = self.sources.remove(&place).ok_or(Trouble::Failed)?;
        let bytes = read(&source)?;
        self.sources.insert(place, source);
        Ok(Outcome::Read(bytes))
    }

    fn write(&mut self, bytes: &[u8]) -> Result<Outcome, Trouble> {
        let mut draft = self.draft.take().ok_or(Trouble::Failed)?;
        draft.file.write_all(bytes)?;
        self.draft = Some(draft);
        Ok(Outcome::Written)
    }
}

/// За чим видно, що файл змінили.
#[derive(PartialEq, Eq)]
struct Stamp {
    size: u64,
    modified: (i64, i64),
}

impl Stamp {
    fn of(file: &File) -> Result<Self, Trouble> {
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Err(Trouble::NotAFile);
        }
        Ok(Self {
            size: meta.size(),
            modified: (meta.mtime(), meta.mtime_nsec()),
        })
    }
}

/// Те, що надсилають.
enum Source {
    File(File, Stamp),
    /// Скопійована картинка.
    Held(Vec<u8>),
}

impl Source {
    fn open(path: &Path) -> Result<Self, Trouble> {
        // Без `NONBLOCK` канал без співрозмовника тримав би потік вічно, без `NOCTTY` термінал міг
        // би стати нашим. Що це звичайний файл, видно лише з уже відкритого.
        let flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOCTTY | OFlags::CLOEXEC;
        let file = File::from(open(path, flags, Mode::empty())?);
        let stamp = Stamp::of(&file)?;
        match stamp.size {
            0 => Err(Trouble::Empty),
            1..=SIZE_MAX => Ok(Self::File(file, stamp)),
            _ => Err(Trouble::TooLarge),
        }
    }

    const fn size(&self) -> u64 {
        match self {
            Self::File(_, stamp) => stamp.size,
            Self::Held(bytes) => bytes.len() as u64,
        }
    }

    fn read(&self, from: u64, len: usize) -> Result<Vec<u8>, Trouble> {
        let left = usize::try_from(self.size().saturating_sub(from)).unwrap_or(usize::MAX);
        let mut bytes = vec![0; len.min(left)];
        self.fill(&mut bytes, from)?;
        self.check()?;
        Ok(bytes)
    }

    fn gather(&self, mut bytes: Vec<u8>, ranges: &[Range<u64>]) -> Result<Vec<u8>, Trouble> {
        for range in ranges {
            let len = range.end.saturating_sub(range.start);
            let start = bytes.len();
            let end = usize::try_from(len)
                .ok()
                .and_then(|len| start.checked_add(len));
            bytes.resize(end.ok_or(Trouble::Failed)?, 0);
            self.fill(bytes.get_mut(start..).unwrap_or_default(), range.start)?;
        }
        self.check()?;
        Ok(bytes)
    }

    fn fill(&self, bytes: &mut [u8], from: u64) -> Result<(), Trouble> {
        let file = match self {
            Self::File(file, _) => file,
            Self::Held(held) => {
                let from = usize::try_from(from).map_err(|_| Trouble::Failed)?;
                let part = held.get(from..).and_then(|rest| rest.get(..bytes.len()));
                bytes.copy_from_slice(part.ok_or(Trouble::Failed)?);
                return Ok(());
            }
        };
        match file.read_exact_at(bytes, from) {
            Err(e) if e.kind() == ErrorKind::UnexpectedEof => Err(Trouble::Changed),
            done => Ok(done?),
        }
    }

    /// Після читання, а не до: зміна посеред нього теж рахується.
    fn check(&self) -> Result<(), Trouble> {
        match self {
            Self::File(file, stamp) if Stamp::of(file)? != *stamp => Err(Trouble::Changed),
            Self::File(..) | Self::Held(_) => Ok(()),
        }
    }
}

/// Файл, який ще пишуть: лежить поруч із вибраним місцем під прихованим іменем. `Drop` без
/// [`Draft::finish`] його видаляє.
struct Draft {
    file: File,
    /// Каталог дескриптором, а не шляхом: його могли б тим часом перейменувати.
    dir: OwnedFd,
    hidden: String,
    name: OsString,
    placed: bool,
}

impl Draft {
    fn new(path: &Path) -> Result<Self, Trouble> {
        let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
            return Err(Trouble::Failed);
        };
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
        let dir = open(dir, flags, Mode::empty())?;
        let mut random = [0; 8];
        OsEntropy.fill(&mut random).map_err(|_| Trouble::Failed)?;
        // Без назви застосунку: після збою живлення такий файл лишиться, і видавати, хто його
        // писав, не мусить.
        let hidden = format!(".{:016x}.part", u64::from_ne_bytes(random));
        let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC;
        let file = openat(&dir, &hidden, flags, Mode::RUSR | Mode::WUSR)?;
        Ok(Self {
            file: file.into(),
            dir,
            hidden,
            name: OsStr::to_os_string(name),
            placed: false,
        })
    }

    fn finish(mut self) -> Result<(), Trouble> {
        // Спершу вміст, потім ім'я: після збою живлення під вибраним іменем буде або старий файл,
        // або весь новий.
        self.file.sync_all()?;
        renameat(&self.dir, &self.hidden, &self.dir, &self.name)?;
        self.placed = true;
        // Файл уже на місці й цілий, а не кожна файлова система вміє `fsync` каталогу: «не вийшло»
        // було б неправдою.
        let _ = rustix::fs::fsync(&self.dir);
        Ok(())
    }
}

impl Drop for Draft {
    fn drop(&mut self) {
        if !self.placed {
            let _ = unlinkat(&self.dir, &self.hidden, AtFlags::empty());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Instant, SystemTime};

    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    use rustix::fs::{CWD, FileType, mknodat};

    use super::*;

    const LIMIT: Duration = Duration::from_secs(10);

    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Self {
            let id = std::process::id();
            let dir = std::env::temp_dir().join(format!("kg-outside-{name}-{id}"));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }

        fn file(&self, name: &str, content: &[u8]) -> PathBuf {
            let path = self.0.join(name);
            fs::write(&path, content).unwrap();
            path
        }

        fn names(&self) -> Vec<String> {
            let entries = fs::read_dir(&self.0).unwrap();
            let mut names: Vec<_> = entries
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Відповідь рядком: самі типи `Debug` навмисно не мають.
    fn told(outcome: Outcome) -> String {
        match outcome {
            Outcome::Opened { name, size } => format!("opened {name} {size}"),
            Outcome::Read(bytes) => format!("read {}", String::from_utf8(bytes).unwrap()),
            Outcome::Created => "created".into(),
            Outcome::Written => "written".into(),
            Outcome::Finished => "finished".into(),
            Outcome::Failed(why) => format!("{why:?}"),
        }
    }

    fn answer(outside: &Outside) -> (u32, String) {
        let begin = Instant::now();
        loop {
            if let Some(((_, number), outcome)) = outside.next().unwrap() {
                return (number, told(outcome));
            }
            assert!(begin.elapsed() < LIMIT, "the thread is silent");
            let mut ready = [PollFd::from_borrowed_fd(outside.ready(), PollFlags::IN)];
            let second = Timespec {
                tv_sec: 1,
                tv_nsec: 0,
            };
            poll(&mut ready, Some(&second)).unwrap();
        }
    }

    fn ask(outside: &Outside, errand: Errand) -> String {
        outside.send((Seat::NOBODY, 7), errand);
        let (number, told) = answer(outside);
        assert_eq!(number, 7);
        told
    }

    fn open_at(place: u8, path: PathBuf) -> Errand {
        Errand::Open { place, path }
    }

    #[test]
    fn several_files_are_open_at_once() {
        let dir = Dir::new("several");
        let (a, b) = (dir.file("a", b"first"), dir.file("b", b"second"));
        let outside = Outside::start().unwrap();
        assert_eq!(ask(&outside, open_at(0, a.clone())), "opened a 5");
        assert_eq!(ask(&outside, open_at(1, b)), "opened b 6");
        let read = |place| {
            ask(
                &outside,
                Errand::Read {
                    place,
                    from: 0,
                    len: 9,
                },
            )
        };
        // Під тим самим іменем уже інший файл, а надіслати треба вибраний.
        fs::remove_file(&a).unwrap();
        dir.file("a", b"other");
        assert_eq!(read(0), "read first");
        assert_eq!(read(1), "read second");
        assert_eq!(read(2), "Failed");
        outside.send((Seat::NOBODY, 1), Errand::Close);
        assert_eq!(read(0), "Failed");
        assert_eq!(read(1), "Failed");
    }

    #[test]
    fn a_file_is_read_in_parts() {
        let dir = Dir::new("read");
        let path = dir.file("за\u{202E}віт.txt", b"0123456789");
        let outside = Outside::start().unwrap();
        assert_eq!(ask(&outside, open_at(0, path)), "opened завіт.txt 10");
        let read = |from, len| {
            ask(
                &outside,
                Errand::Read {
                    place: 0,
                    from,
                    len,
                },
            )
        };
        assert_eq!(read(4, 4), "read 4567");
        assert_eq!(read(0, 4), "read 0123");
        assert_eq!(read(8, 4), "read 89");
        assert_eq!(read(10, 4), "read ");
        assert_eq!(read(u64::MAX, 4), "read ");
        // Невдале відкриття теж кидає попередній файл.
        assert_eq!(ask(&outside, open_at(0, dir.0.join("немає"))), "Failed");
        assert_eq!(read(0, 4), "Failed");
    }

    #[test]
    fn only_plain_files_of_a_fair_size_are_opened() {
        let dir = Dir::new("open");
        let fifo = dir.0.join("fifo");
        let mode = Mode::RUSR | Mode::WUSR;
        mknodat(CWD, &fifo, FileType::Fifo, mode, 0).unwrap();
        let socket = dir.0.join("socket");
        let _listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let sized = |name: &str, size| {
            let path = dir.file(name, b"");
            let file = File::options().write(true).open(&path).unwrap();
            file.set_len(size).unwrap();
            path
        };
        let outside = Outside::start().unwrap();
        for (path, expected) in [
            (fifo, "NotAFile"),
            (socket, "NotAFile"),
            (dir.0.clone(), "NotAFile"),
            ("/".into(), "NotAFile"),
            ("/dev/null".into(), "NotAFile"),
            (sized("empty", 0), "Empty"),
            (sized("largest", SIZE_MAX), "opened largest 2097152000"),
            (sized("larger", SIZE_MAX + 1), "TooLarge"),
        ] {
            assert_eq!(ask(&outside, open_at(0, path)), expected);
        }
    }

    #[test]
    fn a_file_that_changed_is_not_read_further() {
        let dir = Dir::new("changed");
        let outside = Outside::start().unwrap();
        let read = |from| {
            ask(
                &outside,
                Errand::Read {
                    place: 0,
                    from,
                    len: 4,
                },
            )
        };
        let edits: [fn(&File); 3] = [
            |file| file.set_len(5).unwrap(),
            |file| file.set_len(20).unwrap(),
            |file| file.set_modified(SystemTime::UNIX_EPOCH).unwrap(),
        ];
        for edit in edits {
            let path = dir.file("file", b"0123456789");
            ask(&outside, open_at(0, path.clone()));
            assert_eq!(read(0), "read 0123");
            edit(&File::options().write(true).open(path).unwrap());
            assert_eq!(read(4), "Changed");
            assert_eq!(read(0), "Failed");
        }
    }

    #[test]
    fn a_saved_file_appears_whole() {
        let dir = Dir::new("save");
        let target = dir.file("звіт", b"old");
        let outside = Outside::start().unwrap();
        assert_eq!(ask(&outside, Errand::Create(target.clone())), "created");
        assert_eq!(ask(&outside, Errand::Write(b"new ".to_vec())), "written");
        assert_eq!(ask(&outside, Errand::Write(b"text".to_vec())), "written");
        // До кінця — старий файл, а новий прихований і лише для власника.
        assert_eq!(fs::read(&target).unwrap(), b"old");
        let names = dir.names();
        let [hidden, _] = names.as_slice() else {
            panic!("{names:?}");
        };
        assert!(hidden.starts_with('.'), "{hidden}");
        let mode = fs::metadata(dir.0.join(hidden)).unwrap().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(ask(&outside, Errand::Finish), "finished");
        assert_eq!(fs::read(&target).unwrap(), b"new text");
        assert_eq!(dir.names(), ["звіт"]);
        assert_eq!(ask(&outside, Errand::Finish), "Failed");
        assert_eq!(ask(&outside, Errand::Write(b"x".to_vec())), "Failed");
    }

    #[test]
    fn what_was_not_finished_is_removed() {
        let dir = Dir::new("forget");
        let source = dir.file("source", b"text");
        let outside = Outside::start().unwrap();
        let begin = || {
            assert_eq!(ask(&outside, Errand::Create(dir.0.join("new"))), "created");
            assert_eq!(ask(&outside, Errand::Write(b"text".to_vec())), "written");
            assert_eq!(dir.names().len(), 2);
        };
        ask(&outside, open_at(0, source));
        begin();
        // На ці двоє відповіді немає: наступна — вже на читання, і файла для нього теж.
        outside.send((Seat::NOBODY, 1), Errand::Close);
        outside.send((Seat::NOBODY, 1), Errand::Abandon);
        outside.send(
            (Seat::NOBODY, 2),
            Errand::Read {
                place: 0,
                from: 0,
                len: 1,
            },
        );
        assert_eq!(answer(&outside), (2, "Failed".into()));
        assert_eq!(dir.names(), ["source"]);
        // Нове збереження кидає попереднє.
        begin();
        begin();
        // Під вибраним іменем з'явився каталог: стати на його місце файл не може.
        fs::create_dir(dir.0.join("new")).unwrap();
        assert_eq!(ask(&outside, Errand::Finish), "Failed");
        assert_eq!(dir.names(), ["new", "source"]);
        fs::remove_dir(dir.0.join("new")).unwrap();
        begin();
        outside.stop(LIMIT);
        assert_eq!(dir.names(), ["source"]);
    }

    /// Акаунт, який вибрав файл чи зберігає свій, не кидає того, що ще робить інший.
    #[test]
    fn accounts_do_not_touch_the_files_of_each_other() {
        let dir = Dir::new("two");
        let seats = crate::seat::Seats::default();
        let (one, two) = (seats.next(), seats.next());
        let outside = Outside::start().unwrap();
        let ask = |seat, errand| {
            outside.send((seat, 7), errand);
            answer(&outside).1
        };
        ask(one, open_at(0, dir.file("one", b"first")));
        ask(one, Errand::Create(dir.0.join("saved")));
        ask(two, open_at(0, dir.file("two", b"other")));
        ask(two, Errand::Create(dir.0.join("thrown")));
        outside.send((two, 0), Errand::Close);
        outside.send((two, 0), Errand::Abandon);
        assert_eq!(
            ask(
                one,
                Errand::Read {
                    place: 0,
                    from: 0,
                    len: 5
                }
            ),
            "read first"
        );
        assert_eq!(ask(one, Errand::Finish), "finished");
        assert_eq!(dir.names(), ["one", "saved", "two"]);
    }

    #[test]
    fn missing_rights_are_a_failure() {
        if rustix::process::geteuid().is_root() {
            return;
        }
        let dir = Dir::new("rights");
        let path = dir.file("closed", b"text");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        fs::set_permissions(&dir.0, fs::Permissions::from_mode(0o500)).unwrap();
        let outside = Outside::start().unwrap();
        assert_eq!(ask(&outside, open_at(0, path)), "Failed");
        assert_eq!(ask(&outside, Errand::Create(dir.0.join("new"))), "Failed");
        assert_eq!(ask(&outside, Errand::Create("/".into())), "Failed");
        fs::set_permissions(&dir.0, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(dir.names(), ["closed"]);
    }

    #[test]
    fn a_full_disk_is_told_apart() {
        for (errno, trouble) in [
            (Errno::NOSPC, Trouble::NoSpace),
            (Errno::DQUOT, Trouble::NoSpace),
            (Errno::IO, Trouble::Failed),
        ] {
            assert_eq!(Trouble::from(errno), trouble);
        }
    }
}
