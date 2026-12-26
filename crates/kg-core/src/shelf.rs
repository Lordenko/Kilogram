//! Файли в сховищі: робота потоку сховища для [`Files`](crate::files::Files). Кожне доручення —
//! один шматок: між ними потік бере й решту, зокрема закриття бази.

use std::collections::BTreeMap;

use kg_crypto::{Entropy, OsEntropy, padme};
use kg_ipc::{CacheKind, ChatKind, FileTrouble, LIBRARY, MediaKind};
use kg_secmem::Arena;
use kg_store::chats::{Attached, Header, Kept, Load, Stored, message_flags, peer_flags};
use kg_store::{ContainerError, FileDevice, Lock, MediaUpload, StoreError};
use kg_vault::{Accounts, VaultError};

use crate::chats::queued_kind;
use crate::files::{Crowd, Found, Shelf, Shelved, Show, Stash};
use crate::net::{Remote, Spot, bare};
use crate::seat::Seat;
use crate::secret::is_secret;

const SQLITE_FULL: i32 = 13;

/// Чия робота і її номер: рахує їх кожен акаунт сам.
pub(crate) type Job = (Seat, u32);

/// Недописані файли.
pub(crate) struct Shelves {
    arena: Arena,
    uploads: BTreeMap<Job, (MediaUpload, Option<Lock>)>,
    /// Файли, яким іще звільняють місце.
    waiting: BTreeMap<Job, Waiting>,
    /// Останньому файлу місця не знайшлось, хоч забувати вже нема чого.
    full: bool,
}

/// Чому саме бракує місця.
enum Waiting {
    /// Файл у контейнері: його довжина й замок.
    Media(u64, Option<Lock>),
    /// Дрібний у базі: чий і саме доручення.
    Small(u32, Shelf, i32),
}

impl Shelves {
    /// `arena` — потоку сховища: у ній ключі файлів, поки їх пишуть і читають.
    pub(crate) const fn new(arena: Arena) -> Self {
        Self {
            arena,
            uploads: BTreeMap::new(),
            waiting: BTreeMap::new(),
            full: false,
        }
    }

    /// Чи не лишаються забрані файли через брак місця.
    pub(crate) const fn is_full(&self) -> bool {
        self.full
    }

    /// Людина очистила у сховищі файли видів `kinds`: чи вистачить тепер місця, скаже наступний
    /// файл. Дрібне, що на нього чекало, лягло б уже після цього, тож лишається ні з чим (`AUDIT.md`
    /// S264); повертає, хто це. Якого виду дрібний файл повідомлення, тут не видно: досить будь-якого.
    pub(crate) fn emptied(&mut self, kinds: &[CacheKind]) -> Vec<Job> {
        self.full = false;
        let faces = kinds.contains(&CacheKind::Faces);
        let files = kinds.iter().any(|kind| *kind != CacheKind::Faces);
        let small = |_: &Job, waiting: &mut Waiting| match waiting {
            Waiting::Small(_, Shelf::KeepFace { .. }, _) => faces,
            Waiting::Small(..) => files,
            Waiting::Media(..) => false,
        };
        let late = self.waiting.extract_if(.., small);
        late.map(|(job, _)| job).collect()
    }

    /// Профіль закривають. Місце недописаного поверне наступне відкриття.
    pub(crate) fn forget(&mut self) {
        self.uploads.clear();
        self.waiting.clear();
        self.full = false;
    }

    /// Акаунта на цьому місці більше немає: те, що він саме забирав чи копіював, зникає одразу
    /// (`AUDIT.md` S72).
    pub(crate) fn abandon(&mut self, profile: &mut Accounts<'_, FileDevice>, seat: Seat) {
        self.waiting.retain(|(own, _), _| *own != seat);
        let gone = self.uploads.extract_if(.., |(own, _), _| *own == seat);
        for (_, (upload, _)) in gone {
            if let Ok((db, _)) = profile.parts() {
                db.abandon_media(upload);
            }
        }
    }

    /// Хто чекає на місце: для нього потрібен [`make_room`](Self::make_room).
    pub(crate) fn awaits_room(&self) -> Option<Job> {
        self.waiting.keys().next().copied()
    }

    /// Ще один крок до місця для `job`; відповідь — коли воно є чи вже не буде.
    pub(crate) fn make_room(
        &mut self,
        profile: &mut Accounts<'_, FileDevice>,
        job: Job,
    ) -> Option<Shelved> {
        let done = match self.waiting.remove(&job)? {
            Waiting::Media(len, lock) => self.start(profile, job, len, lock),
            Waiting::Small(space, shelf, now) => self.small(profile, space, job, shelf, now),
        };
        done.unwrap_or_else(|Fault(why)| Some(Shelved::Failed(why)))
    }

    /// `None` — відповіді на це немає.
    pub(crate) fn perform(
        &mut self,
        profile: &mut Accounts<'_, FileDevice>,
        space: u32,
        job: Job,
        shelf: Shelf,
        now: i32,
    ) -> Option<Shelved> {
        let done = match shelf {
            Shelf::Find { chat, id, show } => find(profile, space, (chat, id), show, now),
            Shelf::Face { chat } => profile.parts().map_err(Fault::from).and_then(|(db, _)| {
                let face = db.face(space, chat, now)?;
                Ok(Shelved::Face(face.map(Box::new)))
            }),
            Shelf::Create { len, chat, lock } => {
                match self.create(profile, space, job, len, (chat, lock)) {
                    Ok(done) => Ok(done?),
                    Err(e) => Err(e),
                }
            }
            Shelf::Put(bytes) => self.put(profile, job, &bytes),
            Shelf::Keep { file, size } => self.finish(profile, job).and_then(|stash| {
                let (db, _) = profile.parts()?;
                let stored = Stored {
                    media: stash.media,
                    size: open_size(size, stash.lock),
                };
                if db.keep_file(space, file, stored, now)? {
                    Ok(Shelved::Kept(Box::new(stash)))
                } else {
                    Err(Fault(FileTrouble::Gone))
                }
            }),
            Shelf::KeepSmall { .. } | Shelf::KeepFace { .. } => {
                match self.small(profile, space, job, shelf, now) {
                    Ok(done) => Ok(done?),
                    Err(e) => Err(e),
                }
            }
            // Повідомленнями й шпалерами відає `Book`: сюди вони не доходять.
            Shelf::Send(..)
            | Shelf::SendOnce(..)
            | Shelf::Opened { .. }
            | Shelf::Loaded { .. }
            | Shelf::Wall(_) => Err(Fault(FileTrouble::Failed)),
            Shelf::Read { stash, from, len } => self.read(profile, stash, from, len),
            Shelf::Drop => {
                // На `Create` ще чекають: без відповіді робота лишилась би боргом назавжди.
                if self.waiting.remove(&job).is_some() {
                    return Some(Shelved::Failed(FileTrouble::Cancelled));
                }
                if let Some((upload, _)) = self.uploads.remove(&job)
                    && let Ok((db, _)) = profile.parts()
                {
                    db.abandon_media(upload);
                }
                return None;
            }
        };
        Some(done.unwrap_or_else(|Fault(why)| Shelved::Failed(why)))
    }

    fn create(
        &mut self,
        profile: &mut Accounts<'_, FileDevice>,
        space: u32,
        job: Job,
        len: u64,
        (chat, mut lock): (Option<i64>, Option<Lock>),
    ) -> Result<Option<Shelved>, Fault> {
        if let Some(chat) = chat {
            // Краще сказати до того, як копіювати гігабайт.
            let header = profile.chats(space).header(chat)?;
            let header = header.ok_or(Fault(FileTrouble::Gone))?;
            if header.flags & peer_flags::WRITE == 0 {
                return Err(Fault(FileTrouble::Forbidden));
            }
            if is_secret(chat) {
                let mut new = Lock::default();
                OsEntropy.fill(&mut new).map_err(StoreError::from)?;
                lock = Some(new);
            }
        }
        self.start(profile, job, len, lock)
    }

    /// `None` — місце ще звільняють.
    fn start(
        &mut self,
        profile: &mut Accounts<'_, FileDevice>,
        job: Job,
        len: u64,
        lock: Option<Lock>,
    ) -> Result<Option<Shelved>, Fault> {
        let (db, keys) = profile.parts()?;
        let started = db.create_file(len, lock.as_ref(), &keys, &mut OsEntropy, &self.arena);
        let started = started.map_err(Fault::from);
        self.full = matches!(started, Err(Fault(FileTrouble::NoSpace)));
        match started? {
            Some(upload) => self.uploads.insert(job, (upload, lock)),
            None => {
                self.waiting.insert(job, Waiting::Media(len, lock));
                return Ok(None);
            }
        };
        Ok(Some(Shelved::Ready))
    }

    /// Дрібне — у базу. Воно й так відкрите: замка воно не мало б, тож із секретного чату сюди не йде.
    /// `None` — місце ще звільняють.
    fn small(
        &mut self,
        profile: &mut Accounts<'_, FileDevice>,
        space: u32,
        job: Job,
        shelf: Shelf,
        now: i32,
    ) -> Result<Option<Shelved>, Fault> {
        let (db, _) = profile.parts()?;
        let kept = match &shelf {
            Shelf::KeepSmall { file, bytes } => db.keep_small(space, *file, bytes, now),
            Shelf::KeepFace { peer, photo, bytes } => {
                db.keep_face(space, (*peer, *photo), bytes, now)
            }
            _ => return Err(Fault(FileTrouble::Failed)),
        };
        match kept.map_err(Fault::from) {
            Err(Fault(FileTrouble::NoSpace)) => {
                self.full = !db.free_step()?;
                if self.full {
                    return Err(Fault(FileTrouble::NoSpace));
                }
                self.waiting.insert(job, Waiting::Small(space, shelf, now));
                Ok(None)
            }
            kept => {
                let kept = kept?;
                self.full = false;
                // Поки воно їхало, повідомлення чи фото вже не стало.
                let gone = Fault(FileTrouble::Gone);
                kept.then_some(Some(Shelved::Saved)).ok_or(gone)
            }
        }
    }

    fn put(
        &mut self,
        profile: &mut Accounts<'_, FileDevice>,
        job: Job,
        bytes: &[u8],
    ) -> Result<Shelved, Fault> {
        let upload = self.uploads.get_mut(&job);
        let (upload, _) = upload.ok_or(Fault(FileTrouble::Failed))?;
        let (db, _) = profile.parts()?;
        upload.write(db, bytes)?;
        Ok(Shelved::Ready)
    }

    /// Закінчує файл роботи `job`: медіа готове, але на нього ще ніхто не посилається.
    pub(crate) fn finish(
        &mut self,
        profile: &mut Accounts<'_, FileDevice>,
        job: Job,
    ) -> Result<Stash, Fault> {
        let upload = self.uploads.remove(&job);
        let (upload, lock) = upload.ok_or(Fault(FileTrouble::Failed))?;
        let (db, _) = profile.parts()?;
        let media = upload.finish(db)?;
        Ok(Stash { media, lock })
    }

    fn read(
        &self,
        profile: &mut Accounts<'_, FileDevice>,
        Stash { media, lock }: Stash,
        from: u64,
        len: usize,
    ) -> Result<Shelved, Fault> {
        let (db, keys) = profile.parts()?;
        let bytes = db.read_media(media, lock.as_ref(), &keys, &self.arena, from, len)?;
        Ok(Shelved::Read(bytes))
    }
}

/// Довжина для відкритої колонки. Точна довжина файла секретного чату впізнала б його серед
/// відомих, тож вона округлена так само, як і саме медіа.
pub(crate) fn open_size(size: u64, lock: Option<Lock>) -> u64 {
    lock.and_then(|_| padme(size)).unwrap_or(size)
}

fn find(
    profile: &mut Accounts<'_, FileDevice>,
    space: u32,
    (chat, id): (i64, i64),
    show: Option<Show>,
    now: i32,
) -> Result<Shelved, Fault> {
    let gone = Fault(FileTrouble::Gone);
    if chat == LIBRARY {
        return find_doc(profile, space, id, (show, true), now);
    }
    let chats = profile.chats(space);
    let (Some(header), Some(shown)) = (chats.header(chat)?, chats.message(chat, id)?) else {
        return Err(gone);
    };
    let openable = shown.flags & message_flags::OPENABLE != 0;
    let protected =
        shown.flags & message_flags::PROTECTED != 0 || header.flags & peer_flags::PROTECTED != 0;
    let mut found = Found {
        name: String::new(),
        size: 0,
        kind: MediaKind::File,
        sides: (0, 0),
        length: 0,
        seconds: 0,
        openable,
        protected,
        stored: None,
        bytes: Vec::new(),
        spot: None,
        keys: None,
        crowd: Some(crowd(&header)),
    };
    let spot = |remote, channel| -> Option<Spot> {
        let id = i32::try_from(id).ok()?;
        Some(Spot {
            id,
            channel,
            remote,
        })
    };
    match shown.file {
        // Де лежить одноразове, у базі не пишеться: скаже саме повідомлення. А повідомлень секретного
        // чату сервер не має.
        _ if openable && !is_secret(chat) => found.spot = spot(None, None),
        None => return Err(gone),
        // Стікер із панелі ще в черзі, а файл його — вже на сервері.
        Some(Attached::Queued(Load { doc: Some(doc), .. })) => {
            return find_doc(profile, space, doc.id, (show, false), now);
        }
        Some(Attached::Queued(load)) if show.is_some() && !load.cover.is_empty() => {
            (found.kind, found.sides) = (MediaKind::Picture, load.sides);
            (found.size, found.bytes) = (load.cover.len() as u64, load.cover);
        }
        Some(Attached::Queued(load)) => {
            (found.kind, found.sides) = (queued_kind(load.content), load.sides);
            (found.name, found.size, found.length) = (load.name, load.size, load.length);
            found.stored = load.media.map(Stash::from);
        }
        Some(Attached::There { file, .. }) => {
            let channel = match bare(chat).filter(|_| !is_secret(chat)) {
                Some(id) => Some((id, chats.hash(chat)?.ok_or(gone)?)),
                None => None,
            };
            let mut remote = Remote::decode(file.id, &file.place).ok_or(gone)?;
            if show.is_some() && remote.kind.is_film() {
                remote = remote.cover().ok_or(gone)?;
            }
            let there = remote.is_there();
            if openable {
                found.seconds = chats.timer(chat, id)?;
            }
            let (db, _) = profile.parts()?;
            // Рухомий стікер у чаті — завжди він сам, а не його мініатюра.
            let small = remote.cover().filter(|_| {
                let still = matches!(remote.kind, MediaKind::Picture);
                show == Some(Show::Small) && still
            });
            let mut kept = match &small {
                Some(small) => db.stored_file(space, small.file, now)?,
                None => None,
            };
            if kept.is_none() {
                // Меншого немає, а найбільше вже тут (своє надіслане) — досить його.
                kept = db.stored_file(space, remote.file, now)?;
            }
            if kept.is_none()
                && let Some(small) = small
            {
                remote = small;
            }
            let stored = match kept {
                Some(Kept::Media(stored)) => Some(stored),
                // Відео читають із будь-якого місця, а це вміє лише контейнер.
                Some(Kept::Small(bytes)) if show.is_some() || !remote.kind.is_film() => {
                    found.bytes = bytes;
                    None
                }
                _ => None,
            };
            found.keys = remote.keys.take();
            (found.kind, found.sides, found.length) = (remote.kind, remote.sides, remote.seconds);
            // Надіслане нами сервер стискає по-своєму: довжина тут — того, що в нас. У файла
            // секретного чату вона тут округлена, а справжню каже повідомлення.
            let ours = stored.filter(|_| found.keys.is_none());
            found.size = match (ours, found.bytes.len()) {
                (Some(stored), _) => stored.size,
                (None, 0) => remote.size,
                (None, len) => len as u64,
            };
            let lock = found.keys.as_ref().map(|keys| keys.lock);
            found.stored = stored.map(|Stored { media, .. }| Stash { media, lock });
            found.name.clone_from(&remote.name);
            found.spot = spot(Some(remote), channel).filter(|_| there);
        }
    }
    if found.name.is_empty() {
        // Без номера повідомлення: ім'я йде з файлом туди, куди людина його збереже.
        found.name = file_name(found.kind).into();
    }
    Ok(Shelved::Found(Box::new(found)))
}

fn crowd(header: &Header) -> Crowd {
    match ChatKind::from_code(header.kind) {
        Some(ChatKind::Group) => Crowd::Groups,
        Some(ChatKind::Channel) => Crowd::Channels,
        _ => Crowd::People,
    }
}

/// Чим показати документ: ним самим чи його мініатюрою.
fn faced(remote: Remote, show: Option<Show>, still: bool) -> Remote {
    if still && show == Some(Show::Small) || show.is_some() && remote.kind.is_film() {
        remote.cover().unwrap_or(remote)
    } else {
        remote
    }
}

/// Документ із набору, збережених GIF чи пошуку: жодному повідомленню він не належить. Дрібною
/// картинкою від рухомого для панелі (`still`) — його мініатюра: там їх сотня, і грати всім разом
/// нічим. Повідомленню, яке ще в черзі, — сам стікер, як і надісланому.
fn find_doc(
    profile: &mut Accounts<'_, FileDevice>,
    space: u32,
    id: i64,
    (show, still): (Option<Show>, bool),
    now: i32,
) -> Result<Shelved, Fault> {
    let gone = || Fault(FileTrouble::Gone);
    let doc = profile.chats(space).docs(&[id])?.pop().ok_or_else(gone)?;
    let remote = Remote::decode(doc.id, &doc.place).ok_or_else(gone)?;
    let remote = faced(remote, show, still);
    let (db, _) = profile.parts()?;
    let (mut stored, mut bytes) = (None, Vec::new());
    match db.stored_file(space, remote.file, now)? {
        Some(Kept::Media(there)) => stored = Some(there),
        Some(Kept::Small(small)) if show.is_some() || !remote.kind.is_film() => bytes = small,
        _ => {}
    }
    let size = match (&stored, bytes.len()) {
        (Some(there), _) => there.size,
        (None, 0) => remote.size,
        (None, len) => len as u64,
    };
    Ok(Shelved::Found(Box::new(Found {
        name: file_name(remote.kind).into(),
        size,
        kind: remote.kind,
        sides: remote.sides,
        length: remote.seconds,
        seconds: 0,
        openable: false,
        protected: false,
        stored: stored.map(|Stored { media, .. }| Stash { media, lock: None }),
        bytes,
        spot: Some(Spot {
            id: 0,
            channel: None,
            remote: Some(remote),
        }),
        keys: None,
        crowd: None,
    })))
}

/// Ім'я, з яким файл збережуть, коли свого в нього немає.
const fn file_name(kind: MediaKind) -> &'static str {
    match kind {
        MediaKind::File => "",
        MediaKind::Picture => "photo.jpg",
        MediaKind::Sticker => "sticker.webp",
        MediaKind::Vector => "sticker.tgs",
        MediaKind::Clip => "sticker.webm",
        MediaKind::Voice => "voice.ogg",
        MediaKind::Music => "music.mp3",
        MediaKind::Video | MediaKind::Round | MediaKind::Gif => "video.mp4",
    }
}

/// Чому не вийшло.
#[derive(Clone, Copy)]
pub(crate) struct Fault(pub(crate) FileTrouble);

impl From<StoreError> for Fault {
    fn from(e: StoreError) -> Self {
        Self(match e {
            StoreError::Container(ContainerError::NoSpace | ContainerError::ExtentLimit) => {
                FileTrouble::NoSpace
            }
            // Те саме словами SQLite.
            StoreError::Sqlite { extended } if extended & 0xff == SQLITE_FULL => {
                FileTrouble::NoSpace
            }
            StoreError::NoMedia => FileTrouble::Gone,
            _ => FileTrouble::Failed,
        })
    }
}

impl From<VaultError> for Fault {
    fn from(_: VaultError) -> Self {
        Self(FileTrouble::Failed)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// Стікер із панелі, поки він у черзі, — той самий стікер, що й надісланий: міст чекає на його
    /// байти, а не на нерухому мініатюру.
    #[test]
    fn a_queued_sticker_is_shown_whole_and_one_of_the_panel_is_still() {
        let kind = |kind, show, still| {
            let remote = Remote::film(5, 1000, kind);
            faced(remote, show, still).kind
        };
        let small = Some(Show::Small);
        for moving in [MediaKind::Vector, MediaKind::Clip] {
            assert_eq!(kind(moving, small, false), moving);
            assert_eq!(kind(moving, small, true), MediaKind::Sticker);
            assert_eq!(kind(moving, None, true), moving);
        }
        // Відео грає програвач, а картинкою від нього — завжди обкладинка.
        assert_eq!(kind(MediaKind::Gif, small, false), MediaKind::Picture);
        assert_eq!(kind(MediaKind::Gif, None, false), MediaKind::Gif);
    }

    /// Дрібне чекало на місце, а людина тим часом очистила сховище (`AUDIT.md` S264).
    #[test]
    fn what_waited_for_room_is_not_kept_after_clearing() {
        let mut shelves = Shelves::new(Arena::new(64 * 1024).unwrap());
        let (small, big) = ((Seat::NOBODY, 1), (Seat::NOBODY, 2));
        let bytes = vec![7; 100];
        let shelf = Shelf::KeepFace {
            peer: 5,
            photo: 7,
            bytes,
        };
        shelves.waiting.insert(small, Waiting::Small(0, shelf, 1));
        shelves.waiting.insert(big, Waiting::Media(9000, None));
        shelves.full = true;
        assert!(shelves.emptied(&[CacheKind::Films]).is_empty());
        assert_eq!(shelves.emptied(&[CacheKind::Faces]), [small]);
        assert_eq!(
            (shelves.awaits_room(), shelves.is_full()),
            (Some(big), false)
        );
    }
}
