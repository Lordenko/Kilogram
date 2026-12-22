//! Файли в сховищі: робота потоку сховища для [`Files`](crate::files::Files). Кожне доручення —
//! один шматок: між ними потік бере й решту, зокрема закриття бази.

use std::collections::BTreeMap;

use kg_crypto::OsEntropy;
use kg_ipc::{Content, FileTrouble};
use kg_secmem::Arena;
use kg_store::chats::{Attached, Stored, message_flags, peer_flags};
use kg_store::{ContainerError, FileDevice, MediaId, MediaUpload, StoreError};
use kg_vault::{Unlocked, VaultError};

use crate::files::{Found, Shelf, Shelved};
use crate::net::{Remote, Spot, bare};

/// Недописані файли, за номером роботи.
pub(crate) struct Shelves {
    arena: Arena,
    uploads: BTreeMap<u32, MediaUpload>,
}

impl Shelves {
    /// `arena` — потоку сховища: у ній ключі файлів, поки їх пишуть і читають.
    pub(crate) const fn new(arena: Arena) -> Self {
        Self {
            arena,
            uploads: BTreeMap::new(),
        }
    }

    /// Профіль закривають. Місце недописаного поверне наступне відкриття.
    pub(crate) fn forget(&mut self) {
        self.uploads.clear();
    }

    /// `None` — відповіді на це немає.
    pub(crate) fn perform(
        &mut self,
        profile: &mut Unlocked<FileDevice>,
        space: u32,
        job: u32,
        shelf: Shelf,
        now: i32,
    ) -> Option<Shelved> {
        let done = match shelf {
            Shelf::Find { chat, id } => find(profile, space, chat, id, now),
            Shelf::Create { len, chat } => self.create(profile, space, job, len, chat),
            Shelf::Put(bytes) => self.put(profile, job, &bytes),
            Shelf::Keep { file, size } => self.finish(profile, job).and_then(|media| {
                let (db, _) = profile.parts()?;
                db.keep_file(space, file, Stored { media, size }, now)?;
                Ok(Shelved::Kept(media))
            }),
            // Повідомлення ставить у чергу `Book`: сюди воно не доходить.
            Shelf::Send(_) => Err(Fault(FileTrouble::Failed)),
            Shelf::Read { media, from, len } => self.read(profile, media, from, len),
            Shelf::Drop => {
                if let Some(upload) = self.uploads.remove(&job)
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
        profile: &mut Unlocked<FileDevice>,
        space: u32,
        job: u32,
        len: u64,
        chat: Option<i64>,
    ) -> Result<Shelved, Fault> {
        if let Some(chat) = chat {
            // Краще сказати до того, як копіювати гігабайт.
            let header = profile.chats(space).header(chat)?;
            let header = header.ok_or(Fault(FileTrouble::Gone))?;
            if header.flags & peer_flags::WRITE == 0 {
                return Err(Fault(FileTrouble::Forbidden));
            }
        }
        let (db, keys) = profile.parts()?;
        let upload = db.create_file(len, &keys, &mut OsEntropy, &self.arena)?;
        self.uploads.insert(job, upload);
        Ok(Shelved::Ready)
    }

    fn put(
        &mut self,
        profile: &mut Unlocked<FileDevice>,
        job: u32,
        bytes: &[u8],
    ) -> Result<Shelved, Fault> {
        let upload = self.uploads.get_mut(&job);
        let upload = upload.ok_or(Fault(FileTrouble::Failed))?;
        let (db, _) = profile.parts()?;
        upload.write(db, bytes)?;
        Ok(Shelved::Ready)
    }

    /// Закінчує файл роботи `job`: медіа готове, але на нього ще ніхто не посилається.
    pub(crate) fn finish(
        &mut self,
        profile: &mut Unlocked<FileDevice>,
        job: u32,
    ) -> Result<MediaId, Fault> {
        let upload = self.uploads.remove(&job);
        let upload = upload.ok_or(Fault(FileTrouble::Failed))?;
        let (db, _) = profile.parts()?;
        Ok(upload.finish(db)?)
    }

    fn read(
        &self,
        profile: &mut Unlocked<FileDevice>,
        media: MediaId,
        from: u64,
        len: usize,
    ) -> Result<Shelved, Fault> {
        let (db, keys) = profile.parts()?;
        let bytes = db.read_media(media, &keys, &self.arena, from, len)?;
        Ok(Shelved::Read(bytes))
    }
}

fn find(
    profile: &mut Unlocked<FileDevice>,
    space: u32,
    chat: i64,
    id: i64,
    now: i32,
) -> Result<Shelved, Fault> {
    let gone = Fault(FileTrouble::Gone);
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
        picture: false,
        openable,
        protected,
        stored: None,
        spot: None,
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
        // Де лежить одноразове, у базі не пишеться: скаже саме повідомлення.
        _ if openable => found.spot = spot(None, None),
        None => return Err(gone),
        Some(Attached::Queued(load)) => {
            found.picture = load.content == Content::Photo.code();
            (found.name, found.size, found.stored) = (load.name, load.size, load.media);
        }
        Some(Attached::There { file, .. }) => {
            let channel = match bare(chat) {
                Some(id) => Some((id, chats.hash(chat)?.ok_or(gone)?)),
                None => None,
            };
            let remote = Remote::decode(file.id, &file.place).ok_or(gone)?;
            let (db, _) = profile.parts()?;
            let stored = db.stored_file(space, file.id, now)?;
            found.picture = remote.picture;
            // Надіслане нами сервер стискає по-своєму: довжина тут — того, що в нас.
            found.size = stored.map_or(remote.size, |stored| stored.size);
            found.stored = stored.map(|stored| stored.media);
            found.name.clone_from(&remote.name);
            found.spot = spot(Some(remote), channel);
        }
    }
    if found.name.is_empty() && found.picture {
        found.name = format!("photo_{}.jpg", id.unsigned_abs());
    }
    Ok(Shelved::Found(Box::new(found)))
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
