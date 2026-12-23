//! Вхідна скринька основного профілю: туди заблоковане ядро кладе листи секретних чатів
//! (`SECURITY.md`, «Вхідні, поки заблоковано»).
//!
//! Після блокування [`Vault`] має лише щілину — покласти нею можна, прочитати ні. Відкрити чи
//! стерти сховище, поки вона є, не можна: `must_be_closed` забирає її першою.

use kg_crypto::Entropy;
use kg_secmem::{Arena, SecretArray};
use kg_store::{ContainerError, Device, Letter, StoreError};

use super::Vault;
use crate::{Host, LockError, Unlocked, VaultError};

impl<D: Device + Send + 'static> Unlocked<D> {
    /// Готує скриньку акаунта: місце й ключ. `false` — її не буває в прихованого профілю (після
    /// блокування він не лишає нічого) і поки немає кільця: читати листи однаково нічим, тож ті,
    /// що вже в скриньці, чекають, а нові — на сервері.
    ///
    /// # Errors
    /// Немає місця чи вільних комірок; помилка бази.
    pub fn make_inbox(&mut self, space: u32, rng: &mut dyn Entropy) -> Result<bool, VaultError> {
        if self.is_hidden() || self.secrets.ring.is_none() {
            return Ok(false);
        }
        self.own.db.make_inbox(space)?;
        if self.inbox_secret(space)?.is_none() {
            self.renew_inbox(space, rng)?;
        }
        Ok(true)
    }

    /// Що прийшло, поки профіль було заблоковано, і скільки блоків це займає.
    ///
    /// # Errors
    /// Помилка бази чи пристрою.
    pub fn letters(&self, space: u32) -> Result<(Vec<Letter>, u32), VaultError> {
        let Some(secret) = self.inbox_secret(space)? else {
            return Ok((Vec::new(), 0));
        };
        Ok(self.own.db.letters(space, secret.expose(), &self.arena)?)
    }

    /// Стирає прочитане: шум на місці листів і нова пара ключів, а комірка старої піде в
    /// стирання. Листи вже мусять бути в базі.
    ///
    /// # Errors
    /// Помилка бази чи пристрою: скринька лишилась, як була, або вже порожня.
    pub fn empty_inbox(
        &mut self,
        space: u32,
        used: u32,
        rng: &mut dyn Entropy,
    ) -> Result<(), VaultError> {
        self.own.db.clear_inbox(space, used)?;
        self.renew_inbox(space, rng)
    }

    pub(super) fn inbox_secret(&self, space: u32) -> Result<Option<SecretArray<32>>, VaultError> {
        let Some(ring) = &self.secrets.ring else {
            return Ok(None);
        };
        Ok(self.own.db.inbox_secret(ring, space, &self.arena)?)
    }

    fn renew_inbox(&mut self, space: u32, rng: &mut dyn Entropy) -> Result<(), VaultError> {
        let ring = self.secrets.ring.as_ref().ok_or(StoreError::NoRing)?;
        let db = &mut self.own.db;
        Ok(db.renew_inbox(ring, space, rng, &self.arena)?)
    }
}

impl<H: Host> Vault<H> {
    /// Блокує профіль. `spaces` — чиї акаунти лишаються на зв'язку, `arena` — де тримати те, що
    /// знатимуть щілини їхніх скриньок: арена сховища після блокування мусить бути порожня.
    ///
    /// # Errors
    /// Як [`Unlocked::lock`]. Скриньки, яку не вдалось підготувати, просто немає: листи чекатимуть
    /// на сервері.
    pub fn lock(
        &mut self,
        unlocked: Unlocked<H::Device>,
        spaces: &[u32],
        arena: &Arena,
    ) -> Result<(), LockError<H::Device>> {
        let slit = |space: u32| {
            if unlocked.is_hidden() {
                return None;
            }
            let secret = unlocked.inbox_secret(space).ok().flatten()?;
            // Імпорт міг і не вдатись: непрочитане лишається, де лежить.
            let (_, used) = unlocked.letters(space).ok()?;
            let device = self.host.open_container().ok().flatten()?;
            let db = &unlocked.own.db;
            let slit = db.slit(space, secret.expose(), device, used, arena);
            Some((space, slit.ok().flatten()?))
        };
        let slits = spaces.iter().filter_map(|space| slit(*space)).collect();
        unlocked.lock()?;
        self.slits = slits;
        Ok(())
    }

    /// Чи є куди класти листи акаунта з простором `space`.
    #[must_use]
    pub fn has_slit(&self, space: u32) -> bool {
        self.slits.iter().any(|(own, _)| *own == space)
    }

    /// Кладе листи заблокованого профілю. Повернулась — листи переживуть збій живлення.
    ///
    /// # Errors
    /// Щілини немає; скринька повна; пристрій відмовив. Невдала щілина більше не пише.
    pub fn put_letters(&mut self, space: u32, letters: &[Letter]) -> Result<(), VaultError> {
        let slit = self.slits.iter_mut().find(|(own, _)| *own == space);
        let slit = slit.ok_or(ContainerError::NotReady);
        let put = slit
            .map_err(StoreError::from)
            .and_then(|(_, slit)| slit.put(letters, &mut *self.rng));
        if put.is_err() {
            self.close_slit(space);
        }
        Ok(put?)
    }

    /// Забуває щілину: цей акаунт уже не на зв'язку.
    pub fn close_slit(&mut self, space: u32) {
        self.slits.retain(|(own, _)| *own != space);
    }

    /// Забуває всі.
    pub fn close_slits(&mut self) {
        self.slits.clear();
    }
}
