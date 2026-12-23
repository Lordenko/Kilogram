//! Ключі секретних чатів (інваріант 16): хто відкриває кільце, міняє його ключ і що робити, коли
//! чип мовчить.
//!
//! Комірка чипа одна на профіль: 0 — основний, k — прихований глибини k. Місце в чипі займає будь-який
//! профіль, щойно його відкрито, і завжди під усі комірки: інакше поява місця чи його розмір видали б
//! прихований (інваріант 6). Без чипа кільце тримається лише на keyring: стерте тоді захищене від
//! того, хто має базу, але не від того, хто має старі сторінки флешу й пароль.

use kg_crypto::{KeyKind, SlotIndex, chip_auth};
use kg_platform::{CELL_LEN, CELLS_LEN, CellsError, CellsKey};
use kg_secmem::SecretArray;
use kg_store::{Ring, RingKey, RingOpened};

use super::Vault;
use crate::{Host, Unlocked, VaultError};

/// Чим тримаються секретні чати профілю.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecretKeys {
    /// Частина ключа — у чипі: стерте не відновити й зі старих копій диска.
    Hard,
    /// Чипа немає чи в ньому немає місця: стерте відновить той, хто має старі копії диска й пароль.
    Soft,
    /// Чип є в ключі, але мовчить: секретних чатів зараз не прочитати.
    Silent,
}

/// Кільце відкритого профілю.
pub(crate) struct Secrets {
    pub(crate) ring: Option<Ring>,
    pub(crate) keys: SecretKeys,
    /// Чати були, а ключ у чипі стерто: про таке кажуть уголос.
    pub(crate) lost: bool,
    /// Звідки береться місце в чипі: `hdr_salt`.
    place: [u8; CELL_LEN],
}

impl Secrets {
    pub(super) const fn closed(place: [u8; CELL_LEN]) -> Self {
        Self {
            ring: None,
            keys: SecretKeys::Silent,
            lost: false,
            place,
        }
    }
}

/// Комірка чипа.
enum Chip {
    /// Її значення.
    Value(SecretArray<CELL_LEN>),
    /// Місця не було, тож воно нове: попереднє значення стерто.
    New(SecretArray<CELL_LEN>),
    /// Свого там немає й не буде: на нашому місці чуже або чип заповнено.
    Taken,
    /// Невідомо.
    Silent,
}

impl Chip {
    const fn value(&self) -> Option<&SecretArray<CELL_LEN>> {
        match self {
            Self::Value(value) | Self::New(value) => Some(value),
            Self::Taken | Self::Silent => None,
        }
    }
}

const fn cell_of(slot: SlotIndex) -> u8 {
    match slot.hidden_depth() {
        Some(depth) => depth,
        None => 0,
    }
}

impl<H: Host> Vault<H> {
    /// Відкриває кільце, а як його немає — створює. Профіль відкривається за будь-якої відповіді:
    /// через чип без решти даних людина лишитись не може.
    pub(super) fn open_ring(&mut self, unlocked: &mut Unlocked<H::Device>) {
        if self.find_ring(unlocked).is_err() {
            unlocked.secrets.ring = None;
            unlocked.secrets.keys = SecretKeys::Silent;
        }
    }

    fn find_ring(&mut self, unlocked: &mut Unlocked<H::Device>) -> Result<(), VaultError> {
        let chip = self.read_chip(unlocked)?;
        let state = unlocked.own.db.ring_state()?;
        if state.is_some() {
            match reopen(unlocked, chip.value())? {
                RingOpened::Open(ring) => {
                    let hard = unlocked
                        .own
                        .db
                        .ring_state()?
                        .is_some_and(|state| state.hard);
                    unlocked.secrets.ring = Some(ring);
                    unlocked.secrets.keys = keys(hard);
                    if !hard && chip.value().is_some() {
                        // Чип з'явився вже після кільця. Не вийшло — лишається, як було.
                        let _ = self.change_ring(unlocked, chip);
                    }
                    return Ok(());
                }
                RingOpened::NoChip if matches!(chip, Chip::Silent) => return Ok(()),
                RingOpened::NoChip | RingOpened::Lost => {
                    unlocked.secrets.lost = unlocked.own.db.has_secret_chats()?;
                }
            }
        }
        self.new_ring(unlocked, chip)
    }

    fn new_ring(
        &mut self,
        unlocked: &mut Unlocked<H::Device>,
        chip: Chip,
    ) -> Result<(), VaultError> {
        let root = self.random_key()?;
        unlocked.update_keys(|keys| Ok(keys.insert(KeyKind::RING, 0, root.expose())?))?;
        let mut value = None;
        if chip.value().is_some() {
            // Те, що в комірці зараз, міг знати той, хто читав її за попереднього профілю.
            let fresh = self.random_key()?;
            if self.write_chip(unlocked, &fresh).is_ok() {
                value = Some(fresh);
            }
        }
        let key = RingKey {
            root: root.expose(),
            chip: value.as_ref().map(SecretArray::expose),
        };
        let ring = unlocked
            .own
            .db
            .create_ring(key, &mut *self.rng, &self.arena)?;
        unlocked.secrets.ring = Some(ring);
        unlocked.secrets.keys = keys(value.is_some());
        Ok(())
    }

    /// Стирає ключі стертих повідомлень, якщо такі є. Коли це робити, вирішує ядро: чип зношується
    /// від записів. `false` — нічого стирати.
    ///
    /// # Errors
    /// [`VaultError::Chip`] — чип відмовив: стерте ще можна відновити, а повтор доробить; помилка
    /// бази.
    pub fn burn_secrets(&mut self, unlocked: &mut Unlocked<H::Device>) -> Result<bool, VaultError> {
        if unlocked.secrets.ring.is_none() {
            return Ok(false);
        }
        let state = unlocked.own.db.ring_state()?.ok_or(VaultError::Damaged)?;
        if !state.half && !unlocked.own.db.has_dead_cells()? {
            return Ok(false);
        }
        let mut chip = self.read_chip(unlocked)?;
        if state.half {
            // Котрий ключ діє, каже лише чип: доки він мовчить, нового кільця поверх не класти.
            match reopen(unlocked, chip.value())? {
                RingOpened::Open(ring) => {
                    unlocked.secrets.ring = Some(ring);
                    if !unlocked.own.db.has_dead_cells()? {
                        return Ok(true);
                    }
                }
                RingOpened::NoChip | RingOpened::Lost if matches!(chip, Chip::Silent) => {
                    return Err(VaultError::Chip(CellsError::Unavailable));
                }
                // Чип забув обидва ключі, але саме кільце ще в пам'яті: запечатати заново.
                RingOpened::NoChip | RingOpened::Lost => {}
            }
        }
        if state.hard && matches!(chip, Chip::Silent) {
            return Err(VaultError::Chip(CellsError::Unavailable));
        }
        if matches!(chip, Chip::Taken) {
            chip = Chip::Silent;
        }
        self.change_ring(unlocked, chip)?;
        Ok(true)
    }

    /// Нове кільце замість того, що в пам'яті, під новим ключем.
    fn change_ring(
        &mut self,
        unlocked: &mut Unlocked<H::Device>,
        chip: Chip,
    ) -> Result<(), VaultError> {
        // Корінь міняється, коли чипа немає або щойно не було: інакше старе кільце, яке тримав лише
        // keyring, відкривалось би й далі.
        let hard = unlocked
            .own
            .db
            .ring_state()?
            .is_some_and(|state| state.hard);
        let fresh = match chip.value() {
            Some(_) => Some(self.random_key()?),
            None => None,
        };
        let old = root_of(unlocked, &self.arena)?;
        let root = if hard && fresh.is_some() {
            None
        } else {
            Some(self.random_key()?)
        };
        let key = RingKey {
            root: root.as_ref().unwrap_or(&old).expose(),
            chip: fresh.as_ref().map(SecretArray::expose),
        };
        let ring = unlocked.secrets.ring.as_ref().ok_or(VaultError::Damaged)?;
        let db = &mut unlocked.own.db;
        let next = db.prepare_burn(ring, key, &mut *self.rng, &self.arena)?;
        if let Some(fresh) = &fresh {
            self.write_chip(unlocked, fresh).map_err(VaultError::Chip)?;
        }
        if let Some(root) = &root {
            unlocked.update_keys(|keys| Ok(keys.insert(KeyKind::RING, 0, root.expose())?))?;
        }
        // Ключ уже новий, тож діє нове кільце, хай що скаже база далі: під ключами старого, яких
        // там немає, після наступного відкриття нічого б не прочитати.
        unlocked.secrets.ring = Some(next);
        unlocked.secrets.keys = keys(fresh.is_some());
        Ok(unlocked.own.db.finish_burn()?)
    }

    fn random_key(&mut self) -> Result<SecretArray<CELL_LEN>, VaultError> {
        let mut key = self.arena.array::<CELL_LEN>()?;
        self.rng.fill(key.expose_mut())?;
        Ok(key)
    }

    fn auth(&self, unlocked: &Unlocked<H::Device>) -> Result<SecretArray<CELL_LEN>, VaultError> {
        let mut auth = self.arena.array::<CELL_LEN>()?;
        chip_auth(unlocked.cont_seed.expose(), auth.expose_mut())?;
        Ok(auth)
    }

    /// Читає комірку профілю, а як місця в чипі ще немає — займає його.
    fn read_chip(&mut self, unlocked: &Unlocked<H::Device>) -> Result<Chip, VaultError> {
        let auth = self.auth(unlocked)?;
        let key = CellsKey {
            place: &unlocked.secrets.place,
            auth: auth.expose(),
        };
        let cell = cell_of(unlocked.slot);
        let mut value = self.arena.array::<CELL_LEN>()?;
        let mut read = |host: &H| again(|| host.cells().read(key, cell, value.expose_mut()));
        match read(&self.host) {
            Ok(()) => return Ok(Chip::Value(value)),
            Err(CellsError::Foreign) => return Ok(Chip::Taken),
            Err(CellsError::Unavailable | CellsError::Failed | CellsError::Full) => {
                return Ok(Chip::Silent);
            }
            Err(CellsError::Gone) => {}
        }
        let mut noise = self.arena.array::<CELLS_LEN>()?;
        self.rng.fill(noise.expose_mut())?;
        match self.host.cells().create(key, noise.expose()) {
            // Місця немає — це відповідь, а не мовчання: чати, чий ключ зник, уже не повернуться.
            Err(CellsError::Foreign | CellsError::Full) => return Ok(Chip::Taken),
            Err(_) => return Ok(Chip::Silent),
            Ok(()) => {}
        }
        Ok(match read(&self.host) {
            Ok(()) => Chip::New(value),
            Err(_) => Chip::Silent,
        })
    }

    fn write_chip(
        &self,
        unlocked: &Unlocked<H::Device>,
        value: &SecretArray<CELL_LEN>,
    ) -> Result<(), CellsError> {
        let auth = self.auth(unlocked).map_err(|_| CellsError::Failed)?;
        let key = CellsKey {
            place: &unlocked.secrets.place,
            auth: auth.expose(),
        };
        let cell = cell_of(unlocked.slot);
        again(|| self.host.cells().write(key, cell, value.expose()))
    }

    /// Шум замість комірок усіх, хто глибший за `depth`: їхні слоти щойно стерто. Чип, який цього не
    /// зробив, нічого не псує: без слота комірка нічого не відкриває.
    pub(super) fn forget_deeper(&mut self, unlocked: &Unlocked<H::Device>) {
        let from = cell_of(unlocked.slot);
        for slot in SlotIndex::all().filter(|slot| cell_of(*slot) > from) {
            let forgotten = self.random_key().and_then(|noise| {
                let auth = self.auth(unlocked)?;
                let key = CellsKey {
                    place: &unlocked.secrets.place,
                    auth: auth.expose(),
                };
                let cells = self.host.cells();
                cells
                    .write(key, cell_of(slot), noise.expose())
                    .map_err(VaultError::Chip)
            });
            if forgotten.is_err() {
                return;
            }
        }
    }
}

/// Чип буває зайнятий кимось іншим: одна відмова ще нічого не каже.
fn again(mut ask: impl FnMut() -> Result<(), CellsError>) -> Result<(), CellsError> {
    match ask() {
        Err(CellsError::Failed) => ask(),
        done => done,
    }
}

const fn keys(hard: bool) -> SecretKeys {
    if hard {
        SecretKeys::Hard
    } else {
        SecretKeys::Soft
    }
}

fn root_of<D>(
    unlocked: &mut Unlocked<D>,
    arena: &kg_secmem::Arena,
) -> Result<SecretArray<CELL_LEN>, VaultError>
where
    D: kg_store::Device + Send + 'static,
{
    let mut root = arena.array::<CELL_LEN>()?;
    let (_, keys) = unlocked.parts()?;
    let own = keys.get(KeyKind::RING, 0).ok_or(VaultError::Damaged)?;
    root.expose_mut().copy_from_slice(own);
    Ok(root)
}

/// Відкриває кільце з бази тим, що кажуть keyring і чип.
fn reopen<D>(
    unlocked: &mut Unlocked<D>,
    chip: Option<&SecretArray<CELL_LEN>>,
) -> Result<RingOpened, VaultError>
where
    D: kg_store::Device + Send + 'static,
{
    let arena = unlocked.arena.clone();
    let Ok(root) = root_of(unlocked, &arena) else {
        return Ok(RingOpened::Lost);
    };
    let key = RingKey {
        root: root.expose(),
        chip: chip.map(SecretArray::expose),
    };
    Ok(unlocked.own.db.open_ring(key, &arena)?)
}
