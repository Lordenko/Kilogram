//! Файли в дорозі: із сервера, у сервер, у файл людини, у сховище й на екран.
//!
//! Усі дороги однакові: взяти шматок у джерела, віддати його приймачу, дочекатись, доки той
//! візьме, і лише тоді просити наступний. Тож у пам'яті й у кожній черзі — не більше одного
//! шматка [`PART`] на роботу, скільки б важив файл, і блокування не чекає за рештою
//! (`AUDIT.md` S45).
//!
//! Тут — самі рішення, без жодної дії: події заходять методами, а що робити, каже
//! [`Files::next`]. Робіт кожного виду ([`Lane`]) — по одній, решта чекає в черзі.

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use kg_crypto::{Entropy, OsEntropy};
use kg_ipc::{
    Content, FileAsk, FileNews, FileTrouble, PART_MAX, PHOTO_MAX, PICTURE_MAX, PictureOf,
};
use kg_store::MediaId;
use kg_store::chats::{Load, Outgoing};

use crate::chats::{Ask, Cargo};
use crate::dialog::Choice;
use crate::net::{Passed, Piece, Spot, Uploaded, Work};
use crate::outside::{Errand, Outcome, Trouble};

/// Шматок файла: стільки ж сервер віддає й приймає за один запит.
pub(crate) const PART: usize = PART_MAX;
/// Картинок, що чекають на показ: більше на екрані не буває.
const LOOKS_MAX: usize = 48;
/// Збережень, що чекають.
const SAVES_MAX: usize = 16;
/// Після стількох невдач поспіль картинку краще не чекати: людина догорне — UI попросить знову.
const TRIES_MAX: u32 = 5;
/// Частіше показувати, скільки пройшло, нема кому.
const TELL: Duration = Duration::from_millis(150);
/// Файл, більший за стільки, сервер бере іншим запитом.
const BIG: u64 = 10 * 1024 * 1024;
/// Найбільша сторона фото, яку людина може надіслати.
const SIDE_MAX: u32 = 5000;

/// Що зробити головному потоку. Число — номер роботи: з ним повертається й відповідь.
pub(crate) enum Do {
    Shelf(u32, Shelf),
    Net(Piece),
    Outside(u32, Errand),
    Tell(FileNews),
    Work(Work),
    Ask(Ask),
    /// Показати діалог: ім'я — куди зберегти, `None` — що надіслати.
    Dialog(Option<String>),
    /// Діалог на екрані вже ні до чого.
    CloseDialog,
}

/// Що зробити потоку сховища.
pub(crate) enum Shelf {
    /// Що за файл у повідомленні.
    Find {
        chat: i64,
        id: i64,
    },
    /// Місце під файл; `chat` — куди його надсилатимуть.
    Create {
        len: u64,
        chat: Option<i64>,
    },
    Put(Vec<u8>),
    /// Записано все: це файл із таким номером.
    Keep {
        file: i64,
        size: u64,
    },
    /// Записано все: надіслати.
    Send(Box<Letter>),
    Read {
        media: MediaId,
        from: u64,
        len: usize,
    },
    /// Недописане не потрібне. Відповіді немає.
    Drop,
}

/// Що відповів потік сховища.
pub(crate) enum Shelved {
    Found(Box<Found>),
    /// На [`Shelf::Create`] і [`Shelf::Put`].
    Ready,
    Kept(MediaId),
    Sent,
    Read(Vec<u8>),
    Failed(FileTrouble),
}

/// Файл повідомлення.
pub(crate) struct Found {
    /// Під яким ім'ям пропонувати зберегти.
    pub(crate) name: String,
    pub(crate) size: u64,
    pub(crate) picture: bool,
    /// Одноразове фото, якого ще не відкривали.
    pub(crate) openable: bool,
    pub(crate) protected: bool,
    pub(crate) stored: Option<MediaId>,
    /// Де брати на сервері.
    pub(crate) spot: Option<Spot>,
}

/// Повідомлення з файлом, яке ще треба поставити в чергу.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Letter {
    pub(crate) chat: i64,
    pub(crate) reply: i64,
    pub(crate) text: String,
    pub(crate) content: Content,
    pub(crate) name: String,
    pub(crate) size: u64,
    pub(crate) sides: (u32, u32),
}

/// Вид роботи: одночасно — по одній кожного.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lane {
    /// Картинка на екран.
    Look,
    /// Що зберегти: далі — діалог.
    Choose,
    Save,
    /// Вибране людиною — показати.
    Pick,
    /// Вибране — у сховище й у чергу.
    Send,
    Upload,
}

/// На що чекаємо.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Finding,
    Opening,
    Pulling,
    Pushing,
    /// Доки UI прочитає попереднє.
    Showing,
    Ending,
}

enum Source {
    /// Ще невідомо: шукаємо повідомлення.
    Unknown,
    Net(Box<Spot>),
    Store(MediaId),
    Outside,
    Memory(Vec<u8>),
}

enum Sink {
    /// Нікуди: робота лише питає.
    None,
    /// `Some` — файл із сервера з таким номером, `None` — на надсилання.
    Store(Option<i64>),
    Outside,
    Net {
        random: i64,
        upload: Uploaded,
    },
    Ui,
    Memory(Vec<u8>),
}

struct Job {
    lane: Lane,
    /// Чия це картинка, якщо картинка.
    of: PictureOf,
    chat: i64,
    id: i64,
    source: Source,
    sink: Sink,
    step: Step,
    /// Скільки приймач уже взяв.
    at: u64,
    total: u64,
    /// Скільки в шматку, що зараз у дорозі.
    moving: u64,
    /// Коли спробувати знову.
    again: Option<Instant>,
    tries: u32,
    told: Option<Instant>,
    /// Одноразове: скільки секунд показувати.
    seconds: u32,
    letter: Option<Box<Letter>>,
}

impl Job {
    fn new(lane: Lane, chat: i64, id: i64) -> Self {
        Self {
            lane,
            of: match lane {
                Lane::Pick => PictureOf::Picked,
                _ => PictureOf::Message,
            },
            chat,
            id,
            source: Source::Unknown,
            sink: Sink::None,
            step: Step::Finding,
            at: 0,
            total: 0,
            moving: 0,
            again: None,
            tries: 0,
            told: None,
            seconds: 0,
            letter: None,
        }
    }

    fn part(&self) -> usize {
        let left = self.total.saturating_sub(self.at);
        usize::try_from(left).unwrap_or(PART).min(PART)
    }
}

/// Картинка, на яку чекає UI.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Look {
    of: PictureOf,
    chat: i64,
    id: i64,
}

struct Save {
    chat: i64,
    id: i64,
    source: Source,
    total: u64,
    path: PathBuf,
}

/// Файл, який вибрала людина. Відкритий, доки його не надіслано чи не скасовано.
struct Picked {
    name: String,
    size: u64,
}

/// Для чого діалог.
enum Choosing {
    Pick,
    Save {
        chat: i64,
        id: i64,
        source: Source,
        total: u64,
    },
}

/// Файл повідомлення з черги.
struct Waiting {
    chat: i64,
    /// Номер у черзі, від'ємний.
    id: i64,
    size: u64,
    state: State,
}

enum State {
    /// Чекає: де він.
    Here(Source),
    Moving,
    /// Уже на сервері: лишилось саме повідомлення. Джерело — якщо сервер файл забуде.
    There(Uploaded, Source),
}

#[derive(Default)]
pub(crate) struct Files {
    /// Номер останньої роботи. Не повторюється, поки живе ядро: запізніла відповідь попередньому
    /// профілю не мусить дістатись наступному.
    last: u32,
    jobs: BTreeMap<u32, Job>,
    looks: VecDeque<Look>,
    saves: VecDeque<Save>,
    waiting: BTreeMap<i64, Waiting>,
    choosing: Option<Choosing>,
    picked: Option<Picked>,
    /// Фото від UI, яке ще не все прийшло.
    photo: Vec<u8>,
    todo: VecDeque<Do>,
}

impl Files {
    /// Профіль закрито: ні файлів, ні їхніх шматків.
    pub(crate) fn forget(&mut self) {
        *self = Self {
            last: self.last,
            ..Self::default()
        };
    }

    /// Що зробити далі.
    pub(crate) fn next(&mut self) -> Option<Do> {
        self.todo.pop_front()
    }

    /// Коли прокинутись, навіть якщо ніщо не станеться.
    pub(crate) fn deadline(&self) -> Option<Instant> {
        self.jobs.values().filter_map(|job| job.again).min()
    }

    /// Прохання UI. Зайве чи запізніле — не помилка.
    pub(crate) fn ask(&mut self, ask: FileAsk<'_>) {
        match ask {
            FileAsk::Show { chat, id } => {
                let of = PictureOf::Message;
                self.look(Look { of, chat, id });
            }
            FileAsk::OpenOnce { chat, id } => {
                // Одна на екрані: попередню вже закрили.
                self.close_once();
                let of = PictureOf::Once;
                self.looks.push_back(Look { of, chat, id });
            }
            FileAsk::CloseOnce => self.close_once(),
            FileAsk::SaveFile { chat, id } => self.save(chat, id),
            FileAsk::StopFile { chat, id } => self.stop(chat, id),
            FileAsk::Pick => {
                let busy = self.choosing.is_some() || self.find(Lane::Choose).is_some();
                if busy || self.find(Lane::Send).is_some() {
                    self.tell(FileNews::NotPicked(FileTrouble::Busy));
                    return;
                }
                self.unpick();
                self.choosing = Some(Choosing::Pick);
                self.todo.push_back(Do::Dialog(None));
            }
            FileAsk::Unpick => {
                if let Some(number) = self.find(Lane::Send) {
                    self.fail(number, FileTrouble::Cancelled);
                }
                if matches!(self.choosing, Some(Choosing::Pick)) {
                    self.choosing = None;
                    self.todo.push_back(Do::CloseDialog);
                }
                self.unpick();
            }
            FileAsk::SendFile { chat, reply, text } => {
                let Some(Picked { name, size }) = self.picked.take() else {
                    self.moved(chat, 0, Some(FileTrouble::Gone));
                    return;
                };
                self.drop_lane(Lane::Pick);
                self.photo = Vec::new();
                let letter = Letter {
                    chat,
                    reply,
                    text: text.to_owned(),
                    content: Content::File,
                    name,
                    size,
                    sides: (0, 0),
                };
                self.import(Source::Outside, letter);
            }
            FileAsk::PhotoPart(bytes) => {
                let len = self.photo.len().saturating_add(bytes.len());
                if u32::try_from(len).is_ok_and(|len| len <= PHOTO_MAX) {
                    self.photo.extend_from_slice(bytes);
                }
            }
            FileAsk::SendPhoto {
                chat,
                reply,
                width,
                height,
                once,
                text,
            } => {
                let bytes = std::mem::take(&mut self.photo);
                self.drop_lane(Lane::Pick);
                self.unpick();
                let sides = (width, height);
                self.send_photo(bytes, chat, reply, text, sides, once);
            }
        }
    }

    fn send_photo(
        &mut self,
        bytes: Vec<u8>,
        chat: i64,
        reply: i64,
        text: &str,
        sides: (u32, u32),
        once: bool,
    ) {
        let fits = (1..=SIDE_MAX).contains(&sides.0) && (1..=SIDE_MAX).contains(&sides.1);
        // Фото UI стискає сам і завжди в JPEG; решту сервер однаково не прийняв би.
        if !fits || !bytes.starts_with(&JPEG) {
            self.moved(chat, 0, Some(FileTrouble::Unreadable));
            return;
        }
        if self.find(Lane::Send).is_some() {
            self.moved(chat, 0, Some(FileTrouble::Busy));
            return;
        }
        let size = bytes.len() as u64;
        let letter = Letter {
            chat,
            reply,
            text: text.to_owned(),
            content: if once {
                Content::OneTime
            } else {
                Content::Photo
            },
            name: String::new(),
            size,
            sides,
        };
        if once {
            // Одразу в чергу: на диск це фото не лягає ніколи (інваріант 15).
            let (letter, cargo) = (Box::new(letter), Cargo::Once(bytes));
            self.todo.push_back(Do::Ask(Ask::Post { letter, cargo }));
            self.moved(chat, 0, None);
        } else {
            self.import(Source::Memory(bytes), letter);
        }
    }

    /// Вибране — у сховище: без зв'язку воно мусить пережити й блокування, і перезапуск.
    fn import(&mut self, source: Source, letter: Letter) {
        let mut job = Job::new(Lane::Send, letter.chat, 0);
        job.source = source;
        job.sink = Sink::Store(None);
        job.step = Step::Opening;
        job.total = letter.size;
        let create = Shelf::Create {
            len: letter.size,
            chat: Some(letter.chat),
        };
        job.letter = Some(Box::new(letter));
        let number = self.start(job);
        self.todo.push_back(Do::Shelf(number, create));
        self.progress(number);
    }

    fn look(&mut self, look: Look) {
        let mine = |job: &Job| job.lane == Lane::Look && (job.chat, job.id) == (look.chat, look.id);
        if self.looks.contains(&look) || self.jobs.values().any(mine) {
            return;
        }
        self.looks.push_back(look);
        if self.looks.len() > LOOKS_MAX
            && let Some(old) = self.looks.pop_front()
        {
            self.no_picture(old, FileTrouble::Busy);
        }
    }

    fn close_once(&mut self) {
        self.looks.retain(|look| look.of != PictureOf::Once);
        let once = |(_, job): &(&u32, &Job)| job.of == PictureOf::Once;
        if let Some(number) = self.jobs.iter().find(once).map(|(number, _)| *number) {
            self.jobs.remove(&number);
        }
    }

    fn save(&mut self, chat: i64, id: i64) {
        let busy = self.choosing.is_some() || self.find(Lane::Choose).is_some();
        if busy || self.saves.len() >= SAVES_MAX {
            self.moved(chat, id, Some(FileTrouble::Busy));
            return;
        }
        let number = self.start(Job::new(Lane::Choose, chat, id));
        self.todo
            .push_back(Do::Shelf(number, Shelf::Find { chat, id }));
    }

    fn stop(&mut self, chat: i64, id: i64) {
        let before = self.saves.len();
        self.saves.retain(|save| (save.chat, save.id) != (chat, id));
        if self.saves.len() < before {
            self.moved(chat, id, Some(FileTrouble::Cancelled));
        }
        let mine =
            |(_, job): &(&u32, &Job)| job.lane == Lane::Save && (job.chat, job.id) == (chat, id);
        if let Some(number) = self.jobs.iter().find(mine).map(|(number, _)| *number) {
            self.fail(number, FileTrouble::Cancelled);
        }
    }

    /// Вибраного більше не треба.
    fn unpick(&mut self) {
        self.photo = Vec::new();
        self.drop_lane(Lane::Pick);
        if self.picked.take().is_some() {
            self.todo.push_back(Do::Outside(0, Errand::Close));
        }
    }

    /// Діалог закрито.
    pub(crate) fn chosen(&mut self, choice: Choice) {
        let trouble = match &choice {
            Choice::Failed => FileTrouble::NoDialog,
            Choice::Chosen(_) | Choice::Cancelled => FileTrouble::Cancelled,
        };
        match (self.choosing.take(), choice) {
            (Some(Choosing::Pick), Choice::Chosen(path)) => {
                let mut job = Job::new(Lane::Pick, 0, 0);
                job.step = Step::Opening;
                let number = self.start(job);
                self.todo.push_back(Do::Outside(number, Errand::Open(path)));
            }
            (Some(Choosing::Pick), _) => self.tell(FileNews::NotPicked(trouble)),
            (
                Some(Choosing::Save {
                    chat,
                    id,
                    source,
                    total,
                }),
                Choice::Chosen(path),
            ) => {
                self.saves.push_back(Save {
                    chat,
                    id,
                    source,
                    total,
                    path,
                });
                let done = 0;
                self.tell(FileNews::Moving {
                    chat,
                    id,
                    done,
                    total,
                });
            }
            (Some(Choosing::Save { chat, id, .. }), _) => self.moved(chat, id, Some(trouble)),
            (None, _) => {}
        }
    }

    /// Повідомлення з файлом стало в чергу мережі. `once` — одноразове, яке є лише тут.
    pub(crate) fn send(&mut self, out: &Outgoing, once: Option<Vec<u8>>) {
        let Some(load) = &out.load else {
            return;
        };
        let source = match (load.media, once) {
            (Some(media), _) => Source::Store(media),
            (None, Some(bytes)) => Source::Memory(bytes),
            // Одноразове, якого в пам'яті вже немає: людина мусить вибрати його знову.
            (None, None) => {
                let random = out.random;
                self.todo.push_back(Do::Work(Work::NotUploaded(random)));
                return;
            }
        };
        // Надсилається ще раз, а перша спроба саме в дорозі: вона й довезе.
        let busy = |old: &Waiting| matches!(old.state, State::Moving);
        if self.waiting.get(&out.random).is_none_or(|old| !busy(old)) {
            self.waiting
                .insert(out.random, Waiting::new(out, load, source));
        }
    }

    /// Чати почато спочатку: чого мережа чекає тепер.
    pub(crate) fn follow(&mut self, outbox: &[Outgoing]) {
        self.waiting
            .retain(|random, _| outbox.iter().any(|out| out.random == *random));
        let gone = |job: &Job| match job.sink {
            Sink::Net { random, .. } => !outbox.iter().any(|out| out.random == random),
            _ => false,
        };
        self.jobs.retain(|_, job| !gone(job));
        for out in outbox {
            match self.waiting.get(&out.random).map(|old| &old.state) {
                Some(State::There(file, _)) => {
                    let (random, file) = (out.random, *file);
                    self.todo
                        .push_back(Do::Work(Work::Uploaded { random, file }));
                }
                Some(_) => {}
                None => self.send(out, None),
            }
        }
    }

    /// Сервер забув вивантажене: з початку.
    pub(crate) fn again(&mut self, random: i64) {
        if let Some(waiting) = self.waiting.get_mut(&random)
            && let State::There(_, source) = &mut waiting.state
        {
            let source = std::mem::replace(source, Source::Unknown);
            waiting.state = State::Here(source);
        }
    }

    /// Повідомлення дійшло, не вдалось чи прибране: його файл більше не в дорозі.
    pub(crate) fn settled(&mut self, random: i64) {
        self.waiting.remove(&random);
        let mine = |job: &Job| matches!(job.sink, Sink::Net { random: r, .. } if r == random);
        self.jobs.retain(|_, job| !mine(job));
    }

    /// Дає роботу вільним і будить тих, хто чекав. `free` — UI прочитав усе, що йому сказали.
    pub(crate) fn turn(&mut self, free: bool) {
        let now = Instant::now();
        let ready = |job: &Job| {
            job.again.is_some_and(|at| at <= now) || (free && job.step == Step::Showing)
        };
        let jobs = self.jobs.iter().filter(|(_, job)| ready(job));
        for number in jobs.map(|(number, _)| *number).collect::<Vec<_>>() {
            match self.jobs.get_mut(&number) {
                Some(job) if job.step == Step::Showing => self.pushed(number),
                Some(job) => {
                    job.again = None;
                    self.pull(number);
                }
                None => {}
            }
        }
        self.start_look();
        self.start_save();
        self.start_upload();
    }

    fn start_look(&mut self) {
        if self.find(Lane::Look).is_some() {
            return;
        }
        // Останнє прохання — про те, що перед очима зараз.
        let Some(Look { of, chat, id }) = self.looks.pop_back() else {
            return;
        };
        let mut job = Job::new(Lane::Look, chat, id);
        job.of = of;
        let number = self.start(job);
        self.todo
            .push_back(Do::Shelf(number, Shelf::Find { chat, id }));
    }

    fn start_save(&mut self) {
        if self.find(Lane::Save).is_some() {
            return;
        }
        let Some(save) = self.saves.pop_front() else {
            return;
        };
        let mut job = Job::new(Lane::Save, save.chat, save.id);
        (job.source, job.total) = (save.source, save.total);
        job.sink = Sink::Outside;
        job.step = Step::Opening;
        let number = self.start(job);
        let create = Errand::Create(save.path);
        self.todo.push_back(Do::Outside(number, create));
    }

    fn start_upload(&mut self) {
        if self.find(Lane::Upload).is_some() {
            return;
        }
        // За номером у черзі: старіше — першим.
        let next = self
            .waiting
            .iter_mut()
            .map(|(random, waiting)| (*random, waiting))
            .filter(|(_, waiting)| matches!(waiting.state, State::Here(_)))
            .max_by_key(|(_, waiting)| waiting.id);
        let Some((random, waiting)) = next else {
            return;
        };
        let State::Here(source) = std::mem::replace(&mut waiting.state, State::Moving) else {
            return;
        };
        let (chat, id, total) = (waiting.chat, waiting.id, waiting.size);
        let parts = i32::try_from(total.div_ceil(PART as u64));
        let mut file = [0; 8];
        let (Ok(parts), Ok(())) = (parts, OsEntropy.fill(&mut file)) else {
            self.waiting.remove(&random);
            self.todo.push_back(Do::Work(Work::NotUploaded(random)));
            return;
        };
        let upload = Uploaded {
            file: i64::from_le_bytes(file),
            parts,
            big: total > BIG,
        };
        let mut job = Job::new(Lane::Upload, chat, id);
        (job.source, job.total) = (source, total);
        job.sink = Sink::Net { random, upload };
        let number = self.start(job);
        self.pull(number);
    }

    /// Відповідь потоку сховища. Робота могла вже й скінчитись.
    pub(crate) fn shelved(&mut self, number: u32, answer: Shelved) {
        let Some(job) = self.jobs.get_mut(&number) else {
            return;
        };
        match (answer, job.step) {
            (Shelved::Found(found), Step::Finding) => self.found(number, *found),
            (Shelved::Ready, Step::Opening) => self.pull(number),
            (Shelved::Ready, Step::Pushing) => self.pushed(number),
            (Shelved::Read(bytes), Step::Pulling) => self.arrived(number, bytes),
            (Shelved::Kept(media), Step::Ending) => {
                job.source = Source::Store(media);
                self.show(number);
            }
            (Shelved::Sent, Step::Ending) => {
                let chat = job.chat;
                self.jobs.remove(&number);
                self.moved(chat, 0, None);
                self.todo.push_back(Do::Outside(0, Errand::Close));
            }
            // Місця немає навіть після прибирання: картинку показати можна й так, без копії.
            (Shelved::Failed(FileTrouble::NoSpace), Step::Opening) if job.lane == Lane::Look => {
                job.sink = Sink::Memory(Vec::new());
                self.pull(number);
            }
            (Shelved::Failed(why), _) => self.fail(number, why),
            _ => self.fail(number, FileTrouble::Failed),
        }
    }

    fn found(&mut self, number: u32, found: Found) {
        let Some(job) = self.jobs.get_mut(&number) else {
            return;
        };
        let (chat, id, once) = (job.chat, job.id, job.of == PictureOf::Once);
        job.total = found.size;
        let source = match (found.stored, found.spot) {
            (Some(media), _) => Source::Store(media),
            (None, Some(spot)) => Source::Net(Box::new(spot)),
            (None, None) => return self.fail(number, FileTrouble::Gone),
        };
        if job.lane == Lane::Choose {
            self.jobs.remove(&number);
            if found.openable || found.protected {
                return self.moved(chat, id, Some(FileTrouble::Forbidden));
            }
            self.choosing = Some(Choosing::Save {
                chat,
                id,
                source,
                total: found.size,
            });
            self.todo.push_back(Do::Dialog(Some(found.name)));
            return;
        }
        job.source = source;
        match (once, found.openable, found.picture, &job.source) {
            (true, true, ..) => {
                job.sink = Sink::Memory(Vec::new());
                self.pull(number);
            }
            (false, false, true, Source::Store(_)) => self.show(number),
            (false, false, true, Source::Net(spot)) => {
                let file = spot.remote.as_ref().map(|remote| remote.file);
                job.sink = Sink::Store(file);
                job.step = Step::Opening;
                let len = found.size;
                let create = Shelf::Create { len, chat: None };
                self.todo.push_back(Do::Shelf(number, create));
            }
            _ => self.fail(number, FileTrouble::Gone),
        }
    }

    /// Відповідь потоку мережі.
    pub(crate) fn passed(&mut self, number: u32, passed: Passed) {
        let Some(job) = self.jobs.get_mut(&number) else {
            return;
        };
        match (passed, job.step) {
            (
                Passed::Got {
                    bytes,
                    fresh,
                    seconds,
                },
                Step::Pulling,
            ) => {
                job.tries = 0;
                if let (Some(fresh), Source::Net(spot)) = (fresh, &mut job.source) {
                    if job.total == 0 {
                        // Одноразове: що там, стало відомо лише зараз.
                        (job.total, job.seconds) = (fresh.size, seconds);
                    }
                    spot.remote = Some(*fresh);
                }
                self.arrived(number, bytes);
            }
            (Passed::Taken, Step::Pushing) => {
                job.tries = 0;
                self.pushed(number);
            }
            (Passed::Later(pause), Step::Pulling | Step::Pushing) => {
                job.tries = job.tries.saturating_add(1);
                if job.lane == Lane::Look && job.tries > TRIES_MAX {
                    return self.fail(number, FileTrouble::Failed);
                }
                // Шматка в нас уже немає: візьмемо його в джерела ще раз.
                let backoff = Duration::from_secs(1 << job.tries.min(5));
                job.again = Instant::now().checked_add(pause.max(backoff));
            }
            (Passed::Failed(why), _) => self.fail(number, why),
            _ => self.fail(number, FileTrouble::Failed),
        }
    }

    /// Відповідь потоку файлів людини.
    pub(crate) fn outcome(&mut self, number: u32, outcome: Outcome) {
        let Some(job) = self.jobs.get_mut(&number) else {
            // Відкрили файл, який уже скасували.
            if let Outcome::Opened { .. } = outcome {
                self.todo.push_back(Do::Outside(0, Errand::Close));
            }
            return;
        };
        match (outcome, job.step) {
            (Outcome::Opened { name, size }, Step::Opening) => {
                // Картинка це чи ні, скаже перший шматок.
                (job.source, job.total) = (Source::Outside, size);
                job.sink = Sink::Ui;
                self.picked = Some(Picked { name, size });
                self.pull(number);
            }
            (Outcome::Created, Step::Opening) => self.pull(number),
            (Outcome::Read(bytes), Step::Pulling) => self.arrived(number, bytes),
            (Outcome::Written, Step::Pushing) => self.pushed(number),
            (Outcome::Finished, Step::Ending) => {
                let (chat, id) = (job.chat, job.id);
                self.jobs.remove(&number);
                self.moved(chat, id, None);
            }
            (Outcome::Failed(why), _) => self.fail(number, trouble(why)),
            _ => self.fail(number, FileTrouble::Failed),
        }
    }

    /// Просить наступний шматок.
    fn pull(&mut self, number: u32) {
        let Some(job) = self.jobs.get_mut(&number) else {
            return;
        };
        // `total` 0 — одноразове, про яке ще не питали: порожніх файлів не буває.
        if job.at >= job.total && job.total > 0 {
            return self.end(number);
        }
        job.step = Step::Pulling;
        let (from, len) = (job.at, job.part());
        let todo = match &job.source {
            Source::Net(spot) => Do::Net(Piece::Get {
                job: number,
                spot: spot.clone(),
                from,
            }),
            Source::Store(media) => {
                let media = *media;
                Do::Shelf(number, Shelf::Read { media, from, len })
            }
            Source::Outside => Do::Outside(number, Errand::Read { from, len }),
            Source::Memory(bytes) => {
                let from = usize::try_from(from).unwrap_or(usize::MAX);
                let part = bytes.get(from..from.saturating_add(len));
                let part = part.unwrap_or_default().to_vec();
                return self.arrived(number, part);
            }
            Source::Unknown => return self.fail(number, FileTrouble::Failed),
        };
        self.todo.push_back(todo);
    }

    /// Віддає шматок приймачу.
    fn arrived(&mut self, number: u32, bytes: Vec<u8>) {
        let Some(job) = self.jobs.get_mut(&number) else {
            return;
        };
        if bytes.is_empty() || bytes.len() != job.part() {
            // Файл виявився не тим, чим назвався.
            return self.fail(number, FileTrouble::Changed);
        }
        if job.lane == Lane::Pick && job.at == 0 {
            let picture = (bytes.starts_with(&JPEG) || bytes.starts_with(&PNG))
                && job.total <= u64::from(PICTURE_MAX);
            let (name, size) = match &self.picked {
                Some(picked) => (picked.name.clone(), picked.size),
                None => (String::new(), job.total),
            };
            self.todo.push_back(Do::Tell(FileNews::Picked {
                name,
                size,
                picture,
            }));
            if !picture {
                self.jobs.remove(&number);
                return;
            }
        }
        job.moving = bytes.len() as u64;
        job.step = Step::Pushing;
        let todo = match &mut job.sink {
            Sink::Store(_) => Do::Shelf(number, Shelf::Put(bytes)),
            Sink::Outside => Do::Outside(number, Errand::Write(bytes)),
            Sink::Net { upload, .. } => {
                let part = job.at.checked_div(PART as u64).unwrap_or(0);
                Do::Net(Piece::Put {
                    job: number,
                    upload: *upload,
                    part: i32::try_from(part).unwrap_or(i32::MAX),
                    bytes,
                })
            }
            Sink::Ui => {
                let small = |n: u64| u32::try_from(n).ok().filter(|n| *n <= PICTURE_MAX);
                let (Some(offset), Some(total)) = (small(job.at), small(job.total)) else {
                    return self.fail(number, FileTrouble::TooLarge);
                };
                job.step = Step::Showing;
                Do::Tell(FileNews::Picture {
                    of: job.of,
                    chat: job.chat,
                    id: job.id,
                    offset,
                    total,
                    data: bytes,
                })
            }
            Sink::Memory(kept) => {
                if job.total > u64::from(PICTURE_MAX) {
                    return self.fail(number, FileTrouble::TooLarge);
                }
                kept.extend_from_slice(&bytes);
                return self.pushed(number);
            }
            Sink::None => return self.fail(number, FileTrouble::Failed),
        };
        self.todo.push_back(todo);
    }

    /// Приймач узяв шматок.
    fn pushed(&mut self, number: u32) {
        if let Some(job) = self.jobs.get_mut(&number) {
            job.at = job.at.saturating_add(std::mem::take(&mut job.moving));
            self.progress(number);
            self.pull(number);
        }
    }

    /// Усе передано.
    fn end(&mut self, number: u32) {
        let Some(job) = self.jobs.get_mut(&number) else {
            return;
        };
        job.step = Step::Ending;
        match &mut job.sink {
            Sink::Store(Some(file)) => {
                let (file, size) = (*file, job.total);
                self.todo
                    .push_back(Do::Shelf(number, Shelf::Keep { file, size }));
            }
            Sink::Store(None) => match job.letter.take() {
                Some(letter) => self.todo.push_back(Do::Shelf(number, Shelf::Send(letter))),
                None => self.fail(number, FileTrouble::Failed),
            },
            Sink::Outside => self.todo.push_back(Do::Outside(number, Errand::Finish)),
            Sink::Net { random, upload } => {
                let (random, file) = (*random, *upload);
                let source = std::mem::replace(&mut job.source, Source::Unknown);
                self.jobs.remove(&number);
                if let Some(waiting) = self.waiting.get_mut(&random) {
                    waiting.state = State::There(file, source);
                }
                self.todo
                    .push_back(Do::Work(Work::Uploaded { random, file }));
            }
            Sink::Memory(kept) => {
                job.source = Source::Memory(std::mem::take(kept));
                if job.of == PictureOf::Once {
                    let (chat, id, seconds) = (job.chat, job.id, job.seconds);
                    // Відправник мусить знати, що фото відкрили, хай навіть показ зараз обірвуть.
                    self.todo.push_back(Do::Ask(Ask::Opened { chat, id }));
                    self.tell(FileNews::Once { chat, id, seconds });
                }
                self.show(number);
            }
            Sink::Ui | Sink::None => {
                self.jobs.remove(&number);
            }
        }
    }

    /// Картинка вже тут: на екран.
    fn show(&mut self, number: u32) {
        if let Some(job) = self.jobs.get_mut(&number) {
            job.sink = Sink::Ui;
            job.at = 0;
            self.pull(number);
        }
    }

    /// Робота не вдалась: прибрати зроблене й сказати.
    fn fail(&mut self, number: u32, why: FileTrouble) {
        let Some(job) = self.jobs.remove(&number) else {
            return;
        };
        let (chat, id, of) = (job.chat, job.id, job.of);
        match &job.sink {
            Sink::Store(_) => self.todo.push_back(Do::Shelf(number, Shelf::Drop)),
            Sink::Outside => self.todo.push_back(Do::Outside(0, Errand::Abandon)),
            _ => {}
        }
        match job.lane {
            Lane::Look => self.no_picture(Look { of, chat, id }, why),
            Lane::Choose | Lane::Save => self.moved(chat, id, Some(why)),
            Lane::Pick => {
                self.unpick();
                self.todo.push_back(Do::Outside(0, Errand::Close));
                self.tell(FileNews::NotPicked(why));
            }
            Lane::Send => {
                self.todo.push_back(Do::Outside(0, Errand::Close));
                self.moved(chat, 0, Some(why));
            }
            Lane::Upload => {
                if let Sink::Net { random, .. } = job.sink {
                    self.waiting.remove(&random);
                    self.todo.push_back(Do::Work(Work::NotUploaded(random)));
                }
            }
        }
    }

    /// Каже, скільки пройшло, якщо людина за цим стежить.
    fn progress(&mut self, number: u32) {
        let Some(job) = self.jobs.get_mut(&number) else {
            return;
        };
        if !matches!(job.lane, Lane::Save | Lane::Send | Lane::Upload)
            || job.told.is_some_and(|at| at.elapsed() < TELL)
        {
            return;
        }
        job.told = Some(Instant::now());
        let news = FileNews::Moving {
            chat: job.chat,
            id: job.id,
            done: job.at,
            total: job.total,
        };
        self.tell(news);
    }

    fn start(&mut self, job: Job) -> u32 {
        // 0 — доручення, на які відповіді немає.
        self.last = self.last.checked_add(1).unwrap_or(1);
        self.jobs.insert(self.last, job);
        self.last
    }

    fn find(&self, lane: Lane) -> Option<u32> {
        let mut jobs = self.jobs.iter();
        jobs.find(|(_, job)| job.lane == lane)
            .map(|(number, _)| *number)
    }

    fn drop_lane(&mut self, lane: Lane) {
        self.jobs.retain(|_, job| job.lane != lane);
    }

    fn tell(&mut self, news: FileNews) {
        self.todo.push_back(Do::Tell(news));
    }

    fn moved(&mut self, chat: i64, id: i64, trouble: Option<FileTrouble>) {
        self.tell(FileNews::Moved { chat, id, trouble });
    }

    fn no_picture(&mut self, look: Look, why: FileTrouble) {
        let Look { of, chat, id } = look;
        self.tell(FileNews::NoPicture { of, chat, id, why });
    }
}

const JPEG: [u8; 3] = [0xff, 0xd8, 0xff];
const PNG: [u8; 8] = *b"\x89PNG\r\n\x1a\n";

impl Waiting {
    const fn new(out: &Outgoing, load: &Load, source: Source) -> Self {
        Self {
            chat: out.chat,
            id: out.num.saturating_neg(),
            size: load.size,
            state: State::Here(source),
        }
    }
}

const fn trouble(why: Trouble) -> FileTrouble {
    match why {
        Trouble::NotAFile => FileTrouble::Unreadable,
        Trouble::Empty => FileTrouble::Empty,
        Trouble::TooLarge => FileTrouble::TooLarge,
        Trouble::NoSpace => FileTrouble::NoSpace,
        Trouble::Changed => FileTrouble::Changed,
        Trouble::Failed => FileTrouble::Failed,
    }
}

#[cfg(test)]
#[allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]
mod tests;
