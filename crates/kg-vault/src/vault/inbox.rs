//! Вхідна скринька основного профілю: туди заблоковане ядро кладе листи секретних чатів
//! (`SECURITY.md`, «Вхідні, поки заблоковано»).
//!
//! Після блокування [`Vault`] має лише щілину — покласти нею можна, прочитати ні. Відкрити чи
//! стерти сховище, поки вона є, не можна: `must_be_closed` забирає її першою.

use kg_crypto::{Entropy, KeyKind, KeyringBody};
use kg_secmem::{Arena, SecretArray};
use kg_store::{ContainerError, Device, Letter, StoreError};

use super::Vault;
use crate::{Host, LockError, Unlocked, VaultError};

impl<D: Device + Send + 'static> Unlocked<D> {
    /// Готує скриньку акаунта: місце й ключ. `false` — у прихованого профілю її не буває: після
    /// блокування він не лишає нічого.
    ///
    /// # Errors
    /// Немає місця; помилка бази чи keyring.
    pub fn make_inbox(&mut self, space: u32, rng: &mut dyn Entropy) -> Result<bool, VaultError> {
        if self.is_hidden() {
            return Ok(false);
        }
        self.own.db.make_inbox(space)?;
        if self.inbox_secret(space)?.is_none() {
            self.change_inbox_key(space, rng)?;
        }
        Ok(true)
    }

    /// Що прийшло, поки профіль було заблоковано, і скільки блоків це займає.
    ///
    /// # Errors
    /// Помилка бази чи пристрою.
    pub fn letters(&mut self, space: u32) -> Result<(Vec<Letter>, u32), VaultError> {
        let Some(secret) = self.inbox_secret(space)? else {
            return Ok((Vec::new(), 0));
        };
        Ok(self.own.db.letters(space, secret.expose(), &self.arena)?)
    }

    /// Стирає прочитане: шум на місці листів і нова пара ключів. Листи вже мусять бути в базі.
    ///
    /// # Errors
    /// Помилка бази, пристрою чи keyring: скринька лишилась, як була, або вже порожня.
    pub fn empty_inbox(
        &mut self,
        space: u32,
        used: u32,
        rng: &mut dyn Entropy,
    ) -> Result<(), VaultError> {
        self.own.db.clear_inbox(space, used)?;
        self.change_inbox_key(space, rng)
    }

    pub(super) fn inbox_secret(
        &mut self,
        space: u32,
    ) -> Result<Option<SecretArray<32>>, VaultError> {
        let mut own = self.arena.array::<32>()?;
        let (_, keys) = self.parts()?;
        Ok(keys.get(KeyKind::INBOX, space).map(|key| {
            own.expose_mut().copy_from_slice(key);
            own
        }))
    }

    fn change_inbox_key(&mut self, space: u32, rng: &mut dyn Entropy) -> Result<(), VaultError> {
        let mut key = self.arena.array::<32>()?;
        rng.fill(key.expose_mut())?;
        self.update_keys(|keys: &mut KeyringBody<'_>| {
            Ok(keys.insert(KeyKind::INBOX, space, key.expose())?)
        })
    }
}

impl<H: Host> Vault<H> {
    /// Блокує профіль. `inbox` — чий акаунт лишається на зв'язку й де тримати те, що знатиме
    /// щілина його скриньки: арена сховища після блокування мусить бути порожня.
    ///
    /// # Errors
    /// Як [`Unlocked::lock`]. Скриньки, яку не вдалось підготувати, просто немає: листи чекатимуть
    /// на сервері.
    pub fn lock(
        &mut self,
        mut unlocked: Unlocked<H::Device>,
        inbox: Option<(u32, &Arena)>,
    ) -> Result<(), LockError<H::Device>> {
        let slit = inbox.and_then(|(space, arena)| {
            if unlocked.is_hidden() {
                return None;
            }
            let secret = unlocked.inbox_secret(space).ok().flatten()?;
            let device = self.host.open_container().ok().flatten()?;
            let db = &unlocked.own.db;
            db.slit(space, secret.expose(), device, arena)
                .ok()
                .flatten()
        });
        unlocked.lock()?;
        self.slit = slit;
        Ok(())
    }

    /// Чи є куди класти листи.
    #[must_use]
    pub const fn has_slit(&self) -> bool {
        self.slit.is_some()
    }

    /// Кладе листи заблокованого профілю. Повернулась — листи переживуть збій живлення.
    ///
    /// # Errors
    /// Щілини немає; скринька повна; пристрій відмовив. Невдала щілина більше не пише.
    pub fn put_letters(&mut self, letters: &[Letter]) -> Result<(), VaultError> {
        let slit = self.slit.as_mut().ok_or(ContainerError::NotReady);
        let put = slit
            .map_err(StoreError::from)
            .and_then(|slit| slit.put(letters, &mut *self.rng));
        if put.is_err() {
            self.slit = None;
        }
        Ok(put?)
    }

    /// Забуває щілину: на зв'язку вже нікого немає.
    pub fn close_slit(&mut self) {
        self.slit = None;
    }
}
