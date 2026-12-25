//! Платформа в пам'яті зі збоєм живлення на будь-якому кроці: файли й контейнер — один журнал, тож
//! видно саме порядок між ними. Обірвані записи всередині контейнера перевіряє `kg-store`.
#![allow(clippy::indexing_slicing, clippy::arithmetic_side_effects)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use kg_crypto::{Argon2Params, BLOCK_LEN, CryptoError, Entropy, HEADER_LEN};
use kg_platform::{
    BootTime, CELL_LEN, CELLS_LEN, CellsError, CellsKey, Half, HardwareCells, HardwareKey,
    HardwareKeyError, PASSWORD_HASH_LEN, PEPPER_LEN, PepperKind, SEED_LEN, SEEDS_LEN,
};
use kg_secmem::Arena;
use kg_store::{Device, DeviceError, DeviceOp, StoreError};

use crate::{Host, HostError, NewPassword, Password, SmallFile, Vault, VaultError};

type Block = [u8; BLOCK_LEN];

pub(crate) struct Rng(pub(crate) u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
}

impl Entropy for Rng {
    fn fill(&mut self, out: &mut [u8]) -> Result<(), CryptoError> {
        for chunk in out.chunks_mut(8) {
            let bytes = self.next().to_le_bytes();
            chunk.copy_from_slice(&bytes[..chunk.len()]);
        }
        Ok(())
    }
}

/// Блоки, яких не писали, — шум від номера: гігабайт не зберігається.
#[derive(Clone, Default)]
pub(crate) struct Image {
    blocks: HashMap<u64, Arc<Block>>,
    pub(crate) len: u64,
}

impl Image {
    fn block(&self, number: u64) -> Arc<Block> {
        self.blocks.get(&number).cloned().unwrap_or_else(|| {
            let mut block = [0; BLOCK_LEN];
            Rng(!number).fill(&mut block).unwrap();
            Arc::new(block)
        })
    }
}

#[derive(Clone)]
pub(crate) struct World {
    pub(crate) header: Option<Vec<u8>>,
    pub(crate) attempts: Option<Vec<u8>>,
    pub(crate) lock_look: Option<Vec<u8>>,
    pub(crate) container: Option<Image>,
    /// Несинхронізовані записи: номер і що там було.
    pending: Vec<(u64, Option<Arc<Block>>)>,
    pub(crate) steps: usize,
    /// Крок, на якому зникає живлення; далі не вдається нічого.
    pub(crate) fail_at: Option<usize>,
    pub(crate) time: BootTime,
    pub(crate) pepper: PepperKind,
    pub(crate) hardware_fails: bool,
    /// Видалення контейнера не вдається.
    pub(crate) fail_removal: bool,
    pub(crate) unreadable: Option<SmallFile>,
    /// Чип не дає затерти зерна.
    pub(crate) forget_fails: bool,
    /// Місце й зерна ключів перцю.
    pub(crate) seeds: Option<([u8; 32], [u8; SEEDS_LEN])>,
    pub(crate) chip: Chip,
    seed: u64,
}

/// Чип із комірками: сам диск про них не знає.
#[derive(Clone, Default)]
pub(crate) struct Chip {
    pub(crate) exists: bool,
    /// Відмовляє в записі, але читається.
    pub(crate) stuck: bool,
    /// Нового місця не дає.
    pub(crate) full: bool,
    /// Місце, пароль і комірки.
    pub(crate) cells: Option<([u8; 32], [u8; 32], Vec<u8>)>,
}

impl World {
    fn tick(&mut self) -> bool {
        let alive = self.fail_at.is_none_or(|at| self.steps < at);
        self.steps += 1;
        alive
    }

    /// Живлення повернулось. `keep` — усе несинхронізоване дійшло; інакше — ніщо.
    pub(crate) fn reboot(&mut self, keep: bool) {
        let pending = std::mem::take(&mut self.pending);
        if let Some(image) = self.container.as_mut().filter(|_| !keep) {
            for (number, old) in pending.into_iter().rev() {
                match old {
                    Some(old) => image.blocks.insert(number, old),
                    None => image.blocks.remove(&number),
                };
            }
        }
        self.fail_at = None;
        self.time.boot[0] += 1;
        self.time.millis = 1000;
    }
}

#[derive(Clone)]
pub(crate) struct TestHost(Arc<Mutex<World>>);

impl TestHost {
    pub(crate) fn new(seed: u64) -> Self {
        Self::of(World {
            header: None,
            attempts: None,
            lock_look: None,
            container: None,
            pending: Vec::new(),
            steps: 0,
            fail_at: None,
            time: BootTime {
                boot: [1; 16],
                millis: 1000,
            },
            pepper: PepperKind::None,
            hardware_fails: false,
            fail_removal: false,
            unreadable: None,
            forget_fails: false,
            seeds: None,
            chip: Chip::default(),
            // Лічильник хоста росте, тож сусідні числа дали б двом тестам ті самі ключі, і пошук у
            // пам'яті знайшов би чужий відкритий (`AUDIT.md` W32).
            seed: seed << 20,
        })
    }

    pub(crate) fn of(world: World) -> Self {
        Self(Arc::new(Mutex::new(world)))
    }

    pub(crate) fn world(&self) -> MutexGuard<'_, World> {
        self.0.lock().unwrap()
    }

    pub(crate) fn pass(&self, seconds: u64) {
        self.world().time.millis += seconds * 1000;
    }

    fn file(world: &mut World, file: SmallFile) -> &mut Option<Vec<u8>> {
        match file {
            SmallFile::Header => &mut world.header,
            SmallFile::Attempts => &mut world.attempts,
            SmallFile::LockLook => &mut world.lock_look,
        }
    }
}

const DEAD: HostError = HostError::Os(5);

impl HardwareKey for TestHost {
    fn kind(&self) -> PepperKind {
        self.world().pepper
    }

    fn is_ready(&self) -> bool {
        !self.world().hardware_fails
    }

    fn create(&self, place: &[u8; 32], seeds: &[u8; SEEDS_LEN]) -> Result<(), HardwareKeyError> {
        let mut world = self.world();
        if !world.tick() || world.hardware_fails {
            return Err(HardwareKeyError::Failed);
        }
        if world.chip.full {
            return Err(HardwareKeyError::Full);
        }
        world.seeds = Some((*place, *seeds));
        Ok(())
    }

    fn pepper(
        &self,
        place: &[u8; 32],
        half: Half,
        p: &[u8; PASSWORD_HASH_LEN],
        out: &mut [u8; PEPPER_LEN],
    ) -> Result<(), HardwareKeyError> {
        let world = self.world();
        if world.hardware_fails {
            return Err(HardwareKeyError::Failed);
        }
        let seeds = world.seeds.filter(|(own, _)| own == place);
        let (_, seeds) = seeds.ok_or(HardwareKeyError::Gone)?;
        let seed = &seeds[half.offset()..][..SEED_LEN];
        *out = std::array::from_fn(|i| p[i] ^ seed[i % SEED_LEN]);
        Ok(())
    }

    fn forget(
        &self,
        place: &[u8; 32],
        half: Half,
        noise: &[u8; SEED_LEN],
    ) -> Result<(), HardwareKeyError> {
        let mut world = self.world();
        if !world.tick() || world.hardware_fails || world.forget_fails {
            return Err(HardwareKeyError::Failed);
        }
        let seeds = world.seeds.as_mut().filter(|(own, _)| own == place);
        let (_, seeds) = seeds.ok_or(HardwareKeyError::Gone)?;
        seeds[half.offset()..][..SEED_LEN].copy_from_slice(noise);
        Ok(())
    }

    fn places(&self) -> Result<usize, HardwareKeyError> {
        let world = self.world();
        Ok(usize::from(world.seeds.is_some()) + usize::from(world.chip.cells.is_some()))
    }

    fn free_places(&self, agreed: usize) -> Result<(), HardwareKeyError> {
        if self.places()? != agreed {
            return Err(HardwareKeyError::Failed);
        }
        let mut world = self.world();
        world.seeds = None;
        world.chip.cells = None;
        Ok(())
    }

    fn destroy(&self, place: &[u8; 32]) -> Result<(), HardwareKeyError> {
        let mut world = self.world();
        if !world.tick() || world.hardware_fails {
            return Err(HardwareKeyError::Failed);
        }
        world.seeds.take_if(|(own, _)| own == place);
        Ok(())
    }
}

impl TestHost {
    fn cell<T>(
        &self,
        key: CellsKey<'_>,
        cell: u8,
        write: bool,
        work: impl FnOnce(&mut [u8]) -> T,
    ) -> Result<T, CellsError> {
        let mut world = self.world();
        if !world.chip.exists {
            return Err(CellsError::Unavailable);
        }
        if write && (!world.tick() || world.chip.stuck) {
            return Err(CellsError::Failed);
        }
        let (place, auth, cells) = world.chip.cells.as_mut().ok_or(CellsError::Gone)?;
        if place != key.place || auth != key.auth {
            return Err(CellsError::Foreign);
        }
        let at = usize::from(cell) * CELL_LEN;
        Ok(work(&mut cells[at..at + CELL_LEN]))
    }
}

impl HardwareCells for TestHost {
    fn create(&self, key: CellsKey<'_>, noise: &[u8; CELLS_LEN]) -> Result<(), CellsError> {
        let mut world = self.world();
        if !world.chip.exists {
            return Err(CellsError::Unavailable);
        }
        if !world.tick() {
            return Err(CellsError::Failed);
        }
        if world.chip.full {
            return Err(CellsError::Full);
        }
        world.chip.cells = Some((*key.place, *key.auth, noise.to_vec()));
        Ok(())
    }

    fn read(
        &self,
        key: CellsKey<'_>,
        cell: u8,
        out: &mut [u8; CELL_LEN],
    ) -> Result<(), CellsError> {
        self.cell(key, cell, false, |own| out.copy_from_slice(own))
    }

    fn write(&self, key: CellsKey<'_>, cell: u8, value: &[u8; CELL_LEN]) -> Result<(), CellsError> {
        self.cell(key, cell, true, |own| own.copy_from_slice(value))
    }

    fn destroy(&self, place: &[u8; 32]) -> Result<(), CellsError> {
        let mut world = self.world();
        if !world.chip.exists {
            return Err(CellsError::Unavailable);
        }
        if !world.tick() {
            return Err(CellsError::Failed);
        }
        world.chip.cells.take_if(|(own, ..)| own == place);
        Ok(())
    }
}

impl Host for TestHost {
    type Device = Disk;

    fn cells(&self) -> &dyn HardwareCells {
        self
    }

    fn hardware_key(&self) -> &dyn HardwareKey {
        self
    }

    fn boot_time(&self) -> Option<BootTime> {
        Some(self.world().time)
    }

    fn entropy(&self) -> Box<dyn Entropy + Send> {
        let mut world = self.world();
        world.seed += 1;
        Box::new(Rng(world.seed << 20))
    }

    fn read_small(&self, file: SmallFile, out: &mut [u8]) -> Result<bool, HostError> {
        let mut world = self.world();
        if world.unreadable == Some(file) {
            return Err(DEAD);
        }
        let Some(bytes) = Self::file(&mut world, file) else {
            return Ok(false);
        };
        if bytes.len() != out.len() {
            return Err(HostError::WrongLength);
        }
        out.copy_from_slice(bytes);
        Ok(true)
    }

    fn replace_header(&self, bytes: &[u8; HEADER_LEN]) -> Result<bool, HostError> {
        let mut world = self.world();
        if !world.tick() {
            return Err(DEAD);
        }
        world.header = Some(bytes.to_vec());
        Ok(true)
    }

    fn replace_attempts(&self, bytes: &[u8]) -> Result<(), HostError> {
        let mut world = self.world();
        if !world.tick() {
            return Err(DEAD);
        }
        world.attempts = Some(bytes.to_vec());
        Ok(())
    }

    fn remove_header(&self) -> Result<bool, HostError> {
        let mut world = self.world();
        if !world.tick() {
            return Err(DEAD);
        }
        world.header = None;
        Ok(true)
    }

    fn remove_attempts(&self) -> Result<(), HostError> {
        let mut world = self.world();
        if !world.tick() {
            return Err(DEAD);
        }
        world.attempts = None;
        Ok(())
    }

    fn replace_lock_look(&self, bytes: &[u8]) -> Result<(), HostError> {
        let mut world = self.world();
        if !world.tick() {
            return Err(DEAD);
        }
        world.lock_look = Some(bytes.to_vec());
        Ok(())
    }

    fn remove_lock_look(&self) -> Result<(), HostError> {
        let mut world = self.world();
        if !world.tick() {
            return Err(DEAD);
        }
        world.lock_look = None;
        Ok(())
    }

    fn create_container(
        &self,
        fill: &mut dyn FnMut(&mut Disk) -> Result<(), StoreError>,
    ) -> Result<(), VaultError> {
        if self.world().container.is_some() {
            return Err(HostError::Exists.into());
        }
        // Справжнє наповнення — гігабайт шуму, і його перевіряють `kg-store` і `tests/linux.rs`.
        let _ = fill;
        let mut world = self.world();
        if !world.tick() {
            return Err(DEAD.into());
        }
        world.container = Some(Image {
            len: kg_crypto::container_len(kg_crypto::MIN_GROUPS).unwrap(),
            ..Image::default()
        });
        Ok(())
    }

    fn open_container(&self) -> Result<Option<Disk>, HostError> {
        let exists = self.world().container.is_some();
        Ok(exists.then(|| Disk(Arc::clone(&self.0))))
    }

    fn remove_container(&self) -> Result<(), HostError> {
        if self.world().fail_removal {
            return Err(DEAD);
        }
        let mut world = self.world();
        if !world.tick() {
            return Err(DEAD);
        }
        world.container = None;
        world.pending.clear();
        Ok(())
    }
}

pub(crate) struct Disk(Arc<Mutex<World>>);

impl Disk {
    fn world(&self) -> MutexGuard<'_, World> {
        self.0.lock().unwrap()
    }
}

const fn dead(op: DeviceOp) -> DeviceError {
    DeviceError { op, code: 5 }
}

impl Device for Disk {
    fn size(&self) -> Result<u64, DeviceError> {
        let world = self.world();
        let image = world.container.as_ref().ok_or(dead(DeviceOp::Size))?;
        Ok(image.len)
    }

    fn read_at(&self, offset: u64, out: &mut [u8]) -> Result<(), DeviceError> {
        let world = self.world();
        let image = world.container.as_ref().ok_or(dead(DeviceOp::Read))?;
        out.copy_from_slice(&*image.block(offset / BLOCK_LEN as u64));
        Ok(())
    }

    fn write_at(&mut self, offset: u64, data: &[u8]) -> Result<(), DeviceError> {
        let mut world = self.world();
        let (blocks, rest) = data.as_chunks::<BLOCK_LEN>();
        assert!(rest.is_empty());
        for (number, block) in (offset / BLOCK_LEN as u64..).zip(blocks) {
            if !world.tick() {
                return Err(dead(DeviceOp::Write));
            }
            let image = world.container.as_mut().ok_or(dead(DeviceOp::Write))?;
            let old = image.blocks.insert(number, Arc::new(*block));
            world.pending.push((number, old));
        }
        Ok(())
    }

    fn sync(&mut self) -> Result<(), DeviceError> {
        let mut world = self.world();
        if !world.tick() {
            return Err(dead(DeviceOp::Sync));
        }
        world.pending.clear();
        Ok(())
    }

    fn set_len(&mut self, len: u64) -> Result<(), DeviceError> {
        let _ = len;
        Err(dead(DeviceOp::SetLen))
    }
}

thread_local! {
    /// Арена потоку, який перебирає збої: створити нову на кожному кроці — дорожче за сам крок.
    static OWN: std::cell::RefCell<Option<Arena>> = const { std::cell::RefCell::new(None) };
}

/// Далі всі сховища цього потоку живуть в одній арені: одночасно відкрите — лише одне.
pub(crate) fn share_arena() {
    let new = arena();
    OWN.set(Some(new));
}

pub(crate) fn arena() -> Arena {
    new_arena(crate::ARENA_CAPACITY)
}

/// Заблокованої пам'яті процес має 8 МіБ, а тести йдуть у багато потоків: бракує — чекаємо, доки
/// інший тест віддасть свою.
fn new_arena(capacity: usize) -> Arena {
    if let Some(own) = OWN.with_borrow(Clone::clone) {
        return own;
    }
    for _ in 0..600 {
        if let Ok(arena) = Arena::new(capacity) {
            return arena;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    Arena::new(capacity).unwrap()
}

pub(crate) fn vault(host: &TestHost) -> Vault<TestHost> {
    Vault::new(host.clone(), arena())
}

/// Найлегші параметри, які приймає формат.
pub(crate) fn params() -> Argon2Params {
    Argon2Params::new(kg_crypto::MIN_M_KIB, 2, 1).unwrap()
}

/// Арена на один пароль.
fn password_arena() -> Arena {
    new_arena(32 * 1024)
}

pub(crate) fn password(input: &str) -> Password {
    Password::new(&password_arena(), input).unwrap()
}

pub(crate) fn new_password(input: &str) -> NewPassword {
    NewPassword::new(&password_arena(), input, PepperKind::None).unwrap()
}

/// Чи є в пам'яті процесу `masked ^ mask`. Шаблон — під XOR, щоб сам пошук не дав збігу.
#[cfg(target_os = "linux")]
pub(crate) fn memory_hits(masked: &[u8], mask: u8) -> Vec<String> {
    use std::os::unix::fs::FileExt;

    let maps = std::fs::read_to_string("/proc/self/maps").unwrap();
    let mem = std::fs::File::open("/proc/self/mem").unwrap();
    let mut chunk = vec![0u8; 1 << 20];
    let mut hits = Vec::new();
    for line in maps.lines() {
        let mut parts = line.split_whitespace();
        let (Some(range), Some(perms)) = (parts.next(), parts.next()) else {
            continue;
        };
        if !perms.starts_with("rw") {
            continue;
        }
        let (from, to) = range.split_once('-').unwrap();
        let hex = |s| u64::from_str_radix(s, 16).unwrap();
        let (mut at, to) = (hex(from), hex(to));
        while at < to {
            let len = usize::try_from((to - at).min(chunk.len() as u64)).unwrap();
            let buf = &mut chunk[..len];
            if mem.read_exact_at(buf, at).is_err() {
                // Захисна сторінка стека лежить у тій самій ділянці (`AUDIT.md` W261).
                for (page, at) in buf.chunks_mut(4096).zip((at..).step_by(4096)) {
                    if mem.read_exact_at(page, at).is_err() {
                        page.fill(0);
                    }
                }
            }
            let found = buf
                .windows(masked.len())
                .any(|w| w.iter().zip(masked).all(|(x, m)| x ^ mask == *m));
            if found {
                hits.push(line.to_owned());
            }
            // Буфер читає й сам себе: без стирання його вміст дав би збіг.
            buf.fill(0);
            at += len as u64;
        }
    }
    hits
}
