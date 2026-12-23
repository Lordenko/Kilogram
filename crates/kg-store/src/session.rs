//! Розблокована смуга контейнера: рушій, спільний для баз профілів, які в ній живуть.
//!
//! Порядок розблокування (обов'язок `kg-vault`, PR 7):
//!
//! 1. [`Session::open_volume`] — кожен профіль смуги, у смузі 0 — основний і всі резервні;
//! 2. [`Session::open_database`] — база кожного: перше читання й оголошення його медіа, без
//!    жодного запису;
//! 3. [`Session::allow_alloc`] — коли оголошено все;
//! 4. [`Opening::finish`] — прагми, міграції й доробка обірваних медіа.
//!
//! Блокування — навпаки: `close_for_lock` баз, потім [`Session::close`].

use std::fmt;
use std::sync::{Arc, Mutex};

use kg_crypto::{Anchors, BLOCK_LEN, Extent, KEYRING_BODY_LEN};
use kg_secmem::{Arena, SecretArray};
use kg_vfs::{Backend, Fault, File, Mount};

use crate::container::{Container, Device, Object, VolumeId};
use crate::db::{self, Opening};
use crate::{ContainerError, StoreError};

type Page = [u8; 4096];

/// Розблокована смуга.
pub struct Session<D> {
    shared: Arc<Shared<D>>,
}

impl<D> fmt::Debug for Session<D> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Session(..)")
    }
}

struct Shared<D>(Mutex<State<D>>);

struct State<D> {
    /// `None` — закрита: бази, що пережили [`Session::close`], отримують помилку, а не ключі.
    container: Option<Container<D>>,
    /// Томи, чию базу зараз відкрито. Замків у VFS немає, тож друге з'єднання зі своїм індексом
    /// журналу мовчки зіпсувало б базу.
    open: Vec<VolumeId>,
    /// Томи, чиї медіа вже оголошено. Далі карту веде сама сесія: повторне оголошення після
    /// закриття бази зіткнулося б саме з собою.
    claimed: Vec<VolumeId>,
}

impl<D: Device> Shared<D> {
    fn with<T>(
        &self,
        f: impl FnOnce(&mut Container<D>) -> Result<T, StoreError>,
    ) -> Result<T, StoreError> {
        // Отруєний м'ютекс — паніка посеред операції: стан невідомий, як і після збою запису.
        let closed = StoreError::Container(ContainerError::Poisoned);
        let mut guard = self.0.lock().map_err(|_| closed)?;
        f(guard.container.as_mut().ok_or(closed)?)
    }
}

impl<D: Device + Send + 'static> Session<D> {
    /// Бере відкритий контейнер.
    #[must_use]
    pub fn new(container: Container<D>) -> Self {
        Self {
            shared: Arc::new(Shared(Mutex::new(State {
                container: Some(container),
                open: Vec::new(),
                claimed: Vec::new(),
            }))),
        }
    }

    /// [`Container::anchors_fit`].
    ///
    /// # Errors
    /// Як там.
    pub fn anchors_fit(&self, mk: &[u8; 32]) -> Result<bool, StoreError> {
        self.shared.with(|c| c.anchors_fit(mk))
    }

    /// [`Container::create_volume`].
    ///
    /// # Errors
    /// Як там.
    pub fn create_volume(
        &self,
        mk: &[u8; 32],
        body: &[u8; KEYRING_BODY_LEN],
    ) -> Result<VolumeId, StoreError> {
        self.shared.with(|c| c.create_volume(mk, body))
    }

    /// [`Container::open_volume`].
    ///
    /// # Errors
    /// Як там.
    pub fn open_volume(
        &self,
        mk: &[u8; 32],
        body: &mut [u8; KEYRING_BODY_LEN],
    ) -> Result<VolumeId, StoreError> {
        let result = self.shared.with(|c| c.open_volume(mk, body));
        if result.is_err() {
            kg_secmem::wipe(body);
        }
        result
    }

    /// [`Container::set_keyring`].
    ///
    /// # Errors
    /// Як там.
    pub fn set_keyring(
        &self,
        id: VolumeId,
        body: &[u8; KEYRING_BODY_LEN],
    ) -> Result<(), StoreError> {
        self.shared.with(|c| c.set_keyring(id, body))
    }

    /// [`Container::erase_foreign_anchors`].
    ///
    /// # Errors
    /// Як там.
    pub fn erase_foreign_anchors(&self, anchors: &Anchors) -> Result<(), StoreError> {
        self.shared.with(|c| c.erase_foreign_anchors(anchors))
    }

    /// [`Container::allow_alloc`]: оголошено медіа всіх профілів смуги.
    ///
    /// # Errors
    /// [`ContainerError::Poisoned`].
    pub fn allow_alloc(&self) -> Result<(), StoreError> {
        self.shared.with(|c| {
            c.allow_alloc();
            Ok(())
        })
    }

    /// [`Container::grow`]. Бази на час росту чекають.
    ///
    /// # Errors
    /// Як там.
    pub fn grow(&self, groups: u32, progress: &mut dyn FnMut(u32)) -> Result<(), StoreError> {
        self.shared.with(|c| c.grow(groups, progress))
    }

    /// Відкриває базу тома ключем `k_db` і оголошує його медіа. Нічого не пише: резервному
    /// профілю цього й досить — [`Opening`] можна просто кинути.
    ///
    /// # Errors
    /// [`StoreError::AlreadyOpen`] — попередню ще не закрито; [`StoreError::Unauthentic`],
    /// [`StoreError::NewerSchema`], [`StoreError::Build`];
    /// [`ContainerError::Overlap`] — рядки медіа не складаються.
    pub fn open_database(
        &self,
        id: VolumeId,
        k_db: &SecretArray<32>,
        arena: &Arena,
    ) -> Result<Opening, StoreError> {
        let space = Arc::new(Volume::new(&self.shared, id)?);
        let mount = Mount::new(space.clone()).map_err(|_| StoreError::Vfs)?;
        db::open_mounted(mount, space, k_db, arena)
    }

    // Лише для тестів, а вони — лише Unix (`AUDIT.md` D23).
    #[cfg(test)]
    #[cfg(unix)]
    pub(crate) fn free_blocks(&self) -> u32 {
        self.shared.with(|c| Ok(c.free_blocks())).unwrap_or(0)
    }

    /// Закриває контейнер і стирає ключі томів — і тоді, коли повертає помилку. Бази мусять
    /// бути вже закриті: незакрита далі отримує лише помилки.
    ///
    /// # Errors
    /// Як [`Container::close`].
    pub fn close(self) -> Result<(), StoreError> {
        let closed = StoreError::Container(ContainerError::Poisoned);
        let container = match self.shared.0.lock() {
            Ok(mut guard) => guard.container.take(),
            Err(broken) => {
                // Незаписане вже не врятувати, а ключі стерти треба.
                drop(broken.into_inner().container.take());
                return Err(closed);
            }
        };
        container.ok_or(closed)?.close()
    }
}

/// Місце тома під медіа, без типу пристрою: база — не узагальнена.
pub(crate) trait MediaSpace: Send + Sync {
    /// Сторінок у базовому журналі.
    fn wal_base(&self) -> Result<u32, StoreError>;
    /// Оголошує медіа тома; удруге за сесію — нічого не робить.
    fn claim(&self, extents: &[Extent]) -> Result<(), StoreError>;
    fn alloc(&self, blocks: u32, max_extents: usize) -> Result<Vec<Extent>, StoreError>;
    /// Скільки блоків ще можна зайняти.
    fn room(&self) -> Result<u32, StoreError>;
    fn write(&self, extents: &[Extent], first: u32, data: &[Page]) -> Result<(), StoreError>;
    fn read(&self, extents: &[Extent], first: u32, out: &mut [Page]) -> Result<(), StoreError>;
    fn barrier(&self) -> Result<(), StoreError>;
    fn erase(&self, extents: &[Extent]) -> Result<(), StoreError>;
    fn release(&self, extents: &[Extent]) -> Result<(), StoreError>;
    fn numbers(&self, extents: &[Extent]) -> Result<Vec<u64>, StoreError>;
    fn read_sealed(
        &self,
        extents: &[Extent],
        page: u32,
        out: &mut [u8; BLOCK_LEN],
    ) -> Result<u64, StoreError>;
}

/// Том сесії очима SQLite й медіа.
struct Volume<D> {
    shared: Arc<Shared<D>>,
    id: VolumeId,
}

impl<D> Volume<D> {
    /// Позначає базу тома відкритою — до `Drop`, тобто доки живе хоч одне з'єднання з нею.
    fn new(shared: &Arc<Shared<D>>, id: VolumeId) -> Result<Self, StoreError> {
        let mut state = shared.0.lock().map_err(|_| ContainerError::Poisoned)?;
        if state.open.contains(&id) {
            return Err(StoreError::AlreadyOpen);
        }
        state.open.push(id);
        drop(state);
        Ok(Self {
            shared: Arc::clone(shared),
            id,
        })
    }
}

impl<D> Drop for Volume<D> {
    fn drop(&mut self) {
        if let Ok(mut state) = self.shared.0.lock() {
            state.open.retain(|id| *id != self.id);
        }
    }
}

impl<D: Device + Send> MediaSpace for Volume<D> {
    fn wal_base(&self) -> Result<u32, StoreError> {
        self.shared.with(|c| Ok(c.wal_base()))
    }
    fn claim(&self, extents: &[Extent]) -> Result<(), StoreError> {
        let closed = StoreError::Container(ContainerError::Poisoned);
        let mut guard = self.shared.0.lock().map_err(|_| closed)?;
        let state = &mut *guard;
        if state.claimed.contains(&self.id) {
            return Ok(());
        }
        let container = state.container.as_mut().ok_or(closed)?;
        // Без медіа й оголошувати нічого: дозвіл на розміщення лишається, яким був.
        if !extents.is_empty() {
            container.claim(extents)?;
        }
        state.claimed.push(self.id);
        Ok(())
    }
    fn room(&self) -> Result<u32, StoreError> {
        self.shared.with(|c| c.media_room())
    }
    fn alloc(&self, blocks: u32, max_extents: usize) -> Result<Vec<Extent>, StoreError> {
        self.shared.with(|c| c.alloc(blocks, max_extents))
    }
    fn write(&self, extents: &[Extent], first: u32, data: &[Page]) -> Result<(), StoreError> {
        self.shared
            .with(|c| c.write_pages(self.id, extents, first, data))
    }
    fn read(&self, extents: &[Extent], first: u32, out: &mut [Page]) -> Result<(), StoreError> {
        self.shared
            .with(|c| c.read_pages(self.id, extents, first, out))
    }
    fn barrier(&self) -> Result<(), StoreError> {
        self.shared.with(Container::barrier)
    }
    fn erase(&self, extents: &[Extent]) -> Result<(), StoreError> {
        self.shared.with(|c| c.erase(extents))
    }
    fn release(&self, extents: &[Extent]) -> Result<(), StoreError> {
        self.shared.with(|c| c.release(extents))
    }
    fn numbers(&self, extents: &[Extent]) -> Result<Vec<u64>, StoreError> {
        self.shared.with(|c| c.numbers(extents))
    }
    fn read_sealed(
        &self,
        extents: &[Extent],
        page: u32,
        out: &mut [u8; BLOCK_LEN],
    ) -> Result<u64, StoreError> {
        self.shared.with(|c| c.read_sealed(extents, page, out))
    }
}

impl<D: Device + Send> Backend for Volume<D> {
    fn len(&self, file: File) -> Result<u64, Fault> {
        self.shared
            .with(|c| c.object_len(self.id, object(file)))
            .map_err(fault)
    }
    fn read(&self, file: File, offset: u64, out: &mut [u8]) -> Result<usize, Fault> {
        self.shared
            .with(|c| c.read_at(self.id, object(file), offset, out))
            .map_err(fault)
    }
    fn write(&self, file: File, offset: u64, data: &[u8]) -> Result<(), Fault> {
        self.shared
            .with(|c| c.write_at(self.id, object(file), offset, data))
            .map_err(fault)
    }
    fn truncate(&self, file: File, len: u64) -> Result<(), Fault> {
        self.shared
            .with(|c| c.truncate(self.id, object(file), len))
            .map_err(fault)
    }
    fn sync(&self, file: File) -> Result<(), Fault> {
        self.shared
            .with(|c| c.sync(self.id, object(file)))
            .map_err(fault)
    }
}

const fn object(file: File) -> Object {
    match file {
        File::Database => Object::Database,
        File::Wal => Object::Wal,
    }
}

const fn fault(e: StoreError) -> Fault {
    match e {
        StoreError::Container(ContainerError::NoSpace | ContainerError::ExtentLimit) => Fault::Full,
        _ => Fault::Io,
    }
}
