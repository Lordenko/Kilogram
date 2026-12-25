//! Резервний профіль, паролі-примуси, приховані профілі й повне стирання (`SECURITY.md`,
//! «Механізми проти примусу й підбору»; рішення власника 15/12/2026).

use std::fmt;
use std::time::Duration;

use kg_crypto::{
    Anchors, HEADER_LEN, KEYRING_BODY_LEN, KeyKind, KeyringBody, Lane, RECORD_LEN, ReserveProfile,
    SlotIndex, SlotMask, anchors, randomize_slot, read_prefix, seal_slot, switch_half,
    write_duress_record, write_profile_record,
};
use kg_platform::PepperKind;
use kg_secmem::SecretArray;
use kg_store::{Device, Session, VolumeId};

use super::{PasswordChanged, Vault};
use crate::unlocked::Profile;
use crate::{Host, NewPassword, Password, Unlocked, VaultError};

/// Що пароль-примус робить на серверах. Локальне стирання — завжди, його тут немає. Значення
/// бітів заморожено: вони лежать у слоті.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct ServerActions(u32);

// Наявність дій у журналі — це «спрацював примус» (`AUDIT.md` S20).
impl fmt::Debug for ServerActions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ServerActions(..)")
    }
}

impl ServerActions {
    /// Нічого.
    pub const NONE: Self = Self(0);
    /// Вийти з акаунтів на сервері.
    pub const LOG_OUT: Self = Self(1);
    /// Завершити інші сесії акаунтів.
    pub const END_OTHER_SESSIONS: Self = Self(2);

    /// Обидва набори разом.
    #[must_use]
    pub const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Чи є в наборі все з `other`.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Чи нічого робити.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Невідомі біти від новішої версії відкидаються: стирати через них не відмовляємось.
    pub(super) const fn from_bits(bits: u32) -> Self {
        Self(bits & (Self::LOG_OUT.0 | Self::END_OTHER_SESSIONS.0))
    }
}

/// Скільки ще разів просити чип забути ключ стертого сховища і як часто.
const KEY_TRIES: u32 = 3;
const KEY_PAUSE: Duration = Duration::from_millis(300);

/// Усе стерто.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Erased {
    /// Чи знищено апаратний ключ і комірки секретних чатів. Немає чипа — теж `true`, а немає
    /// доступу до нього — `false`: чи були вони там, уже не дізнатись.
    pub hardware_key: bool,
    /// Чи забув чип ключ самого сховища. `false` — стара копія диска, цей комп'ютер і пароль
    /// відкрили б його й далі.
    pub vault_key: bool,
    /// Чи затерто всі старі заголовки.
    pub header_wiped: bool,
}

impl<H: Host> Vault<H> {
    /// Створює резервний профіль — той, що його відкриє пароль-примус. Сам примус додає
    /// [`add_duress`](Self::add_duress). Зіпсований резервний новий заступає.
    ///
    /// # Errors
    /// Як [`change_password`](Self::change_password) — для `current`; [`VaultError::NotMain`],
    /// [`VaultError::ReserveExists`], [`VaultError::DuressExists`]; помилки бази. Обірване
    /// створення нічого не лишає.
    pub fn create_reserve(
        &mut self,
        unlocked: &mut Unlocked<H::Device>,
        current: &Password,
    ) -> Result<(), VaultError> {
        let header = self.header()?;
        self.reauthorize(&header, unlocked, current)?;
        if unlocked.is_hidden() {
            return Err(VaultError::NotMain);
        }
        let (_, keys) = unlocked.parts()?;
        if keys.get(KeyKind::RESERVE_MK, 0).is_some() && !unlocked.reserve_lost {
            return Err(VaultError::ReserveExists);
        }
        if unlocked.known_slots != SlotMask::EMPTY.with(unlocked.slot) {
            return Err(VaultError::DuressExists);
        }
        self.halt.check()?;
        // Примус не знатиме MK основного, тож знає хоча б, де його якорі (`AUDIT.md` D38).
        let main = anchors(unlocked.mk.expose(), Lane::MAIN)?.encode();
        let (mk, mut keyring, volume) = self.new_volume(&unlocked.session, |keys| {
            Ok(keys.insert(KeyKind::MAIN_ANCHORS, 0, &main)?)
        })?;
        let opening = self.read_database(&unlocked.session, volume, &mut keyring)?;
        // Відкриття бази забирає дозвіл; нового воно не оголосило, а решту смуги вже оголошено.
        unlocked.session.allow_alloc()?;
        let db = opening.finish()?;
        // Останнім: доки ключа немає в основному, резервного ніби немає, і його місце вільне.
        let cont_seed = self.copy(unlocked.cont_seed.expose())?;
        unlocked.update_keys(|keys| {
            keys.insert(KeyKind::RESERVE_MK, 0, mk.expose())?;
            Ok(keys.insert(KeyKind::RESERVE_CONT_SEED, 0, cont_seed.expose())?)
        })?;
        unlocked.reserve = Some(Profile {
            db,
            volume,
            keyring,
        });
        unlocked.reserve_lost = false;
        Ok(())
    }

    /// Додає пароль-примус. Він стирає основний профіль і всі приховані, а тоді відкриває
    /// резервний; немає резервного — стирає все.
    ///
    /// # Errors
    /// Як [`change_password`](Self::change_password); [`VaultError::NotMain`];
    /// [`VaultError::NoFreeSlot`].
    pub fn add_duress(
        &mut self,
        unlocked: &mut Unlocked<H::Device>,
        current: &Password,
        new: &NewPassword,
        server: ServerActions,
    ) -> Result<PasswordChanged, VaultError> {
        let mut header = self.header()?;
        new.fits(read_prefix(&header)?.pepper())?;
        let checked = self.reauthorize(&header, unlocked, current)?;
        // Після пароля: до нього відмова сказала б, що це прихований профіль, кожному, хто тримає
        // відкритий пристрій (`AUDIT.md` S160).
        if unlocked.is_hidden() {
            return Err(VaultError::NotMain);
        }
        let slot = SlotIndex::all()
            .find(|i| i.is_main_region() && !unlocked.known_slots.contains(*i))
            .ok_or(VaultError::NoFreeSlot)?;
        let kek = self.new_kek(&header, unlocked, new)?;

        let (_, keys) = unlocked.parts()?;
        let reserve = match (
            keys.get(KeyKind::RESERVE_MK, 0),
            keys.get(KeyKind::RESERVE_CONT_SEED, 0),
        ) {
            (Some(mk), Some(cont_seed)) => Some(ReserveProfile { mk, cont_seed }),
            (None, None) => None,
            _ => return Err(VaultError::Damaged),
        };
        let mut record = self.arena.array::<RECORD_LEN>()?;
        write_duress_record(server.0, reserve, record.expose_mut());
        seal_slot(
            &mut header,
            slot,
            kek.expose(),
            record.expose(),
            &mut *self.rng,
        )?;
        let known = unlocked.known_slots.with(slot);
        self.seal_own(&mut header, unlocked, &checked.kek, known)?;
        // До запису: після помилки слот на диску міг з'явитись, і забути про нього гірше.
        unlocked.known_slots = known;
        self.publish(&header)
    }

    /// Прибирає всі паролі-примуси. По одному не можна: котрий слот якого пароля, не відомо.
    ///
    /// # Errors
    /// Як [`change_password`](Self::change_password); [`VaultError::NotMain`].
    pub fn remove_duress(
        &mut self,
        unlocked: &mut Unlocked<H::Device>,
        current: &Password,
    ) -> Result<PasswordChanged, VaultError> {
        let mut header = self.header()?;
        let checked = self.reauthorize(&header, unlocked, current)?;
        if unlocked.is_hidden() {
            return Err(VaultError::NotMain);
        }
        for slot in SlotIndex::all().filter(|i| i.is_main_region() && *i != unlocked.slot) {
            randomize_slot(&mut header, slot, &mut *self.rng)?;
        }
        let known = SlotMask::EMPTY.with(unlocked.slot);
        self.seal_own(&mut header, unlocked, &checked.kek, known)?;
        let published = self.publish(&header)?;
        unlocked.known_slots = known;
        Ok(published)
    }

    /// Створює прихований профіль, глибший на один за відкритий. Усі ще глибші зникають, зокрема
    /// й ті, про які відкритий не знає: попередження про це UI показує завжди (інваріант 6).
    /// Відкрити його — заблокувати цей і ввести новий пароль. Потрібен поточний пароль: інакше
    /// той, хто вихопив розблокований пристрій, однією дією мовчки знищив би ланцюжок.
    ///
    /// # Errors
    /// Як [`change_password`](Self::change_password); [`VaultError::NoFreeSlot`] — найбільшої
    /// глибини досягнуто; помилки бази. Після помилки глибші профілі вже можуть бути стерті.
    /// [`PasswordChanged::old_wiped`] — як у зміни пароля: старий ланцюжок у незатертому
    /// заголовку відкривається далі.
    pub fn create_hidden(
        &mut self,
        unlocked: &Unlocked<H::Device>,
        current: &Password,
        new: &NewPassword,
    ) -> Result<PasswordChanged, VaultError> {
        let mut header = self.header()?;
        new.fits(read_prefix(&header)?.pepper())?;
        self.reauthorize(&header, unlocked, current)?;
        let deeper = |i: &SlotIndex| i.hidden_depth() > unlocked.slot.hidden_depth();
        let slot = SlotIndex::all().find(deeper);
        let slot = slot.ok_or(VaultError::NoFreeSlot)?;
        let kek = self.new_kek(&header, unlocked, new)?;
        // Спершу прибрати старий ланцюжок: новий том пишеться поверх його смуги.
        for i in SlotIndex::all().filter(deeper) {
            randomize_slot(&mut header, i, &mut *self.rng)?;
        }
        let first = self.publish(&header)?;

        let seed = unlocked.cont_seed.expose();
        let session = self.session(seed, Lane::of_slot(slot))?;
        session.allow_alloc()?;
        let (mk, mut keyring, volume) = self.new_volume(&session, |_| Ok(()))?;
        let opening = self.read_database(&session, volume, &mut keyring)?;
        session.allow_alloc()?;
        opening
            .finish()?
            .close_for_lock()
            .map_err(|e| VaultError::from(e.error))?;
        session.close()?;

        // Заголовок останнім, як і при створенні сховища.
        let mut record = self.arena.array::<RECORD_LEN>()?;
        let known = unlocked.known_slots.with(slot);
        write_profile_record(known, mk.expose(), seed, record.expose_mut());
        seal_slot(
            &mut header,
            slot,
            kek.expose(),
            record.expose(),
            &mut *self.rng,
        )?;
        let last = self.publish(&header)?;
        self.forget_deeper(unlocked);
        // Не затерто хоч один старий заголовок — у ньому живі слоти старого ланцюжка.
        Ok(PasswordChanged {
            old_wiped: first.old_wiped && last.old_wiped,
        })
    }

    /// Забуває комірки чипа. `false` — він відмовив або до нього не дістатись: чи цілі вони,
    /// невідомо. Немає самого чипа — нема чого й забувати.
    fn destroy_cells(&self) -> bool {
        let Ok(header) = self.header() else {
            // Без заголовка не дізнатись, де вони, але й відкрити ними вже нічого.
            return true;
        };
        read_prefix(&header).is_ok_and(|prefix| self.host.cells().destroy(prefix.salt()).is_ok())
    }

    /// Забуває ключ перцю: далі сховища не відкрити й паролем. `false` — чип відмовив.
    fn destroy_key(&self, place: Option<&[u8; 32]>) -> bool {
        place.is_none_or(|place| self.host.hardware_key().destroy(place).is_ok())
    }

    /// Де в чипі ключ цього сховища; `None` — не прив'язане або заголовка вже не прочитати.
    fn key_place(&self) -> Option<[u8; 32]> {
        let prefix = read_prefix(&self.header().ok()?).ok()?;
        (prefix.pepper() != PepperKind::None).then(|| *prefix.salt())
    }

    /// Стирає все: апаратний ключ → заголовок → контейнер → лічильник і кольори (інваріант 5). Збій одного
    /// кроку решти не спиняє. Профіль має бути вже закрито.
    ///
    /// # Errors
    /// [`VaultError::AlreadyOpen`]; [`VaultError::Host`] — заголовок чи контейнер лишився: ядро
    /// повторює.
    pub fn erase_all(&mut self) -> Result<Erased, VaultError> {
        self.must_be_closed()?;
        // Без заголовка місця в чипі не знайти, тож його сіль — у пам'яті, доки не вийде.
        let place = self.key_place();
        let mut vault_key = self.destroy_key(place.as_ref());
        let hardware_key = self.destroy_cells();
        let header = self.host.remove_header().or_else(|_| {
            // Не видалився — хоча б слоти в ньому нехай будуть випадкові.
            let mut random = self.header()?;
            for slot in SlotIndex::all() {
                randomize_slot(&mut random, slot, &mut *self.rng)?;
            }
            self.host.replace_header(&random)?;
            self.host.remove_header().map_err(VaultError::from)
        });
        let container = self.host.remove_container();
        let attempts = self.host.remove_attempts();
        let look = self.host.remove_lock_look();
        // Решту вже стерто, а чип міг бути зайнятий кимось іншим.
        for _ in 0..KEY_TRIES {
            if vault_key {
                break;
            }
            std::thread::sleep(KEY_PAUSE);
            vault_key = self.destroy_key(place.as_ref());
        }
        let header_wiped = header?;
        container?;
        attempts?;
        look?;
        self.throttle.reset();
        self.unread = false;
        Ok(Erased {
            hardware_key: hardware_key && vault_key,
            vault_key,
            header_wiped,
        })
    }

    /// Примус. Спершу заголовок: після нього основного й прихованих уже немає, і пароль-примус —
    /// звичайний пароль резервного. Якорі стирає [`finish_erasure`] — тут чи, після збою, при
    /// наступному вході. `None` — стерто все.
    ///
    /// Сховище, прив'язане до чипа, переходить на другий апаратний ключ (`AUDIT.md` D42): старий
    /// забувається одразу після нового заголовка, і копія старого з основним паролем нічого не
    /// відкриє. Другий KEK пораховано ще під час перевірки пароля.
    pub(super) fn run_duress(
        &mut self,
        keks: (&SecretArray<32>, Option<&SecretArray<32>>),
        reserve: Option<&ReserveProfile<'_>>,
    ) -> Result<Option<Unlocked<H::Device>>, VaultError> {
        // Чип — перший (інваріант 5): секретних чатів не повернути вже й тоді, коли далі зникне
        // живлення. Відмовив — решта стирання однаково триває.
        self.destroy_cells();
        if let Some(reserve) = reserve
            && let Ok(unlocked) = self.open_reserve_only(keks, reserve)
        {
            return Ok(Some(unlocked));
        }
        // Не відкрився й резервний: показати помилку означало б сказати, що тут щось було.
        self.erase_all().map(|_| None)
    }

    fn open_reserve_only(
        &mut self,
        (kek, next): (&SecretArray<32>, Option<&SecretArray<32>>),
        reserve: &ReserveProfile<'_>,
    ) -> Result<Unlocked<H::Device>, VaultError> {
        let mk = self.copy(reserve.mk)?;
        let cont_seed = self.copy(reserve.cont_seed)?;
        let mut header = self.header()?;
        // Не `new_header`: нова сіль вимагала б другого Argon2id, і його було б видно за часом.
        for slot in SlotIndex::all() {
            randomize_slot(&mut header, slot, &mut *self.rng)?;
        }
        if next.is_some() {
            switch_half(&mut header)?;
        }
        let kek = next.unwrap_or(kek);
        let slot = SlotIndex::all().next().ok_or(VaultError::Damaged)?;
        let known = SlotMask::EMPTY.with(slot);
        let mut record = self.arena.array::<RECORD_LEN>()?;
        write_profile_record(known, mk.expose(), cont_seed.expose(), record.expose_mut());
        seal_slot(
            &mut header,
            slot,
            kek.expose(),
            record.expose(),
            &mut *self.rng,
        )?;
        // Чи затерто старий заголовок, тут не сказати: резервний показав би попередження, якого
        // звичайний вхід не показує, і видав би примус (інваріант 6). Ціна — `SECURITY.md`.
        self.host.replace_header(&header)?;
        self.open_slot(mk, cont_seed, slot, known)
    }

    /// Запечатує слот відкритого профілю з новим набором відомих слотів.
    fn seal_own(
        &mut self,
        header: &mut [u8; HEADER_LEN],
        unlocked: &Unlocked<H::Device>,
        kek: &SecretArray<32>,
        known: SlotMask,
    ) -> Result<(), VaultError> {
        let mut record = self.arena.array::<RECORD_LEN>()?;
        write_profile_record(
            known,
            unlocked.mk.expose(),
            unlocked.cont_seed.expose(),
            record.expose_mut(),
        );
        seal_slot(
            header,
            unlocked.slot,
            kek.expose(),
            record.expose(),
            &mut *self.rng,
        )?;
        Ok(())
    }
}

/// Чи пам'ятає keyring якорі основного: примус ще не довершено.
pub(super) fn is_erasure_pending(
    keyring: &mut SecretArray<KEYRING_BODY_LEN>,
) -> Result<bool, VaultError> {
    let keys = KeyringBody::parse(keyring.expose_mut())?;
    Ok(keys.get(KeyKind::MAIN_ANCHORS, 0).is_some())
}

/// Довершує примус: якщо keyring ще пам'ятає якорі основного, затирає їх і забуває. До першого
/// запису в смугу: далі там може лежати вже своє. Чип не забув старого ключа — keyring пам'ятає про
/// це, доки не вийде.
pub(super) fn finish_erasure<D: Device + Send + 'static>(
    session: &Session<D>,
    volume: VolumeId,
    keyring: &mut SecretArray<KEYRING_BODY_LEN>,
    slot: SlotIndex,
    forgotten: bool,
) -> Result<(), VaultError> {
    let mut keys = KeyringBody::parse(keyring.expose_mut())?;
    let Some(main) = keys.get(KeyKind::MAIN_ANCHORS, 0) else {
        return Ok(());
    };
    let main = Anchors::decode(main, Lane::of_slot(slot))?;
    session.erase_foreign_anchors(&main)?;
    keys.remove(KeyKind::MAIN_ANCHORS, 0);
    if !forgotten {
        keys.insert(KeyKind::SPARE_KEY, 0, &[1; 32])?;
    }
    Ok(session.set_keyring(volume, keyring.expose())?)
}
