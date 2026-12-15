//! Створення сховища, перевірка пароля, відкриття профілю, зміна пароля.

use std::fmt;

use kg_crypto::{
    ATTEMPTS_LEN, Argon2Params, CryptoError, Entropy, GROUPS_PER_GIB, HEADER_LEN, HeaderPrefix,
    KEYRING_BODY_LEN, KeyKind, KeyringBody, Lane, RECORD_LEN, SlotIndex, SlotMask, SlotRecord,
    container_len, derive_kek, derive_password_hash, new_header, open_slots, parse_record,
    read_prefix, seal_slot, write_profile_record,
};
use kg_platform::{HardwareKeyError, PepperKind};
use kg_secmem::{Arena, SecretArray};
use kg_store::{Container, Session, VolumeId};

use crate::throttle::Throttle;
use crate::{Host, HostError, NewPassword, Password, SmallFile, Unlocked, VaultError};

/// Розміри контейнера на вибір, ГіБ; 1 — лише Android (рішення власника 15/12/2026).
pub const GIB_LEVELS: [u32; 6] = [1, 2, 4, 8, 16, 32];

/// Рядків кешу місць контейнера: 64 КіБ арени.
const CACHE_LINES: usize = 256;

/// Спроб підібрати MK із вільними якорями. У наполовину зайнятій смузі одна вдається раз на
/// шістнадцять, тож стільки невдач — зламана ентропія, а не випадок.
const MK_TRIES: usize = 1024;

/// Розмір контейнера за замовчуванням: найбільший рівень у межах чверті вільного місця, інакше
/// найменший дозволений. `None` — не влазить і він.
#[must_use]
pub fn suggested_gib(free: u64, min: u32) -> Option<u32> {
    let fits = |gib: &u32, free: u64| {
        let groups = gib.checked_mul(GROUPS_PER_GIB);
        groups.is_some_and(|g| container_len(g).is_ok_and(|len| len <= free))
    };
    let mut levels = GIB_LEVELS.iter().filter(|gib| **gib >= min);
    let smallest = levels.clone().find(|gib| fits(gib, free));
    levels
        .rfind(|gib| fits(gib, free >> 2))
        .or(smallest)
        .copied()
}

/// Сховище на диску й усе, що про нього відомо без пароля.
pub struct Vault<H> {
    host: H,
    arena: Arena,
    rng: Box<dyn Entropy + Send>,
    throttle: Throttle,
}

impl<H> fmt::Debug for Vault<H> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Vault(..)")
    }
}

/// Пароль, що щось відкрив. Що саме — з ядра не виходить: ні номер, ні вид слота (інваріант 6).
/// Далі — [`Vault::open`].
pub struct Checked {
    slot: SlotIndex,
    record: SecretArray<RECORD_LEN>,
}

impl fmt::Debug for Checked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Checked(..)")
    }
}

/// Пароль змінено.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PasswordChanged {
    /// Чи затерто старий заголовок. Ні — старий пароль ще відкриває його залишок на диску.
    pub old_wiped: bool,
}

impl<H: Host> Vault<H> {
    /// Бере каталог платформи. Арена — щонайменше [`crate::ARENA_CAPACITY`], створена до першої
    /// бази.
    #[must_use]
    pub fn new(host: H, arena: Arena) -> Self {
        let mut file = [0; ATTEMPTS_LEN];
        let found = host.read_small(SmallFile::Attempts, &mut file) == Ok(true);
        // Заголовок, що не читається, теж заголовок.
        let exists = host.read_small(SmallFile::Header, &mut [0; HEADER_LEN]) != Ok(false);
        let throttle = Throttle::new(found.then_some(&file), exists, host.boot_time());
        let rng = host.entropy();
        let vault = Self {
            host,
            arena,
            rng,
            throttle,
        };
        if exists && found && vault.throttle.encode() != file {
            vault.save_attempts();
        }
        vault
    }

    /// Платформа.
    #[must_use]
    pub const fn host(&self) -> &H {
        &self.host
    }

    /// Чи є сховище.
    ///
    /// # Errors
    /// [`VaultError::Host`] — заголовок є, але не читається.
    pub fn exists(&self) -> Result<bool, VaultError> {
        let found = self
            .host
            .read_small(SmallFile::Header, &mut [0; HEADER_LEN])?;
        Ok(found)
    }

    /// Створює сховище з основним профілем і відкриває його. Заголовок пишеться останнім: доки
    /// його немає, сховища теж немає, а контейнер, що лишився від обірваної спроби, мертвий — його
    /// MK не зберігся ніде. Тому такий тут видаляється.
    ///
    /// `progress` отримує кількість готових ГіБ.
    ///
    /// # Errors
    /// [`VaultError::Exists`]; [`VaultError::Size`]; помилки заліза, файлів і бази. Помилка запису
    /// заголовка може лишити сховище створеним: тоді [`exists`](Self::exists) каже так.
    pub fn create(
        &mut self,
        password: &NewPassword,
        params: Argon2Params,
        gib: u32,
        progress: &mut dyn FnMut(u32),
    ) -> Result<Unlocked<H::Device>, VaultError> {
        if self.exists()? {
            return Err(VaultError::Exists);
        }
        let groups = gib
            .checked_mul(GROUPS_PER_GIB)
            .filter(|_| GIB_LEVELS.contains(&gib))
            .ok_or(VaultError::Size)?;
        // Пароль — першим: не вистачить пам'яті чи заліза — гігабайти ще не писались.
        let pepper = self.host.hardware_key().kind();
        let prefix = HeaderPrefix::generate(pepper, params, &mut *self.rng)?;
        let mut header = [0; HEADER_LEN];
        new_header(&prefix, &mut *self.rng, &mut header)?;
        let kek = self.kek(&header, password.get())?;
        let mut cont_seed = self.arena.array::<32>()?;
        self.rng.fill(cont_seed.expose_mut())?;

        self.host.remove_container()?;
        let rng = &mut *self.rng;
        self.host
            .create_container(&mut |dev| Container::format(dev, groups, rng, progress))?;
        let session = self.session(cont_seed.expose(), Lane::MAIN)?;
        session.allow_alloc()?;
        let mut mk = self.arena.array::<32>()?;
        let mut tries = 0..MK_TRIES;
        loop {
            tries.next().ok_or(VaultError::Damaged)?;
            self.rng.fill(mk.expose_mut())?;
            if session.anchors_fit(mk.expose())? {
                break;
            }
        }
        let keyring = self.new_keyring()?;
        let volume = session.create_volume(mk.expose(), keyring.expose())?;
        let slot = SlotIndex::all().next().ok_or(VaultError::Damaged)?;
        let known_slots = SlotMask::EMPTY.with(slot);
        let unlocked = self.open_profile(
            session,
            Parts {
                volume,
                keyring,
                mk,
                slot,
                known_slots,
                new: true,
            },
        )?;

        let mut record = self.arena.array::<RECORD_LEN>()?;
        write_profile_record(
            known_slots,
            unlocked.mk.expose(),
            cont_seed.expose(),
            record.expose_mut(),
        );
        seal_slot(
            &mut header,
            slot,
            kek.expose(),
            record.expose(),
            &mut *self.rng,
        )?;
        // Лічильник — до заголовка: поруч із ним відсутній файл означав би затримку.
        self.throttle.succeeded();
        self.host.replace_attempts(&self.throttle.encode())?;
        self.host.replace_header(&header)?;
        Ok(unlocked)
    }

    /// Перевіряє пароль: один Argon2id, 16 ключів, 16 спроб — для будь-якого пароля. Блокує
    /// потік на секунди й не скасовується; що робити з відповіддю, якщо за цей час прийшов
    /// тригер блокування, вирішує ядро.
    ///
    /// # Errors
    /// [`VaultError::Wait`] — ще зарано; [`VaultError::WrongPassword`]; [`VaultError::NoVault`];
    /// [`VaultError::Newer`], [`VaultError::Damaged`]. Помилка без відповіді — залізо, пам'ять —
    /// спробою не рахується.
    pub fn check(&mut self, password: &Password) -> Result<Checked, VaultError> {
        let header = self.header()?;
        self.check_in(&header, password)
    }

    fn check_in(
        &mut self,
        header: &[u8; HEADER_LEN],
        password: &Password,
    ) -> Result<Checked, VaultError> {
        read_prefix(header)?;
        let mut record = self.arena.array::<RECORD_LEN>()?;
        self.throttle
            .begin(self.host.boot_time())
            .map_err(VaultError::Wait)?;
        self.save_attempts();
        let found = self
            .kek(header, password)
            .and_then(|kek| Ok(open_slots(header, kek.expose(), record.expose_mut())?));
        match found {
            Ok(found) => {
                self.throttle.succeeded();
                self.save_attempts();
                Ok(Checked {
                    slot: found.first,
                    record,
                })
            }
            Err(VaultError::Crypto(CryptoError::NoMatchingSlot)) => {
                Err(VaultError::WrongPassword {
                    erase: self.throttle.erase_due(),
                })
            }
            Err(e) => {
                self.throttle.undo();
                self.save_attempts();
                Err(e)
            }
        }
    }

    /// Відкриває профіль, знайдений паролем.
    ///
    /// # Errors
    /// [`VaultError::RolledBack`] — база порожня, хоч профіль уже працював; [`VaultError::Damaged`];
    /// [`VaultError::Newer`]; помилки файлів і бази.
    pub fn open(&mut self, checked: Checked) -> Result<Unlocked<H::Device>, VaultError> {
        let Checked { slot, record } = checked;
        let mut mk = self.arena.array::<32>()?;
        let (session, known_slots) = match parse_record(record.expose())? {
            SlotRecord::Profile(profile) => {
                mk.expose_mut().copy_from_slice(profile.mk);
                let lane = Lane::of_slot(slot);
                (self.session(profile.cont_seed, lane)?, profile.known_slots)
            }
            // Паролі-примуси цей код ще не створює (PR 7b).
            SlotRecord::Duress(_) => return Err(VaultError::Newer),
        };
        if !known_slots.contains(slot) {
            return Err(VaultError::Damaged);
        }
        let mut keyring = self.arena.array::<KEYRING_BODY_LEN>()?;
        let volume = session.open_volume(mk.expose(), keyring.expose_mut())?;
        let unlocked = self.open_profile(
            session,
            Parts {
                volume,
                keyring,
                mk,
                slot,
                known_slots,
                new: false,
            },
        )?;
        // Той самий заголовок — у свіжий файл: час створення й зміни файла тоді каже лише, коли
        // розблокували востаннє, а не коли змінили пароль. Не вийшло — профіль однаково відкрито.
        if let Ok(header) = self.header() {
            let _ = self.host.replace_header(&header);
        }
        Ok(unlocked)
    }

    /// Змінює пароль відкритого профілю. MK лишається тим самим — слот лише запечатується
    /// заново, — тож хто має старий заголовок і старий пароль, відкриє й нові дані.
    ///
    /// # Errors
    /// Як [`check`](Self::check) — для `current`, зокрема коли він відкриває інший профіль;
    /// [`VaultError::PasswordInUse`] — новий уже відкриває цей профіль чи той, про який він знає.
    /// Помилка [`VaultError::Host`] — діє старий або новий.
    pub fn change_password(
        &mut self,
        unlocked: &Unlocked<H::Device>,
        current: &Password,
        new: &NewPassword,
    ) -> Result<PasswordChanged, VaultError> {
        let mut header = self.header()?;
        let checked = self.check_in(&header, current)?;
        let ours = match parse_record(checked.record.expose())? {
            SlotRecord::Profile(p) => checked.slot == unlocked.slot && p.mk == unlocked.mk.expose(),
            SlotRecord::Duress(_) => false,
        };
        if !ours {
            return Err(VaultError::WrongPassword { erase: false });
        }
        let kek = self.kek(&header, new.get())?;
        let mut scratch = self.arena.array::<RECORD_LEN>()?;
        match open_slots(&header, kek.expose(), scratch.expose_mut()) {
            Err(CryptoError::NoMatchingSlot) => {}
            Err(e) => return Err(e.into()),
            // Збіг із невідомим слотом — це прихований профіль, про який відкритий не знає.
            // Відмова видала б його, тож пароль приймається, а відкриватиме менший слот.
            Ok(found) => {
                if SlotIndex::all()
                    .any(|i| found.all.contains(i) && unlocked.known_slots.contains(i))
                {
                    return Err(VaultError::PasswordInUse);
                }
            }
        }
        seal_slot(
            &mut header,
            unlocked.slot,
            kek.expose(),
            checked.record.expose(),
            &mut *self.rng,
        )?;
        let old_wiped = self.host.replace_header(&header)?;
        Ok(PasswordChanged { old_wiped })
    }

    /// Скільки ще чекати до наступної спроби.
    pub fn wait(&mut self) -> std::time::Duration {
        self.throttle.wait(self.host.boot_time())
    }

    /// Після скількох невдач стерти все. Число лежить відкрито: до пароля ядро читає лише те, що
    /// прочитає будь-хто з диском.
    #[must_use]
    pub fn erase_after(&self) -> Option<u32> {
        Some(self.throttle.erase_after()).filter(|n| *n != 0)
    }

    /// Вмикає чи вимикає стирання після `after` невдач. Лише з відкритого профілю.
    ///
    /// # Errors
    /// [`VaultError::Size`] — число поза [`crate::ERASE_AFTER_MIN`]…[`crate::ERASE_AFTER_MAX`];
    /// [`VaultError::Host`] — не записано, діє попереднє.
    pub fn set_erase_after(
        &mut self,
        _unlocked: &Unlocked<H::Device>,
        after: Option<u32>,
    ) -> Result<(), VaultError> {
        let previous = self.erase_after();
        if !self.throttle.set_erase_after(after) {
            return Err(VaultError::Size);
        }
        let saved = self.host.replace_attempts(&self.throttle.encode());
        if saved.is_err() {
            self.throttle.set_erase_after(previous);
        }
        Ok(saved?)
    }

    fn header(&self) -> Result<[u8; HEADER_LEN], VaultError> {
        let mut header = [0; HEADER_LEN];
        match self.host.read_small(SmallFile::Header, &mut header) {
            Ok(true) => Ok(header),
            Ok(false) => Err(VaultError::NoVault),
            Err(HostError::WrongLength) => Err(VaultError::Damaged),
            Err(e) => Err(e.into()),
        }
    }

    /// Не записався — рахуємо в пам'яті: повний диск не привід не пустити власника.
    fn save_attempts(&self) {
        let _ = self.host.replace_attempts(&self.throttle.encode());
    }

    /// KEK пароля для цього заголовка: Argon2id, перець заліза, HKDF.
    fn kek(
        &self,
        header: &[u8; HEADER_LEN],
        password: &Password,
    ) -> Result<SecretArray<32>, VaultError> {
        let prefix = read_prefix(header)?;
        let hardware = self.host.hardware_key();
        if hardware.kind() != prefix.pepper() {
            // Сховище з іншого пристрою або залізо зникло.
            return Err(HardwareKeyError::Unavailable.into());
        }
        let mut hash = self.arena.array::<32>()?;
        derive_password_hash(
            password.expose(),
            prefix.salt(),
            prefix.params(),
            hash.expose_mut(),
        )?;
        let mut pepper = self.arena.array::<32>()?;
        let pepper = match prefix.pepper() {
            PepperKind::None => None,
            _ => {
                hardware.pepper(hash.expose(), pepper.expose_mut())?;
                Some(pepper.expose())
            }
        };
        let mut kek = self.arena.array::<32>()?;
        derive_kek(header, hash.expose(), pepper, kek.expose_mut())?;
        Ok(kek)
    }

    fn session(&self, cont_seed: &[u8; 32], lane: Lane) -> Result<Session<H::Device>, VaultError> {
        // Заголовок є, а контейнера немає — його видалили повз застосунок.
        let device = self.host.open_container()?.ok_or(VaultError::Damaged)?;
        let rng = self.host.entropy();
        let container = Container::open(device, cont_seed, lane, &self.arena, CACHE_LINES, rng)?;
        Ok(Session::new(container))
    }

    /// Ключі нового профілю: база, медіа, налаштування, дизайни. Решта — коли з'являється.
    fn new_keyring(&mut self) -> Result<SecretArray<KEYRING_BODY_LEN>, VaultError> {
        let mut keyring = self.arena.array::<KEYRING_BODY_LEN>()?;
        let mut keys = KeyringBody::init_empty(keyring.expose_mut());
        let mut key = self.arena.array::<32>()?;
        for kind in [
            KeyKind::DB,
            KeyKind::MEDIA,
            KeyKind::PREFS,
            KeyKind::DESIGNS,
        ] {
            self.rng.fill(key.expose_mut())?;
            keys.insert(kind, 0, key.expose())?;
        }
        Ok(keyring)
    }

    /// Від відкритого тома — до робочої бази.
    fn open_profile(
        &self,
        session: Session<H::Device>,
        mut parts: Parts,
    ) -> Result<Unlocked<H::Device>, VaultError> {
        let mut k_db = self.arena.array::<32>()?;
        let keys = KeyringBody::parse(parts.keyring.expose_mut())?;
        let key = keys.get(KeyKind::DB, 0).ok_or(VaultError::Damaged)?;
        k_db.expose_mut().copy_from_slice(key);
        let opening = session.open_database(parts.volume, &k_db, &self.arena)?;
        // Слот пишеться лише після того, як база готова, тож порожня — не наша.
        if opening.is_new() != parts.new {
            return Err(VaultError::RolledBack);
        }
        session.allow_alloc()?;
        let db = opening.finish()?;
        Ok(Unlocked {
            db,
            session,
            volume: parts.volume,
            keyring: parts.keyring,
            mk: parts.mk,
            slot: parts.slot,
            known_slots: parts.known_slots,
            arena: self.arena.clone(),
        })
    }
}

/// Профіль до відкриття бази.
struct Parts {
    volume: VolumeId,
    keyring: SecretArray<KEYRING_BODY_LEN>,
    mk: SecretArray<32>,
    slot: SlotIndex,
    known_slots: SlotMask,
    /// Чи том щойно створено.
    new: bool,
}

#[cfg(test)]
#[cfg(unix)]
#[allow(clippy::indexing_slicing, clippy::arithmetic_side_effects)]
mod tests;
