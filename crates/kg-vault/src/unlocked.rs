//! Відкритий профіль.

use std::fmt;
use std::sync::Arc;

use kg_crypto::{Entropy, KEYRING_BODY_LEN, KeyKind, KeyringBody, Namespace, SlotIndex, SlotMask};
use kg_secmem::{Arena, SecretArray};
use kg_store::chats::{Chats, Places};
use kg_store::{Database, Device, Ring, Session, StoreError, VolumeId};

use crate::vault::Secrets;
use crate::{LockSettings, SecretKeys, VaultError};

/// База профілю і її ключі.
pub(crate) struct Profile {
    pub(crate) db: Database,
    pub(crate) volume: VolumeId,
    pub(crate) keyring: SecretArray<KEYRING_BODY_LEN>,
}

impl Profile {
    fn parts(&mut self) -> Result<(&Database, KeyringBody<'_>), VaultError> {
        Ok((&self.db, KeyringBody::parse(self.keyring.expose_mut())?))
    }

    fn update_keys<D: Device + Send + 'static, T>(
        &mut self,
        session: &Session<D>,
        arena: &Arena,
        change: impl FnOnce(&mut KeyringBody<'_>) -> Result<T, VaultError>,
    ) -> Result<T, VaultError> {
        let mut next = arena.array::<KEYRING_BODY_LEN>()?;
        next.expose_mut().copy_from_slice(self.keyring.expose());
        let result = change(&mut KeyringBody::parse(next.expose_mut())?)?;
        session.set_keyring(self.volume, next.expose())?;
        self.keyring = next;
        Ok(result)
    }

    /// `Err` повертає профіль, якщо база лишилась відкритою.
    fn close(self) -> Result<(), (VaultError, Option<Box<Self>>)> {
        let Self {
            db,
            volume,
            keyring,
        } = self;
        db.close_for_lock().map_err(|e| {
            let open = e.db.map(|db| {
                Box::new(Self {
                    db: *db,
                    volume,
                    keyring,
                })
            });
            (e.error.into(), open)
        })
    }
}

/// Акаунти Telegram одного профілю — відкритого чи його резервного. Кожен — окремий простір зі
/// своїм ключем: вихід з акаунта стає криптографічним стиранням (інваріант 5).
pub struct Accounts<'a, D> {
    profile: &'a mut Profile,
    /// Кільце секретних чатів. У резервного, поки відкрито основний, його немає: комірка чипа одна
    /// на регіон, і зараз вона — основного.
    ring: Option<&'a Ring>,
    session: &'a Session<D>,
    arena: &'a Arena,
}

impl<D: Device + Send + 'static> Accounts<'_, D> {
    /// Як [`Unlocked::parts`].
    ///
    /// # Errors
    /// Як там.
    pub fn parts(&mut self) -> Result<(&Database, KeyringBody<'_>), VaultError> {
        self.profile.parts()
    }

    /// Чати акаунта з простором `space`.
    pub fn chats(&mut self, space: u32) -> Chats<'_> {
        self.profile.db.chats(space, self.ring)
    }

    /// Де людина спинилась у чатах акаунтів, за простором кожного.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn set_places(&mut self, all: &[(u32, Places)]) -> Result<(), StoreError> {
        self.profile.db.set_places(all)
    }

    /// Простори, які є в профілі.
    ///
    /// # Errors
    /// Як [`parts`](Self::parts).
    pub fn spaces(&mut self) -> Result<Vec<Namespace>, VaultError> {
        let (_, keys) = self.parts()?;
        let ids = keys.ids(KeyKind::AUTH);
        Ok(ids
            .filter_map(|id| Namespace::new(KeyKind::AUTH, id))
            .collect())
    }

    /// Новий простір: у ньому — ключ авторизації й дані входу.
    ///
    /// # Errors
    /// Як [`Unlocked::update_keys`].
    pub fn add(&mut self, rng: &mut dyn Entropy) -> Result<Namespace, VaultError> {
        self.add_space(KeyKind::AUTH, rng)
    }

    /// Стирає простір акаунта так само, як [`Unlocked::remove_plugin_space`], і його чати.
    ///
    /// # Errors
    /// Як там; чати, що лишились, прибирає [`drop_stray_chats`](Self::drop_stray_chats).
    pub fn remove(&mut self, id: u32) -> Result<(), VaultError> {
        self.remove_space(space(KeyKind::AUTH, id)?)?;
        self.profile.db.erase_chats(id)?;
        Ok(())
    }

    /// Стирає чати акаунтів, яких у профілі вже немає: вихід обірвався посередині.
    ///
    /// # Errors
    /// Як [`parts`](Self::parts); помилка бази.
    pub fn drop_stray_chats(&mut self) -> Result<(), VaultError> {
        let known = self.spaces()?;
        for id in self.profile.db.chat_spaces()? {
            if !known.iter().any(|ns| ns.id() == id) {
                self.profile.db.erase_chats(id)?;
            }
        }
        Ok(())
    }

    /// Id — випадковий: лічильник чи похідне від плагіна видали б історію встановлень і самі
    /// плагіни, а від акаунта — ID Telegram (`AUDIT.md` S28).
    fn add_space(&mut self, kind: KeyKind, rng: &mut dyn Entropy) -> Result<Namespace, VaultError> {
        // Рядки без ключа — слід обірваного видалення: їхній id теж зайнятий.
        let mut orphans = self.profile.db.namespace_ids(kind)?;
        orphans.extend(self.profile.db.chat_spaces()?);
        let mut key = self.arena.array::<32>()?;
        rng.fill(key.expose_mut())?;
        self.profile.update_keys(self.session, self.arena, |keys| {
            let id = loop {
                let mut id = [0; 4];
                rng.fill(&mut id)?;
                let id = u32::from_le_bytes(id);
                if !orphans.contains(&id) && keys.get(kind, id).is_none() {
                    break id;
                }
            };
            keys.insert(kind, id, key.expose())?;
            space(kind, id)
        })
    }

    fn remove_space(&mut self, ns: Namespace) -> Result<(), VaultError> {
        self.profile.update_keys(self.session, self.arena, |keys| {
            keys.remove(ns.kind(), ns.id());
            Ok(())
        })?;
        self.profile.db.erase_namespace(ns)?;
        Ok(())
    }
}

/// Відкритий профіль: база, ключі й смуга контейнера. Закривають його лише через
/// [`lock`](Self::lock): `Drop` стирає ключі, але журнал бази лишає незлитим.
pub struct Unlocked<D> {
    /// Ключі секретних чатів.
    pub(crate) secrets: Secrets,
    // Далі поля закриваються в цьому порядку: бази — перші.
    pub(crate) own: Profile,
    /// Резервний профіль, який основний показує другим акаунтом.
    pub(crate) reserve: Option<Profile>,
    /// Резервний є, але не відкрився.
    pub(crate) reserve_lost: bool,
    pub(crate) session: Session<D>,
    pub(crate) mk: SecretArray<32>,
    pub(crate) cont_seed: SecretArray<32>,
    pub(crate) slot: SlotIndex,
    pub(crate) known_slots: SlotMask,
    pub(crate) arena: Arena,
    /// Доки живе, сховище не відкриє другого профілю. Останнє: контейнер уже закрито.
    pub(crate) alive: Arc<()>,
}

// Який профіль відкрито, у журналі не назвати (`AUDIT.md` S20).
impl<D> fmt::Debug for Unlocked<D> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Unlocked(..)")
    }
}

/// Профіль не закрився чисто.
pub struct LockError<D> {
    /// Чому.
    pub error: VaultError,
    /// Профіль, якщо база лишилась відкритою: її ключ ще в пам'яті. Ядро повторює, а не вийшло —
    /// переходить у суворий режим. `None` — усе закрито й стерто, але останні зміни могли не
    /// дійти до бази; їх доробить наступне відкриття.
    pub still_open: Option<Box<Unlocked<D>>>,
}

impl<D> fmt::Debug for LockError<D> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LockError")
            .field("error", &self.error)
            .field("still_open", &self.still_open.is_some())
            .finish()
    }
}

/// Ім'я запису в просторі налаштувань.
const LOCK_SETTINGS: &[u8] = b"kg/lock";

fn prefs() -> Result<Namespace, VaultError> {
    Namespace::new(KeyKind::PREFS, 0).ok_or(VaultError::Damaged)
}

fn space(kind: KeyKind, id: u32) -> Result<Namespace, VaultError> {
    Namespace::new(kind, id).ok_or(VaultError::Damaged)
}

impl<D: Device + Send + 'static> Unlocked<D> {
    /// База профілю.
    #[must_use]
    pub const fn database(&self) -> &Database {
        &self.own.db
    }

    /// База й ключі разом: простір імен бере і те, і те.
    ///
    /// # Errors
    /// [`VaultError::Damaged`] — не буває: ключі перевірено при відкритті.
    pub fn parts(&mut self) -> Result<(&Database, KeyringBody<'_>), VaultError> {
        self.own.parts()
    }

    /// База резервного профілю, якщо він є: другий акаунт основного.
    #[must_use]
    pub fn reserve(&self) -> Option<&Database> {
        self.reserve.as_ref().map(|r| &r.db)
    }

    /// Як [`parts`](Self::parts), але резервного; `None` — його немає.
    ///
    /// # Errors
    /// Як там.
    pub fn reserve_parts(&mut self) -> Result<Option<(&Database, KeyringBody<'_>)>, VaultError> {
        self.reserve.as_mut().map(Profile::parts).transpose()
    }

    /// Резервний профіль створювали, але його том не відкрився. Пароль-примус тоді стирає все.
    #[must_use]
    pub const fn reserve_lost(&self) -> bool {
        self.reserve_lost
    }

    /// Чи це прихований профіль. Від цього залежить режим блокування (рішення власника
    /// 15/12/2026), тож знає лише ядро: ні в журнал, ні в UI.
    #[must_use]
    pub const fn is_hidden(&self) -> bool {
        !self.slot.is_main_region()
    }

    /// Налаштування блокування профілю; не збережені — за замовчуванням.
    ///
    /// # Errors
    /// [`VaultError::Store`].
    pub fn lock_settings(&mut self) -> Result<LockSettings, VaultError> {
        let (db, keys) = self.parts()?;
        let store = db.namespace(prefs()?, &keys)?;
        let saved = store.get(LOCK_SETTINGS)?;
        Ok(saved.map_or_else(LockSettings::default, |v| LockSettings::decode(v.value())))
    }

    /// Зберігає їх. Ядро передає й [`crate::Machine`] — подією [`crate::Event::Settings`].
    ///
    /// # Errors
    /// [`VaultError::Store`].
    pub fn set_lock_settings(
        &mut self,
        settings: LockSettings,
        rng: &mut dyn Entropy,
    ) -> Result<(), VaultError> {
        let (db, keys) = self.parts()?;
        let store = db.namespace(prefs()?, &keys)?;
        Ok(store.put(LOCK_SETTINGS, &settings.encode(), rng)?)
    }

    /// Змінює ключі профілю й записує їх. Помилка `change` нічого не змінює.
    ///
    /// # Errors
    /// Помилка `change`; [`VaultError::Store`] — на диску старі або нові ключі.
    pub fn update_keys<T>(
        &mut self,
        change: impl FnOnce(&mut KeyringBody<'_>) -> Result<T, VaultError>,
    ) -> Result<T, VaultError> {
        self.own.update_keys(&self.session, &self.arena, change)
    }

    /// Як [`update_keys`](Self::update_keys), але резервного профілю.
    ///
    /// # Errors
    /// Як там; [`VaultError::NoReserve`].
    pub fn update_reserve_keys<T>(
        &mut self,
        change: impl FnOnce(&mut KeyringBody<'_>) -> Result<T, VaultError>,
    ) -> Result<T, VaultError> {
        let reserve = self.reserve.as_mut().ok_or(VaultError::NoReserve)?;
        reserve.update_keys(&self.session, &self.arena, change)
    }

    /// Акаунти профілю.
    pub const fn accounts(&mut self) -> Accounts<'_, D> {
        Accounts {
            profile: &mut self.own,
            ring: self.secrets.ring.as_ref(),
            session: &self.session,
            arena: &self.arena,
        }
    }

    /// Акаунти резервного профілю: у нього входять заздалегідь, бо під примусом коду вже не
    /// отримати. `None` — його немає.
    pub fn reserve_accounts(&mut self) -> Option<Accounts<'_, D>> {
        Some(Accounts {
            profile: self.reserve.as_mut()?,
            ring: None,
            session: &self.session,
            arena: &self.arena,
        })
    }

    /// Новий простір імен плагіна зі своїм ключем.
    ///
    /// # Errors
    /// Як [`update_keys`](Self::update_keys).
    pub fn add_plugin_space(&mut self, rng: &mut dyn Entropy) -> Result<Namespace, VaultError> {
        self.accounts().add_space(KeyKind::PLUGIN, rng)
    }

    /// Чати акаунта з простором `space`.
    pub fn chats(&mut self, space: u32) -> Chats<'_> {
        self.own.db.chats(space, self.secrets.ring.as_ref())
    }

    /// Чим тримаються секретні чати.
    #[must_use]
    pub const fn secret_keys(&self) -> SecretKeys {
        self.secrets.keys
    }

    /// Секретні чати були, а ключ у чипі стерто: їх більше немає.
    #[must_use]
    pub const fn secrets_lost(&self) -> bool {
        self.secrets.lost
    }

    /// Стирає простір плагіна: спершу ключ, потім рядки. Ключ лишається в старій копії
    /// `keyring.bin`, якщо її зберегла флеш (`AUDIT.md` S19).
    ///
    /// # Errors
    /// Як [`update_keys`](Self::update_keys); рядки без ключа прибирає повтор.
    pub fn remove_plugin_space(&mut self, id: u32) -> Result<(), VaultError> {
        self.accounts().remove_space(space(KeyKind::PLUGIN, id)?)
    }

    /// Збільшує контейнер до `groups` груп. Місця більшає в усіх профілів.
    ///
    /// # Errors
    /// Як [`Session::grow`].
    pub fn grow(&self, groups: u32, progress: &mut dyn FnMut(u32)) -> Result<(), VaultError> {
        Ok(self.session.grow(groups, progress)?)
    }

    /// Блокування: зливає журнали, закриває бази, тоді контейнер; усі ключі стерто.
    ///
    /// # Errors
    /// [`LockError`].
    pub fn lock(mut self) -> Result<(), LockError<D>> {
        let mut result = Ok(());
        if let Some(Err((error, open))) = self.reserve.take().map(Profile::close) {
            if open.is_some() {
                self.reserve = open.map(|reserve| *reserve);
                return Err(LockError {
                    error,
                    still_open: Some(Box::new(self)),
                });
            }
            result = Err(error);
        }
        let Self {
            secrets,
            own,
            reserve,
            reserve_lost,
            session,
            mk,
            cont_seed,
            slot,
            known_slots,
            arena,
            alive,
        } = self;
        if let Err((error, open)) = own.close() {
            if let Some(own) = open {
                return Err(LockError {
                    error,
                    still_open: Some(Box::new(Self {
                        secrets,
                        own: *own,
                        reserve,
                        reserve_lost,
                        session,
                        mk,
                        cont_seed,
                        slot,
                        known_slots,
                        arena,
                        alive,
                    })),
                });
            }
            result = result.and(Err(error));
        }
        drop(secrets);
        let container = session.close().map_err(VaultError::from);
        drop(alive);
        result.and(container).map_err(|error| LockError {
            error,
            still_open: None,
        })
    }
}
