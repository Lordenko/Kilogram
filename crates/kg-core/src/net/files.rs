//! Шматки файлів: завантаження й вивантаження. Окремі з'єднання, щоб великий файл не тримав
//! повідомлень, і окреме майбутнє потоку мережі: блокування кидає його цілим — із чергою,
//! з'єднаннями й постійними ключами чужих датацентрів.
//!
//! Кілька картинок їдуть водночас: кожен шматок — своє майбутнє, а з'єднання в них спільні
//! ([`Runner::lines`]). Довге (відео, збереження, вивантаження) рахується окремо й картинок не
//! тримає.
//!
//! Файл лежить у датацентрі, куди його надіслали. Наш — той самий тимчасовий ключ, що й у
//! повідомлень. Для чужого треба свій постійний ключ: сервер переносить на нього вхід
//! (`auth.exportAuthorization`), а ми зберігаємо його в профілі, щоб не робити цього щоразу.

use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::pin::Pin;
use std::rc::Rc;
use std::task::Poll;
use std::time::Duration;

use grammers_crypto::AuthKey;
use grammers_mtsender::RpcError;
use grammers_session::types::{PeerId, PeerKind};
use grammers_tl_types::{RemoteCall, enums, functions, types};
use kg_crypto::wipe_call_stack;
use kg_ipc::{FileTrouble, MediaKind, PART_MAX};
use kg_store::chats::Face;
use tokio::sync::{Mutex, mpsc, watch};
use tokio::time::Instant;

use super::keys::{Temporary, server_now};
use super::link::{CallError, Link, permanent_key};
use super::remote::{Remote, WEB_DC, WEB_MAX};
use super::scene::WallFile;
use super::{Context, Dc, News};

/// З'єднання, яким довго не користувались, закриваємо: сервер зробив би це сам.
const IDLE: Duration = Duration::from_secs(60);
/// Шматків довгих файлів у дорозі. Картинок не більше, ніж робіт у [`crate::files`].
const SLOW: usize = 2;

/// Де взяти файл.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Spot {
    /// Повідомлення з ним: посилання на файл старіє, а свіже є лише в самому повідомленні. 0 —
    /// документ із панелі: свіже дає його набір.
    pub(crate) id: i32,
    /// Канал і право звертатись до нього; `None` — решта чатів, у них нумерація спільна.
    pub(crate) channel: Option<(i64, i64)>,
    /// `None` — ще не відомо: одноразове в базу не пишеться.
    pub(crate) remote: Option<Remote>,
}

/// Файл, який вивантажуємо.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Uploaded {
    /// Число, яке ми йому дали.
    pub(crate) file: i64,
    pub(crate) parts: i32,
    /// Понад 10 МБ: сервер бере такі іншим запитом.
    pub(crate) big: bool,
    /// Число, під яким сервер має обкладинку цього відео.
    pub(crate) thumb: Option<i64>,
}

/// Один шматок. Відповідь — [`News::Passed`] із тим самим номером роботи.
pub(crate) enum Piece {
    Get {
        job: u32,
        spot: Box<Spot>,
        from: u64,
        /// На нього чекає екран: довгі файли його не затримують.
        quick: bool,
    },
    /// Фото співрозмовника, найменше: приходить одним шматком.
    Face { job: u32, face: Box<Face> },
    /// Фото шпалер: теж одним шматком, до [`kg_ipc::WALL_PHOTO_MAX`].
    Wall { job: u32, file: Box<WallFile> },
    Put {
        job: u32,
        upload: Uploaded,
        part: i32,
        bytes: Vec<u8>,
    },
}

/// Що вийшло.
pub(crate) enum Passed {
    Got {
        bytes: Vec<u8>,
        /// Свіже місце файла, якщо старе не діяло.
        fresh: Option<Box<Remote>>,
        /// Одноразове: скільки секунд показувати.
        seconds: u32,
    },
    Taken,
    /// Зв'язку немає чи сервер просить зачекати: спитати знову.
    Later(Duration),
    Failed(FileTrouble),
}

/// Чим говорити з домашнім датацентром.
#[derive(Clone)]
pub(super) struct Home {
    pub(super) dc: Dc,
    pub(super) key: Temporary,
    pub(super) offset: i32,
}

impl Home {
    fn is(&self, other: &Self) -> bool {
        (self.dc, self.key.key.key_id()) == (other.dc, other.key.key.key_id())
    }
}

/// Робота, що триває, доки профіль відкрито.
pub(super) struct Files {
    run: Pin<Box<dyn Future<Output = ()>>>,
    home: watch::Sender<Option<Home>>,
}

impl Files {
    /// `keys` — постійні ключі чужих датацентрів, які вже знає профіль.
    pub(super) fn new(
        context: &Context,
        pieces: mpsc::UnboundedReceiver<Piece>,
        keys: Vec<(i32, AuthKey)>,
    ) -> Self {
        let (home, watched) = watch::channel(None);
        let runner = Runner {
            context: context.clone(),
            home: watched,
            foreign: RefCell::new(keys.into_iter().collect()),
            guests: RefCell::default(),
            lines: RefCell::default(),
            door: Mutex::default(),
            fresh: RefCell::default(),
        };
        Self {
            run: Box::pin(Rc::new(runner).run(pieces)),
            home,
        }
    }

    /// Ключ повідомлень; `None` — зв'язку немає.
    pub(super) fn home(&self, home: Option<Home>) {
        self.home.send_if_modified(|old| {
            let same = match (&*old, &home) {
                (Some(old), Some(new)) => old.is(new),
                (None, None) => true,
                _ => false,
            };
            *old = home;
            !same
        });
    }

    pub(super) async fn turn(files: &mut Option<Self>) {
        match files {
            Some(files) => files.run.as_mut().await,
            None => std::future::pending().await,
        }
        *files = None;
    }
}

/// З'єднання з одним датацентром.
struct Line {
    link: Link,
    key: Temporary,
    used: Instant,
}

struct Runner {
    context: Context,
    home: watch::Receiver<Option<Home>>,
    /// Постійні ключі чужих датацентрів.
    foreign: RefCell<BTreeMap<i32, AuthKey>>,
    /// Їхні робочі ключі й різниця годинників: друге з'єднання бере той самий.
    guests: RefCell<BTreeMap<i32, (Temporary, i32)>>,
    /// Вільні з'єднання; беремо останнє, щоб зайві встигли зістаритись.
    lines: RefCell<BTreeMap<i32, Vec<Line>>>,
    /// Вхід у чужий датацентр переносить хтось один, решта бере готове.
    door: Mutex<()>,
    /// Свіжі посилання на документи панелі. Набір старіє весь одразу: без цього кожен його стікер
    /// питав би про нього знову.
    fresh: RefCell<BTreeMap<i64, Remote>>,
}

/// Скільки таких пам'ятати: кілька великих наборів.
const FRESH_MAX: usize = 1000;

/// Шматок у дорозі.
struct Trip {
    quick: bool,
    run: Pin<Box<dyn Future<Output = ()>>>,
}

/// Чому шматка немає.
enum Stop {
    Call(CallError),
    Trouble(FileTrouble),
}

impl From<CallError> for Stop {
    fn from(error: CallError) -> Self {
        Self::Call(error)
    }
}

/// Найдовше чекати один шматок не можна: `FILE_MIGRATE` і застарілі посилання — по разу.
const ROUNDS: u32 = 4;

impl Runner {
    async fn run(self: Rc<Self>, mut pieces: mpsc::UnboundedReceiver<Piece>) {
        let mut road = self.context.road.clone();
        road.now();
        let mut trips: Vec<Trip> = Vec::new();
        let mut queue = VecDeque::new();
        loop {
            let slow = trips.iter().filter(|trip| !trip.quick).count();
            let place = queue
                .iter()
                .position(|piece: &Piece| piece.is_quick() || slow < SLOW);
            if let Some(piece) = place.and_then(|place| queue.remove(place)) {
                let (quick, runner) = (piece.is_quick(), Rc::clone(&self));
                let run = Box::pin(async move { runner.carry(piece).await });
                trips.push(Trip { quick, run });
                continue;
            }
            tokio::select! {
                piece = pieces.recv() => match piece {
                    Some(piece) => queue.push_back(piece),
                    None => return,
                },
                place = arrival(&mut trips) => drop(trips.swap_remove(place)),
                // Людина вибрала іншу дорогу: стара не має лишатись навіть без діла.
                () = road.changed() => self.lines.borrow_mut().clear(),
                () = tokio::time::sleep(IDLE), if !self.lines.borrow().is_empty() => {}
            }
            self.lines.borrow_mut().retain(|_, lines| {
                lines.retain(|line| line.used.elapsed() < IDLE);
                !lines.is_empty()
            });
            // Ключі проходять через кадри чужих бібліотек (`AUDIT.md` S8).
            wipe_call_stack();
        }
    }

    /// Везе один шматок і каже, що вийшло.
    async fn carry(&self, piece: Piece) {
        let (job, done) = match piece {
            Piece::Get {
                job, spot, from, ..
            } => (job, self.get(*spot, from).await),
            Piece::Face { job, face } => (job, self.face(&face).await),
            Piece::Wall { job, file } => (job, self.wall(&file).await),
            Piece::Put {
                job,
                upload,
                part,
                bytes,
            } => {
                let done = self.put(upload, part, bytes).await;
                (job, done.map(|()| Passed::Taken))
            }
        };
        let passed = done.unwrap_or_else(|stop| match stop {
            Stop::Trouble(why) => Passed::Failed(why),
            Stop::Call(error) => refusal(&error),
        });
        self.context.tell(News::Passed(job, passed));
    }

    async fn put(&self, upload: Uploaded, part: i32, bytes: Vec<u8>) -> Result<(), Stop> {
        let home = self.home().await;
        let Uploaded {
            file, parts, big, ..
        } = upload;
        let taken = if big {
            let request = functions::upload::SaveBigFilePart {
                file_id: file,
                file_part: part,
                file_total_parts: parts,
                bytes,
            };
            self.call(&home, home.dc.id, &request).await?
        } else {
            let request = functions::upload::SaveFilePart {
                file_id: file,
                file_part: part,
                bytes,
            };
            self.call(&home, home.dc.id, &request).await?
        };
        if taken {
            Ok(())
        } else {
            Err(Stop::Trouble(FileTrouble::Failed))
        }
    }

    async fn get(&self, mut spot: Spot, from: u64) -> Result<Passed, Stop> {
        let home = self.home().await;
        let (mut fresh, mut seconds) = (None, 0);
        let cover = spot.remote.as_ref().is_some_and(Remote::is_cover);
        let doc = spot.remote.clone().filter(|_| spot.id == 0);
        if let Some(doc) = &doc
            && let Some(known) = self.known(doc)
        {
            spot.remote = Some(known);
        }
        for _ in 0..ROUNDS {
            let remote = match spot.remote.take() {
                Some(remote) => remote,
                None if let Some(doc) = &doc => {
                    self.ask_kin(&home, doc).await?;
                    self.known(doc).ok_or(Stop::Trouble(FileTrouble::Gone))?
                }
                None => {
                    let (remote, shown) = self.look_up(&home, &spot).await?;
                    seconds = shown;
                    let gone = Stop::Trouble(FileTrouble::Gone);
                    let remote = if cover {
                        remote.cover().ok_or(gone)?
                    } else {
                        remote
                    };
                    fresh = Some(remote.clone());
                    remote
                }
            };
            if let Some(location) = remote.web_location() {
                return self.web(&home, remote, location, from).await;
            }
            let request = functions::upload::GetFile {
                precise: false,
                cdn_supported: false,
                location: remote.location(),
                offset: i64::try_from(from).unwrap_or(i64::MAX),
                limit: i32::try_from(PART_MAX).unwrap_or(i32::MAX),
            };
            let error = match self.call(&home, remote.dc, &request).await {
                Ok(enums::upload::File::File(file)) => {
                    let fresh = fresh.map(Box::new);
                    let bytes = file.bytes;
                    return Ok(Passed::Got {
                        bytes,
                        fresh,
                        seconds,
                    });
                }
                // Ми сказали, що чужих серверів із копіями не вміємо.
                Ok(enums::upload::File::CdnRedirect(_)) => {
                    return Err(Stop::Trouble(FileTrouble::Failed));
                }
                Err(Stop::Call(CallError::Rpc(error))) => error,
                Err(stop) => return Err(stop),
            };
            if let Some(dc) = moved(&error) {
                let mut remote = remote;
                remote.dc = dc;
                fresh = Some(remote.clone());
                spot.remote = Some(remote);
            } else if remote.is_secret() || !error.name.starts_with("FILE_REFERENCE_") {
                // Номера повідомлення секретного чату сервер не знає: під ним лежало б чуже.
                return Err(CallError::Rpc(error).into());
            }
        }
        Err(Stop::Trouble(FileTrouble::Failed))
    }

    /// Шматок файла, який сервер дістає деінде сам. Скільки в ньому, каже лише відповідь.
    async fn web(
        &self,
        home: &Home,
        mut remote: Remote,
        location: enums::InputWebFileLocation,
        from: u64,
    ) -> Result<Passed, Stop> {
        let failed = || Stop::Trouble(FileTrouble::Failed);
        if home.dc.test && remote.dc == WEB_DC.0 {
            remote.dc = WEB_DC.1;
        }
        let request = functions::upload::GetWebFile {
            location,
            offset: i32::try_from(from).map_err(|_| failed())?,
            limit: i32::try_from(PART_MAX).unwrap_or(i32::MAX),
        };
        for _ in 0..ROUNDS {
            match self.call(home, remote.dc, &request).await {
                Ok(enums::upload::WebFile::File(file)) => {
                    let size = u64::try_from(file.size).ok();
                    remote.size = size
                        .filter(|size| (1..=WEB_MAX).contains(size))
                        .ok_or_else(failed)?;
                    return Ok(Passed::Got {
                        bytes: file.bytes,
                        fresh: Some(Box::new(remote)),
                        seconds: 0,
                    });
                }
                Err(Stop::Call(CallError::Rpc(error))) => match moved(&error) {
                    Some(there) => remote.dc = there,
                    None => return Err(CallError::Rpc(error).into()),
                },
                Err(stop) => return Err(stop),
            }
        }
        Err(failed())
    }

    async fn face(&self, face: &Face) -> Result<Passed, Stop> {
        let home = self.home().await;
        let gone = || Stop::Trouble(FileTrouble::Gone);
        let location = types::InputPeerPhotoFileLocation {
            big: false,
            peer: owner(face).ok_or_else(gone)?,
            photo_id: face.photo,
        };
        let limit = i32::try_from(PART_MAX).unwrap_or(i32::MAX);
        self.small(&home, location.into(), face.dc, limit).await
    }

    async fn wall(&self, file: &WallFile) -> Result<Passed, Stop> {
        let home = self.home().await;
        let location = types::InputDocumentFileLocation {
            id: file.file,
            access_hash: file.hash,
            file_reference: file.reference.clone(),
            thumb_size: file.thumb.clone(),
        };
        // Сервер бере лише такі межі, на які ділиться мегабайт.
        self.small(&home, location.into(), file.dc, 1024 * 1024)
            .await
    }

    /// Файл, що вміщується в одну відповідь.
    async fn small(
        &self,
        home: &Home,
        location: enums::InputFileLocation,
        mut dc: i32,
        limit: i32,
    ) -> Result<Passed, Stop> {
        let request = functions::upload::GetFile {
            precise: false,
            cdn_supported: false,
            location,
            offset: 0,
            limit,
        };
        for _ in 0..ROUNDS {
            match self.call(home, dc, &request).await {
                Ok(enums::upload::File::File(file)) => {
                    return Ok(Passed::Got {
                        bytes: file.bytes,
                        fresh: None,
                        seconds: 0,
                    });
                }
                Ok(enums::upload::File::CdnRedirect(_)) => break,
                Err(Stop::Call(CallError::Rpc(error))) => match moved(&error) {
                    Some(there) => dc = there,
                    None => return Err(CallError::Rpc(error).into()),
                },
                Err(stop) => return Err(stop),
            }
        }
        Err(Stop::Trouble(FileTrouble::Failed))
    }

    /// Документ панелі зі свіжим посиланням, якщо воно вже є.
    fn known(&self, doc: &Remote) -> Option<Remote> {
        let fresh = self.fresh.borrow();
        if doc.is_cover() {
            fresh.get(&!doc.file)?.cover()
        } else {
            fresh.get(&doc.file).cloned()
        }
    }

    /// Питає там, звідки документ: разом із ним свіжими стають і його сусіди.
    async fn ask_kin(&self, home: &Home, doc: &Remote) -> Result<(), Stop> {
        use functions::messages;
        let dc = home.dc.id;
        let id = if doc.is_cover() { !doc.file } else { doc.file };
        let kin = match doc.kit {
            Some(kit) if kit.emoji => {
                let document_id = vec![id];
                let request = messages::GetCustomEmojiDocuments { document_id };
                self.call(home, dc, &quietly(request)).await?
            }
            Some(kit) => {
                let (stickerset, hash) = (kit.input(), 0);
                let request = messages::GetStickerSet { stickerset, hash };
                match self.call(home, dc, &quietly(request)).await? {
                    enums::messages::StickerSet::Set(set) => set.documents,
                    enums::messages::StickerSet::NotModified => Vec::new(),
                }
            }
            None if doc.kind == MediaKind::Gif => {
                let request = messages::GetSavedGifs { hash: 0 };
                match self.call(home, dc, &quietly(request)).await? {
                    enums::messages::SavedGifs::Gifs(gifs) => gifs.gifs,
                    enums::messages::SavedGifs::NotModified => Vec::new(),
                }
            }
            None => {
                let request = messages::GetFavedStickers { hash: 0 };
                let mut all = match self.call(home, dc, &quietly(request)).await? {
                    enums::messages::FavedStickers::Stickers(faved) => faved.stickers,
                    enums::messages::FavedStickers::NotModified => Vec::new(),
                };
                if !all.iter().any(|document| document.id() == id) {
                    let request = messages::GetRecentStickers {
                        attached: false,
                        hash: 0,
                    };
                    let recent = self.call(home, dc, &quietly(request)).await?;
                    if let enums::messages::RecentStickers::Stickers(recent) = recent {
                        all.extend(recent.stickers);
                    }
                }
                all
            }
        };
        let mut fresh = self.fresh.borrow_mut();
        if fresh.len() > FRESH_MAX {
            fresh.clear();
        }
        let kin = kin.iter().filter_map(Remote::document);
        fresh.extend(kin.map(|remote| (remote.file, remote)));
        Ok(())
    }

    /// Питає саме повідомлення: у ньому свіже посилання на файл.
    async fn look_up(&self, home: &Home, spot: &Spot) -> Result<(Remote, u32), Stop> {
        let id = vec![types::InputMessageId { id: spot.id }.into()];
        let messages = match spot.channel {
            Some((channel_id, access_hash)) => {
                let channel = types::InputChannel {
                    channel_id,
                    access_hash,
                };
                let request = functions::channels::GetMessages {
                    channel: channel.into(),
                    id,
                };
                self.call(home, home.dc.id, &quietly(request)).await?
            }
            None => {
                let request = functions::messages::GetMessages { id };
                self.call(home, home.dc.id, &quietly(request)).await?
            }
        };
        let gone = Stop::Trouble(FileTrouble::Gone);
        let messages = match messages {
            enums::messages::Messages::Messages(m) => m.messages,
            enums::messages::Messages::Slice(m) => m.messages,
            enums::messages::Messages::ChannelMessages(m) => m.messages,
            enums::messages::Messages::NotModified(_) => return Err(gone),
        };
        let media = messages.into_iter().find_map(|message| match message {
            enums::Message::Message(m) if m.id == spot.id => m.media,
            _ => None,
        });
        let media = media.ok_or(gone)?;
        let seconds = match &media {
            enums::MessageMedia::Photo(p) => p.ttl_seconds.map(seconds),
            enums::MessageMedia::Document(d) => d.ttl_seconds.map(seconds),
            _ => None,
        };
        let remote = Remote::of(&media).ok_or(Stop::Trouble(FileTrouble::Gone))?;
        Ok((remote, seconds.unwrap_or(0)))
    }

    /// Чекає, доки повідомлення буде чим передавати.
    async fn home(&self) -> Home {
        let mut watched = self.home.clone();
        loop {
            if let Some(home) = watched.borrow_and_update().clone() {
                return home;
            }
            if watched.changed().await.is_err() {
                std::future::pending::<()>().await;
            }
        }
    }

    /// Запит до датацентру `dc`. З'єднання, що зламалось, наступний запит відкриє знову.
    async fn call<R: RemoteCall>(
        &self,
        home: &Home,
        dc: i32,
        request: &R,
    ) -> Result<R::Return, Stop> {
        let mut line = match self.spare(home, dc) {
            Some(line) => line,
            None => self.open(home, dc).await?,
        };
        // Оновлення йдуть з'єднанням повідомлень, а не цим: файлові запити сервер і так рахує
        // такими, решту загортаємо.
        let answer = line.link.call(request).await;
        line.link.take_updates();
        line.used = Instant::now();
        match answer {
            Ok(answer) => {
                self.give_back(dc, line);
                Ok(answer)
            }
            Err(CallError::Rpc(error)) => {
                let error = CallError::Rpc(error);
                if dc != home.dc.id && error.is_logged_out() {
                    // Вхід у чужому датацентрі скінчився: домашній дасть новий.
                    self.forget(dc, &line.key);
                    return Err(CallError::Lost.into());
                }
                self.give_back(dc, line);
                Err(error.into())
            }
            Err(error) => Err(error.into()),
        }
    }

    /// Вільне з'єднання, яке ще годиться.
    fn spare(&self, home: &Home, dc: i32) -> Option<Line> {
        let mut lines = self.lines.borrow_mut();
        let lines = lines.get_mut(&dc)?;
        // Домашній ключ міг змінитись: старий скоро забуде сервер.
        lines.retain(|line| dc != home.dc.id || same(line, home));
        lines.pop()
    }

    fn give_back(&self, dc: i32, line: Line) {
        self.lines.borrow_mut().entry(dc).or_default().push(line);
    }

    /// Вхід у чужому датацентрі з ключем `key` вже не діє. Сусід міг дізнатись про це раніше й
    /// перенести новий: того не чіпаємо.
    fn forget(&self, dc: i32, key: &Temporary) {
        let mut guests = self.guests.borrow_mut();
        if guests.get(&dc).is_some_and(|(now, _)| now.key == key.key) {
            guests.remove(&dc);
            self.foreign.borrow_mut().remove(&dc);
            self.lines.borrow_mut().remove(&dc);
        }
    }

    async fn open(&self, home: &Home, dc: i32) -> Result<Line, Stop> {
        if dc == home.dc.id {
            return Ok(self.join(home.dc, &home.key, home.offset).await?);
        }
        let place = Dc::known(dc, home.dc.test).ok_or(Stop::Trouble(FileTrouble::Failed))?;
        // Одночасно з рештою просити новий вхід не можна: сервер лічив би кожен.
        let door = self.door.lock().await;
        let guest = self.guests.borrow().get(&dc).cloned();
        if let Some((key, offset)) = guest.filter(|(key, offset)| key.ends > server_now(*offset)) {
            drop(door);
            let joined = self.join(place, &key, offset).await;
            if joined.as_ref().is_err_and(unwelcome) {
                // Робочий ключ сервер забув, а постійний, може, й ні: наступна спроба скаже.
                let mut guests = self.guests.borrow_mut();
                if guests.get(&dc).is_some_and(|(now, _)| now.key == key.key) {
                    guests.remove(&dc);
                }
                return Err(CallError::Lost.into());
            }
            return Ok(joined?);
        }
        let line = self.enter(home, place).await?;
        let guest = (line.key.clone(), line.link.offset());
        self.guests.borrow_mut().insert(dc, guest);
        Ok(line)
    }

    /// Перше з'єднання з чужим датацентром.
    async fn enter(&self, home: &Home, place: Dc) -> Result<Line, Stop> {
        let dc = place.id;
        let permanent = self.foreign.borrow().get(&dc).cloned();
        if let Some(permanent) = permanent {
            let hello = quietly(functions::help::GetNearestDc {});
            match self.greet(place, &permanent, hello).await {
                Ok(line) => return Ok(line),
                // Забув сервер ключ чи вхід на ньому — той самий ключ дістав би ту саму відмову
                // щоразу, і після перезапуску теж (`AUDIT.md` C12). Домашній дасть новий вхід.
                Err(error) if unwelcome(&error) => drop(self.foreign.borrow_mut().remove(&dc)),
                Err(error) => return Err(error.into()),
            }
        }
        let export = quietly(functions::auth::ExportAuthorization { dc_id: dc });
        let exported = Box::pin(self.call(home, home.dc.id, &export)).await?;
        let enums::auth::ExportedAuthorization::Authorization(exported) = exported;
        let permanent = permanent_key(place, &self.context).await?;
        let import = quietly(functions::auth::ImportAuthorization {
            id: exported.id,
            bytes: exported.bytes,
        });
        let line = self.greet(place, &permanent, import).await?;
        self.foreign.borrow_mut().insert(dc, permanent.clone());
        self.context.tell(News::Line(dc, permanent));
        Ok(line)
    }

    /// Ще одне з'єднання з ключем, який сервер уже знає.
    async fn join(&self, place: Dc, key: &Temporary, offset: i32) -> Result<Line, CallError> {
        let api = self.context.api.ok_or(CallError::Lost)?;
        let mut link = Link::with_key(place, &key.key, key.salt, offset, &self.context).await?;
        let hello = quietly(functions::help::GetNearestDc {});
        link.greet(api, hello).await?;
        Ok(Line::new(link, key.clone()))
    }

    /// З'єднання з чужим датацентром: `permanent` — його ключ, `hello` — перший запит.
    async fn greet<R: RemoteCall>(
        &self,
        place: Dc,
        permanent: &AuthKey,
        hello: R,
    ) -> Result<Line, CallError> {
        let api = self.context.api.ok_or(CallError::Lost)?;
        let (mut link, key) = Link::with_new_key(place, permanent, &self.context).await?;
        link.greet(api, hello).await?;
        Ok(Line::new(link, key))
    }
}

impl Piece {
    const fn is_quick(&self) -> bool {
        matches!(
            self,
            Self::Get { quick: true, .. } | Self::Face { .. } | Self::Wall { .. }
        )
    }
}

/// Чекає, доки хтось доїде, і каже, котрий. Їдуть усі водночас.
async fn arrival(trips: &mut [Trip]) -> usize {
    std::future::poll_fn(|cx| {
        let mut trips = trips.iter_mut();
        trips
            .position(|trip| trip.run.as_mut().poll(cx).is_ready())
            .map_or(Poll::Pending, Poll::Ready)
    })
    .await
}

impl Line {
    fn new(link: Link, key: Temporary) -> Self {
        let used = Instant::now();
        Self { link, key, used }
    }
}

fn same(line: &Line, home: &Home) -> bool {
    line.key.key.key_id() == home.key.key.key_id() && line.key.ends > server_now(line.link.offset())
}

fn quietly<R>(query: R) -> functions::InvokeWithoutUpdates<R> {
    functions::InvokeWithoutUpdates { query }
}

/// Чи відмовив чужий датацентр саме нашому ключу, а не попросив зачекати.
fn unwelcome(error: &CallError) -> bool {
    match error {
        CallError::NoKey => true,
        CallError::Rpc(e) => (400..500).contains(&e.code) && error.flood().is_none(),
        CallError::Unreachable | CallError::Lost => false,
    }
}

/// Чиє це фото, словами сервера.
fn owner(face: &Face) -> Option<enums::InputPeer> {
    let id = PeerId::from_bot_api_dialog_id(face.peer)?;
    let (bare, access_hash) = (id.bare_id()?, face.hash);
    Some(match id.kind() {
        PeerKind::Chat => types::InputPeerChat { chat_id: bare }.into(),
        PeerKind::Channel => types::InputPeerChannel {
            channel_id: bare,
            access_hash,
        }
        .into(),
        _ => types::InputPeerUser {
            user_id: bare,
            access_hash,
        }
        .into(),
    })
}

/// `FILE_MIGRATE_X`: файл в іншому датацентрі.
fn moved(error: &RpcError) -> Option<i32> {
    let dc = error.value.filter(|_| error.name == "FILE_MIGRATE")?;
    i32::try_from(dc).ok()
}

/// Одноразове на стільки секунд; найбільше число — «доки не закриють».
fn seconds(ttl: i32) -> u32 {
    let ttl = u32::try_from(ttl).ok();
    ttl.filter(|ttl| (1..0x7fff_ffff).contains(ttl))
        .unwrap_or(u32::MAX)
}

fn refusal(error: &CallError) -> Passed {
    if let Some(wait) = error.flood() {
        return Passed::Later(wait);
    }
    match error {
        // Свої внутрішні тайм-аути сервер каже від'ємним кодом.
        CallError::Rpc(e) if (400..500).contains(&e.code) && !error.is_logged_out() => {
            Passed::Failed(match e.name.as_str() {
                "FILE_ID_INVALID" | "LOCATION_INVALID" | "CHANNEL_PRIVATE" => FileTrouble::Gone,
                _ => FileTrouble::Failed,
            })
        }
        // Скільки чекати, сервер не сказав.
        _ => Passed::Later(Duration::ZERO),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn error(code: i32, name: &str, value: Option<u32>) -> RpcError {
        RpcError {
            code,
            name: name.into(),
            value,
            caused_by: None,
        }
    }

    #[test]
    fn the_server_says_when_and_where_to_ask() {
        assert_eq!(moved(&error(303, "FILE_MIGRATE", Some(2))), Some(2));
        assert_eq!(moved(&error(303, "USER_MIGRATE", Some(2))), None);
        let said = |code, name, value| refusal(&CallError::Rpc(error(code, name, value)));
        let premium = said(420, "FLOOD_PREMIUM_WAIT", Some(7));
        assert!(matches!(premium, Passed::Later(pause) if pause == Duration::from_secs(7)));
        assert!(matches!(said(-503, "Timeout", None), Passed::Later(_)));
        assert!(matches!(
            said(400, "LOCATION_INVALID", None),
            Passed::Failed(FileTrouble::Gone)
        ));
        // Обірване з'єднання — не прохання сервера: решти картинок воно не спиняє.
        assert!(matches!(refusal(&CallError::Lost), Passed::Later(pause) if pause.is_zero()));
        // Вхід закінчився: про це дізнається з'єднання повідомлень, а файл зачекає.
        assert!(matches!(
            said(401, "AUTH_KEY_UNREGISTERED", None),
            Passed::Later(_)
        ));
    }

    #[test]
    fn a_refused_key_is_told_apart_from_a_wait() {
        let said = |code, name, value| unwelcome(&CallError::Rpc(error(code, name, value)));
        assert!(said(401, "AUTH_KEY_UNREGISTERED", None));
        assert!(said(400, "ENCRYPTED_MESSAGE_INVALID", None));
        assert!(unwelcome(&CallError::NoKey));
        assert!(!said(420, "FLOOD_WAIT", Some(7)));
        assert!(!said(-503, "Timeout", None));
        assert!(!unwelcome(&CallError::Lost));
    }

    #[test]
    fn one_time_photos_are_timed() {
        assert_eq!(seconds(30), 30);
        for ttl in [i32::MAX, 0, -1] {
            assert_eq!(seconds(ttl), u32::MAX);
        }
    }
}
