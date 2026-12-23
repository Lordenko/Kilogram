//! Рушій контейнера (`ARCHITECTURE.md` §5, `AUDIT.md` D18): томи профілів однієї смуги, їхні
//! суперблоки, `keyring.bin`, бази, журнали й місце під медіа.
//!
//! - **Одна сесія — одна смуга.** Блоки пишуться лише за індексом цієї смуги, тож профіль не
//!   зачепить прихованого, про якого не знає. Винятки — [`Container::format`] і
//!   [`Container::grow`]: вони пишуть за старим кінцем файла.
//! - **Коміт — суперблок.** Спершу `sync` усього, на що він посилається, потім копія з більшим
//!   `seq` на місце неактивної, потім `sync`. Після збою діє стара копія або нова.
//! - **Звільнене — шум** на диску ще до коміту, який його звільняє: інакше стертий текст
//!   читався б із образу ключем профілю (інваріант 1).
//! - **Запис чи `sync` не вдався — отруєння:** далі лише [`Container::close`]. Що саме дійшло,
//!   невідомо, а повторний `fsync` у Linux неправдиво вдається.
//!
//! Ключі, насіння карти й перестановки — в арені. У купі — сторінки в роботі (шифротекст
//! SQLCipher і медіа під ключем файла), екстенти й номери блоків поточного пакета: метадані.
//! Звільнену купу стирає `ZeroizingAlloc` ядра.

mod device;
mod file;
mod io;
mod map;
mod object;
mod places;
#[cfg(test)]
#[cfg(unix)]
pub(crate) mod tests;

use std::collections::BTreeMap;
use std::fmt;

use kg_crypto::{
    AnchorCopy, Anchors, BLOCK_LEN, BlockClass, CryptoError, Entropy, Extent, GROUP_BLOCKS,
    GROUP_LEN, GROUPS_PER_GIB, KEYRING_BODY_LEN, KEYRING_LEN, Lane, SbObject, Superblock, anchors,
    choose_superblock, container_groups_floor, container_len, noise_blocks, object_kind,
    open_keyring, seal_keyring,
};
use kg_secmem::{Arena, SecretArray};

pub use device::{Device, DeviceError, DeviceOp};
pub use file::FileDevice;

use self::io::{Io, capacity, pages};
use self::map::FreeMap;
use self::places::Places;
use crate::{ContainerError, StoreError};

/// Логічна сторінка: корисні байти блока.
const PAGE: usize = 4096;
type Page = [u8; PAGE];

/// Сторінок бази в новому томі; менше її місце не стає.
const DATABASE_BASE: u32 = 64;
/// Найбільше екстентів на одне розширення об'єкта.
const GROW_EXTENTS: usize = 32;

/// Об'єкт тома з байтовим доступом — те, що SQLite бачить як файли.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Object {
    /// База. Пишеться цілими сторінками по 4096 Б.
    Database,
    /// Журнал WAL.
    Wal,
}

/// Том профілю, відкритий у [`Container`].
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct VolumeId(usize);

// Другий том у смузі — це резервний профіль, тобто налаштований примус (`AUDIT.md` S20).
impl fmt::Debug for VolumeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("VolumeId(..)")
    }
}

struct Volume {
    mk: SecretArray<32>,
    anchors: Anchors,
    /// Чинний суперблок і копія, де він лежить.
    sb: Superblock,
    at: AnchorCopy,
    /// Незаписані сторінки бази.
    database: BTreeMap<u32, Box<Page>>,
    /// Довжина бази в сторінках разом із незакоміченим.
    database_pages: u32,
    /// Незаписані сторінки журналу.
    wal: BTreeMap<u32, Box<Page>>,
    wal_len: u64,
    /// Сторінок журналу, де може бути щось, крім шуму.
    wal_used: u32,
    /// Те саме для подвійного запису.
    doublewrite_used: u32,
    /// За довжиною бази можуть лежати сторінки обірваної контрольної точки.
    slack: bool,
}

impl Volume {
    /// Чи це блок якоря чи об'єкта суперблока.
    fn owns(&self, index: u32) -> bool {
        let own = self.sb.objects.iter().flat_map(|o| &o.extents);
        self.anchors.within(index, 1)
            || own
                .into_iter()
                .any(|e| e.start <= index && index < e.start.saturating_add(e.len))
    }

    fn object(&self, kind: u16) -> Result<&SbObject, ContainerError> {
        find(&self.sb, kind)
    }
}

fn find(sb: &Superblock, kind: u16) -> Result<&SbObject, ContainerError> {
    sb.objects
        .iter()
        .find(|o| (o.kind, o.id) == (kind, 0))
        .ok_or(ContainerError::Damaged)
}

fn find_mut(sb: &mut Superblock, kind: u16) -> Result<&mut SbObject, ContainerError> {
    sb.objects
        .iter_mut()
        .find(|o| (o.kind, o.id) == (kind, 0))
        .ok_or(ContainerError::Damaged)
}

/// Відкрита смуга контейнера.
pub struct Container<D> {
    io: Io<D>,
    lane: Lane,
    groups: u32,
    map: FreeMap,
    volumes: Vec<Volume>,
    arena: Arena,
    may_alloc: bool,
    poisoned: bool,
}

// Смуга, розміри й розкладка — метадані (інваріант 8, `AUDIT.md` S20).
impl<D> fmt::Debug for Container<D> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Container(..)")
    }
}

impl<D: Device> Container<D> {
    /// Наповнює порожній пристрій випадковими байтами: `groups` груп, ціле число ГіБ.
    /// `progress` отримує кількість готових ГіБ. Обірване наповнення лишає менший файл, тож
    /// викликач наповнює під тимчасовим ім'ям.
    ///
    /// # Errors
    /// [`ContainerError::Geometry`] — не той розмір чи пристрій не порожній;
    /// [`StoreError::Device`]; [`StoreError::Crypto`] — немає ентропії.
    pub fn format(
        dev: &mut D,
        groups: u32,
        rng: &mut dyn Entropy,
        progress: &mut dyn FnMut(u32),
    ) -> Result<(), StoreError> {
        if container_len(groups).is_err() || dev.size()? != 0 {
            return Err(ContainerError::Geometry.into());
        }
        fill(dev, 0, groups, rng, progress)
    }

    /// Відкриває смугу `lane`. Томів ще немає, а розміщення заборонене до
    /// [`allow_alloc`](Self::allow_alloc). `cache_lines` — рядків кешу місць по 256 Б в арені.
    ///
    /// # Errors
    /// [`ContainerError::Geometry`] — файл менший за найменший контейнер чи більший за
    /// найбільший; [`StoreError::SecMem`]; [`StoreError::Device`].
    pub fn open(
        dev: D,
        cont_seed: &[u8; 32],
        lane: Lane,
        arena: &Arena,
        cache_lines: usize,
        rng: Box<dyn Entropy + Send>,
    ) -> Result<Self, StoreError> {
        // Обірваний ріст лишає хвіст, менший за ГіБ: він не рахується.
        let groups = container_groups_floor(dev.size()?).map_err(|_| ContainerError::Geometry)?;
        Ok(Self {
            map: FreeMap::new(lane_blocks(lane, groups)?),
            io: Io::new(dev, Places::new(cont_seed, lane, arena, cache_lines)?, rng),
            lane,
            groups,
            volumes: Vec::new(),
            arena: arena.clone(),
            may_alloc: false,
            poisoned: false,
        })
    }

    /// Нарощує контейнер до `groups` груп. Обірваний ріст можна продовжити; коли на диску
    /// скінчилось місце, дописане відрізається, і контейнер працює далі.
    ///
    /// # Errors
    /// [`ContainerError::Geometry`] — менше за наявне чи не ціле число ГіБ; як
    /// [`format`](Self::format).
    pub fn grow(&mut self, groups: u32, progress: &mut dyn FnMut(u32)) -> Result<(), StoreError> {
        self.check()?;
        if container_len(groups).is_err() || groups < self.groups {
            return Err(ContainerError::Geometry.into());
        }
        let blocks = lane_blocks(self.lane, groups)?;
        // Свої записи — на диск окремо: далі відмова запису стосується лише нового місця.
        self.guarded(|c| c.io.sync_if_needed())?;
        let from = self.groups;
        let rng = self.io.rng.as_mut();
        if let Err(e) = fill(&mut self.io.dev, from, groups, rng, progress) {
            if matches!(
                e,
                StoreError::Device(DeviceError {
                    op: DeviceOp::Sync,
                    ..
                })
            ) {
                self.poisoned = true;
            } else if let Ok(len) = container_len(from) {
                // Не відрізалось — не біда: неповний ГіБ при відкритті не рахується.
                let _ = self.io.dev.set_len(len);
            }
            return Err(e);
        }
        self.groups = groups;
        self.map.extend(blocks);
        Ok(())
    }

    /// Чи вільні місця якорів для профілю з цим MK. Ні — творець профілю бере інший MK.
    ///
    /// # Errors
    /// [`ContainerError::Poisoned`].
    pub fn anchors_fit(&self, mk: &[u8; 32]) -> Result<bool, StoreError> {
        self.check()?;
        Ok(anchors(mk, self.lane).is_ok_and(|a| {
            anchor_extents(&a)
                .iter()
                .all(|e| self.map.is_free(*e) == Some(true))
        }))
    }

    /// Створює том профілю: `keyring.bin` із тілом `body`, порожні база й журнал. Заголовок із
    /// MK викликач пише після повернення: до того тома ніби немає.
    ///
    /// # Errors
    /// [`ContainerError::NotReady`], [`ContainerError::AnchorsTaken`],
    /// [`ContainerError::NoSpace`]; [`ContainerError::Damaged`] — тіло keyring неканонічне.
    pub fn create_volume(
        &mut self,
        mk: &[u8; 32],
        body: &[u8; KEYRING_BODY_LEN],
    ) -> Result<VolumeId, StoreError> {
        if !self.may_alloc {
            self.check()?;
            return Err(ContainerError::NotReady.into());
        }
        self.guarded(|c| {
            let anchors = anchors(mk, c.lane).map_err(|_| ContainerError::AnchorsTaken)?;
            let mut taken = anchor_extents(&anchors).to_vec();
            c.map
                .take(&taken)
                .map_err(|_| ContainerError::AnchorsTaken)?;
            let result = c.build_volume(mk, body, anchors, &mut taken);
            if result.is_err() {
                taken.iter().for_each(|e| c.map.release(*e));
            }
            result
        })
    }

    fn build_volume(
        &mut self,
        mk: &[u8; 32],
        body: &[u8; KEYRING_BODY_LEN],
        anchors: Anchors,
        taken: &mut Vec<Extent>,
    ) -> Result<VolumeId, StoreError> {
        let blocks = self.map.blocks();
        let mut objects = Vec::new();
        for (kind, n) in [
            (object_kind::DATABASE, DATABASE_BASE),
            (object_kind::WAL, wal_base(blocks)),
            (object_kind::DOUBLEWRITE, doublewrite_pages(blocks)),
        ] {
            let extents = self.map.alloc(n, GROW_EXTENTS, self.io.rng.as_mut())?;
            taken.extend_from_slice(&extents);
            let size = if kind == object_kind::DOUBLEWRITE {
                bytes(n)
            } else {
                0
            };
            objects.push(SbObject {
                kind,
                id: 0,
                size,
                extents,
            });
        }
        let mut own = self.arena.array::<32>()?;
        own.expose_mut().copy_from_slice(mk);
        let volume = Volume {
            mk: own,
            sb: Superblock {
                lane: self.lane,
                keyring: AnchorCopy::A,
                groups: self.groups,
                seq: 0,
                objects,
            },
            // Перший коміт пише іншу копію — A.
            at: AnchorCopy::B,
            anchors,
            database: BTreeMap::new(),
            database_pages: 0,
            wal: BTreeMap::new(),
            wal_len: 0,
            wal_used: 0,
            doublewrite_used: 0,
            slack: false,
        };
        self.volumes.push(volume);
        let id = VolumeId(self.volumes.len().saturating_sub(1));
        let result = [AnchorCopy::A, AnchorCopy::B]
            .into_iter()
            .try_for_each(|copy| self.write_keyring(id, copy, body))
            .and_then(|()| self.commit(id, |_| Ok(())));
        if result.is_err() {
            self.volumes.pop();
        }
        result.map(|()| id)
    }

    /// Відкриває том профілю з ключем `mk` і кладе тіло його `keyring.bin` у `body`. Тут же —
    /// усе відновлення після збою: коли метод повернувся, сторінки бази цілі.
    ///
    /// # Errors
    /// [`ContainerError::NoVolume`] — цим ключем тут нічого немає; [`ContainerError::Newer`];
    /// [`ContainerError::Damaged`]; [`ContainerError::Overlap`] — місце тома вже зайняте іншим
    /// відкритим томом. Після помилки `body` обнулено.
    pub fn open_volume(
        &mut self,
        mk: &[u8; 32],
        body: &mut [u8; KEYRING_BODY_LEN],
    ) -> Result<VolumeId, StoreError> {
        self.may_alloc = false;
        let result = self.guarded(|c| c.load_volume(mk, body));
        if result.is_err() {
            kg_secmem::wipe(body);
        }
        result
    }

    fn load_volume(
        &mut self,
        mk: &[u8; 32],
        body: &mut [u8; KEYRING_BODY_LEN],
    ) -> Result<VolumeId, StoreError> {
        let anchors = anchors(mk, self.lane).map_err(|_| ContainerError::NoVolume)?;
        let a = self.read_superblock(mk, &anchors, AnchorCopy::A)?;
        let b = self.read_superblock(mk, &anchors, AnchorCopy::B)?;
        let (sb, at) = choose_superblock(a, b).map_err(|e| match e {
            CryptoError::Unauthentic => ContainerError::NoVolume.into(),
            e => crypto(e),
        })?;
        let (database, wal) = check_objects(&sb)?;
        let mut taken = anchor_extents(&anchors).to_vec();
        taken.extend(sb.objects.iter().flat_map(|o| o.extents.iter().copied()));
        self.map.take(&taken)?;
        let result = self
            .arena
            .array::<32>()
            .map_err(StoreError::from)
            .and_then(|mut own| {
                own.expose_mut().copy_from_slice(mk);
                self.volumes.push(Volume {
                    mk: own,
                    anchors,
                    sb,
                    at,
                    database: BTreeMap::new(),
                    database_pages: database,
                    wal: BTreeMap::new(),
                    // Розмір не нуль — журнал писали й не прибрали: кадри можуть бути будь-де.
                    wal_len: bytes(wal),
                    wal_used: wal,
                    slack: wal > 0,
                    doublewrite_used: 0,
                });
                let id = VolumeId(self.volumes.len().saturating_sub(1));
                let result = self
                    .load_keyring(id, body)
                    .and_then(|()| self.recover_doublewrite(id));
                if result.is_err() {
                    self.volumes.pop();
                }
                result.map(|()| id)
            });
        if result.is_err() {
            taken.iter().for_each(|e| self.map.release(*e));
        }
        result
    }

    fn read_superblock(
        &mut self,
        mk: &[u8; 32],
        anchors: &Anchors,
        copy: AnchorCopy,
    ) -> Result<Result<Superblock, CryptoError>, StoreError> {
        let index = anchors.superblock(copy);
        let page = self.io.read_one(mk, BlockClass::Superblock, index)?;
        Ok(page
            .ok_or(CryptoError::Unauthentic)
            .and_then(|page| Superblock::parse(&page, self.lane, self.groups, anchors)))
    }

    /// Чинна копія keyring — у `body`; друга, якщо не така сама, переписується. Так завершується
    /// обірвана заміна: прибраний ключ не лишається в жодній копії.
    fn load_keyring(
        &mut self,
        id: VolumeId,
        body: &mut [u8; KEYRING_BODY_LEN],
    ) -> Result<(), StoreError> {
        let active = self.volume(id)?.sb.keyring;
        let mut spare = self.arena.array::<KEYRING_BODY_LEN>()?;
        let first = self.read_keyring(id, active, body)?;
        let second = self.read_keyring(id, other(active), spare.expose_mut())?;
        match (first, second) {
            (true, true) if *body == *spare.expose() => Ok(()),
            (true, _) => {
                self.write_keyring(id, other(active), body)?;
                self.io.sync()
            }
            (false, true) => {
                body.copy_from_slice(spare.expose());
                self.write_keyring(id, active, body)?;
                self.io.sync()
            }
            (false, false) => Err(ContainerError::Damaged.into()),
        }
    }

    /// `false` — копія не відкрилась.
    fn read_keyring(
        &mut self,
        id: VolumeId,
        copy: AnchorCopy,
        body: &mut [u8; KEYRING_BODY_LEN],
    ) -> Result<bool, StoreError> {
        let (io, volume) = self.parts(id)?;
        let index = volume.anchors.keyring(copy);
        let mk = volume.mk.expose();
        let Some(page) = io.read_one(mk, BlockClass::Keyring, index)? else {
            return Ok(false);
        };
        open_keyring(mk, &page, body).map_err(crypto)?;
        Ok(true)
    }

    fn write_keyring(
        &mut self,
        id: VolumeId,
        copy: AnchorCopy,
        body: &[u8; KEYRING_BODY_LEN],
    ) -> Result<(), StoreError> {
        // Буфер в арені: під час шифрування в ньому відкрите тіло.
        let mut file = self.arena.array::<KEYRING_LEN>()?;
        let (io, volume) = self.parts(id)?;
        let index = volume.anchors.keyring(copy);
        let mk = volume.mk.expose();
        seal_keyring(mk, body, io.rng.as_mut(), file.expose_mut()).map_err(crypto)?;
        io.write(mk, BlockClass::Keyring, &[(index, file.expose())], |_| {})
    }

    /// Замінює `keyring.bin`. Після повернення старого тіла немає в жодній копії; лишається
    /// хіба залишок на флеші (`AUDIT.md` S19).
    ///
    /// # Errors
    /// [`ContainerError::Damaged`] — тіло неканонічне, нічого не записано;
    /// [`StoreError::Device`] — після неї діє старе тіло або нове.
    pub fn set_keyring(
        &mut self,
        id: VolumeId,
        body: &[u8; KEYRING_BODY_LEN],
    ) -> Result<(), StoreError> {
        self.guarded(|c| {
            let old = c.volume(id)?.sb.keyring;
            c.write_keyring(id, other(old), body)?;
            c.commit(id, |sb| {
                sb.keyring = other(old);
                Ok(())
            })?;
            c.write_keyring(id, old, body)?;
            c.io.sync()
        })
    }

    /// Затирає шумом якорі чужого тома цієї смуги — основного, коли спрацював примус. Ключа від
    /// нього тут немає, а без суперблока й `keyring.bin` решта його блоків не читається нічим.
    /// Повторювати можна, але лише до першого розміщення: потім там може бути вже своє.
    ///
    /// # Errors
    /// [`ContainerError::OutOfRange`] — якорі іншої смуги чи блок належить відкритому тому;
    /// [`ContainerError::AlreadyAllocating`] — розміщення вже дозволено; [`StoreError::Device`].
    pub fn erase_foreign_anchors(&mut self, anchors: &Anchors) -> Result<(), StoreError> {
        self.check()?;
        if self.may_alloc {
            return Err(ContainerError::AlreadyAllocating.into());
        }
        let spots = anchors.all();
        let foreign = anchors.lane() == self.lane
            && spots
                .iter()
                .all(|i| self.map.is_free(Extent { start: *i, len: 1 }) == Some(true));
        if !foreign {
            return Err(ContainerError::OutOfRange.into());
        }
        self.guarded(|c| {
            c.io.noise(spots.into_iter())?;
            c.io.sync()
        })
    }

    /// Оголошує зайнятими екстенти медіа з рядків бази — усіх, і тих, що пишуться чи
    /// видаляються. Як і [`open_volume`](Self::open_volume), забирає дозвіл
    /// [`allow_alloc`](Self::allow_alloc): зайняте, про яке дізнались після нього, вже могли
    /// роздати.
    ///
    /// # Errors
    /// [`ContainerError::Overlap`], [`ContainerError::OutOfRange`] — рядки бази не складаються;
    /// тоді не зайнято жодного.
    pub fn claim(&mut self, extents: &[Extent]) -> Result<(), StoreError> {
        self.check()?;
        self.may_alloc = false;
        Ok(self.map.take(extents)?)
    }

    /// Дозволяє розміщення. Викликач обіцяє, що оголосив усе зайняте в смузі: відкрив том
    /// кожного профілю, який у ній живе, і передав [`claim`](Self::claim) медіа кожного. У смузі
    /// 0 це основний і всі резервні: не відкрився хоч один — кликати не можна. Резервний сам,
    /// без основного, — лише коли якорі основного вже стерто (`AUDIT.md` D38).
    pub const fn allow_alloc(&mut self) {
        self.may_alloc = true;
    }

    /// Займає `blocks` блоків під медіа. Рядок бази з цими екстентами й позначкою «пишеться»
    /// мусить бути закомічений до першого [`write_pages`](Self::write_pages): інакше після збою
    /// записане не належить нікому, і затерти його нема кому.
    ///
    /// Частину смуги медіа не отримує: без неї контрольна точка не виростила б базу, і журнал
    /// не очистився б навіть для видалення.
    ///
    /// # Errors
    /// [`ContainerError::NotReady`], [`ContainerError::NoSpace`],
    /// [`ContainerError::ExtentLimit`] — вільне подрібнене більш ніж на `max_extents`.
    pub fn alloc(&mut self, blocks: u32, max_extents: usize) -> Result<Vec<Extent>, StoreError> {
        self.check()?;
        if !self.may_alloc {
            return Err(ContainerError::NotReady.into());
        }
        if self.media_room()? < blocks {
            return Err(ContainerError::NoSpace.into());
        }
        self.map.alloc(blocks, max_extents, self.io.rng.as_mut())
    }

    /// Скільки блоків ще можна віддати під медіа.
    ///
    /// # Errors
    /// [`ContainerError::Poisoned`].
    pub fn media_room(&self) -> Result<u32, StoreError> {
        self.check()?;
        let mut reserve = wal_base(self.map.blocks());
        for volume in &self.volumes {
            let wal = capacity(&volume.object(object_kind::WAL)?.extents);
            reserve = reserve.max(wal);
        }
        Ok(self.map.free_blocks().saturating_sub(reserve))
    }

    /// Пише сторінки медіа, починаючи з `first`, — уже запечатані ключем файла (FK): ключ
    /// профілю їх не ховає від того, хто має пароль. Далі для викликача:
    /// [`barrier`](Self::barrier) → рядок бази «готове».
    ///
    /// # Errors
    /// [`ContainerError::OutOfRange`] — поза екстентами, чи вони не зайняті під медіа.
    pub fn write_pages(
        &mut self,
        id: VolumeId,
        extents: &[Extent],
        first: u32,
        data: &[Page],
    ) -> Result<(), StoreError> {
        self.check()?;
        let indexes = media_pages(extents, first, data.len())?;
        self.check_media(&indexes)?;
        self.guarded(|c| {
            let list: Vec<(u32, &Page)> = indexes.into_iter().zip(data).collect();
            let (io, volume) = c.parts(id)?;
            io.write(volume.mk.expose(), BlockClass::Data, &list, |_| {})
        })
    }

    /// Читає сторінки медіа.
    ///
    /// # Errors
    /// Як [`write_pages`](Self::write_pages); [`ContainerError::Damaged`] — блок не відкрився.
    /// Після помилки `out` обнулено.
    pub fn read_pages(
        &mut self,
        id: VolumeId,
        extents: &[Extent],
        first: u32,
        out: &mut [Page],
    ) -> Result<(), StoreError> {
        let result = self.check().and_then(|()| {
            let indexes = media_pages(extents, first, out.len())?;
            self.check_media(&indexes)?;
            let (io, volume) = self.parts(id)?;
            io.read(volume.mk.expose(), BlockClass::Data, &indexes, |n, page| {
                let (_, page) = page.ok_or(ContainerError::Damaged)?;
                let slot = out.get_mut(n).ok_or(ContainerError::OutOfRange)?;
                slot.copy_from_slice(page);
                Ok(())
            })
        });
        if result.is_err() {
            out.as_flattened_mut().fill(0);
        }
        result
    }

    /// Записані досі медіа й журнали переживуть збій живлення. База — лише після свого
    /// [`sync`](Self::sync).
    ///
    /// # Errors
    /// [`StoreError::Device`]: контейнер отруєно.
    pub fn barrier(&mut self) -> Result<(), StoreError> {
        self.guarded(Self::settle)
    }

    fn settle(&mut self) -> Result<(), StoreError> {
        for n in 0..self.volumes.len() {
            self.flush_wal(VolumeId(n), None)?;
        }
        self.io.sync_if_needed()
    }

    /// Затирає екстенти медіа шумом, але не звільняє. Порядок для викликача: рядок бази
    /// «видаляється» (екстенти ще оголошені) → `erase` → видалити рядок → [`release`](Self::release).
    /// Збій посередині тоді лишає рядок, за яким `erase` повторюють після відкриття, а не
    /// читабельну сироту (інваріант 1).
    ///
    /// # Errors
    /// Як [`write_pages`](Self::write_pages).
    pub fn erase(&mut self, extents: &[Extent]) -> Result<(), StoreError> {
        self.check()?;
        self.check_media(&all_pages(extents)?)?;
        self.guarded(|c| {
            // Рядок «видаляється» — на диск раніше за шум.
            c.settle()?;
            c.io.noise(pages(extents, 0, u32::MAX))?;
            c.io.sync()
        })
    }

    /// Звільняє екстенти, яких уже не оголошує жоден стійкий рядок. Раніше — не можна: блоки
    /// міг би зайняти журнал самого видалення, і після збою рядок претендував би на чуже
    /// (`AUDIT.md` S33).
    ///
    /// # Errors
    /// Як [`write_pages`](Self::write_pages).
    pub fn release(&mut self, extents: &[Extent]) -> Result<(), StoreError> {
        self.check()?;
        self.check_media(&all_pages(extents)?)?;
        extents.iter().for_each(|e| self.map.release(*e));
        Ok(())
    }

    /// Де на пристрої лежать ці сторінки. Потрібно лише вхідній скриньці: у неї пише заблоковане
    /// ядро, а ключа, з якого рахуються місця, у нього немає.
    ///
    /// # Errors
    /// Як [`write_pages`](Self::write_pages).
    pub fn numbers(&mut self, extents: &[Extent]) -> Result<Vec<u64>, StoreError> {
        self.check()?;
        let indexes = all_pages(extents)?;
        self.check_media(&indexes)?;
        self.io.numbers(indexes.into_iter())
    }

    /// Читає сторінку `page` як є, нічим не відкриваючи, і повертає її номер на пристрої.
    ///
    /// # Errors
    /// Як [`write_pages`](Self::write_pages).
    pub fn read_sealed(
        &mut self,
        extents: &[Extent],
        page: u32,
        out: &mut [u8; BLOCK_LEN],
    ) -> Result<u64, StoreError> {
        self.check()?;
        let indexes = media_pages(extents, page, 1)?;
        self.check_media(&indexes)?;
        let numbers = self.io.numbers(indexes.into_iter())?;
        let number = *numbers.first().ok_or(ContainerError::OutOfRange)?;
        self.io.read_sealed(number, out)?;
        Ok(number)
    }

    /// Дописує незаписане й закриває. Ключі стираються завжди, і після помилки теж.
    ///
    /// # Errors
    /// [`ContainerError::Poisoned`] — попередній запис не вдався, і незаписане втрачено;
    /// [`StoreError::Device`].
    pub fn close(mut self) -> Result<(), StoreError> {
        for n in 0..self.volumes.len() {
            self.sync(VolumeId(n), Object::Database)?;
            self.sync(VolumeId(n), Object::Wal)?;
            self.guarded(|c| c.clear_doublewrite(VolumeId(n)))?;
        }
        self.barrier()
    }

    /// Коміт суперблока зі змінами `change`. У пам'яті він стає чинним лише після `sync`.
    fn commit(
        &mut self,
        id: VolumeId,
        change: impl FnOnce(&mut Superblock) -> Result<(), ContainerError>,
    ) -> Result<(), StoreError> {
        let groups = self.groups;
        let (io, volume) = self.parts(id)?;
        let mut next = volume.sb.clone();
        change(&mut next)?;
        next.groups = groups;
        next.seq = next.seq.checked_add(1).ok_or(ContainerError::Damaged)?;
        let mut payload = [0u8; PAGE];
        next.encode(groups, &volume.anchors, &mut payload)
            .map_err(crypto)?;
        io.sync_if_needed()?;
        let copy = other(volume.at);
        let index = volume.anchors.superblock(copy);
        let mk = volume.mk.expose();
        io.write(mk, BlockClass::Superblock, &[(index, &payload)], |_| {})?;
        io.sync()?;
        volume.sb = next;
        volume.at = copy;
        Ok(())
    }

    const fn check(&self) -> Result<(), StoreError> {
        if self.poisoned {
            Err(StoreError::Container(ContainerError::Poisoned))
        } else {
            Ok(())
        }
    }

    /// Виконує операцію, що пише. Отруює, якщо відмовив пристрій, або якщо її обірвало після
    /// першого запису: пам'ять і диск тоді могли розійтись. «Немає місця» не отруює — воно
    /// з'ясовується між завершеними кроками.
    fn guarded<T>(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<T, StoreError>,
    ) -> Result<T, StoreError> {
        self.check()?;
        let before = self.io.writes;
        let result = f(self);
        if let Err(e) = &result {
            self.poisoned = match e {
                StoreError::Device(DeviceError { op, .. }) => {
                    matches!(op, DeviceOp::Write | DeviceOp::Sync | DeviceOp::SetLen)
                }
                StoreError::Container(ContainerError::NoSpace | ContainerError::ExtentLimit) => {
                    false
                }
                _ => self.io.writes != before,
            };
        }
        result
    }

    /// Чи всі блоки — медіа: у смузі, зайняті й не належать суперблоку чи якорю жодного тома.
    fn check_media(&self, indexes: &[u32]) -> Result<(), StoreError> {
        let fine = !indexes.is_empty()
            && indexes.iter().all(|index| {
                self.map.is_used(*index)
                    && *index < self.map.blocks()
                    && !self.volumes.iter().any(|v| v.owns(*index))
            });
        if fine {
            Ok(())
        } else {
            Err(ContainerError::OutOfRange.into())
        }
    }

    // Лише для тестів, а вони — лише Unix (`AUDIT.md` D23).
    #[cfg(test)]
    #[cfg(unix)]
    pub(crate) fn free_blocks(&self) -> u32 {
        self.map.free_blocks()
    }

    /// Скільки сторінок має базовий журнал: від цього залежить частота контрольних точок.
    pub(crate) fn wal_base(&self) -> u32 {
        wal_base(self.map.blocks())
    }

    fn volume(&self, id: VolumeId) -> Result<&Volume, ContainerError> {
        self.volumes.get(id.0).ok_or(ContainerError::OutOfRange)
    }

    fn parts(&mut self, id: VolumeId) -> Result<(&mut Io<D>, &mut Volume), ContainerError> {
        let volume = self
            .volumes
            .get_mut(id.0)
            .ok_or(ContainerError::OutOfRange)?;
        Ok((&mut self.io, volume))
    }
}

/// Шум у групи [`from`, `to`), по ГіБ: усе, крім останнього блока → `sync` → останній блок →
/// `sync`. Файл, довший за k ГіБ, тоді означає, що ці k ГіБ уже випадкові на диску, а не дірка з
/// нулів.
fn fill<D: Device>(
    dev: &mut D,
    from: u32,
    to: u32,
    rng: &mut dyn Entropy,
    progress: &mut dyn FnMut(u32),
) -> Result<(), StoreError> {
    let mut blocks = vec![[0u8; BLOCK_LEN]; GROUP_BLOCKS];
    for group in from..to {
        noise_blocks(&mut blocks, rng).map_err(crypto)?;
        let offset = u64::from(group)
            .checked_mul(GROUP_LEN)
            .ok_or(ContainerError::Geometry)?;
        let next = group.saturating_add(1);
        if next.is_multiple_of(GROUPS_PER_GIB) {
            let (last, rest) = blocks.split_last().ok_or(ContainerError::Geometry)?;
            let rest = rest.as_flattened();
            dev.write_at(offset, rest)?;
            dev.sync()?;
            let at = offset
                .checked_add(rest.len() as u64)
                .ok_or(ContainerError::Geometry)?;
            dev.write_at(at, last)?;
            dev.sync()?;
            progress(next.checked_div(GROUPS_PER_GIB).unwrap_or(0));
        } else {
            dev.write_at(offset, blocks.as_flattened())?;
        }
    }
    Ok(())
}

/// Форма трьох обов'язкових об'єктів: (сторінок бази, сторінок журналу, де можуть бути кадри).
fn check_objects(sb: &Superblock) -> Result<(u32, u32), ContainerError> {
    let database = find(sb, object_kind::DATABASE)?;
    let wal = find(sb, object_kind::WAL)?;
    let doublewrite = find(sb, object_kind::DOUBLEWRITE)?;
    let database_pages = whole_pages(database.size).ok_or(ContainerError::Damaged)?;
    let wal_pages = capacity(&wal.extents);
    let doublewrite_pages = capacity(&doublewrite.extents);
    if (wal.size != 0 && wal.size != bytes(wal_pages))
        || doublewrite.size != bytes(doublewrite_pages)
        || doublewrite_pages < 2
        || capacity(&database.extents) == 0
        || wal_pages == 0
    {
        return Err(ContainerError::Damaged);
    }
    Ok((database_pages, if wal.size == 0 { 0 } else { wal_pages }))
}

fn anchor_extents(anchors: &Anchors) -> [Extent; 4] {
    anchors.all().map(|start| Extent { start, len: 1 })
}

const fn other(copy: AnchorCopy) -> AnchorCopy {
    match copy {
        AnchorCopy::A => AnchorCopy::B,
        AnchorCopy::B => AnchorCopy::A,
    }
}

/// Індекси всіх сторінок екстентів.
fn all_pages(extents: &[Extent]) -> Result<Vec<u32>, ContainerError> {
    media_pages(extents, 0, to_usize(capacity(extents)))
}

/// Індекси рівно `n` сторінок від `first`, або помилка.
fn media_pages(extents: &[Extent], first: u32, n: usize) -> Result<Vec<u32>, ContainerError> {
    let to = u32::try_from(n).ok().and_then(|n| first.checked_add(n));
    let to = to.ok_or(ContainerError::OutOfRange)?;
    let indexes: Vec<u32> = pages(extents, first, to).collect();
    if indexes.len() == n {
        Ok(indexes)
    } else {
        Err(ContainerError::OutOfRange)
    }
}

/// Журнал нового тома, сторінок: 1/16 смуги в межах 256 КіБ – 8 МіБ.
fn wal_base(blocks: u32) -> u32 {
    (blocks >> 4).clamp(64, 2048)
}

/// Подвійний запис, сторінок: маніфест і копії одного пакета.
fn doublewrite_pages(blocks: u32) -> u32 {
    (blocks >> 7).clamp(15, 252).saturating_add(1)
}

fn lane_blocks(lane: Lane, groups: u32) -> Result<u32, ContainerError> {
    u32::try_from(lane.blocks(groups)).map_err(|_| ContainerError::Geometry)
}

const fn bytes(pages: u32) -> u64 {
    (pages as u64).saturating_mul(PAGE as u64)
}

fn whole_pages(len: u64) -> Option<u32> {
    let pages = len.checked_div(PAGE as u64)?;
    u32::try_from(pages).ok().filter(|p| bytes(*p) == len)
}

pub(crate) fn to_usize(n: u32) -> usize {
    usize::try_from(n).unwrap_or(usize::MAX)
}

/// Помилка формату в контейнері — його помилка, а не «значення простору імен».
fn crypto(e: CryptoError) -> StoreError {
    match e {
        CryptoError::Entropy => StoreError::Crypto(e),
        CryptoError::UnsupportedVersion => ContainerError::Newer.into(),
        _ => ContainerError::Damaged.into(),
    }
}
