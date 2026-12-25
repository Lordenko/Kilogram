//! Створення сховища, перевірка пароля, відкриття профілю, зміна пароля.

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};

use kg_crypto::{
    ATTEMPTS_LEN, Argon2Params, CryptoError, Entropy, GROUPS_PER_GIB, HEADER_LEN, HeaderPrefix,
    KEYRING_BODY_LEN, KeyKind, KeyringBody, Lane, RECORD_LEN, SlotIndex, SlotMask, SlotRecord,
    container_len, derive_kek, derive_password_hash, new_header, open_slots, parse_record,
    pepper_input, read_prefix, seal_slot, write_profile_record,
};
use kg_platform::{HardwareKeyError, PepperKind, SEED_LEN, SEEDS_LEN};
use kg_secmem::{Arena, SecretArray};
use kg_store::{Container, ContainerError, Opening, Session, Slit, StoreError, VolumeId};

use crate::throttle::Throttle;
use crate::unlocked::Profile;
use crate::{Found, Host, HostError, NewPassword, Password, SmallFile, Unlocked, VaultError};

pub use self::profiles::{Erased, ServerActions};
use self::profiles::{finish_erasure, is_erasure_pending};
pub use self::secrets::SecretKeys;
pub(crate) use self::secrets::Secrets;

mod inbox;
mod profiles;
mod secrets;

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
    let mut levels = GIB_LEVELS.iter().filter(|gib| **gib >= min);
    let smallest = levels.clone().find(|gib| fits(gib, free));
    levels
        .rfind(|gib| fits(gib, free >> 2))
        .or(smallest)
        .copied()
}

/// Розміри контейнера, які влазять у вільне місце, від `min`.
pub fn offered_gib(free: u64, min: u32) -> impl Iterator<Item = u32> {
    let levels = GIB_LEVELS.into_iter();
    levels.filter(move |gib| *gib >= min && fits(gib, free))
}

fn fits(gib: &u32, free: u64) -> bool {
    let groups = gib.checked_mul(GROUPS_PER_GIB);
    groups.is_some_and(|g| container_len(g).is_ok_and(|len| len <= free))
}

/// Спиняє дію з паролем посеред роботи: з відкритим профілем вона триває дві перевірки Argon2id, а
/// блокування не мусить чекати на обидві (інваріант 3). Ставить і знімає її ядро; що вже почало
/// писатись, доробляється.
#[derive(Clone, Default)]
pub struct Halt(Arc<AtomicBool>);

impl fmt::Debug for Halt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Halt(..)")
    }
}

impl Halt {
    /// `true` — далі не йти.
    pub fn set(&self, on: bool) {
        self.0.store(on, Ordering::SeqCst);
    }

    fn check(&self) -> Result<(), VaultError> {
        if self.0.load(Ordering::SeqCst) {
            return Err(VaultError::Interrupted);
        }
        Ok(())
    }
}

/// Сховище на диску й усе, що про нього відомо без пароля.
pub struct Vault<H: Host> {
    host: H,
    arena: Arena,
    rng: Box<dyn Entropy + Send>,
    throttle: Throttle,
    /// `attempts` є, але не прочитався: поверх нього не пишемо, щоб не стерти N.
    unread: bool,
    /// Невдачі, яких власник ще не бачив: відповідь могли викинути, бо прийшов тригер.
    unseen_failures: u32,
    /// Живе, доки відкрито профіль.
    open: Weak<()>,
    /// Скриньки заблокованого профілю, за простором акаунта. Будь-що, що відкриває чи стирає
    /// сховище, спершу забирає їх: далі на тих самих блоках може лежати вже чуже.
    slits: Vec<(u32, Slit<H::Device>)>,
    halt: Halt,
}

impl<H: Host> fmt::Debug for Vault<H> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Vault(..)")
    }
}

/// Пароль, що щось відкрив. Що саме — з ядра не виходить: ні номер, ні вид слота (інваріант 6).
/// Далі — [`Vault::open`].
pub struct Checked {
    slot: SlotIndex,
    record: SecretArray<RECORD_LEN>,
    kek: SecretArray<32>,
    /// Те саме для другого апаратного ключа. Рахується за кожного пароля: примус запечатує ним
    /// слот резервного профілю, а другого Argon2id чи зайвих команд чипа було б видно за часом.
    next: Option<SecretArray<32>>,
    failed_before: u32,
}

/// Що відкрив пароль.
pub struct Opened<D> {
    /// Профіль. `None` — усе стерто: застосунок як щойно встановлений, далі — суворий режим.
    pub profile: Option<Unlocked<D>>,
    /// Профілю немає, а стерто не все: ядро повторює [`Vault::erase_all`]. Серверні дії
    /// однаково виконуються: заради них примус і налаштовували.
    pub erase_failed: bool,
    /// Що ще зробити на серверах: пароль був примусом. Лише після того, як локальне стерто.
    pub server: ServerActions,
    /// Скільки спроб не вдалося з того часу, як власник бачив це число востаннє: UI каже про
    /// них після входу (рішення власника 15/12/2026, `AUDIT.md` D41), тоді
    /// [`Vault::failures_seen`]. Лічильник затримки обнуляється раніше, тож число живе в пам'яті:
    /// перезапуск ядра його губить.
    pub failed_before: u32,
}

// Чи був це примус, у журналі не назвати (`AUDIT.md` S20).
impl<D> fmt::Debug for Opened<D> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Opened(..)")
    }
}

impl Checked {
    /// Що саме знайшов пароль. Лише для [`crate::Machine`]: ні в журнал, ні в UI.
    #[must_use]
    pub fn found(&self) -> Found {
        if matches!(
            parse_record(self.record.expose()),
            Ok(SlotRecord::Duress(_))
        ) {
            Found::Duress
        } else if self.slot.is_main_region() {
            Found::Main
        } else {
            Found::Hidden
        }
    }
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
        let rng = host.entropy();
        let (throttle, unread) = load_attempts(&host);
        let vault = Self {
            host,
            arena,
            rng,
            throttle,
            unread,
            unseen_failures: 0,
            open: Weak::new(),
            slits: Vec::new(),
            halt: Halt::default(),
        };
        // Після перезавантаження затримка починається від цієї миті, а не від наступного запуску.
        if vault.throttle.has_failures() && !vault.throttle.lost() {
            vault.save_attempts();
        }
        vault
    }

    /// Платформа.
    #[must_use]
    pub const fn host(&self) -> &H {
        &self.host
    }

    /// Чим спинити дію з паролем, поки вона триває в іншому потоці.
    #[must_use]
    pub fn halt(&self) -> Halt {
        self.halt.clone()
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

    /// Чи є заголовок, який уже ніхто не прочитає: не тієї довжини чи не наш. Лише таке сховище й
    /// те, ключа якого немає в чипі ([`Self::is_key_gone`]), можна стерти без пароля (рішення
    /// власника 22/12/2026, `AUDIT.md` D43). Збій диска й новіша версія — не воно.
    #[must_use]
    pub fn is_dead(&self) -> bool {
        let read = self
            .header()
            .and_then(|header| Ok(read_prefix(&header).map(drop)?));
        matches!(read, Err(VaultError::Damaged))
    }

    /// Створює сховище з основним профілем і відкриває його. Заголовок пишеться останнім: доки
    /// його немає, сховища теж немає, а контейнер, що лишився від обірваної спроби, мертвий — його
    /// MK не зберігся ніде. Тому такий тут видаляється.
    ///
    /// `progress` отримує кількість готових ГіБ. `bind` — прив'язати до чипа цього пристрою:
    /// вибір назавжди (`AUDIT.md` S5, D17).
    ///
    /// # Errors
    /// [`VaultError::Exists`]; [`VaultError::Size`]; [`VaultError::HardwareKey`] — чип ключа не
    /// дав, і без нього сховище мовчки не створюється (`AUDIT.md` S61); помилки файлів і бази.
    /// Помилка запису заголовка може лишити сховище створеним: тоді [`exists`](Self::exists) каже
    /// так.
    pub fn create(
        &mut self,
        password: &NewPassword,
        params: Argon2Params,
        gib: u32,
        bind: bool,
        progress: &mut dyn FnMut(u32),
    ) -> Result<Unlocked<H::Device>, VaultError> {
        self.must_be_closed()?;
        if self.exists()? {
            return Err(VaultError::Exists);
        }
        let groups = gib
            .checked_mul(GROUPS_PER_GIB)
            .filter(|_| GIB_LEVELS.contains(&gib))
            .ok_or(VaultError::Size)?;
        // Пароль — першим: не вистачить пам'яті чи заліза — гігабайти ще не писались.
        let pepper = match self.host.hardware_key().kind() {
            PepperKind::None if bind => return Err(HardwareKeyError::Unavailable.into()),
            _ if !bind => PepperKind::None,
            kind => kind,
        };
        password.fits(pepper)?;
        let prefix = HeaderPrefix::generate(pepper, params, &mut *self.rng)?;
        let mut header = [0; HEADER_LEN];
        new_header(&prefix, &mut *self.rng, &mut header)?;
        let mut seeds = self.arena.array::<SEEDS_LEN>()?;
        self.rng.fill(seeds.expose_mut())?;
        let seeds = (pepper != PepperKind::None).then_some(seeds);
        let kek = self.try_chip(prefix.salt(), seeds.as_ref(), |vault| {
            vault.kek(&header, password.get())
        })?;
        let mut cont_seed = self.arena.array::<32>()?;
        self.rng.fill(cont_seed.expose_mut())?;

        self.host.remove_container()?;
        // Нове сховище — як щойно встановлений застосунок, хоч би чиїми були старі кольори.
        self.host.remove_lock_look()?;
        let rng = &mut *self.rng;
        self.host
            .create_container(&mut |dev| Container::format(dev, groups, rng, progress))?;
        let session = self.session(cont_seed.expose(), Lane::MAIN)?;
        session.allow_alloc()?;
        let (mk, keyring, volume) = self.new_volume(&session, |_| Ok(()))?;
        let slot = SlotIndex::all().next().ok_or(VaultError::Damaged)?;
        let known_slots = SlotMask::EMPTY.with(slot);
        let mut unlocked = self.open_profile(
            session,
            Parts {
                place: *prefix.salt(),
                volume,
                keyring,
                mk,
                slot,
                known_slots,
                cont_seed,
                new: true,
            },
        )?;

        let mut record = self.arena.array::<RECORD_LEN>()?;
        write_profile_record(
            known_slots,
            unlocked.mk.expose(),
            unlocked.cont_seed.expose(),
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
        self.throttle.reset();
        self.host.replace_attempts(&self.throttle.encode())?;
        self.unread = false;
        if let Some(seeds) = &seeds {
            let key = self.host.hardware_key();
            key.create(prefix.salt(), seeds.expose())?;
        }
        if let Err(e) = self.host.replace_header(&header) {
            // Заголовок міг і лягти: тоді без цього місця в чипі сховища вже не відкрити.
            if self.exists().is_ok_and(|exists| !exists) {
                let _ = self.host.hardware_key().destroy(prefix.salt());
            }
            return Err(e.into());
        }
        // Після заголовка: місце в чипі, зайняте обірваною спробою, прибрати було б нікому.
        self.open_ring(&mut unlocked);
        Ok(unlocked)
    }

    /// Робить `work` із місцем у чипі й одразу його звільняє. Контейнер пишеться хвилинами, і якби
    /// живлення зникло посередині, зайняте місце прибрати було б нікому; тож перед ним чип лише
    /// пробують, а ті самі зерна кладуть туди вже поруч із заголовком.
    fn try_chip<T>(
        &self,
        place: &[u8; 32],
        seeds: Option<&SecretArray<SEEDS_LEN>>,
        work: impl FnOnce(&Self) -> Result<T, VaultError>,
    ) -> Result<T, VaultError> {
        let Some(seeds) = seeds else {
            return work(self);
        };
        let key = self.host.hardware_key();
        key.create(place, seeds.expose())?;
        let done = work(self);
        key.destroy(place)?;
        done
    }

    /// Чи можна прив'язати нове сховище до чипа. Питає в нього самого: частки секунди.
    #[must_use]
    pub fn can_bind(&self) -> bool {
        let key = self.host.hardware_key();
        key.kind() != PepperKind::None && key.is_ready()
    }

    /// Скільки місць у чипі займають сховища Kilogram.
    #[must_use]
    pub fn chip_places(&self) -> usize {
        self.host.hardware_key().places().unwrap_or(0)
    }

    /// Звільняє їх усі, якщо їх досі `agreed`. Своє сховище не дає: його місце звільняє
    /// [`Self::erase_all`], а чужі разом із ним — уже не те, на що людина погодилась.
    ///
    /// # Errors
    /// [`VaultError::Exists`]; [`VaultError::HardwareKey`].
    pub fn free_chip(&self, agreed: usize) -> Result<(), VaultError> {
        if self.exists()? {
            return Err(VaultError::Exists);
        }
        Ok(self.host.hardware_key().free_places(agreed)?)
    }

    /// Чи забув чип ключ цього сховища: скинутий, замінений або це інший пристрій. Питає чип;
    /// мовчання заліза — ще не відповідь.
    #[must_use]
    pub fn is_key_gone(&self) -> bool {
        let gone = || {
            let prefix = read_prefix(&self.header().ok()?).ok()?;
            let mut out = self.arena.array::<32>().ok()?;
            let place = (prefix.salt(), prefix.half());
            let asked =
                self.host
                    .hardware_key()
                    .pepper(place.0, place.1, &[0; 32], out.expose_mut());
            Some(prefix.pepper() != PepperKind::None && asked == Err(HardwareKeyError::Gone))
        };
        gone() == Some(true)
    }

    /// Вид перцю сховища: від нього залежить найменша довжина нового пароля.
    ///
    /// # Errors
    /// [`VaultError::NoVault`]; заголовка не розібрати.
    pub fn pepper(&self) -> Result<PepperKind, VaultError> {
        Ok(read_prefix(&self.header()?)?.pepper())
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
        let checked = self.attempt(&header, password)?;
        self.attempt_succeeded();
        Ok(checked)
    }

    /// Спроба лишається порахованою як невдала: чи вдала вона, вирішує викликач.
    fn attempt(
        &mut self,
        header: &[u8; HEADER_LEN],
        password: &Password,
    ) -> Result<Checked, VaultError> {
        read_prefix(header)?;
        let mut record = self.arena.array::<RECORD_LEN>()?;
        if self.unread {
            let (mut throttle, unread) = load_attempts(&self.host);
            if !unread {
                throttle.add_failures_of(&self.throttle);
                (self.throttle, self.unread) = (throttle, false);
            }
        }
        self.throttle
            .begin(self.host.boot_time())
            .map_err(VaultError::Wait)?;
        self.save_attempts();
        let found = self.keks(header, password).and_then(|(kek, next)| {
            let found = open_slots(header, kek.expose(), record.expose_mut())?;
            Ok((found, kek, next))
        });
        match found {
            Ok((found, kek, next)) => Ok(Checked {
                slot: found.first,
                record,
                kek,
                next,
                failed_before: {
                    let failures = self.throttle.failures_before();
                    self.unseen_failures = self.unseen_failures.saturating_add(failures);
                    self.unseen_failures
                },
            }),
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

    /// Відкриває профіль, знайдений паролем, або виконує примус.
    ///
    /// # Errors
    /// [`VaultError::RolledBack`] — база порожня, хоч профіль уже працював; [`VaultError::Damaged`];
    /// [`VaultError::Newer`]; помилки файлів і бази. Від примусу — лише те, чого не вдалося
    /// стерти.
    pub fn open(&mut self, checked: Checked) -> Result<Opened<H::Device>, VaultError> {
        self.must_be_closed()?;
        let failed_before = checked.failed_before;
        let mut erase_failed = false;
        let (profile, server) = match parse_record(checked.record.expose())? {
            SlotRecord::Profile(p) => {
                let mk = self.copy(p.mk)?;
                let cont_seed = self.copy(p.cont_seed)?;
                let profile = self.open_slot(mk, cont_seed, checked.slot, p.known_slots)?;
                // Той самий заголовок — у свіжий файл: час створення й зміни файла тоді каже
                // лише, коли розблокували востаннє, а не коли змінили пароль. Не вийшло —
                // профіль однаково відкрито.
                if let Ok(header) = self.header() {
                    let _ = self.host.replace_header(&header);
                }
                (Some(profile), ServerActions::NONE)
            }
            SlotRecord::Duress(duress) => {
                let keys = (&checked.kek, checked.next.as_ref());
                let opened = self.run_duress(keys, duress.reserve.as_ref());
                erase_failed = opened.is_err();
                (
                    opened.ok().flatten(),
                    ServerActions::from_bits(duress.actions),
                )
            }
        };
        Ok(Opened {
            profile,
            erase_failed,
            server,
            failed_before,
        })
    }

    /// Власник побачив кількість невдалих спроб: далі [`Opened::failed_before`] рахує з нуля.
    pub const fn failures_seen(&mut self) {
        self.unseen_failures = 0;
    }

    fn open_slot(
        &mut self,
        mk: SecretArray<32>,
        cont_seed: SecretArray<32>,
        slot: SlotIndex,
        known_slots: SlotMask,
    ) -> Result<Unlocked<H::Device>, VaultError> {
        if !known_slots.contains(slot) {
            return Err(VaultError::Damaged);
        }
        let session = self.session(cont_seed.expose(), Lane::of_slot(slot))?;
        let mut keyring = self.arena.array::<KEYRING_BODY_LEN>()?;
        let volume = session.open_volume(mk.expose(), keyring.expose_mut())?;
        if is_erasure_pending(&mut keyring)? {
            // Чип — перший (інваріант 5): без старого ключа стара копія заголовка вже мертва.
            let forgotten = self.forget_spare_key()?;
            finish_erasure(&session, volume, &mut keyring, slot, forgotten)?;
        } else if KeyringBody::parse(keyring.expose_mut())?
            .get(KeyKind::SPARE_KEY, 0)
            .is_some()
            && self.forget_spare_key()?
        {
            KeyringBody::parse(keyring.expose_mut())?.remove(KeyKind::SPARE_KEY, 0);
            session.set_keyring(volume, keyring.expose())?;
        }
        let place = *read_prefix(&self.header()?)?.salt();
        let mut unlocked = self.open_profile(
            session,
            Parts {
                place,
                volume,
                keyring,
                mk,
                slot,
                known_slots,
                cont_seed,
                new: false,
            },
        )?;
        self.open_ring(&mut unlocked);
        Ok(unlocked)
    }

    /// Змінює пароль відкритого профілю. MK лишається тим самим — слот лише запечатується
    /// заново, — тож хто має старий заголовок і старий пароль, відкриє й нові дані.
    ///
    /// # Errors
    /// Як [`check`](Self::check) — для `current`, зокрема коли він відкриває інший профіль;
    /// [`VaultError::PasswordInUse`] — новий уже відкриває цей профіль чи той, про який він знає;
    /// [`VaultError::Interrupted`] — спинено через [`Halt`], нічого не змінилось.
    /// Помилка [`VaultError::Host`] — діє старий або новий.
    pub fn change_password(
        &mut self,
        unlocked: &Unlocked<H::Device>,
        current: &Password,
        new: &NewPassword,
    ) -> Result<PasswordChanged, VaultError> {
        let mut header = self.header()?;
        new.fits(read_prefix(&header)?.pepper())?;
        let checked = self.reauthorize(&header, unlocked, current)?;
        let kek = self.new_kek(&header, unlocked, new)?;
        seal_slot(
            &mut header,
            unlocked.slot,
            kek.expose(),
            checked.record.expose(),
            &mut *self.rng,
        )?;
        self.publish(&header)
    }

    /// Поточний пароль саме цього профілю — перед зміною слотів.
    fn reauthorize(
        &mut self,
        header: &[u8; HEADER_LEN],
        unlocked: &Unlocked<H::Device>,
        current: &Password,
    ) -> Result<Checked, VaultError> {
        // Блокування випередило дію: ні спроби, ні пари секунд на неї.
        self.halt.check()?;
        let checked = self.attempt(header, current)?;
        let ours = match parse_record(checked.record.expose())? {
            SlotRecord::Profile(p) => checked.slot == unlocked.slot && p.mk == unlocked.mk.expose(),
            SlotRecord::Duress(_) => false,
        };
        if !ours {
            // Точно як від пароля, що не відкриває нічого: інакше відповідь чи лічильник видали
            // б, що є ще один профіль.
            return Err(VaultError::WrongPassword {
                erase: self.throttle.erase_due(),
            });
        }
        self.attempt_succeeded();
        Ok(checked)
    }

    /// KEK нового пароля, якщо він не відкриває нічого, про що знає `unlocked`.
    fn new_kek(
        &self,
        header: &[u8; HEADER_LEN],
        unlocked: &Unlocked<H::Device>,
        new: &NewPassword,
    ) -> Result<SecretArray<32>, VaultError> {
        self.halt.check()?;
        let kek = self.kek(header, new.get())?;
        self.halt.check()?;
        let mut scratch = self.arena.array::<RECORD_LEN>()?;
        match open_slots(header, kek.expose(), scratch.expose_mut()) {
            Err(CryptoError::NoMatchingSlot) => Ok(kek),
            Err(e) => Err(e.into()),
            Ok(found) if found.all.intersects(unlocked.known_slots) => {
                Err(VaultError::PasswordInUse)
            }
            // Збіг із невідомим слотом — це прихований профіль, про який відкритий не знає.
            // Відмова видала б його, тож пароль приймається, а відкриватиме менший слот.
            Ok(_) => Ok(kek),
        }
    }

    /// Записує заголовок зі зміненими слотами.
    fn publish(&self, header: &[u8; HEADER_LEN]) -> Result<PasswordChanged, VaultError> {
        // Лічильник — поруч із заголовком, як і при розблокуванні: різниця їхнього часу не
        // каже, що тут був ще один Argon2id.
        self.save_attempts();
        let old_wiped = self.host.replace_header(header)?;
        Ok(PasswordChanged { old_wiped })
    }

    /// Скільки ще чекати до наступної спроби.
    pub fn wait(&mut self) -> std::time::Duration {
        self.throttle.wait(self.host.boot_time())
    }

    /// Кольори екрана блокування, `len` байтів; порожньо — стандартні. Вони потрібні до пароля,
    /// тож лежать відкритими й однакові для всіх профілів (рішення власника 25/12/2026). Тут — лише
    /// байти: чи з ними видно поле пароля, перевіряє той, хто показує.
    #[must_use]
    pub fn lock_look(&self, len: usize) -> Vec<u8> {
        let mut bytes = vec![0; len];
        if self.host.read_small(SmallFile::LockLook, &mut bytes) != Ok(true) {
            // Немає, не прочитався чи не тієї довжини: екран блокування мусить бути завжди.
            bytes.clear();
        }
        bytes
    }

    /// Замінює їх; порожньо — повертає стандартні.
    ///
    /// # Errors
    /// [`VaultError::Host`]: діють старі.
    pub fn set_lock_look(&self, bytes: &[u8]) -> Result<(), VaultError> {
        if bytes.is_empty() {
            return Ok(self.host.remove_lock_look()?);
        }
        Ok(self.host.replace_lock_look(bytes)?)
    }

    /// Після скількох невдач стерти все. Число лежить відкрито: до пароля ядро читає лише те, що
    /// прочитає будь-хто з диском.
    #[must_use]
    pub fn erase_after(&self) -> Option<u32> {
        Some(self.throttle.erase_after()).filter(|n| *n != 0)
    }

    /// Чи могло зникнути налаштування «стерти після N»: файл лічильника видалено, зіпсовано чи
    /// не прочитано. UI каже про це після входу, а не до: інакше це підказка нападнику.
    #[must_use]
    pub const fn erase_after_lost(&self) -> bool {
        self.unread || self.throttle.lost()
    }

    /// Вмикає чи вимикає стирання після `after` невдач. Лише з відкритого профілю, а послабити
    /// межу — лише з поточним паролем: інакше той, хто вихопив відкритий пристрій, спершу зняв би
    /// її, а тоді підбирав пароль без ризику (`AUDIT.md` S165).
    ///
    /// # Errors
    /// [`VaultError::WrongPassword`] і [`VaultError::Wait`] — як у решти дій із поточним паролем;
    /// [`VaultError::Size`] — число поза [`crate::ERASE_AFTER_MIN`]…[`crate::ERASE_AFTER_MAX`];
    /// [`VaultError::Host`] — не записано, діє попереднє.
    pub fn set_erase_after(
        &mut self,
        unlocked: &Unlocked<H::Device>,
        after: Option<u32>,
        current: Option<&Password>,
    ) -> Result<(), VaultError> {
        let previous = self.erase_after();
        if let Some(current) = current {
            let header = self.header()?;
            self.reauthorize(&header, unlocked, current)?;
        } else if weakens(previous, after) {
            return Err(VaultError::WrongPassword { erase: false });
        }
        if !self.throttle.set_erase_after(after) {
            return Err(VaultError::Size);
        }
        let saved = self.host.replace_attempts(&self.throttle.encode());
        if saved.is_ok() {
            self.unread = false;
        } else {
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
        if !self.unread {
            let _ = self.host.replace_attempts(&self.throttle.encode());
        }
    }

    fn attempt_succeeded(&mut self) {
        self.throttle.succeeded();
        self.save_attempts();
    }

    /// Дві сесії на одному контейнері мають окремі карти вільного й затерли б блоки одна одної.
    fn must_be_closed(&mut self) -> Result<(), VaultError> {
        self.slits.clear();
        if self.open.strong_count() == 0 {
            Ok(())
        } else {
            Err(VaultError::AlreadyOpen)
        }
    }

    /// KEK пароля для цього заголовка: Argon2id, перець заліза, HKDF.
    fn kek(
        &self,
        header: &[u8; HEADER_LEN],
        password: &Password,
    ) -> Result<SecretArray<32>, VaultError> {
        Ok(self.keks(header, password)?.0)
    }

    /// KEK із ключем заліза, який діє, і, якщо сховище до заліза прив'язане, — із другим.
    fn keks(
        &self,
        header: &[u8; HEADER_LEN],
        password: &Password,
    ) -> Result<(SecretArray<32>, Option<SecretArray<32>>), VaultError> {
        let prefix = read_prefix(header)?;
        let kind = prefix.pepper();
        if kind != PepperKind::None && self.host.hardware_key().kind() != kind {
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
        let mut kek = self.arena.array::<32>()?;
        if kind == PepperKind::None {
            derive_kek(header, hash.expose(), None, kek.expose_mut())?;
            return Ok((kek, None));
        }
        let mut input = self.arena.array::<32>()?;
        pepper_input(hash.expose(), input.expose_mut())?;
        let mut next = self.arena.array::<32>()?;
        for (half, kek) in [
            (prefix.half(), &mut kek),
            (prefix.half().other(), &mut next),
        ] {
            let mut pepper = self.arena.array::<32>()?;
            self.host.hardware_key().pepper(
                prefix.salt(),
                half,
                input.expose(),
                pepper.expose_mut(),
            )?;
            // Котрий із ключів, у KEK не входить: це каже префікс, а він — в AAD кожного слота.
            derive_kek(
                header,
                hash.expose(),
                Some(pepper.expose()),
                kek.expose_mut(),
            )?;
        }
        Ok((kek, Some(next)))
    }

    /// Забуває апаратний ключ, на який заголовок уже не спирається. `false` — чип відмовив: людині
    /// про це не скажемо, бо напис видав би примус (інваріант 6), а повторимо за наступного входу.
    fn forget_spare_key(&mut self) -> Result<bool, VaultError> {
        let prefix = read_prefix(&self.header()?)?;
        if prefix.pepper() == PepperKind::None {
            return Ok(true);
        }
        let mut noise = self.arena.array::<SEED_LEN>()?;
        self.rng.fill(noise.expose_mut())?;
        let key = self.host.hardware_key();
        let forgotten = key.forget(prefix.salt(), prefix.half().other(), noise.expose());
        // Місця вже немає — немає й ключа.
        Ok(matches!(forgotten, Ok(()) | Err(HardwareKeyError::Gone)))
    }

    fn session(&self, cont_seed: &[u8; 32], lane: Lane) -> Result<Session<H::Device>, VaultError> {
        // Заголовок є, а контейнера немає — його видалили повз застосунок.
        let device = self.host.open_container()?.ok_or(VaultError::Damaged)?;
        let rng = self.host.entropy();
        let container = Container::open(device, cont_seed, lane, &self.arena, CACHE_LINES, rng)?;
        Ok(Session::new(container))
    }

    /// Том нового профілю: MK із вільними якорями, свіжі ключі й те, що додасть `extra`.
    fn new_volume(
        &mut self,
        session: &Session<H::Device>,
        extra: impl FnOnce(&mut KeyringBody<'_>) -> Result<(), VaultError>,
    ) -> Result<NewVolume, VaultError> {
        let mut mk = self.arena.array::<32>()?;
        let mut tries = 0..MK_TRIES;
        loop {
            tries.next().ok_or(VaultError::Damaged)?;
            self.rng.fill(mk.expose_mut())?;
            if session.anchors_fit(mk.expose())? {
                break;
            }
        }
        let mut keyring = self.new_keyring()?;
        extra(&mut KeyringBody::parse(keyring.expose_mut())?)?;
        let volume = session.create_volume(mk.expose(), keyring.expose())?;
        Ok((mk, keyring, volume))
    }

    fn copy(&self, key: &[u8; 32]) -> Result<SecretArray<32>, VaultError> {
        let mut own = self.arena.array::<32>()?;
        own.expose_mut().copy_from_slice(key);
        Ok(own)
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
        &mut self,
        session: Session<H::Device>,
        mut parts: Parts,
    ) -> Result<Unlocked<H::Device>, VaultError> {
        let keys = KeyringBody::parse(parts.keyring.expose_mut())?;
        let reserve = match (
            keys.get(KeyKind::RESERVE_MK, 0),
            parts.slot.is_main_region(),
        ) {
            (Some(mk), true) => Some(self.copy(mk)?),
            _ => None,
        };
        // Спершу прочитати все, що живе в смузі, і лише тоді писати.
        let own = self.read_database(&session, parts.volume, &mut parts.keyring)?;
        // Слот пишеться лише після того, як база готова, тож порожня — не наша.
        if own.is_new() != parts.new {
            return Err(VaultError::RolledBack);
        }
        let reserve_known = reserve.is_some();
        let reserve = match reserve {
            Some(mk) => self.read_reserve(&session, &mk)?,
            None => None,
        };
        session.allow_alloc()?;
        let db = own.finish()?;
        let reserve = match reserve {
            Some((opening, volume, keyring)) => Some(Profile {
                db: opening.finish()?,
                volume,
                keyring,
            }),
            None => None,
        };
        let reserve_lost = reserve_known && reserve.is_none();
        let alive = Arc::new(());
        self.open = Arc::downgrade(&alive);
        Ok(Unlocked {
            secrets: Secrets::closed(parts.place),
            own: Profile {
                db,
                volume: parts.volume,
                keyring: parts.keyring,
            },
            reserve,
            reserve_lost,
            session,
            mk: parts.mk,
            cont_seed: parts.cont_seed,
            slot: parts.slot,
            known_slots: parts.known_slots,
            arena: self.arena.clone(),
            alive,
        })
    }

    fn read_database(
        &self,
        session: &Session<H::Device>,
        volume: VolumeId,
        keyring: &mut SecretArray<KEYRING_BODY_LEN>,
    ) -> Result<Opening, VaultError> {
        let keys = KeyringBody::parse(keyring.expose_mut())?;
        let k_db = self.copy(keys.get(KeyKind::DB, 0).ok_or(VaultError::Damaged)?)?;
        Ok(session.open_database(volume, &k_db, &self.arena)?)
    }

    /// `None` — резервний зіпсовано. Основний через це не закривається: у ньому все, що є у
    /// власника.
    fn read_reserve(
        &self,
        session: &Session<H::Device>,
        mk: &SecretArray<32>,
    ) -> Result<Option<ReadProfile>, VaultError> {
        let mut keyring = self.arena.array::<KEYRING_BODY_LEN>()?;
        let volume = match session.open_volume(mk.expose(), keyring.expose_mut()) {
            Ok(volume) => volume,
            // Його місце в смузі стане вільним, тож лише коли тому справді немає. Збій пристрою чи
            // новіший формат — помилка: інакше основний затер би живе.
            Err(
                StoreError::Unauthentic
                | StoreError::Corrupt
                | StoreError::Container(ContainerError::NoVolume | ContainerError::Damaged),
            ) => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        // Медіа тома займає лише відкрита база. Не прочиталась через збій — розміщувати не можна:
        // основний затер би медіа резервного (`AUDIT.md` S43).
        match self.read_database(session, volume, &mut keyring) {
            Ok(opening) if !opening.is_new() => Ok(Some((opening, volume, keyring))),
            Ok(_) => Ok(None),
            Err(e) if reserve_database_gone(&e) => Ok(None),
            Err(e) => Err(e),
        }
    }
}

/// Чи лишає нова межа більше спроб, ніж та, що діє.
const fn weakens(now: Option<u32>, new: Option<u32>) -> bool {
    match (now, new) {
        (None, _) => false,
        (Some(_), None) => true,
        (Some(now), Some(new)) => new > now,
    }
}

/// Бази резервного справді немає чи її зіпсовано — а не збій, що минеться.
const fn reserve_database_gone(e: &VaultError) -> bool {
    matches!(
        e,
        VaultError::Damaged
            | VaultError::Store(
                StoreError::Unauthentic
                    | StoreError::Corrupt
                    | StoreError::Container(ContainerError::Damaged)
            )
    )
}

type ReadProfile = (Opening, VolumeId, SecretArray<KEYRING_BODY_LEN>);
type NewVolume = (SecretArray<32>, SecretArray<KEYRING_BODY_LEN>, VolumeId);

/// Лічильник із диска; `true` — файл є, але цього разу не прочитався.
fn load_attempts<H: Host>(host: &H) -> (Throttle, bool) {
    let mut file = [0; ATTEMPTS_LEN];
    let found = host.read_small(SmallFile::Attempts, &mut file);
    // Заголовок, що не читається, теж заголовок.
    let exists = host.read_small(SmallFile::Header, &mut [0; HEADER_LEN]) != Ok(false);
    let file = (found == Ok(true)).then_some(&file);
    let throttle = Throttle::new(file, exists, host.boot_time());
    (throttle, matches!(found, Err(HostError::Os(_))))
}

/// Профіль до відкриття бази.
struct Parts {
    /// `hdr_salt`: з неї — місце в чипі.
    place: [u8; 32],
    volume: VolumeId,
    keyring: SecretArray<KEYRING_BODY_LEN>,
    mk: SecretArray<32>,
    slot: SlotIndex,
    known_slots: SlotMask,
    cont_seed: SecretArray<32>,
    /// Чи том щойно створено.
    new: bool,
}

#[cfg(test)]
#[cfg(unix)]
#[allow(clippy::indexing_slicing, clippy::arithmetic_side_effects)]
mod tests;
