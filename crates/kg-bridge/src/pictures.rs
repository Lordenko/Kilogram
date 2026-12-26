//! Картинки: складає шматки, які дало ядро, декодує їх в окремому потоці й віддає Dart пікселі.
//! Стиснутих байтів Dart не бачить: декодери Flutter — на C++ (інваріант 10, `AUDIT.md` D66).
//!
//! Одноразове до Dart не доходить і пікселями: кадр лишається тут, а малює його `Texture`
//! ([`once`](crate::once), інваріант 15).

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use kg_ipc::{
    ActAsk, FileAsk, FileNews, FileTrouble, MediaKind, Need, OnceFor, PART_MAX, PHOTO_MAX,
    PanelAsk, PictureOf, PlayTrouble, SHOWN_PIXELS_MAX, SHOWN_SIDE_MAX, SceneAsk, ToCore,
};
use kg_media::{Frame, Limits, MediaError, Picture, Vector, is_vector, is_webp, sticker};

use crate::api::scene::{SceneInfo, WallPhotoInfo};
use crate::api::studio::PhotoEdit;
use crate::api::{
    CacheInfo, CacheKind, CacheLimit, CacheShare, FaceInfo, FileTroubleWhy, FromCore, MovedInfo,
    MovingInfo, OnceInfo, PickedInfo, PickedLook, PictureInfo, PictureKind,
};
use crate::client::{EMPTY, send};
use crate::frb_generated::StreamSink;
use crate::{films, moving, once, play, scene};

/// Найдовша сторона картинки в чаті, доки Dart не сказав, у якій її видно, і найдовша взагалі.
const SMALL: u32 = 960;
const FULL: u32 = 2560;
/// Найдовша сторона фото, яке надсилаємо звичайним, а не «HD» (тоді — [`FULL`]).
const USUAL: u32 = 1280;
/// Більшого фото профілю ядро не просить.
const FACE: u32 = 160;
/// Сторона нерухомого векторного стікера.
const STICKER: u16 = 512;
/// Якість фото, яке надсилаємо: далі файл росте, а різниці не видно.
const QUALITY: u8 = 87;
/// Довша за стільки ширин картинка — не фото: сервер її не прийме.
const RATIO: u32 = 20;
// Картинкою ядро називає лише те, що тут декодується: решта — рядок файла (`AUDIT.md` P15).
const _: () =
    assert!(Limits::RECEIVED.side == SHOWN_SIDE_MAX && Limits::RECEIVED.pixels == SHOWN_PIXELS_MAX);

static JOBS: OnceLock<mpsc::Sender<Job>> = OnceLock::new();
/// Чат, повідомлення й чи на весь екран.
type Key = (i64, i64, bool);
/// Картинки, яких чекає Dart, і найдовша сторона, в якій їх видно, — в пікселях екрана: більші лише
/// їли б пам'ять (`AUDIT.md` D260). Ядро про це не знає.
static WANTED: Mutex<BTreeMap<Key, u32>> = Mutex::new(BTreeMap::new());

/// Шпалери, фото яких чекає Dart, і найдовша сторона: розмиті просять маленькими.
static WALLS: Mutex<BTreeMap<i64, u32>> = Mutex::new(BTreeMap::new());

/// Найдовша сторона аватара на екрані.
static FACE_SIDE: AtomicU32 = AtomicU32::new(FACE);

/// Одноразове, яке людина хоче бачити саме зараз: чат і повідомлення. Під цим замком ідуть і
/// прохання до ядра: інакше потік картинок, закриваючи одне фото, закрив би вже наступне, а
/// кадр закритого ліг би на місце щойно стертого.
static ONCE: Mutex<Option<(i64, i64)>> = Mutex::new(None);
/// Картинки, що ще приходять: зі сховища, із сервера, одноразова й вибрана — навперемін. Де треба
/// обидва замки, [`ONCE`] — перший.
static PARTS: Mutex<Vec<Raw>> = Mutex::new(Vec::new());
/// Більше разом ядро не шле (по чотири зі сховища й із сервера, одноразова й вибрана): найстаріше —
/// від роботи, яку воно кинуло.
const PARTS_ALIVE: usize = 10;
/// Скільки разів від вибраного відмовились. Надсилає його інший потік, і скасування мусить
/// наздогнати його й там.
static UNPICKED: Mutex<u64> = Mutex::new(0);

enum Job {
    Picture(Raw),
    Once {
        chat: i64,
        id: i64,
        seconds: u32,
        kind: MediaKind,
        length: u32,
    },
    CloseOnce,
    Unpick,
    /// Обкладинка вибраного відео вже не та: іде інша.
    Uncover(u8),
    /// Вибране фото великим — для редактора.
    Origin(u8),
    Edit {
        place: u8,
        edit: Option<PhotoEdit>,
    },
    Send(Sending),
    Face {
        chat: i64,
        photo: i64,
        bytes: Vec<u8>,
    },
    Wall {
        wall: i64,
        side: u32,
        bytes: Vec<u8>,
    },
}

/// Чим стане вибране.
#[derive(Clone, Copy)]
pub(crate) enum SendTo {
    /// Новими повідомленнями.
    New(kg_ipc::ReplyTo),
    /// Файлом цього надісланого повідомлення.
    Instead(i64),
}

/// Що й як надіслати з вибраного.
pub(crate) struct Asked {
    pub(crate) chat: i64,
    pub(crate) to: SendTo,
    /// Оформлення спільного підпису й сам він.
    pub(crate) caption: (Vec<u8>, String),
    /// Про кожне з вибраних. Те, що йде не як фото, йде файлом, і людина це бачить.
    pub(crate) looks: Vec<PickedLook>,
    pub(crate) hd: bool,
    pub(crate) quiet: bool,
    pub(crate) once: Option<OnceFor>,
    /// Коли надіслати, Unix; 0 — одразу.
    pub(crate) later: i32,
}

struct Label {
    place: u8,
    spoiler: bool,
    marks: Vec<u8>,
    text: String,
}

impl Label {
    fn ask(&self) -> ToCore<'_> {
        ToCore::Panel(PanelAsk::Label {
            place: self.place,
            spoiler: self.spoiler,
            marks: &self.marks,
            text: &self.text,
        })
    }
}

/// Те саме, розкладене на повідомлення ядру.
struct Sending {
    chat: i64,
    to: SendTo,
    caption: (Vec<u8>, String),
    photos: Vec<u8>,
    /// Лише ті, де є що сказати.
    labels: Vec<Label>,
    hd: bool,
    quiet: bool,
    once: Option<OnceFor>,
    later: i32,
    /// [`UNPICKED`] на мить, коли людина натиснула «надіслати».
    unpicked: u64,
}

impl Sending {
    fn of(asked: Asked, unpicked: u64) -> Self {
        let looks = asked.looks.iter();
        let photos = looks.filter(|look| look.photo).map(|look| look.place);
        let photos = photos.collect();
        let labels = asked.looks.into_iter().map(|look| Label {
            place: look.place,
            spoiler: look.spoiler && look.photo,
            marks: crate::marks::pack(&look.text, look.marks),
            text: look.text,
        });
        Self {
            chat: asked.chat,
            to: asked.to,
            caption: asked.caption,
            photos,
            labels: labels.filter(|l| l.spoiler || !l.text.is_empty()).collect(),
            hd: asked.hd,
            quiet: asked.quiet,
            once: asked.once,
            later: asked.later,
            unpicked,
        }
    }

    fn ask(&self) -> ToCore<'_> {
        let (chat, marks, text) = (self.chat, &self.caption.0, &self.caption.1);
        match self.to {
            SendTo::New(reply) => ToCore::File(FileAsk::SendPicked {
                chat,
                reply,
                once: self.once,
                quiet: self.quiet,
                later: self.later,
                marks,
                text,
            }),
            SendTo::Instead(id) => ToCore::Act(ActAsk::Replace {
                chat,
                id,
                marks,
                text,
            }),
        }
    }

    /// Чи вміщаються всі підписи.
    fn fits(&self) -> bool {
        let labels = self.labels.iter();
        self.ask().frame().is_ok() && { labels }.all(|l| l.ask().frame().is_ok())
    }
}

/// Фото, готове до надсилання: зменшене, стиснуте, без метаданих.
struct Shot {
    jpeg: Vec<u8>,
    sides: (u32, u32),
}

/// Фото з вибраного файла. Обидва розміри — одразу: зменшувати вже стиснуте означало б стискати
/// вдруге.
struct Ready {
    usual: Shot,
    /// Лише коли воно справді більше.
    hd: Option<Shot>,
}

impl Ready {
    fn shot(&self, hd: bool) -> &Shot {
        self.hd.as_ref().filter(|_| hd).unwrap_or(&self.usual)
    }

    /// Найбільше з того, що є, — знов пікселями.
    fn open(&self) -> Result<Picture, MediaError> {
        caught(|| kg_media::decode(&self.shot(true).jpeg, &Limits::RECEIVED))
    }
}

/// Вибране фото: яким його взяли і яким воно стало в редакторі. Правиться завжди перше: інакше
/// кожна правка стискала б фото ще раз, а «скинути» не було б до чого.
struct Chosen {
    origin: Ready,
    edited: Option<Ready>,
}

impl Chosen {
    fn into_ready(self) -> Ready {
        self.edited.unwrap_or(self.origin)
    }
}

/// Стиснута картинка, ціла чи поки ні.
struct Raw {
    of: PictureOf,
    chat: i64,
    id: i64,
    total: usize,
    bytes: Vec<u8>,
}

impl Raw {
    fn is(&self, of: PictureOf, chat: i64, id: i64) -> bool {
        (self.of, self.chat, self.id) == (of, chat, id)
    }
}

/// Просить картинку повідомлення не більшою за `side`.
pub(crate) fn show((chat, id, full): Key, side: u32, need: Need) {
    lock(&WANTED).insert((chat, id, full), side.clamp(1, FULL));
    send(&ToCore::File(FileAsk::Show {
        chat,
        id,
        full,
        need,
    }));
}

/// Просить фото чату зі стороною до `side`: вона в усіх аватарів одна.
pub(crate) fn show_face(chat: i64, side: u32, tapped: bool) {
    FACE_SIDE.store(side.clamp(1, FACE), Ordering::Relaxed);
    let need = if tapped { Need::Tapped } else { Need::Seen };
    send(&ToCore::File(FileAsk::Face { chat, need }));
}

/// Просить фото шпалер зі стороною до `side`.
pub(crate) fn show_wall(wall: i64, side: u32) {
    lock(&WALLS).insert(wall, side.clamp(1, FULL));
    send(&ToCore::Scene(SceneAsk::Photo { wall }));
}

/// Фото, якого вже не чекають, не розбираємо.
pub(crate) fn hear_wall(wall: i64, bytes: Vec<u8>) {
    if let Some(side) = lock(&WALLS).remove(&wall) {
        job(Job::Wall { wall, side, bytes });
    }
}

/// Чат почато спочатку: на що чекали, могло вже й не прийти.
pub(crate) fn forget() {
    lock(&WANTED).clear();
    lock(&WALLS).clear();
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn open_once(chat: i64, id: i64) {
    let mut open = lock(&ONCE);
    *open = Some((chat, id));
    once::clear();
    send(&ToCore::File(FileAsk::OpenOnce { chat, id }));
}

/// Закриває й те, що ще завантажується: інакше ядро дотягнуло б його, сказало співрозмовнику
/// «відкрито», і фото згоріло б непобаченим.
pub(crate) fn close_once() {
    let mut open = lock(&ONCE);
    if let Some((chat, id)) = open.take() {
        // Одразу: наступний кадр — уже без нього, хоч би чим був зайнятий потік.
        once::clear();
        films::stop_of(chat, id);
        lock(&PARTS).retain(|raw| raw.of != PictureOf::Once);
        send(&ToCore::File(FileAsk::CloseOnce));
        job(Job::CloseOnce);
    }
}

/// Вибраного більше не треба — навіть якщо його вже просили надіслати.
pub(crate) fn unpick() {
    let mut unpicked = lock(&UNPICKED);
    *unpicked = unpicked.wrapping_add(1);
    send(&ToCore::File(FileAsk::Unpick));
    job(Job::Unpick);
}

/// Від вибраного відео лишився інший відрізок: на старій обкладинці — кадр, якого людина, можливо,
/// саме й позбулась. Доки нової немає, надіслати його не вийде.
pub(crate) fn uncover(place: u8) {
    job(Job::Uncover(place));
}

/// Просить вибране фото без правок і великим: його показує редактор.
pub(crate) fn show_origin(place: u8) {
    job(Job::Origin(place));
}

/// Змінює вибране фото; `None` — повертає, яким було.
pub(crate) fn edit(place: u8, edit: Option<PhotoEdit>) {
    job(Job::Edit { place, edit });
}

/// `false` — котрийсь підпис задовгий.
pub(crate) fn send_picked(asked: Asked) -> bool {
    let sending = Sending::of(asked, *lock(&UNPICKED));
    if !sending.fits() {
        return false;
    }
    job(Job::Send(sending));
    true
}

fn job(job: Job) {
    if let Some(jobs) = JOBS.get() {
        let _ = jobs.send(job);
    }
}

/// Те, що каже ядро про файли. Живе в потоці читання.
pub(crate) struct Pictures {
    sink: StreamSink<FromCore>,
}

impl Pictures {
    pub(crate) fn start(sink: &StreamSink<FromCore>) -> Self {
        let (jobs, inbox) = mpsc::channel();
        let worker = Worker {
            sink: sink.clone(),
            picked: BTreeMap::new(),
            shown: None,
        };
        let thread = std::thread::Builder::new().name("kg-pictures".into());
        // Не запустився — картинок не буде, а решта працює.
        if thread.spawn(move || worker.run(&inbox)).is_ok() {
            let _ = JOBS.set(jobs);
        }
        Self { sink: sink.clone() }
    }

    pub(crate) fn hear(&self, news: FileNews) {
        let mut event = EMPTY;
        match news {
            FileNews::Picture {
                of,
                chat,
                id,
                offset,
                total,
                data,
            } => return part(of, (chat, id), (offset, total), data),
            FileNews::NoPicture { of, chat, id, why } => {
                // Лише її: решта ще приходить (`AUDIT.md` P15).
                lock(&PARTS).retain(|raw| !raw.is(of, chat, id));
                if of == PictureOf::Once {
                    // Закрите людиною — уже не новина.
                    if lock(&ONCE).take_if(|open| *open == (chat, id)).is_none() {
                        return;
                    }
                    event.once = Some(once_over(chat, id, Some(trouble(why))));
                } else {
                    let full = of == PictureOf::Full;
                    let still = lock(&WANTED).remove(&(chat, id, full));
                    let moves = of == moving::comes_as(chat) && moving::leave((chat, id)).is_some();
                    if moves {
                        play::sticker(((chat, id), Err(PlayTrouble::File(why))), &mut event);
                    }
                    if still.is_some() || !moves {
                        event.picture = Some(no_picture(of, (chat, id), full, why));
                    }
                }
            }
            FileNews::Once {
                chat,
                id,
                seconds,
                kind,
                length,
            } => {
                return job(Job::Once {
                    chat,
                    id,
                    seconds,
                    kind,
                    length,
                });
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
                place,
                count,
                name,
                size,
                picture,
                length,
                raw,
            } => {
                let size = self::size(size);
                event.picked = Some(PickedInfo {
                    place,
                    count,
                    name,
                    size,
                    picture,
                    length,
                    raw,
                });
            }
            FileNews::NotPicked(why) => {
                // Відмова буває й посеред вибору: перші файли вже тут.
                job(Job::Unpick);
                event.not_picked = Some(trouble(why));
            }
            FileNews::Face { chat, photo, data } => {
                let bytes = data;
                return job(Job::Face { chat, photo, bytes });
            }
            FileNews::NoFace { chat, why } => event.face = Some(no_face(chat, why)),
            FileNews::Cache { used, limit, full } => {
                let used = used.kinds().map(|(kind, used)| CacheShare {
                    kind: match kind {
                        kg_ipc::CacheKind::Photos => CacheKind::Photos,
                        kg_ipc::CacheKind::Films => CacheKind::Films,
                        kg_ipc::CacheKind::Stickers => CacheKind::Stickers,
                        kg_ipc::CacheKind::Faces => CacheKind::Faces,
                        kg_ipc::CacheKind::Other => CacheKind::Other,
                    },
                    used: size(used),
                });
                event.cache = Some(CacheInfo {
                    used: used.collect(),
                    full,
                    limit: match limit {
                        kg_ipc::CacheLimit::Mib256 => CacheLimit::Mib256,
                        kg_ipc::CacheLimit::Gib1 => CacheLimit::Gib1,
                        kg_ipc::CacheLimit::Gib4 => CacheLimit::Gib4,
                        kg_ipc::CacheLimit::Whole => CacheLimit::Whole,
                    },
                });
            }
        }
        let _ = self.sink.add(event);
    }
}

fn part(of: PictureOf, (chat, id): (i64, i64), (offset, total): (u32, u32), data: Vec<u8>) {
    let number = |n: u32| usize::try_from(n).unwrap_or(usize::MAX);
    // До кінця: інакше закрите саме зараз одноразове лягло б сюди вже після прибирання.
    let open = lock(&ONCE);
    if of == PictureOf::Once && *open != Some((chat, id)) {
        return;
    }
    let mut parts = lock(&PARTS);
    if offset == 0 {
        parts.retain(|raw| !raw.is(of, chat, id));
        if parts.len() >= PARTS_ALIVE {
            parts.remove(0);
        }
        parts.push(Raw {
            of,
            chat,
            id,
            total: number(total),
            bytes: Vec::with_capacity(number(total)),
        });
    }
    let Some(place) = parts.iter().position(|raw| raw.is(of, chat, id)) else {
        return;
    };
    let done = parts.get_mut(place).is_some_and(|raw| {
        if raw.bytes.len() == number(offset) {
            raw.bytes.extend(data);
        }
        raw.bytes.len() >= raw.total
    });
    if done {
        job(Job::Picture(parts.swap_remove(place)));
    }
}

/// Потік декодування. Кожен декодер — під `catch_unwind`: паніка на чужій картинці — це картинка,
/// якої не видно, а не зниклий застосунок. Тому міст збирається профілем `ui`.
struct Worker {
    sink: StreamSink<FromCore>,
    /// Вибрані фото за місцем серед вибраного: чекають, доки їх надішлють. Стиснуті одразу: десять
    /// декодованих зайняли б чверть гігабайта.
    picked: BTreeMap<u8, Chosen>,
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
                Err(RecvTimeoutError::Timeout) => self.close_once(None),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn perform(&mut self, job: Job) {
        match job {
            Job::Picture(raw) => self.picture(raw),
            Job::Once {
                chat,
                id,
                seconds,
                kind,
                length,
            } => {
                self.shown = Some(Shown {
                    chat,
                    id,
                    seconds,
                    until: None,
                });
                if !kind.is_picture() {
                    self.once_plays(kind, length);
                }
            }
            // Кадр уже стерто, ядру вже сказано: лишилось перестати рахувати час.
            Job::CloseOnce => {
                if let Some(Shown { chat, id, .. }) = self.shown.take() {
                    self.tell(|event| event.once = Some(once_over(chat, id, None)));
                }
            }
            Job::Unpick => self.picked.clear(),
            Job::Uncover(place) => {
                self.picked.remove(&place);
            }
            Job::Origin(place) => self.origin(place),
            Job::Edit { place, edit } => self.edit(place, edit),
            Job::Face { chat, photo, bytes } => {
                let face = face((chat, photo), &bytes);
                self.tell(|event| event.face = Some(face));
            }
            Job::Wall { wall, side, bytes } => {
                let photo = wall_photo(wall, side, &bytes);
                self.tell(|event| {
                    event.scene = Some(SceneInfo {
                        photo: Some(photo),
                        ..scene::EMPTY
                    });
                });
            }
            Job::Send(sending) => {
                let mut picked = std::mem::take(&mut self.picked);
                let photos = sending.photos.iter();
                let photos = photos.map(|place| Some((*place, picked.remove(place)?.into_ready())));
                // Котрогось немає — не йде нічого: файлом замість фото пішли б і координати.
                let Some(photos) = photos.collect::<Option<Vec<_>>>() else {
                    let (chat, id) = (sending.chat, 0);
                    let trouble = Some(FileTroubleWhy::Unreadable);
                    send(&ToCore::File(FileAsk::Unpick));
                    self.tell(|event| event.moved = Some(MovedInfo { chat, id, trouble }));
                    return;
                };
                give_photos(&sending, &photos);
            }
        }
    }

    /// Одноразове, яке грає: байти тримає ядро, а показують його, як звичайне. Час — уся його
    /// тривалість і ще строк: подивитись мусить вистачити й тому, хто ввімкнув не одразу.
    fn once_plays(&mut self, kind: MediaKind, length: u32) {
        let open = lock(&ONCE);
        let wanted = |shown: &&mut Shown| *open == Some((shown.chat, shown.id));
        let Some(shown) = self.shown.as_mut().filter(wanted) else {
            return;
        };
        let (chat, id) = (shown.chat, shown.id);
        let seconds = (shown.seconds != u32::MAX).then(|| shown.seconds.saturating_add(length));
        shown.until = seconds
            .and_then(|seconds| Instant::now().checked_add(Duration::from_secs(seconds.into())));
        drop(open);
        self.tell(|event| {
            event.once = Some(OnceInfo {
                open: true,
                kind: play::kind(kind),
                length,
                seconds,
                ..once_over(chat, id, None)
            });
        });
    }

    fn tell(&self, fill: impl FnOnce(&mut FromCore)) {
        let mut event = EMPTY;
        fill(&mut event);
        let _ = self.sink.add(event);
    }

    fn picture(&mut self, mut raw: Raw) {
        let (of, chat, id) = (raw.of, raw.chat, raw.id);
        if of == moving::comes_as(chat) && moving::side((chat, id)).is_some() {
            // Нерухомого не просили — вистачить і рухомого.
            let still = lock(&WANTED).contains_key(&(chat, id, of == PictureOf::Full));
            if !still {
                return moving::vector((chat, id), std::mem::take(&mut raw.bytes));
            }
            moving::vector((chat, id), raw.bytes.clone());
        }
        let full = of == PictureOf::Full;
        let wanted = match of {
            PictureOf::Message | PictureOf::Full => lock(&WANTED).remove(&(chat, id, full)),
            PictureOf::Once | PictureOf::Picked => None,
        };
        let limits = match of {
            PictureOf::Picked => Limits::PICKED,
            PictureOf::Message | PictureOf::Full | PictureOf::Once => Limits::RECEIVED,
        };
        let Ok(picture) = decode(&raw.bytes, &limits) else {
            let why = FileTrouble::Unreadable;
            if of == PictureOf::Once {
                return self.close_once(Some(FileTroubleWhy::Unreadable));
            }
            return self.tell(|event| {
                event.picture = Some(no_picture(of, (chat, id), full, why));
            });
        };
        let picture = picture.fit(wanted.unwrap_or(match of {
            PictureOf::Message => SMALL,
            PictureOf::Full | PictureOf::Once | PictureOf::Picked => FULL,
        }));
        let give = |picture: Picture| {
            self.tell(|event| event.picture = Some(pixels(of, (chat, id), full, picture)));
        };
        match of {
            PictureOf::Once => {
                let open = lock(&ONCE);
                let wanted = *open == Some((chat, id));
                let Some(shown) = self.shown.as_mut().filter(|_| wanted) else {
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
                drop(open);
                self.tell(|event| {
                    event.once = Some(OnceInfo {
                        open: true,
                        seconds: (seconds != u32::MAX).then_some(seconds),
                        width,
                        height,
                        ..once_over(chat, id, None)
                    });
                });
            }
            PictureOf::Message | PictureOf::Full => give(picture),
            PictureOf::Picked => {
                let place = u8::try_from(id).ok().zip(ready(&picture));
                let Some((place, origin)) = place else {
                    let none = no_picture(of, (chat, id), false, FileTrouble::Unreadable);
                    return self.tell(|event| event.picture = Some(none));
                };
                give(picture.fit(SMALL));
                let edited = None;
                self.picked.insert(place, Chosen { origin, edited });
            }
        }
    }

    /// Вибраного вже може й не бути: тоді немає й редактора.
    fn origin(&self, place: u8) {
        if let Some(chosen) = self.picked.get(&place) {
            let mut info = match chosen.origin.open() {
                Ok(picture) => pixels(PictureOf::Picked, (0, place.into()), true, picture),
                Err(_) => {
                    let why = FileTrouble::Unreadable;
                    no_picture(PictureOf::Picked, (0, place.into()), true, why)
                }
            };
            info.of = PictureKind::Origin;
            self.tell(|event| event.picture = Some(info));
        }
    }

    /// Не вийшло — фото лишається тим, чим було до цієї правки.
    fn edit(&mut self, place: u8, edit: Option<PhotoEdit>) {
        let Some(chosen) = self.picked.get_mut(&place) else {
            return;
        };
        let key = (0, i64::from(place));
        let info = match edited(&chosen.origin, edit) {
            Some((edited, preview)) => {
                chosen.edited = edited;
                pixels(PictureOf::Picked, key, false, preview)
            }
            None => no_picture(PictureOf::Picked, key, false, FileTrouble::Unreadable),
        };
        self.tell(|event| event.picture = Some(info));
    }

    /// Час минув чи показати нічого.
    fn close_once(&mut self, trouble: Option<FileTroubleWhy>) {
        let Some(Shown { chat, id, .. }) = self.shown.take() else {
            return;
        };
        let mut open = lock(&ONCE);
        // Людина встигла закрити й, може, відкрити наступне: воно вже не наше.
        if open.take_if(|open| *open == (chat, id)).is_some() {
            once::clear();
            films::stop_of(chat, id);
            send(&ToCore::File(FileAsk::CloseOnce));
        }
        drop(open);
        self.tell(|event| event.once = Some(once_over(chat, id, trouble)));
    }
}

fn face((chat, photo): (i64, i64), bytes: &[u8]) -> FaceInfo {
    // Стікером аватар не буває, тож розбирачів для них йому не даємо.
    let Ok(picture) = caught(|| kg_media::decode(bytes, &Limits::FACE)) else {
        return no_face(chat, FileTrouble::Unreadable);
    };
    let picture = picture.fit(FACE_SIDE.load(Ordering::Relaxed));
    FaceInfo {
        chat,
        photo,
        width: picture.width(),
        height: picture.height(),
        rgba: picture.into_rgba(),
        trouble: None,
    }
}

/// Шпалери — теж чужа картинка, і стікером вони не бувають.
fn wall_photo(wall: i64, side: u32, bytes: &[u8]) -> WallPhotoInfo {
    let picture = caught(|| kg_media::decode(bytes, &Limits::RECEIVED));
    let picture = picture.map(|picture| picture.fit(side)).ok();
    WallPhotoInfo {
        wall,
        width: picture.as_ref().map_or(0, Picture::width),
        height: picture.as_ref().map_or(0, Picture::height),
        rgba: picture.map(Picture::into_rgba).unwrap_or_default(),
    }
}

const fn no_face(chat: i64, why: FileTrouble) -> FaceInfo {
    FaceInfo {
        chat,
        photo: 0,
        width: 0,
        height: 0,
        rgba: Vec::new(),
        trouble: Some(trouble(why)),
    }
}

/// Правлене фото й мініатюра з нього. Без правок — лише мініатюра.
fn edited(origin: &Ready, edit: Option<PhotoEdit>) -> Option<(Option<Ready>, Picture)> {
    let picture = origin.open().ok()?;
    let Some(PhotoEdit {
        flip,
        quarters,
        frame,
        ink,
    }) = edit
    else {
        return Some((None, picture.fit(SMALL)));
    };
    let frame = Frame {
        left: frame.left,
        top: frame.top,
        width: frame.width,
        height: frame.height,
    };
    let picture = caught(|| {
        let mut picture = picture.turned(flip, quarters)?.cropped(frame)?;
        match ink {
            Some(ink) if !picture.inked(&ink) => Err(MediaError::Damaged),
            _ => Ok(picture),
        }
    });
    let picture = picture.ok()?;
    let ready = ready(&picture)?;
    Some((Some(ready), picture.fit(SMALL)))
}

/// `None` — не стиснулось чи надто довге для фото.
fn ready(picture: &Picture) -> Option<Ready> {
    let (width, height) = (picture.width(), picture.height());
    if width.max(height) > width.min(height).saturating_mul(RATIO) {
        return None;
    }
    if picture.width().max(picture.height()) <= USUAL {
        let (usual, hd) = (compress(picture)?, None);
        return Some(Ready { usual, hd });
    }
    Some(Ready {
        usual: compress(&picture.clone().fit(USUAL))?,
        hd: compress(picture),
    })
}

/// `None` — не стиснулось чи завелике.
fn compress(picture: &Picture) -> Option<Shot> {
    let jpeg = catch_unwind(AssertUnwindSafe(|| picture.to_jpeg(QUALITY)));
    let jpeg = jpeg.ok()?.ok()?;
    let fits = u32::try_from(jpeg.len()).is_ok_and(|len| len <= PHOTO_MAX);
    let sides = (picture.width(), picture.height());
    fits.then_some(Shot { jpeg, sides })
}

/// Віддає ядру фото й просить надіслати все разом. Відмовились, поки черга дійшла сюди, — не
/// надсилає нічого.
fn give_photos(sending: &Sending, photos: &[(u8, Ready)]) {
    // Замок — до кінця: скасування посеред частин прийшло б ядру раніше за решту.
    let now = lock(&UNPICKED);
    if *now != sending.unpicked {
        return;
    }
    for (place, ready) in photos {
        let Shot { jpeg, sides } = ready.shot(sending.hd);
        for part in jpeg.chunks(PART_MAX) {
            send(&ToCore::File(FileAsk::PhotoPart(part)));
        }
        send(&ToCore::File(FileAsk::Photo {
            place: *place,
            width: sides.0,
            height: sides.1,
        }));
    }
    for label in &sending.labels {
        send(&label.ask());
    }
    send(&sending.ask());
}

/// Вид — за вмістом: стікери приходять тією самою дорогою. Векторний стоїть на середньому кадрі, бо
/// перший у них часто порожній.
fn decode(bytes: &[u8], limits: &Limits) -> Result<Picture, MediaError> {
    caught(|| {
        if is_webp(bytes) {
            return sticker(bytes);
        }
        if is_vector(bytes) {
            let vector = Vector::read(bytes)?;
            return vector.draw(vector.frames() / 2, STICKER);
        }
        kg_media::decode(bytes, limits)
    })
}

/// Паніка декодера — це зіпсована картинка, а не кінець потоку.
fn caught(decode: impl FnOnce() -> Result<Picture, MediaError>) -> Result<Picture, MediaError> {
    catch_unwind(AssertUnwindSafe(decode)).unwrap_or(Err(MediaError::Damaged))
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
        kind: crate::api::MediaKind::Picture,
        length: 0,
        seconds: None,
        width: 0,
        height: 0,
        trouble,
    }
}

const fn kind(of: PictureOf) -> PictureKind {
    match of {
        PictureOf::Message | PictureOf::Full | PictureOf::Once => PictureKind::Message,
        PictureOf::Picked => PictureKind::Picked,
    }
}

/// Dart має лише знакові 64 біти.
pub(crate) fn size(size: u64) -> i64 {
    i64::try_from(size).unwrap_or(i64::MAX)
}

pub(crate) const fn trouble(from: FileTrouble) -> FileTroubleWhy {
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
        FileTrouble::TooMany => FileTroubleWhy::TooMany,
        FileTrouble::NoDialog => FileTroubleWhy::NoDialog,
        FileTrouble::Failed => FileTroubleWhy::Failed,
        FileTrouble::Off => FileTroubleWhy::Off,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::api::studio::FrameInfo;

    /// Звичайне фото — удвічі менше за HD, а маленьке не росте ні там, ні там.
    #[test]
    fn a_photo_has_two_sizes() {
        let flat = |width: u16, height: u16| {
            let pixels = vec![200; usize::from(width) * usize::from(height) * 4];
            ready(&Picture::from_frame(width, height, pixels).unwrap()).unwrap()
        };
        let big = flat(2000, 1000);
        assert_eq!(big.shot(false).sides, (1280, 640));
        assert_eq!(big.shot(true).sides, (2000, 1000));
        let small = flat(1280, 200);
        assert!(small.hd.is_none() && small.shot(true).sides == (1280, 200));
    }

    /// Файл зі спойлером не ховають, а порожніх слів про нього ядру не кажуть.
    #[test]
    fn only_what_matters_is_said_about_a_file() {
        let look = |place, photo, spoiler, text: &str| PickedLook {
            place,
            photo,
            spoiler,
            text: text.into(),
            marks: Vec::new(),
        };
        let asked = |looks| Asked {
            chat: 5,
            to: SendTo::New(kg_ipc::ReplyTo::default()),
            caption: (Vec::new(), String::new()),
            looks,
            hd: false,
            quiet: true,
            once: None,
            later: 0,
        };
        let looks = vec![
            look(0, true, false, ""),
            look(1, true, true, ""),
            look(2, false, true, ""),
            look(3, false, false, "свій"),
        ];
        let sending = Sending::of(asked(looks), 0);
        assert_eq!(sending.photos, [0, 1]);
        let labels: Vec<_> = sending
            .labels
            .iter()
            .map(|l| (l.place, l.spoiler))
            .collect();
        assert_eq!(labels, [(1, true), (3, false)]);
        assert!(sending.fits());
        let long = "я".repeat(100_000);
        assert!(!Sending::of(asked(vec![look(0, true, false, &long)]), 0).fits());
    }

    /// Аватар — лише звичайна маленька картинка: стікер чи роздуте фото — це літери.
    #[test]
    fn a_face_is_a_small_photo() {
        let square = |side: u16| {
            let pixels = vec![200; usize::from(side) * usize::from(side) * 4];
            let picture = Picture::from_frame(side, side, pixels).unwrap();
            picture.to_jpeg(80).unwrap()
        };
        let small = face((5, 7), &square(160));
        assert!(small.trouble.is_none() && small.photo == 7 && small.width == small.height);
        let sticker = include_bytes!("../../../fuzz/seeds/stickers/opaque.webp");
        for wrong in [&square(1000)[..], sticker, b"nothing"] {
            let info = face((5, 7), wrong);
            assert!(info.trouble.is_some() && info.rgba.is_empty());
        }
    }

    /// Правка починається з узятого, а не з попередньої правки, і лишає по собі лише те, що в рамці.
    #[test]
    fn an_edit_starts_from_the_photo_as_it_was() {
        let halves = |x: usize| {
            if x < 1000 {
                [250, 0, 0, 255]
            } else {
                [0, 0, 250, 255]
            }
        };
        let pixels = (0..1000 * 2000).flat_map(|n| halves(n % 2000)).collect();
        let origin = ready(&Picture::from_frame(2000, 1000, pixels).unwrap()).unwrap();
        let edit = |quarters, (left, top, width, height), ink| PhotoEdit {
            flip: false,
            quarters,
            frame: FrameInfo {
                left,
                top,
                width,
                height,
            },
            ink,
        };
        let blue = |picture: &Picture| {
            let pixels = picture.rgba().as_chunks::<4>().0;
            pixels.iter().all(|[r, _, b, _]| *r < 40 && *b > 200)
        };
        // Після чверті за стрілкою права половина — внизу.
        let below = edit(1, (0, 1010, 1000, 990), None);
        let (kept, preview) = edited(&origin, Some(below)).unwrap();
        let kept = kept.unwrap();
        assert_eq!(kept.shot(true).sides, (1000, 990));
        assert!(kept.hd.is_none() && blue(&preview) && blue(&kept.open().unwrap()));
        assert_eq!(preview.width(), 960);
        // Намальоване — розміром із рамку, інакше правки немає.
        let ink = [0, 200, 0, 255].repeat(100 * 50);
        let drawn = edit(0, (0, 0, 100, 50), Some(ink));
        let (_, preview) = edited(&origin, Some(drawn)).unwrap();
        assert_eq!(preview.rgba().first_chunk(), Some(&[0, 200, 0, 255]));
        for wrong in [
            edit(0, (0, 0, 100, 50), Some(vec![0; 4])),
            edit(0, (0, 0, 2001, 50), None),
            edit(0, (0, 0, 2000, 90), None),
        ] {
            assert!(edited(&origin, Some(wrong)).is_none());
        }
        let (none, whole) = edited(&origin, None).unwrap();
        assert!(none.is_none() && (whole.width(), whole.height()) == (960, 480));
    }

    #[test]
    fn a_wall_is_a_photo_no_larger_than_asked() {
        let picture = Picture::from_frame(400, 200, vec![200; 400 * 200 * 4]).unwrap();
        let photo = wall_photo(5, 100, &picture.to_jpeg(80).unwrap());
        assert_eq!((photo.wall, photo.width, photo.height), (5, 100, 50));
        let sticker = include_bytes!("../../../fuzz/seeds/stickers/opaque.webp");
        for wrong in [&sticker[..], b"nothing"] {
            let photo = wall_photo(5, 100, wrong);
            assert!(photo.width == 0 && photo.rgba.is_empty());
        }
    }
}
