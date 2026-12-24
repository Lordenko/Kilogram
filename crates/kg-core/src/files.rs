//! Файли в дорозі: із сервера, у сервер, у файл людини, у сховище й на екран.
//!
//! Усі дороги однакові: взяти шматок у джерела, віддати його приймачу, дочекатись, доки той
//! візьме, і лише тоді просити наступний. Тож у пам'яті й у кожній черзі — не більше одного
//! шматка [`PART`] на роботу, скільки б важив файл, і блокування не чекає за рештою
//! (`AUDIT.md` S45).
//!
//! Тут — самі рішення, без жодної дії: події заходять методами, а що робити, каже
//! [`Files::next`]. Робіт кожного виду ([`Lane`]) — по одній, решта чекає в черзі. А скільки
//! доручень ще без відповіді, рахує [`Files::next`]: кинута робота місця в черзі сховища чи мережі
//! не звільняє, і зламаний UI міг би засипати їх парами «відкрити — закрити» (`AUDIT.md` S76).

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use kg_crypto::{Entropy, OsEntropy};
use kg_e2e::chat::{FILE_BLOCK, FileKey};
use kg_ipc::{
    COVER_MAX, COVER_SIDE, Content, FileAsk, FileNews, FileTrouble, MediaKind, OnceFor, PART_MAX,
    PHOTO_MAX, PICTURE_MAX, PictureOf,
};
use kg_movie::Cut;
use kg_secmem::Held;
use kg_store::chats::{Load, Outgoing};
use kg_store::{Lock, MediaId};

use crate::dialog::Choice;
use crate::net::{Keys, Passed, Piece, Remote, Spot, Uploaded, Work, played_max};
use crate::outside::{Errand, Outcome, Trouble};
use crate::player::Recorded;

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
/// Скільки важать разом усі фото, які тримає пам'ять, доки людина їх надсилає: десять стиснутих —
/// це кілька мегабайтів, а більше надішле хіба що зламаний UI.
const PHOTOS_MAX: usize = 32 * 1024 * 1024;
/// Коли спитати про шматок відео, для якого зараз немає місця в черзі.
const BUSY: Duration = Duration::from_millis(20);
/// Доручень сховищу чи мережі, на які ще немає відповіді; стільки разом саме собою не буває.
const OWED_MAX: usize = 12;
/// Відео, не більше за стільки, спершу лягає в сховище цілим: удруге й без зв'язку воно вже тут. Більше
/// грає просто із сервера, шматок за шматком: чекати, доки прийде гігабайт, ніхто не стане.
const FILM_WHOLE: u64 = 10 * 1024 * 1024;
/// Діалог — це новий процес і вікно порталу. Після того, який закрив UI, наступний — не раніше.
pub(crate) const DIALOG_REST: Duration = Duration::from_millis(500);

/// Що зробити головному потоку. Число — номер роботи: з ним повертається й відповідь.
pub(crate) enum Do {
    Shelf(u32, Shelf),
    Net(Piece),
    Outside(u32, Errand),
    Tell(FileNews),
    Work(Work),
    Dialog(Wish),
    /// Діалог на екрані вже ні до чого.
    CloseDialog,
    /// Файл, який треба програти, тут цілий.
    Play(Box<Reel>),
    /// Програти не вийде.
    NotPlayed {
        chat: i64,
        id: i64,
        why: FileTrouble,
    },
    /// Відео є звідки читати.
    Film(Box<Print>),
    /// Показати відео не вийде.
    NotFilmed {
        chat: i64,
        id: i64,
        why: FileTrouble,
    },
    /// Шматок, про який просив [`Files::read`].
    Part {
        film: u32,
        from: u64,
        part: Result<Vec<u8>, FileTrouble>,
        /// Свіже місце на сервері, якщо старе не діяло.
        fresh: Option<Box<Remote>>,
    },
    /// Записане голосове стало в чергу; `Some` — ні, і чому.
    VoiceSent(Option<FileTrouble>),
    /// Зробити обкладинку вибраного відео. Відповідь — [`Files::covered`] із номером роботи.
    Cover {
        job: u32,
        place: u8,
        size: u64,
    },
    /// Обкладинка вже ні до чого.
    NoCover,
}

/// Вибране відео, яке вміємо надіслати як відео.
pub(crate) struct Shot {
    /// Перший кадр, PNG.
    pub(crate) cover: Vec<u8>,
    /// Те саме відео, але без усього, що не потрібне для показу.
    pub(crate) film: kg_movie::Outgoing,
}

/// Файл у сховищі. Без `lock` файла секретного чату не прочитати (`AUDIT.md` S145).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stash {
    pub(crate) media: MediaId,
    pub(crate) lock: Option<Lock>,
}

impl From<MediaId> for Stash {
    fn from(media: MediaId) -> Self {
        Self { media, lock: None }
    }
}

/// Файл повідомлення секретного чату, якого сервер ще не має. Пакета в такого немає: у ньому мусить
/// бути номер файла на сервері.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Unloaded {
    pub(crate) chat: i64,
    pub(crate) id: i32,
    /// Число, спільне для обох сторін: за ним файл упізнають і тут.
    pub(crate) random: i64,
    pub(crate) size: u64,
    pub(crate) stash: Stash,
    pub(crate) key: Box<FileKey>,
}

/// Файл повідомлення, який декодує окремий процес: голосове чи відеостікер.
pub(crate) struct Reel {
    pub(crate) chat: i64,
    pub(crate) id: i64,
    pub(crate) kind: MediaKind,
    pub(crate) sides: (u32, u32),
    pub(crate) bytes: Vec<u8>,
    /// Скільки триває, секунд, зі слів відправника; 0 — невідомо.
    pub(crate) length: u32,
    /// Одноразове: замовкає, щойно його закрили.
    pub(crate) once: bool,
}

/// Звідки читати відео: цілим воно в пам'ять не йде, хіба що одноразове.
#[derive(Clone)]
pub(crate) enum Tape {
    Store(Stash),
    Net(Box<Spot>),
    Memory(Arc<Held>),
    /// Файл людини: котрий із вибраних. Лише для обкладинки.
    Outside(u8),
}

/// Відео, яке можна читати з будь-якого місця.
#[derive(Clone)]
pub(crate) struct Print {
    pub(crate) chat: i64,
    pub(crate) id: i64,
    pub(crate) kind: MediaKind,
    pub(crate) sides: (u32, u32),
    pub(crate) size: u64,
    pub(crate) tape: Tape,
}

/// Одноразове відео чи голосове, доки його не закрили: лише в пам'яті (інваріант 15).
struct Kept {
    chat: i64,
    id: i64,
    kind: MediaKind,
    sides: (u32, u32),
    length: u32,
    bytes: Arc<Held>,
}

/// Шматок відео в дорозі.
struct Reading {
    film: u32,
    tape: Tape,
    from: u64,
    len: usize,
    again: Option<Instant>,
    tries: u32,
}

/// Який діалог показати.
#[derive(Debug)]
pub(crate) enum Wish {
    /// Куди зберегти файл із таким іменем.
    Save(String),
    /// Що надіслати; `many` — чи можна кілька.
    Open { many: bool },
}

/// Що зробити потоку сховища.
pub(crate) enum Shelf {
    /// Що за файл у повідомленні; `show` — картинкою, тож від відео потрібна обкладинка.
    Find {
        chat: i64,
        id: i64,
        show: bool,
    },
    /// Місце під файл; `chat` — куди його надсилатимуть. `lock` — замок файла із секретного чату:
    /// тому, що туди йде, його дає сховище.
    Create {
        len: u64,
        chat: Option<i64>,
        lock: Option<Lock>,
    },
    Put(Vec<u8>),
    /// Записано все: це файл із таким номером.
    Keep {
        file: i64,
        size: u64,
    },
    /// Записано все: надіслати. Число біля файла — робота, під якою його записано.
    Send(Box<Envelope>, Vec<(u32, Letter)>),
    /// Надіслати одноразове: воно на диск не лягає ніколи (інваріант 15).
    SendOnce(Box<Envelope>, Letter, Vec<u8>),
    /// Файл секретного повідомлення вже на сервері; `None` — і не буде.
    Loaded {
        chat: i64,
        id: i32,
        upload: Option<Uploaded>,
    },
    /// Одноразове зараз покажуть: спершу записати, що його бачили.
    Opened {
        chat: i64,
        id: i64,
    },
    Read {
        stash: Stash,
        from: u64,
        len: usize,
    },
    /// Недописане не потрібне. Відповіді на це немає, але є на те, на що ще чекали.
    Drop,
}

/// Що відповів потік сховища.
pub(crate) enum Shelved {
    Found(Box<Found>),
    /// На [`Shelf::Create`], [`Shelf::Put`] і [`Shelf::Opened`].
    Ready,
    Kept(Box<Stash>),
    /// Повідомлення стало в чергу.
    Sent,
    Read(Vec<u8>),
    Failed(FileTrouble),
}

/// Файл повідомлення.
pub(crate) struct Found {
    /// Під яким ім'ям пропонувати зберегти.
    pub(crate) name: String,
    pub(crate) size: u64,
    pub(crate) kind: MediaKind,
    pub(crate) sides: (u32, u32),
    /// Скільки триває, секунд; 0 — невідомо або не триває.
    pub(crate) length: u32,
    /// Скільки секунд показувати одноразове; 0 — невідомо або доки не закриють.
    pub(crate) seconds: u32,
    /// Одноразове, якого ще не відкривали.
    pub(crate) openable: bool,
    pub(crate) protected: bool,
    pub(crate) stored: Option<Stash>,
    /// Обкладинка відео, яке ще в черзі: на сервері її немає.
    pub(crate) cover: Vec<u8>,
    /// Де брати на сервері.
    pub(crate) spot: Option<Spot>,
    /// Чим відкрити взяте там, якщо чат секретний.
    pub(crate) keys: Option<Box<Keys>>,
}

/// Куди й із яким підписом надіслати вибране чи записане.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Envelope {
    pub(crate) chat: i64,
    pub(crate) topic: i32,
    pub(crate) reply: i64,
    pub(crate) text: String,
    /// Одноразово.
    pub(crate) once: Option<OnceFor>,
    /// Оформлення тексту: [`kg_ipc::pack`].
    pub(crate) marks: Vec<u8>,
}

/// Файл, який ще треба поставити в чергу: кожен — окреме повідомлення.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Letter {
    pub(crate) content: Content,
    pub(crate) name: String,
    pub(crate) size: u64,
    pub(crate) sides: (u32, u32),
    /// Скільки показувати одноразове; 0 — не одноразове.
    pub(crate) seconds: u32,
    /// Скільки триває голосове чи відео, секунд.
    pub(crate) length: u32,
    /// Хвиля голосового.
    pub(crate) wave: Vec<u8>,
    /// Обкладинка відео, JPEG.
    pub(crate) cover: Vec<u8>,
}

impl Letter {
    /// Лист із самим файлом: решту каже вид. Справжнє ім'я вибраної картинки чи відео далі не йде.
    const fn new(content: Content, size: u64) -> Self {
        Self {
            content,
            name: String::new(),
            size,
            sides: (0, 0),
            seconds: 0,
            length: 0,
            wave: Vec::new(),
            cover: Vec::new(),
        }
    }
}

/// Як у Telegram: до найближчої секунди, але не нуль.
fn whole_seconds(ms: u32) -> u32 {
    ms.saturating_add(500).div_euclid(1000).max(1)
}

/// Кому потрібен файл повідомлення.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Goal {
    /// Екрану — картинкою.
    Show,
    /// Екрану, але одноразово (інваріант 15).
    Once,
    /// Екрану — вибране людиною.
    Pick,
    /// Декодеру — голосове чи відеостікер.
    Play,
    /// Декодеру ж, але шматками: відео.
    Film,
}

impl Goal {
    const fn of(self) -> PictureOf {
        match self {
            Self::Once => PictureOf::Once,
            Self::Pick => PictureOf::Picked,
            Self::Show | Self::Play | Self::Film => PictureOf::Message,
        }
    }

    /// Чи можна це з таким файлом.
    const fn suits(self, found: &Found) -> bool {
        match self {
            Self::Show => found.kind.is_picture() && !found.openable,
            Self::Play => {
                matches!(found.kind, MediaKind::Voice | MediaKind::Clip) && !found.openable
            }
            Self::Film => found.kind.is_film() && !found.openable,
            Self::Once => found.openable,
            Self::Pick => false,
        }
    }
}

/// Вид роботи: одночасно — по одній кожного.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lane {
    /// Картинка на екран — зі сховища.
    Look,
    /// Картинка із сервера. Окремо: без зв'язку вона чекає довго, а ті, що вже тут, не мусять.
    Fetch,
    /// Відео із сервера: воно важить, як сотня картинок, і вони його не чекають.
    Film,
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
    /// Доки програвач зробить обкладинку вибраного відео.
    Covering,
    Ending,
}

enum Source {
    /// Ще невідомо: шукаємо повідомлення.
    Unknown,
    Net(Box<Spot>),
    Store(Stash),
    /// Файл людини: котрий із вибраних.
    Outside(u8),
    /// Він же, але відео: збирається заново, без того, що камера дописала про людину
    /// (`AUDIT.md` S148).
    Film(u8, Box<Cut>),
    /// Одноразове: чекає тут на мережу чи на UI, буває й довго.
    Memory(Held),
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
        /// Це обкладинка: саме відео — слідом.
        cover: bool,
    },
    Ui,
    Memory(Vec<u8>),
    /// Декодеру: йому потрібен цілий файл.
    Player(Vec<u8>),
}

struct Job {
    lane: Lane,
    /// Навіщо файл, якщо це файл повідомлення.
    goal: Goal,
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
    /// Файл секретного чату: на сервері він зашифрований, і шматки зчеплені. Стан — до шматка, який
    /// у дорозі, і після нього: не дійшов — шифрувати доведеться ще раз.
    crypt: Option<Box<FileKey>>,
    next: Option<Box<FileKey>>,
    /// Коли спробувати знову.
    again: Option<Instant>,
    tries: u32,
    told: Option<Instant>,
    /// Одноразове: скільки секунд показувати.
    seconds: u32,
    /// Воно ж: скільки триває саме.
    length: u32,
    /// Що за файл: декодеру треба знати наперед.
    kind: MediaKind,
    sides: (u32, u32),
    letter: Option<Letter>,
    /// Куди зберегти.
    path: Option<PathBuf>,
}

impl Job {
    fn new(lane: Lane, chat: i64, id: i64) -> Self {
        Self {
            lane,
            goal: match lane {
                Lane::Pick => Goal::Pick,
                _ => Goal::Show,
            },
            chat,
            id,
            source: Source::Unknown,
            sink: Sink::None,
            step: Step::Finding,
            at: 0,
            total: 0,
            moving: 0,
            crypt: None,
            next: None,
            again: None,
            tries: 0,
            told: None,
            seconds: 0,
            length: 0,
            kind: MediaKind::File,
            sides: (0, 0),
            letter: None,
            path: None,
        }
    }

    /// Усе передано, лишилось стати в чергу чату `chat`.
    fn ending(chat: i64) -> Self {
        let mut job = Self::new(Lane::Send, chat, 0);
        job.step = Step::Ending;
        job
    }

    fn part(&self) -> usize {
        let left = self.total.saturating_sub(self.at);
        usize::try_from(left).unwrap_or(PART).min(PART)
    }

    /// Шматок із сервера — відкритим. `false` — він не тієї довжини.
    fn open(&mut self, bytes: &mut Vec<u8>) -> bool {
        let part = self.part();
        let Some(key) = &self.crypt else {
            return true;
        };
        // Доповнення в кінці файла інші застосунки лишають і довшим.
        let sealed = part.next_multiple_of(FILE_BLOCK);
        if bytes.len() < sealed {
            return false;
        }
        bytes.truncate(sealed);
        let mut key = key.clone();
        let done = key.open(bytes);
        bytes.truncate(part);
        self.next = Some(key);
        done
    }

    /// Шматок для сервера — шифротекстом: сервер бачить довжину з точністю до блока.
    fn seal(&mut self, bytes: &mut Vec<u8>) -> bool {
        let Some(key) = &self.crypt else {
            return true;
        };
        let mut padding = [0; FILE_BLOCK];
        if OsEntropy.fill(&mut padding).is_err() {
            return false;
        }
        let short = bytes
            .len()
            .next_multiple_of(FILE_BLOCK)
            .saturating_sub(bytes.len());
        bytes.extend(padding.into_iter().take(short));
        let mut key = key.clone();
        let done = key.seal(bytes);
        self.next = Some(key);
        done
    }
}

/// Файл повідомлення, на який чекає екран чи декодер.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Look {
    goal: Goal,
    chat: i64,
    id: i64,
}

struct Save {
    chat: i64,
    id: i64,
    path: PathBuf,
}

/// Файл, який вибрала людина.
struct Picked {
    name: String,
    size: u64,
    /// Фото, яке зробив із нього UI: надіслати треба його. У відео — обкладинка.
    photo: Option<Photo>,
    /// Відео, яке можна надіслати як відео.
    film: Option<kg_movie::Outgoing>,
}

struct Photo {
    bytes: Vec<u8>,
    sides: (u32, u32),
}

/// Усе, що вибрано за раз. Файли відкриті, доки їх не надіслано чи не скасовано.
#[derive(Default)]
struct Picks {
    /// Про які вже сказано UI.
    files: Vec<Picked>,
    /// Ще не відкриті.
    paths: VecDeque<PathBuf>,
    count: u8,
}

/// Вибране, що надсилається: файли один за одним лягають у сховище, а в чергу стають разом, бо
/// половина альбому — уже не те, що вибрала людина.
struct Batch {
    envelope: Box<Envelope>,
    left: VecDeque<(Source, Letter)>,
    ready: Vec<(u32, Letter)>,
    /// Байтів у готових і в усіх.
    done: u64,
    total: u64,
}

/// Для чого діалог.
enum Choosing {
    Pick { many: bool },
    Save { chat: i64, id: i64, total: u64 },
}

/// Файл повідомлення з черги.
struct Waiting {
    chat: i64,
    /// Номер у черзі, від'ємний.
    id: i64,
    size: u64,
    /// Підпис і хвиля одноразового: у базі їх немає.
    hidden: Option<(String, Vec<u8>)>,
    /// Обкладинка відео і номер, під яким її вже має сервер.
    cover: Vec<u8>,
    thumb: Option<i64>,
    /// Ключ файла секретного чату.
    crypt: Option<Box<FileKey>>,
    state: State,
}

enum State {
    /// Чекає: де він.
    Here(Source),
    Moving,
    /// Уже на сервері: лишилось саме повідомлення. Джерело — якщо сервер файл забуде.
    There(Uploaded, Source),
}

/// Файли одного акаунта.
#[derive(Default)]
pub(crate) struct Files {
    /// Номер останньої роботи: у кожного акаунта свій.
    last: u32,
    jobs: BTreeMap<u32, Job>,
    looks: VecDeque<Look>,
    /// Картинки, яких у сховищі немає.
    fetches: VecDeque<Look>,
    /// Відео, яких там немає.
    films: VecDeque<Look>,
    /// Шматки відео, які зараз грають.
    reads: BTreeMap<u32, Reading>,
    /// Відкрите одноразове, яке грає.
    once: Option<Kept>,
    saves: VecDeque<Save>,
    waiting: BTreeMap<i64, Waiting>,
    choosing: Option<Choosing>,
    picked: Option<Picks>,
    /// Фото від UI, яке ще не все прийшло.
    photo: Vec<u8>,
    /// Фото від UI, яке взяти не вийшло. Надіслати замість нього файл не можна: у ньому лишились
    /// координати, а людина про це не знала б.
    spoiled: bool,
    batch: Option<Batch>,
    /// Те, що зараз надсилається, — записане голосове, а не вибране: вибране людиною тим часом
    /// лишається, і «скасувати» — не про нього.
    voice: bool,
    /// Вибране, яке людина вже надіслала, а дорогу ще займає голосове.
    held: Option<Envelope>,
    /// Коли UI закрив діалог, і коли відкрити наступний, якщо ще зарано.
    dismissed: Option<Instant>,
    dialog_at: Option<Instant>,
    /// Роботи, на чиї доручення сховище ще не відповіло; можуть бути вже й кинуті.
    owed: BTreeSet<u32>,
    /// Те саме про мережу.
    afar: BTreeSet<u32>,
    todo: VecDeque<Do>,
}

impl Files {
    /// Акаунта більше немає на екрані: усе, чого хотів екран, кинуто, а надсилання й збереження
    /// тривають — і того вибраного, яке ще чекає за голосовим. Діалог закриває головний потік.
    pub(crate) fn leave(&mut self) {
        self.close_once();
        self.looks.clear();
        self.fetches.clear();
        self.films.clear();
        self.reads.clear();
        self.choosing = None;
        self.dialog_at = None;
        if self.held.is_none() {
            self.unpick();
        }
        let seen = |_: &u32, job: &mut Job| {
            matches!(
                job.lane,
                Lane::Look | Lane::Fetch | Lane::Film | Lane::Choose
            )
        };
        for (number, job) in self.jobs.extract_if(.., seen) {
            if matches!(job.sink, Sink::Store(_)) {
                self.todo.push_back(Do::Shelf(number, Shelf::Drop));
            }
        }
    }

    /// Що зробити далі.
    pub(crate) fn next(&mut self) -> Option<Do> {
        let what = self.todo.pop_front()?;
        match &what {
            Do::Shelf(_, Shelf::Drop) => {}
            Do::Shelf(number, _) => {
                self.owed.insert(*number);
            }
            Do::Net(Piece::Get { job, .. } | Piece::Put { job, .. }) => {
                self.afar.insert(*job);
            }
            _ => {}
        }
        Some(what)
    }

    /// Сховище ще не відповіло на стільки, що нового йому не дають.
    fn is_swamped(&self) -> bool {
        self.owed.len() >= OWED_MAX
    }

    /// Коли прокинутись, навіть якщо ніщо не станеться.
    pub(crate) fn deadline(&self) -> Option<Instant> {
        let again = self.jobs.values().filter_map(|job| job.again);
        let reads = self.reads.values().filter_map(|read| read.again);
        again.chain(reads).chain(self.dialog_at).min()
    }

    /// Прохання UI. Зайве чи запізніле — не помилка.
    ///
    /// `topic` — тема, яку показано: у ній і стоятиме те, що надсилають.
    pub(crate) fn ask(&mut self, ask: FileAsk<'_>, topic: i32) {
        match ask {
            FileAsk::Show { chat, id } => {
                let goal = Goal::Show;
                self.look(Look { goal, chat, id });
            }
            FileAsk::OpenOnce { chat, id } => {
                // Одна на екрані: попередню вже закрили.
                self.close_once();
                let goal = Goal::Once;
                self.looks.push_back(Look { goal, chat, id });
            }
            FileAsk::CloseOnce => self.close_once(),
            FileAsk::SaveFile { chat, id } => self.save(chat, id),
            FileAsk::StopFile { chat, id } => self.stop(chat, id),
            FileAsk::Pick { many } => {
                let busy = self.choosing.is_some() || self.find(Lane::Choose).is_some();
                if busy || self.find(Lane::Send).is_some() {
                    self.tell(FileNews::NotPicked(FileTrouble::Busy));
                    return;
                }
                self.unpick();
                self.choosing = Some(Choosing::Pick { many });
                let rested = self.dismissed.and_then(|at| at.checked_add(DIALOG_REST));
                self.dialog_at = Some(rested.unwrap_or_else(Instant::now));
            }
            FileAsk::Unpick => {
                // Уже стає в чергу — пізно: «скасовано» було б неправдою.
                let ending = |job: &Job| job.step == Step::Ending;
                if let Some(number) = self.find(Lane::Send)
                    && !self.voice
                    && !self.jobs.get(&number).is_some_and(ending)
                {
                    self.fail(number, FileTrouble::Cancelled);
                }
                if let Some(envelope) = self.held.take() {
                    self.moved(envelope.chat, 0, Some(FileTrouble::Cancelled));
                }
                if matches!(self.choosing, Some(Choosing::Pick { .. })) {
                    self.choosing = None;
                    if self.dialog_at.take().is_none() {
                        self.dismissed = Some(Instant::now());
                        self.todo.push_back(Do::CloseDialog);
                    }
                }
                self.unpick();
            }
            FileAsk::PhotoPart(bytes) => {
                let len = self.photo.len().saturating_add(bytes.len());
                if u32::try_from(len).is_ok_and(|len| len <= PHOTO_MAX) {
                    self.photo.extend_from_slice(bytes);
                } else {
                    self.spoiled = true;
                }
            }
            FileAsk::Photo {
                place,
                width,
                height,
            } => self.spoiled |= self.take_photo(place, (width, height)).is_none(),
            FileAsk::SendPicked {
                chat,
                reply,
                once,
                marks,
                text,
            } => {
                let (text, marks) = (text.to_owned(), marks.to_vec());
                let envelope = Envelope {
                    chat,
                    topic,
                    reply,
                    text,
                    marks,
                    once,
                };
                if self.voice_goes() {
                    // Друге натискання нічого не міняє.
                    self.held.get_or_insert(envelope);
                } else {
                    self.send_or_unpick(envelope);
                }
            }
            // Це — до сховища напряму: файлів у дорозі воно не торкається.
            FileAsk::SetCache(_) | FileAsk::ClearCache | FileAsk::AskCache => {}
        }
    }

    /// Голосове ще лягає в сховище: дорога в них із вибраними файлами одна.
    fn voice_goes(&self) -> bool {
        self.voice && (self.batch.is_some() || self.find(Lane::Send).is_some())
    }

    fn send_or_unpick(&mut self, envelope: Envelope) {
        let chat = envelope.chat;
        if let Err(why) = self.send_picked(envelope) {
            self.unpick();
            self.moved(chat, 0, Some(why));
        }
    }

    /// Фото, яке UI зробив із вибраного файла `place`; `None` — не взяли.
    fn take_photo(&mut self, place: u8, sides: (u32, u32)) -> Option<()> {
        let bytes = std::mem::take(&mut self.photo);
        let fits = (1..=SIDE_MAX).contains(&sides.0) && (1..=SIDE_MAX).contains(&sides.1);
        // Фото UI стискає сам і завжди в JPEG; решту сервер однаково не прийняв би.
        if !fits || !bytes.starts_with(&JPEG) {
            return None;
        }
        let covering = self.is_covering();
        let files = &mut self.picked.as_mut()?.files;
        let photos = files.iter().filter_map(|file| file.photo.as_ref());
        let held = photos.map(|photo| photo.bytes.len());
        if held.fold(bytes.len(), usize::saturating_add) > PHOTOS_MAX {
            return None;
        }
        // Доки обкладинки ще немає, невідомо й чим файл стане: межа в неї інша, ніж у фото.
        if covering && usize::from(place).checked_add(1) == Some(files.len()) {
            return None;
        }
        let file = files.get_mut(usize::from(place))?;
        let small = bytes.len() <= COVER_MAX && sides.0.max(sides.1) <= COVER_SIDE;
        if file.film.is_some() && !small {
            return None;
        }
        file.photo = Some(Photo { bytes, sides });
        Some(())
    }

    fn send_picked(&mut self, envelope: Envelope) -> Result<(), FileTrouble> {
        if self.find(Lane::Send).is_some() || self.is_swamped() {
            return Err(FileTrouble::Busy);
        }
        let picks = self.picked.as_ref().ok_or(FileTrouble::Gone)?;
        let opened = !picks.files.is_empty() && picks.files.len() == usize::from(picks.count);
        if !opened || self.is_covering() {
            // Ще не все відкрито: людина бачить не те, що пішло б.
            return Err(FileTrouble::Busy);
        }
        if self.spoiled {
            return Err(FileTrouble::Unreadable);
        }
        self.voice = false;
        if envelope.once.is_some()
            && !matches!(picks.files.as_slice(), [Picked { photo: Some(_), .. }])
        {
            return Err(FileTrouble::Forbidden);
        }
        self.drop_lane(Lane::Pick);
        self.photo = Vec::new();
        let files = self.picked.take().map(|picks| picks.files);
        let mut left = VecDeque::new();
        for (place, file) in (0..).zip(files.unwrap_or_default()) {
            left.push_back(match (file.photo, file.film) {
                (None, _) => {
                    let letter = Letter {
                        name: file.name,
                        ..Letter::new(Content::File, file.size)
                    };
                    (Source::Outside(place), letter)
                }
                (Some(Photo { bytes, sides }), None) => {
                    let letter = Letter {
                        sides,
                        ..Letter::new(Content::Photo, bytes.len() as u64)
                    };
                    (Source::Memory(Held::new(bytes)), letter)
                }
                (Some(Photo { bytes: cover, .. }), Some(film)) => {
                    let letter = Letter {
                        sides: (film.sides.0.into(), film.sides.1.into()),
                        length: whole_seconds(film.length),
                        cover,
                        ..Letter::new(Content::Video, film.size().unwrap_or(u64::MAX))
                    };
                    let cut = Box::new(Cut::new(film.feed));
                    (Source::Film(place, cut), letter)
                }
            });
        }
        let Some(once) = envelope.once else {
            self.send_all(envelope, left);
            return Ok(());
        };
        let (source, letter) = left.pop_front().ok_or(FileTrouble::Gone)?;
        let letter = Letter {
            content: Content::OneTime,
            seconds: once.seconds(),
            cover: Vec::new(),
            ..letter
        };
        self.send_once(envelope, source, letter)
    }

    /// Одноразове на диск не лягає ніколи, тож іде просто в пам'ять (інваріант 15). «Надіслано»
    /// скаже відповідь: чат може й відмовити, а файл людина ще тримає.
    fn send_once(
        &mut self,
        envelope: Envelope,
        source: Source,
        letter: Letter,
    ) -> Result<(), FileTrouble> {
        let chat = envelope.chat;
        let bytes = match source {
            Source::Memory(bytes) => bytes.bytes().to_vec(),
            source => {
                let size = letter.size;
                if size > played_max(MediaKind::Video) {
                    self.todo.push_back(Do::Outside(0, Errand::Close));
                    return Err(FileTrouble::TooLarge);
                }
                let mut job = Job::new(Lane::Send, chat, 0);
                (job.source, job.sink) = (source, Sink::Memory(Vec::new()));
                (job.total, job.kind) = (size, MediaKind::Video);
                job.letter = Some(letter);
                self.batch = Some(Batch {
                    envelope: Box::new(envelope),
                    left: VecDeque::new(),
                    ready: Vec::new(),
                    done: 0,
                    total: size,
                });
                let number = self.start(job);
                self.pull(number);
                return Ok(());
            }
        };
        let number = self.start(Job::ending(chat));
        let send = Shelf::SendOnce(Box::new(envelope), letter, bytes);
        self.todo.push_back(Do::Shelf(number, send));
        Ok(())
    }

    /// Надсилає записане голосове. `Err` повертає його: людина спробує ще раз.
    pub(crate) fn send_voice(
        &mut self,
        envelope: Envelope,
        voice: Recorded,
    ) -> Result<(), Recorded> {
        let taken = self.find(Lane::Send).is_some() || self.batch.is_some();
        if taken || self.held.is_some() || self.is_swamped() {
            return Err(voice);
        }
        self.voice = true;
        let Recorded { bytes, ms, wave } = voice;
        let letter = Letter {
            length: whole_seconds(ms),
            wave,
            ..Letter::new(Content::Voice, bytes.len() as u64)
        };
        if let Some(once) = envelope.once {
            let letter = Letter {
                content: Content::OneTime,
                seconds: once.seconds(),
                ..letter
            };
            let number = self.start(Job::ending(envelope.chat));
            let send = Shelf::SendOnce(Box::new(envelope), letter, bytes);
            self.todo.push_back(Do::Shelf(number, send));
            return Ok(());
        }
        let voice = (Source::Memory(Held::new(bytes)), letter);
        self.send_all(envelope, VecDeque::from([voice]));
        Ok(())
    }

    fn send_all(&mut self, envelope: Envelope, left: VecDeque<(Source, Letter)>) {
        let sizes = left.iter().map(|(_, letter)| letter.size);
        self.batch = Some(Batch {
            envelope: Box::new(envelope),
            total: sizes.fold(0, u64::saturating_add),
            left,
            ready: Vec::new(),
            done: 0,
        });
        self.import();
    }

    /// Файл повідомлення — декодеру. Відповідь — [`Do::Play`] чи [`Do::NotPlayed`].
    pub(crate) fn play(&mut self, chat: i64, id: i64) {
        let once = self.once.as_ref().filter(|o| (o.chat, o.id) == (chat, id));
        if let Some(once) = once {
            let what = if once.kind == MediaKind::Voice {
                Do::Play(Box::new(Reel {
                    chat,
                    id,
                    kind: once.kind,
                    sides: once.sides,
                    bytes: once.bytes.bytes().to_vec(),
                    length: once.length,
                    once: true,
                }))
            } else {
                let why = FileTrouble::Gone;
                Do::NotPlayed { chat, id, why }
            };
            return self.todo.push_back(what);
        }
        let goal = Goal::Play;
        self.look(Look { goal, chat, id });
    }

    /// Програвати вже не треба: людина вимкнула, доки файл ішов.
    pub(crate) fn unplay(&mut self, chat: i64, id: i64) {
        self.unlook(Look {
            goal: Goal::Play,
            chat,
            id,
        });
    }

    /// Звідки читати відео повідомлення. Відповідь — [`Do::Film`] чи [`Do::NotFilmed`], одна на всі
    /// однакові прохання.
    pub(crate) fn film(&mut self, chat: i64, id: i64) {
        let once = self.once.as_ref().filter(|o| (o.chat, o.id) == (chat, id));
        if let Some(once) = once {
            let what = if once.kind.is_film() {
                Do::Film(Box::new(Print {
                    chat,
                    id,
                    kind: once.kind,
                    sides: once.sides,
                    size: once.bytes.bytes().len() as u64,
                    tape: Tape::Memory(Arc::clone(&once.bytes)),
                }))
            } else {
                let why = FileTrouble::Gone;
                Do::NotFilmed { chat, id, why }
            };
            return self.todo.push_back(what);
        }
        let goal = Goal::Film;
        self.look(Look { goal, chat, id });
    }

    /// Відео вже не треба.
    pub(crate) fn unfilm(&mut self, chat: i64, id: i64) {
        self.unlook(Look {
            goal: Goal::Film,
            chat,
            id,
        });
    }

    /// Шматок відео. Відповідь — [`Do::Part`] із тим самим `film` і `from`.
    pub(crate) fn read(&mut self, film: u32, tape: Tape, from: u64, len: usize) {
        let swamped = match &tape {
            Tape::Store(_) => self.is_swamped(),
            Tape::Net(_) => self.afar.len() >= OWED_MAX,
            Tape::Memory(_) | Tape::Outside(_) => false,
        };
        let number = self.number();
        let mut read = Reading {
            film,
            tape,
            from,
            len,
            again: None,
            tries: 0,
        };
        // Попередні ще без відповіді: спитаємо, коли дійде черга.
        if swamped {
            read.again = Instant::now().checked_add(BUSY);
        } else {
            self.issue(number, &read);
        }
        self.reads.insert(number, read);
    }

    fn issue(&mut self, number: u32, read: &Reading) {
        let (film, from, len) = (read.film, read.from, read.len);
        self.todo.push_back(match &read.tape {
            Tape::Store(stash) => {
                let stash = *stash;
                Do::Shelf(number, Shelf::Read { stash, from, len })
            }
            Tape::Net(spot) => Do::Net(Piece::Get {
                job: number,
                spot: spot.clone(),
                from,
            }),
            Tape::Outside(place) => {
                let place = *place;
                Do::Outside(number, Errand::Read { place, from, len })
            }
            Tape::Memory(bytes) => {
                let start = usize::try_from(from).unwrap_or(usize::MAX);
                let part = bytes.bytes().get(start..start.saturating_add(len));
                Do::Part {
                    film,
                    from,
                    part: part.map(<[u8]>::to_vec).ok_or(FileTrouble::Changed),
                    fresh: None,
                }
            }
        });
    }

    /// Це відео вже не читають.
    pub(crate) fn unread(&mut self, film: u32) {
        self.reads.retain(|_, read| read.film != film);
    }

    /// Шматок відео прийшов. `false` — просили не його.
    fn read_part(
        &mut self,
        number: u32,
        part: Result<Vec<u8>, FileTrouble>,
        fresh: Option<Box<Remote>>,
    ) -> bool {
        let Some(read) = self.reads.remove(&number) else {
            return false;
        };
        let part = part.and_then(|part| {
            // Файл виявився не тим, чим назвався.
            let whole = part.len() == read.len;
            whole.then_some(part).ok_or(FileTrouble::Changed)
        });
        self.todo.push_back(Do::Part {
            film: read.film,
            from: read.from,
            part,
            fresh,
        });
        true
    }

    fn unlook(&mut self, look: Look) {
        let Look { goal, chat, id } = look;
        self.looks.retain(|old| *old != look);
        self.fetches.retain(|old| *old != look);
        self.films.retain(|old| *old != look);
        let mine = |job: &Job| (job.goal, job.chat, job.id) == (goal, chat, id);
        let dropped = self.jobs.iter().find(|(_, job)| mine(job));
        if let Some((number, job)) = dropped.map(|(number, job)| (*number, job)) {
            // Недописане в сховищі — прибрати; дочекатись його там, де воно вже все, — теж.
            if matches!(job.sink, Sink::Store(_)) {
                self.todo.push_back(Do::Shelf(number, Shelf::Drop));
            }
            self.jobs.remove(&number);
        }
    }

    /// Наступне вибране — у сховище: без зв'язку воно мусить пережити й блокування, і перезапуск.
    /// Усе вже там — у чергу.
    fn import(&mut self) {
        let Some(batch) = &mut self.batch else {
            return;
        };
        let chat = batch.envelope.chat;
        let Some((source, letter)) = batch.left.pop_front() else {
            if let Some(Batch {
                envelope, ready, ..
            }) = self.batch.take()
            {
                let number = self.start(Job::ending(chat));
                let send = Shelf::Send(envelope, ready);
                self.todo.push_back(Do::Shelf(number, send));
            }
            return;
        };
        let mut job = Job::new(Lane::Send, chat, 0);
        job.source = source;
        job.sink = Sink::Store(None);
        job.step = Step::Opening;
        job.total = letter.size;
        let create = Shelf::Create {
            len: letter.size,
            chat: Some(chat),
            lock: None,
        };
        job.letter = Some(letter);
        let number = self.start(job);
        self.todo.push_back(Do::Shelf(number, create));
        self.progress(number);
    }

    fn look(&mut self, look: Look) {
        let mine = |job: &Job| {
            matches!(job.lane, Lane::Look | Lane::Fetch | Lane::Film)
                && (job.goal, job.chat, job.id) == (look.goal, look.chat, look.id)
        };
        let mut queued = self.looks.iter().chain(&self.fetches).chain(&self.films);
        if queued.any(|old| *old == look) || self.jobs.values().any(mine) {
            return;
        }
        self.looks.push_back(look);
        if self.looks.len() > LOOKS_MAX
            && let Some(old) = self.looks.pop_front()
        {
            self.no_picture(old, FileTrouble::Busy);
        }
    }

    /// Одноразове, яке відкрито чи саме відкривається.
    pub(crate) fn once(&self) -> Option<(i64, i64)> {
        let ours = |look: &&Look| look.goal == Goal::Once;
        let queued = self.looks.iter().chain(&self.fetches).find(ours);
        let job = self.jobs.values().find(|job| job.goal == Goal::Once);
        let open = self.once.as_ref().map(|once| (once.chat, once.id));
        open.or(job.map(|job| (job.chat, job.id)))
            .or(queued.map(|look| (look.chat, look.id)))
    }

    fn close_once(&mut self) {
        self.once = None;
        // Попросили й закрили за один раз: віддавати вже нікому.
        self.todo.retain(|what| match what {
            Do::Play(reel) => !reel.once,
            Do::Film(print) => !matches!(print.tape, Tape::Memory(_)),
            _ => true,
        });
        self.reads
            .retain(|_, read| !matches!(read.tape, Tape::Memory(_)));
        self.looks.retain(|look| look.goal != Goal::Once);
        self.fetches.retain(|look| look.goal != Goal::Once);
        let once = |(_, job): &(&u32, &Job)| job.goal == Goal::Once;
        if let Some(number) = self.jobs.iter().find(once).map(|(number, _)| *number) {
            self.jobs.remove(&number);
        }
    }

    fn save(&mut self, chat: i64, id: i64) {
        let busy = self.choosing.is_some() || self.find(Lane::Choose).is_some();
        if busy || self.saves.len() >= SAVES_MAX || self.is_swamped() {
            self.moved(chat, id, Some(FileTrouble::Busy));
            return;
        }
        let number = self.start(Job::new(Lane::Choose, chat, id));
        self.todo
            .push_back(Do::Shelf(number, find(chat, id, false)));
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
        self.spoiled = false;
        if self.is_covering() {
            self.todo.push_back(Do::NoCover);
        }
        self.reads
            .retain(|_, read| !matches!(read.tape, Tape::Outside(_)));
        self.drop_lane(Lane::Pick);
        if self.picked.take().is_some() {
            self.todo.push_back(Do::Outside(0, Errand::Close));
        }
    }

    /// Відкриває наступний вибраний файл. По одному: картинки читає ще й UI.
    fn open_next(&mut self) {
        let Some(picks) = &mut self.picked else {
            return;
        };
        let Some(path) = picks.paths.pop_front() else {
            return;
        };
        let place = u8::try_from(picks.files.len()).unwrap_or(u8::MAX);
        let mut job = Job::new(Lane::Pick, 0, place.into());
        job.source = Source::Outside(place);
        job.step = Step::Opening;
        let number = self.start(job);
        let open = Errand::Open { place, path };
        self.todo.push_back(Do::Outside(number, open));
    }

    /// Діалог закрито.
    pub(crate) fn chosen(&mut self, choice: Choice) {
        let trouble = match &choice {
            Choice::Failed => FileTrouble::NoDialog,
            Choice::TooMany => FileTrouble::TooMany,
            Choice::Chosen(_) | Choice::Opened | Choice::Cancelled => FileTrouble::Cancelled,
        };
        match (self.choosing.take(), choice) {
            (Some(Choosing::Pick { .. }), Choice::Chosen(paths)) => {
                // Запізніле фото від попереднього вибору цього не псує.
                (self.photo, self.spoiled) = (Vec::new(), false);
                self.picked = Some(Picks {
                    count: u8::try_from(paths.len()).unwrap_or(u8::MAX),
                    paths: paths.into(),
                    files: Vec::new(),
                });
                self.open_next();
            }
            (Some(Choosing::Pick { .. }), _) => self.tell(FileNews::NotPicked(trouble)),
            (Some(Choosing::Save { chat, id, total }), Choice::Chosen(mut paths)) => {
                // Місце для збереження діалог дає одне.
                let Some(path) = paths.pop() else {
                    return self.moved(chat, id, Some(FileTrouble::Failed));
                };
                self.saves.push_back(Save { chat, id, path });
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
            (Some(media), _) => Source::Store(media.into()),
            (None, Some(bytes)) => Source::Memory(Held::new(bytes)),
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

    /// Файл секретного повідомлення — на сервер.
    pub(crate) fn load(&mut self, new: Unloaded) {
        let id = i64::from(new.id);
        // Той самий уже в дорозі чи на сервері: удруге не треба.
        self.waiting.entry(new.random).or_insert(Waiting {
            chat: new.chat,
            id,
            size: new.size,
            hidden: None,
            cover: Vec::new(),
            thumb: None,
            crypt: Some(new.key),
            state: State::Here(Source::Store(new.stash)),
        });
    }

    /// Чати почато спочатку: чого мережа чекає тепер, і `loads` — чиї файли сервер мусить дістати
    /// раніше за саме повідомлення. Одноразовим повертає підпис і хвилю.
    pub(crate) fn follow(&mut self, outbox: &mut [Outgoing], loads: Vec<Unloaded>) {
        for out in &mut *outbox {
            let kept = self.waiting.get(&out.random);
            let Some((text, wave)) = kept.and_then(|kept| kept.hidden.as_ref()) else {
                continue;
            };
            out.text.clone_from(text);
            if let Some(load) = &mut out.load {
                load.wave.clone_from(wave);
            }
        }
        let outbox = &*outbox;
        let randoms = outbox.iter().map(|out| out.random);
        let known: BTreeSet<_> = randoms.chain(loads.iter().map(|new| new.random)).collect();
        self.waiting.retain(|random, _| known.contains(random));
        let gone = |job: &Job| match job.sink {
            Sink::Net { random, .. } => !known.contains(&random),
            _ => false,
        };
        self.jobs.retain(|_, job| !gone(job));
        for new in loads {
            self.load(new);
        }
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
            // Обкладинку він міг забути теж.
            waiting.thumb = None;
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
        self.reread(now);
        if self.dialog_at.take_if(|at| *at <= now).is_some()
            && let Some(Choosing::Pick { many }) = self.choosing
        {
            self.todo.push_back(Do::Dialog(Wish::Open { many }));
        }
        if !self.is_swamped() {
            // Останнє прохання — про те, що перед очима зараз.
            if self.find(Lane::Look).is_none()
                && let Some(look) = self.looks.pop_back()
            {
                self.start_look(Lane::Look, look);
            }
            if self.find(Lane::Fetch).is_none()
                && self.afar.len() < OWED_MAX
                && let Some(look) = self.fetches.pop_back()
            {
                self.start_look(Lane::Fetch, look);
            }
            if self.find(Lane::Film).is_none()
                && self.afar.len() < OWED_MAX
                && let Some(look) = self.films.pop_back()
            {
                self.start_look(Lane::Film, look);
            }
            self.start_save();
            if !self.voice_goes()
                && let Some(envelope) = self.held.take()
            {
                self.send_or_unpick(envelope);
            }
        }
        self.start_upload();
    }

    fn start_look(&mut self, lane: Lane, Look { goal, chat, id }: Look) {
        let mut job = Job::new(lane, chat, id);
        job.goal = goal;
        let number = self.start(job);
        let find = find(chat, id, goal == Goal::Show);
        self.todo.push_back(Do::Shelf(number, find));
    }

    /// Питає ще раз про шматки відео, на які сервер відповів «згодом».
    fn reread(&mut self, now: Instant) {
        let ready = |read: &Reading| read.again.is_some_and(|at| at <= now);
        let ready = self.reads.iter().filter(|(_, read)| ready(read));
        for number in ready.map(|(number, _)| *number).collect::<Vec<_>>() {
            if let Some(Reading {
                film,
                tape,
                from,
                len,
                tries,
                ..
            }) = self.reads.remove(&number)
            {
                self.read(film, tape, from, len);
                if let Some(read) = self.reads.get_mut(&self.last) {
                    read.tries = tries;
                }
            }
        }
    }

    /// Де файл зараз, питаємо знову: поки людина вибирала, куди його зберегти, місце міг забрати
    /// інший.
    fn start_save(&mut self) {
        if self.find(Lane::Save).is_some() {
            return;
        }
        let Some(Save { chat, id, path }) = self.saves.pop_front() else {
            return;
        };
        let mut job = Job::new(Lane::Save, chat, id);
        job.path = Some(path);
        let number = self.start(job);
        self.todo
            .push_back(Do::Shelf(number, find(chat, id, false)));
    }

    fn start_upload(&mut self) {
        if self.find(Lane::Upload).is_some() || self.afar.len() >= OWED_MAX {
            return;
        }
        // За номером у черзі: старіше — першим.
        let next = self
            .waiting
            .iter_mut()
            .map(|(random, waiting)| (*random, waiting))
            .filter(|(_, waiting)| matches!(waiting.state, State::Here(_)))
            // У секретному чаті номери додатні, і менший — старіший.
            .max_by_key(|(_, waiting)| waiting.id.min(waiting.id.saturating_neg()));
        let Some((random, waiting)) = next else {
            return;
        };
        let (chat, id, thumb) = (waiting.chat, waiting.id, waiting.thumb);
        // Спершу обкладинка: повідомлення називає її разом із відео.
        let cover = !waiting.cover.is_empty() && thumb.is_none();
        let (source, total) = if cover {
            let bytes = Held::new(waiting.cover.clone());
            (Source::Memory(bytes), waiting.cover.len() as u64)
        } else {
            let state = std::mem::replace(&mut waiting.state, State::Moving);
            let State::Here(source) = state else {
                return;
            };
            (source, waiting.size)
        };
        let crypt = waiting.crypt.clone();
        let parts = i32::try_from(total.div_ceil(PART as u64));
        let mut file = [0; 8];
        let (Ok(parts), Ok(())) = (parts, OsEntropy.fill(&mut file)) else {
            return self.not_uploaded(random);
        };
        let upload = Uploaded {
            file: i64::from_le_bytes(file),
            parts,
            big: total > BIG,
            thumb,
        };
        let mut job = Job::new(Lane::Upload, chat, id);
        (job.source, job.total, job.crypt) = (source, total, crypt);
        job.sink = Sink::Net {
            random,
            upload,
            cover,
        };
        let number = self.start(job);
        self.pull(number);
    }

    fn not_uploaded(&mut self, random: i64) {
        match self.waiting.remove(&random) {
            Some(Waiting {
                chat,
                id,
                crypt: Some(_),
                ..
            }) => {
                let number = self.number();
                let loaded = loaded(chat, id, None);
                self.todo.push_back(Do::Shelf(number, loaded));
            }
            _ => self.todo.push_back(Do::Work(Work::NotUploaded(random))),
        }
    }

    /// Відповідь потоку сховища. Робота могла вже й скінчитись.
    pub(crate) fn shelved(&mut self, number: u32, answer: Shelved) {
        self.owed.remove(&number);
        let answer = match answer {
            Shelved::Read(part) if self.reads.contains_key(&number) => {
                self.read_part(number, Ok(part), None);
                return;
            }
            Shelved::Failed(why) if self.read_part(number, Err(why), None) => return,
            answer => answer,
        };
        let Some(job) = self.jobs.get_mut(&number) else {
            return;
        };
        match (answer, job.step) {
            (Shelved::Found(found), Step::Finding) => self.found(number, *found),
            (Shelved::Ready, Step::Opening) => self.pull(number),
            (Shelved::Ready, Step::Pushing) => self.pushed(number),
            (Shelved::Read(bytes), Step::Pulling) => self.arrived(number, bytes),
            (Shelved::Kept(stash), Step::Ending) => {
                job.source = Source::Store(*stash);
                self.show(number);
            }
            // Записано: удруге фото вже не відкриється, і лише тепер його можна показати.
            (Shelved::Ready, Step::Ending) if job.goal == Goal::Once => {
                let (chat, id, kind) = (job.chat, job.id, job.kind);
                let (seconds, length) = (job.seconds, job.length);
                self.tell(FileNews::Once {
                    chat,
                    id,
                    seconds,
                    kind,
                    length,
                });
                self.show(number);
            }
            (Shelved::Sent, Step::Ending) if job.lane == Lane::Upload => {
                if let Sink::Net { random, .. } = job.sink {
                    self.settled(random);
                }
            }
            (Shelved::Sent, Step::Ending) => {
                let chat = job.chat;
                self.jobs.remove(&number);
                if self.voice {
                    return self.todo.push_back(Do::VoiceSent(None));
                }
                self.moved(chat, 0, None);
                self.todo.push_back(Do::Outside(0, Errand::Close));
            }
            // Місця немає навіть після прибирання: картинку показати можна й так, без копії.
            (Shelved::Failed(FileTrouble::NoSpace), Step::Opening) if job.lane == Lane::Fetch => {
                job.sink = Sink::Memory(Vec::new());
                self.pull(number);
            }
            // А відео — просто із сервера; із секретного чату не вийде: шматки там зчеплені.
            (Shelved::Failed(FileTrouble::NoSpace), Step::Opening)
                if job.lane == Lane::Film && job.crypt.is_none() =>
            {
                self.show_film(number);
            }
            (Shelved::Failed(why), _) => self.fail(number, why),
            _ => self.fail(number, FileTrouble::Failed),
        }
    }

    fn found(&mut self, number: u32, found: Found) {
        let Some(job) = self.jobs.get_mut(&number) else {
            return;
        };
        let (chat, id, once) = (job.chat, job.id, job.goal == Goal::Once);
        let fits = job.goal.suits(&found);
        (job.total, job.kind, job.sides) = (found.size, found.kind, found.sides);
        (job.length, job.seconds) = (found.length, found.seconds);
        let lock = found.keys.as_ref().map(|keys| keys.lock);
        let secret = lock.is_some();
        if found.stored.is_none() {
            job.crypt = found.keys.map(|keys| Box::new(keys.file));
        }
        let source = match (found.stored, found.spot) {
            (Some(stash), _) => Source::Store(stash),
            (None, Some(spot)) => Source::Net(Box::new(spot)),
            (None, None) if !found.cover.is_empty() => Source::Memory(Held::new(found.cover)),
            (None, None) => return self.fail(number, FileTrouble::Gone),
        };
        if matches!(job.lane, Lane::Choose | Lane::Save) {
            if found.openable || found.protected {
                return self.fail(number, FileTrouble::Forbidden);
            }
            let Some(path) = job.path.take() else {
                let total = found.size;
                self.jobs.remove(&number);
                self.choosing = Some(Choosing::Save { chat, id, total });
                self.todo.push_back(Do::Dialog(Wish::Save(found.name)));
                return;
            };
            (job.source, job.sink) = (source, Sink::Outside);
            job.step = Step::Opening;
            self.todo
                .push_back(Do::Outside(number, Errand::Create(path)));
            return;
        }
        if fits && job.lane == Lane::Look && matches!(source, Source::Net(_)) {
            let goal = job.goal;
            let whole = found.kind == MediaKind::Gif || found.size <= FILM_WHOLE || secret;
            if goal == Goal::Film && !whole {
                job.source = source;
                return self.show_film(number);
            }
            self.jobs.remove(&number);
            let queue = if goal == Goal::Film {
                &mut self.films
            } else {
                &mut self.fetches
            };
            queue.push_back(Look { goal, chat, id });
            if queue.len() > LOOKS_MAX
                && let Some(old) = queue.pop_front()
            {
                self.no_picture(old, FileTrouble::Busy);
            }
            return;
        }
        job.source = source;
        match (once, &job.source) {
            _ if !fits => self.fail(number, FileTrouble::Gone),
            (true, _) => {
                job.sink = Sink::Memory(Vec::new());
                self.pull(number);
            }
            (false, Source::Store(_) | Source::Memory(_)) => self.show(number),
            (false, Source::Net(spot)) => {
                let file = spot.remote.as_ref().map(|remote| remote.file);
                job.sink = Sink::Store(file);
                job.step = Step::Opening;
                let len = found.size;
                let create = Shelf::Create {
                    len,
                    chat: None,
                    lock,
                };
                self.todo.push_back(Do::Shelf(number, create));
            }
            _ => self.fail(number, FileTrouble::Gone),
        }
    }

    /// Відповідь потоку мережі.
    pub(crate) fn passed(&mut self, number: u32, passed: Passed) {
        self.afar.remove(&number);
        let passed = match passed {
            Passed::Got { bytes, fresh, .. } if self.reads.contains_key(&number) => {
                self.read_part(number, Ok(bytes), fresh);
                return;
            }
            Passed::Failed(why) if self.read_part(number, Err(why), None) => return,
            // Відео чекає, скільки треба: людина бачить, що воно спинилось, і може закрити.
            Passed::Later(pause) if let Some(read) = self.reads.get_mut(&number) => {
                read.tries = read.tries.saturating_add(1);
                let backoff = Duration::from_secs(1 << read.tries.min(3));
                read.again = Instant::now().checked_add(pause.max(backoff));
                return;
            }
            passed => passed,
        };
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
                        (job.kind, job.sides) = (fresh.kind, fresh.sides);
                        job.length = fresh.seconds;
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
                if matches!(job.lane, Lane::Fetch | Lane::Film) && job.tries > TRIES_MAX {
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
        let outcome = match outcome {
            Outcome::Read(bytes) if self.reads.contains_key(&number) => {
                self.read_part(number, Ok(bytes), None);
                return;
            }
            // Після невдачі файла вже не відкрито: просто файлом його теж не надіслати.
            Outcome::Failed(why) if self.reads.remove(&number).is_some() => {
                if let Some(job) = self.find(Lane::Pick) {
                    self.fail(job, trouble(why));
                }
                return;
            }
            outcome => outcome,
        };
        // Відкрите для кинутої роботи закриває `Close`, який кинув її слідом.
        let Some(job) = self.jobs.get_mut(&number) else {
            return;
        };
        match (outcome, job.step) {
            (Outcome::Opened { name, size }, Step::Opening) => {
                // Картинка це чи ні, скаже перший шматок.
                (job.total, job.sink) = (size, Sink::Ui);
                let Some(picks) = &mut self.picked else {
                    return self.fail(number, FileTrouble::Gone);
                };
                picks.files.push(Picked {
                    name,
                    size,
                    photo: None,
                    film: None,
                });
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
        let todo = match &mut job.source {
            Source::Net(spot) => Do::Net(Piece::Get {
                job: number,
                spot: spot.clone(),
                from,
            }),
            Source::Store(stash) => {
                let stash = *stash;
                Do::Shelf(number, Shelf::Read { stash, from, len })
            }
            Source::Outside(place) => {
                let place = *place;
                Do::Outside(number, Errand::Read { place, from, len })
            }
            // Лише вперед: удруге того самого шматка в цих роботах не просять.
            Source::Film(place, cut) => {
                let (place, (bytes, ranges)) = (*place, cut.next(len));
                let gather = Errand::Gather {
                    place,
                    bytes,
                    ranges,
                };
                Do::Outside(number, gather)
            }
            Source::Memory(bytes) => {
                let from = usize::try_from(from).unwrap_or(usize::MAX);
                let part = bytes.bytes().get(from..from.saturating_add(len));
                let part = part.unwrap_or_default().to_vec();
                return self.arrived(number, part);
            }
            Source::Unknown => return self.fail(number, FileTrouble::Failed),
        };
        self.todo.push_back(todo);
    }

    /// Віддає шматок приймачу.
    fn arrived(&mut self, number: u32, mut bytes: Vec<u8>) {
        let Some(job) = self.jobs.get_mut(&number) else {
            return;
        };
        if matches!(job.source, Source::Net(_)) && !job.open(&mut bytes) {
            return self.fail(number, FileTrouble::Changed);
        }
        if bytes.is_empty() || bytes.len() != job.part() {
            // Файл виявився не тим, чим назвався.
            return self.fail(number, FileTrouble::Changed);
        }
        if job.lane == Lane::Pick
            && job.at == 0
            && let Source::Outside(place) = job.source
        {
            if bytes.get(4..8) == Some(b"ftyp") {
                // Чи можна його надіслати як відео, скаже програвач, і не одразу. Що файл уже вибрано,
                // людина мусить бачити: інакше підпис пішов би окремим повідомленням.
                job.step = Step::Covering;
                let (job, size) = (number, job.total);
                self.name_picked(number, true, 0, false);
                return self.todo.push_back(Do::Cover { job, place, size });
            }
            let picture = (bytes.starts_with(&JPEG) || bytes.starts_with(&PNG))
                && job.total <= u64::from(PICTURE_MAX);
            if !self.name_picked(number, picture, 0, false) {
                return;
            }
        }
        let Some(job) = self.jobs.get_mut(&number) else {
            return;
        };
        job.moving = bytes.len() as u64;
        job.step = Step::Pushing;
        if matches!(job.sink, Sink::Net { .. }) && !job.seal(&mut bytes) {
            return self.fail(number, FileTrouble::Failed);
        }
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
                    of: job.goal.of(),
                    chat: job.chat,
                    id: job.id,
                    offset,
                    total,
                    data: bytes,
                })
            }
            Sink::Memory(kept) => {
                if job.total > held_max(job.kind) {
                    return self.fail(number, FileTrouble::TooLarge);
                }
                kept.extend_from_slice(&bytes);
                return self.pushed(number);
            }
            // Розмір із повідомлення вже перевірено, але у сховищі під тим самим номером може лежати
            // інший файл: той, який людина надіслала сама.
            Sink::Player(kept) => {
                if job.total > played_max(job.kind) {
                    return self.fail(number, FileTrouble::TooLarge);
                }
                kept.extend_from_slice(&bytes);
                return self.pushed(number);
            }
            Sink::None => return self.fail(number, FileTrouble::Failed),
        };
        self.todo.push_back(todo);
    }

    /// Каже UI про щойно відкритий файл. `false` — на цьому робота `number` скінчилась.
    fn name_picked(&mut self, number: u32, picture: bool, length: u32, raw: bool) -> bool {
        let picks = self.picked.as_ref();
        let last = picks.and_then(|picks| Some((picks, picks.files.last()?)));
        let Some((picks, Picked { name, size, .. })) = last else {
            self.fail(number, FileTrouble::Gone);
            return false;
        };
        let place = picks.files.len().saturating_sub(1);
        self.todo.push_back(Do::Tell(FileNews::Picked {
            place: u8::try_from(place).unwrap_or(u8::MAX),
            count: picks.count,
            name: name.clone(),
            size: *size,
            picture,
            length,
            raw,
        }));
        if !picture {
            self.jobs.remove(&number);
            self.open_next();
        }
        picture
    }

    fn is_covering(&self) -> bool {
        let mut jobs = self.jobs.values();
        jobs.any(|job| job.step == Step::Covering)
    }

    /// Обкладинка відео, про яку просив [`Do::Cover`]; `None` — надіслати його можна лише файлом.
    pub(crate) fn covered(&mut self, number: u32, shot: Option<Shot>) {
        let job = self.jobs.get_mut(&number);
        let Some(job) = job.filter(|job| job.step == Step::Covering) else {
            return;
        };
        let last = self
            .picked
            .as_mut()
            .and_then(|picks| picks.files.last_mut());
        let mut length = 0;
        if let (Some(Shot { cover, film }), Some(file)) = (shot, last) {
            length = whole_seconds(film.length);
            job.total = cover.len() as u64;
            job.source = Source::Memory(Held::new(cover));
            file.film = Some(film);
        }
        if self.name_picked(number, length > 0, length, length == 0) {
            self.pull(number);
        }
    }

    /// Приймач узяв шматок.
    fn pushed(&mut self, number: u32) {
        if let Some(job) = self.jobs.get_mut(&number) {
            job.at = job.at.saturating_add(std::mem::take(&mut job.moving));
            if let Some(next) = job.next.take() {
                job.crypt = Some(next);
            }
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
            Sink::Store(None) => {
                let (letter, size) = (job.letter.take(), job.total);
                let Some((batch, letter)) = self.batch.as_mut().zip(letter) else {
                    return self.fail(number, FileTrouble::Failed);
                };
                batch.ready.push((number, letter));
                batch.done = batch.done.saturating_add(size);
                self.jobs.remove(&number);
                self.import();
            }
            Sink::Outside => self.todo.push_back(Do::Outside(number, Errand::Finish)),
            Sink::Net {
                random,
                upload,
                cover: true,
            } => {
                let (random, file) = (*random, upload.file);
                self.jobs.remove(&number);
                if let Some(waiting) = self.waiting.get_mut(&random) {
                    waiting.thumb = Some(file);
                }
            }
            Sink::Net { random, upload, .. } => {
                let (random, file) = (*random, *upload);
                if job.crypt.is_some() {
                    // Пакет із номером файла робить сховище: відповість воно — і роботу скінчено.
                    let loaded = loaded(job.chat, job.id, Some(file));
                    return self.todo.push_back(Do::Shelf(number, loaded));
                }
                let source = std::mem::replace(&mut job.source, Source::Unknown);
                self.jobs.remove(&number);
                if let Some(waiting) = self.waiting.get_mut(&random) {
                    waiting.state = State::There(file, source);
                }
                self.todo
                    .push_back(Do::Work(Work::Uploaded { random, file }));
            }
            Sink::Memory(kept) if job.lane == Lane::Send => {
                let bytes = std::mem::take(kept);
                let letter = job.letter.take();
                let Some((batch, letter)) = self.batch.take().zip(letter) else {
                    return self.fail(number, FileTrouble::Failed);
                };
                let send = Shelf::SendOnce(batch.envelope, letter, bytes);
                self.todo.push_back(Do::Shelf(number, send));
            }
            Sink::Memory(kept) => {
                if job.goal == Goal::Once && !shown_once(job.kind) {
                    return self.fail(number, FileTrouble::Unreadable);
                }
                job.source = Source::Memory(Held::new(std::mem::take(kept)));
                if job.goal == Goal::Once {
                    // Відправник мусить знати, що фото відкрили, хай навіть показ зараз обірвуть.
                    let (chat, id) = (job.chat, job.id);
                    let opened = Shelf::Opened { chat, id };
                    self.todo.push_back(Do::Shelf(number, opened));
                    return;
                }
                self.show(number);
            }
            Sink::Player(kept) => {
                let reel = Reel {
                    chat: job.chat,
                    id: job.id,
                    kind: job.kind,
                    sides: job.sides,
                    bytes: std::mem::take(kept),
                    length: job.length,
                    once: false,
                };
                self.jobs.remove(&number);
                self.todo.push_back(Do::Play(Box::new(reel)));
            }
            Sink::Ui | Sink::None => {
                let picked = job.lane == Lane::Pick;
                self.jobs.remove(&number);
                if picked {
                    self.open_next();
                }
            }
        }
    }

    /// Відео є звідки читати: далі ним займається програвач.
    fn show_film(&mut self, number: u32) {
        let Some(job) = self.jobs.remove(&number) else {
            return;
        };
        let (chat, id) = (job.chat, job.id);
        let tape = match job.source {
            Source::Store(stash) => Tape::Store(stash),
            Source::Net(spot) => Tape::Net(spot),
            _ => {
                let why = FileTrouble::Gone;
                return self.todo.push_back(Do::NotFilmed { chat, id, why });
            }
        };
        self.todo.push_back(Do::Film(Box::new(Print {
            chat,
            id,
            kind: job.kind,
            sides: job.sides,
            size: job.total,
            tape,
        })));
    }

    /// Картинка вже тут: на екран.
    fn show(&mut self, number: u32) {
        if let Some(job) = self.jobs.get_mut(&number) {
            // Одноразове, яке грає, чекає тут, доки його попросять: і вдруге, й з іншого місця.
            if job.goal == Goal::Once && !job.kind.is_picture() {
                if let Some(job) = self.jobs.remove(&number)
                    && let Source::Memory(bytes) = job.source
                {
                    self.once = Some(Kept {
                        chat: job.chat,
                        id: job.id,
                        kind: job.kind,
                        sides: job.sides,
                        length: job.length,
                        bytes: Arc::new(bytes),
                    });
                }
                return;
            }
            job.sink = match job.goal {
                Goal::Film => return self.show_film(number),
                Goal::Play => Sink::Player(Vec::new()),
                Goal::Show | Goal::Once | Goal::Pick => Sink::Ui,
            };
            job.at = 0;
            self.pull(number);
        }
    }

    /// Робота не вдалась: прибрати зроблене й сказати.
    fn fail(&mut self, number: u32, why: FileTrouble) {
        let Some(job) = self.jobs.remove(&number) else {
            return;
        };
        let (chat, id, goal) = (job.chat, job.id, job.goal);
        match &job.sink {
            Sink::Store(_) => self.todo.push_back(Do::Shelf(number, Shelf::Drop)),
            Sink::Outside => self.todo.push_back(Do::Outside(0, Errand::Abandon)),
            _ => {}
        }
        match job.lane {
            Lane::Look | Lane::Fetch | Lane::Film => self.no_picture(Look { goal, chat, id }, why),
            Lane::Choose | Lane::Save => self.moved(chat, id, Some(why)),
            // Один не прочитався — не беремо жодного: інакше людина надіслала б не все й не знала б.
            Lane::Pick => {
                if job.step == Step::Covering {
                    self.todo.push_back(Do::NoCover);
                }
                self.unpick();
                self.tell(FileNews::NotPicked(why));
            }
            Lane::Send => {
                for (number, _) in self.batch.take().into_iter().flat_map(|batch| batch.ready) {
                    self.todo.push_back(Do::Shelf(number, Shelf::Drop));
                }
                if self.voice {
                    return self.todo.push_back(Do::VoiceSent(Some(why)));
                }
                self.todo.push_back(Do::Outside(0, Errand::Close));
                self.moved(chat, 0, Some(why));
            }
            Lane::Upload => {
                if let Sink::Net { random, .. } = job.sink {
                    self.not_uploaded(random);
                }
            }
        }
    }

    /// Каже, скільки пройшло, якщо людина за цим стежить.
    fn progress(&mut self, number: u32) {
        let Some(job) = self.jobs.get_mut(&number) else {
            return;
        };
        let cover = matches!(job.sink, Sink::Net { cover: true, .. });
        if cover || self.voice && job.lane == Lane::Send {
            return;
        }
        if !matches!(job.lane, Lane::Save | Lane::Send | Lane::Upload)
            || job.told.is_some_and(|at| at.elapsed() < TELL)
        {
            return;
        }
        job.told = Some(Instant::now());
        // Вибране людина бачить одним цілим, хоч скільки там файлів.
        let batch = self.batch.as_ref().filter(|_| job.lane == Lane::Send);
        let (before, total) = batch.map_or((0, job.total), |batch| (batch.done, batch.total));
        let news = FileNews::Moving {
            chat: job.chat,
            id: job.id,
            done: before.saturating_add(job.at),
            total,
        };
        self.tell(news);
    }

    fn start(&mut self, job: Job) -> u32 {
        let number = self.number();
        self.jobs.insert(number, job);
        number
    }

    fn number(&mut self) -> u32 {
        // 0 — доручення, на які відповіді немає.
        self.last = self.last.checked_add(1).unwrap_or(1);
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
        let Look { goal, chat, id } = look;
        if goal == Goal::Play {
            return self.todo.push_back(Do::NotPlayed { chat, id, why });
        }
        if goal == Goal::Film {
            return self.todo.push_back(Do::NotFilmed { chat, id, why });
        }
        let of = goal.of();
        self.tell(FileNews::NoPicture { of, chat, id, why });
    }
}

/// Чи вміємо показати таке одноразовим.
pub(crate) const fn shown_once(kind: MediaKind) -> bool {
    kind.is_picture() || kind.is_film() || matches!(kind, MediaKind::Voice)
}

/// Скільки байтів такого файла вміщає пам'ять.
const fn held_max(kind: MediaKind) -> u64 {
    match kind {
        MediaKind::Voice | MediaKind::Video | MediaKind::Round | MediaKind::Gif => played_max(kind),
        _ => played_max(MediaKind::Picture),
    }
}

/// Чи вийде показати цей файл одноразовим: інакше й ключа до нього берегти нема для чого.
pub(crate) const fn fits_once(remote: &Remote) -> bool {
    shown_once(remote.kind) && remote.size <= held_max(remote.kind)
}

const fn find(chat: i64, id: i64, show: bool) -> Shelf {
    Shelf::Find { chat, id, show }
}

/// Що сталось із файлом секретного повідомлення. Номер у такого — додатний, із бази.
fn loaded(chat: i64, id: i64, upload: Option<Uploaded>) -> Shelf {
    let id = i32::try_from(id).unwrap_or(0);
    Shelf::Loaded { chat, id, upload }
}

const JPEG: [u8; 3] = [0xff, 0xd8, 0xff];
const PNG: [u8; 8] = *b"\x89PNG\r\n\x1a\n";

impl Waiting {
    fn new(out: &Outgoing, load: &Load, source: Source) -> Self {
        Self {
            chat: out.chat,
            id: out.num.saturating_neg(),
            size: load.size,
            hidden: (load.media.is_none()).then(|| (out.text.clone(), load.wave.clone())),
            cover: load.cover.clone(),
            thumb: None,
            crypt: None,
            state: State::Here(source),
        }
    }
}

pub(crate) const fn trouble(why: Trouble) -> FileTrouble {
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
