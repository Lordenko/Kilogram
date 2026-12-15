//! Відкритий профіль.

use std::fmt;
use std::sync::Arc;

use kg_crypto::{Entropy, KEYRING_BODY_LEN, KeyKind, KeyringBody, Namespace, SlotIndex, SlotMask};
use kg_secmem::{Arena, SecretArray};
use kg_store::{Database, Device, Session, VolumeId};

use crate::VaultError;

/// Відкритий профіль: база, ключі й смуга контейнера. Закривають його лише через
/// [`lock`](Self::lock): `Drop` стирає ключі, але журнал бази лишає незлитим.
pub struct Unlocked<D> {
    // Поля закриваються в цьому порядку: база — перша.
    pub(crate) db: Database,
    pub(crate) session: Session<D>,
    pub(crate) volume: VolumeId,
    pub(crate) keyring: SecretArray<KEYRING_BODY_LEN>,
    pub(crate) mk: SecretArray<32>,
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

fn plugin_space(id: u32) -> Result<Namespace, VaultError> {
    Namespace::new(KeyKind::PLUGIN, id).ok_or(VaultError::Damaged)
}

impl<D: Device + Send + 'static> Unlocked<D> {
    /// База профілю.
    #[must_use]
    pub const fn database(&self) -> &Database {
        &self.db
    }

    /// База й ключі разом: простір імен бере і те, і те.
    ///
    /// # Errors
    /// [`VaultError::Damaged`] — не буває: ключі перевірено при відкритті.
    pub fn parts(&mut self) -> Result<(&Database, KeyringBody<'_>), VaultError> {
        Ok((&self.db, KeyringBody::parse(self.keyring.expose_mut())?))
    }

    /// Змінює ключі профілю й записує їх. Помилка `change` нічого не змінює.
    ///
    /// # Errors
    /// Помилка `change`; [`VaultError::Store`] — на диску старі або нові ключі.
    pub fn update_keys<T>(
        &mut self,
        change: impl FnOnce(&mut KeyringBody<'_>) -> Result<T, VaultError>,
    ) -> Result<T, VaultError> {
        let mut next = self.arena.array::<KEYRING_BODY_LEN>()?;
        next.expose_mut().copy_from_slice(self.keyring.expose());
        let result = change(&mut KeyringBody::parse(next.expose_mut())?)?;
        self.session.set_keyring(self.volume, next.expose())?;
        self.keyring = next;
        Ok(result)
    }

    /// Новий простір імен плагіна зі своїм ключем. Id — випадковий: лічильник чи похідне від
    /// плагіна видали б історію встановлень і самі плагіни (`AUDIT.md` S28).
    ///
    /// # Errors
    /// Як [`update_keys`](Self::update_keys).
    pub fn add_plugin_space(&mut self, rng: &mut dyn Entropy) -> Result<Namespace, VaultError> {
        // Рядки без ключа — слід обірваного видалення: їхній id теж зайнятий.
        let orphans = self.db.namespace_ids(KeyKind::PLUGIN)?;
        let mut key = self.arena.array::<32>()?;
        rng.fill(key.expose_mut())?;
        self.update_keys(|keys| {
            let id = loop {
                let mut id = [0; 4];
                rng.fill(&mut id)?;
                let id = u32::from_le_bytes(id);
                if !orphans.contains(&id) && keys.get(KeyKind::PLUGIN, id).is_none() {
                    break id;
                }
            };
            keys.insert(KeyKind::PLUGIN, id, key.expose())?;
            plugin_space(id)
        })
    }

    /// Стирає простір плагіна: спершу ключ, потім рядки. Ключ лишається в старій копії
    /// `keyring.bin`, якщо її зберегла флеш (`AUDIT.md` S19).
    ///
    /// # Errors
    /// Як [`update_keys`](Self::update_keys); рядки без ключа прибирає повтор.
    pub fn remove_plugin_space(&mut self, id: u32) -> Result<(), VaultError> {
        self.update_keys(|keys| {
            keys.remove(KeyKind::PLUGIN, id);
            Ok(())
        })?;
        self.db.erase_namespace(plugin_space(id)?)?;
        Ok(())
    }

    /// Збільшує контейнер до `groups` груп. Місця більшає в усіх профілів.
    ///
    /// # Errors
    /// Як [`Session::grow`].
    pub fn grow(&self, groups: u32, progress: &mut dyn FnMut(u32)) -> Result<(), VaultError> {
        Ok(self.session.grow(groups, progress)?)
    }

    /// Блокування: зливає журнал, закриває базу, тоді контейнер; усі ключі стерто.
    ///
    /// # Errors
    /// [`LockError`].
    pub fn lock(self) -> Result<(), LockError<D>> {
        let Self {
            db,
            session,
            volume,
            keyring,
            mk,
            slot,
            known_slots,
            arena,
            alive,
        } = self;
        let database = match db.close_for_lock() {
            Ok(()) => Ok(()),
            Err(e) => match e.db {
                Some(db) => {
                    return Err(LockError {
                        error: e.error.into(),
                        still_open: Some(Box::new(Self {
                            db,
                            session,
                            volume,
                            keyring,
                            mk,
                            slot,
                            known_slots,
                            arena,
                            alive,
                        })),
                    });
                }
                None => Err(e.error),
            },
        };
        let container = session.close();
        drop(alive);
        database.and(container).map_err(|e| LockError {
            error: e.into(),
            still_open: None,
        })
    }
}
