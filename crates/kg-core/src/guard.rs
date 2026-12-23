//! Дії екрана безпеки, які міняють слоти сховища: з поточним паролем, у потоці сховища.
//!
//! Чи є паролі-примуси чи прихований профіль, звідси не дізнатись: відповідь — лише «зроблено» чи
//! чому ні, і чому ні — лише після пароля (`AUDIT.md` S160).

use std::time::{Duration, SystemTime};

use kg_crypto::{KeyKind, Namespace, OsEntropy};
use kg_ipc::{GuardAsk, GuardDone, GuardRefusal, Refusal};
use kg_platform::PepperKind;
use kg_secmem::Arena;
use kg_store::FileDevice;
use kg_vault::{
    LinuxHost, NewPassword, Password, PasswordError, ServerActions, Unlocked, Vault, VaultError,
};

use crate::keeper;

/// Як часто нагадувати про хмарний пароль, коли людина просила пізніше.
const REMIND: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// Що зробити. Паролі — в арені сховища.
pub(crate) struct Deed {
    current: Password,
    what: What,
}

enum What {
    ChangePassword(NewPassword),
    AddDuress(NewPassword, ServerActions),
    RemoveDuress,
    CreateHidden(NewPassword),
    MakeReserve,
    /// Послабити межу невдалих спроб.
    EraseAfter(Option<u32>),
}

/// Чому не зроблено. `erase` — невдач стільки, що час стирати все.
pub(crate) struct Failed {
    pub(crate) why: GuardRefusal,
    pub(crate) erase: bool,
    /// Коли можна наступного разу.
    pub(crate) wait: Duration,
}

impl Failed {
    /// Профілю вже немає.
    pub(crate) const fn closed() -> Self {
        Self {
            why: GuardRefusal::Failed,
            erase: false,
            wait: Duration::ZERO,
        }
    }
}

/// Найменша довжина нового пароля — у вигляді, в якому її чекає UI.
pub(crate) fn min_chars(pepper: PepperKind) -> u32 {
    u32::try_from(kg_vault::min_chars(pepper)).unwrap_or(u32::MAX)
}

impl Deed {
    /// `None` — це прохання не про паролі.
    pub(crate) fn new(
        ask: &GuardAsk<'_>,
        arena: &Arena,
        pepper: PepperKind,
    ) -> Option<Result<Self, GuardRefusal>> {
        let fresh = |text| NewPassword::new(arena, text, pepper);
        let (current, what) = match *ask {
            GuardAsk::ChangePassword { current, new } => {
                (current, fresh(new).map(What::ChangePassword))
            }
            GuardAsk::AddDuress {
                log_out,
                end_others,
                current,
                new,
            } => {
                let mut server = ServerActions::NONE;
                if log_out {
                    server = server.with(ServerActions::LOG_OUT);
                }
                if end_others {
                    server = server.with(ServerActions::END_OTHER_SESSIONS);
                }
                (current, fresh(new).map(|new| What::AddDuress(new, server)))
            }
            GuardAsk::RemoveDuress { current } => (current, Ok(What::RemoveDuress)),
            GuardAsk::CreateHidden { current, new } => {
                (current, fresh(new).map(What::CreateHidden))
            }
            GuardAsk::Reserve { current } => (current, Ok(What::MakeReserve)),
            GuardAsk::EraseAfter { times, current } if !current.is_empty() => {
                (current, Ok(What::EraseAfter(limit(times))))
            }
            _ => return None,
        };
        let deed = what.and_then(|what| {
            let current = Password::new(arena, current)?;
            Ok(Self { current, what })
        });
        Some(deed.map_err(|why| refusal(why.into())))
    }

    /// Разом із тим, чи міг старий заголовок лишитись на диску.
    pub(crate) fn perform(
        self,
        vault: &mut Vault<LinuxHost>,
        profile: &mut Unlocked<FileDevice>,
    ) -> Result<(GuardDone, bool), Failed> {
        let current = &self.current;
        let done = match &self.what {
            What::ChangePassword(new) => vault
                .change_password(profile, current, new)
                .map(|done| (GuardDone::PasswordChanged, done)),
            What::AddDuress(new, server) => vault
                .add_duress(profile, current, new, *server)
                .map(|done| (GuardDone::DuressAdded, done)),
            What::RemoveDuress => vault
                .remove_duress(profile, current)
                .map(|done| (GuardDone::DuressRemoved, done)),
            What::CreateHidden(new) => vault
                .create_hidden(profile, current, new)
                .map(|done| (GuardDone::HiddenCreated, done)),
            What::MakeReserve => match vault.create_reserve(profile, current) {
                // Уже є — теж добре: минулого разу до акаунта не дійшло. Заголовка це не міняє.
                Ok(()) | Err(VaultError::ReserveExists) => {
                    return Ok((GuardDone::ReserveReady, false));
                }
                Err(why) => Err(why),
            },
            What::EraseAfter(after) => {
                match vault.set_erase_after(profile, *after, Some(current)) {
                    Ok(()) => return Ok((GuardDone::LimitChanged, false)),
                    Err(why) => Err(why),
                }
            }
        };
        match done {
            Ok((what, done)) => Ok((what, !done.old_wiped)),
            Err(why) => Err(Failed {
                why: refusal(why),
                erase: matches!(why, VaultError::WrongPassword { erase: true }),
                wait: vault.wait(),
            }),
        }
    }
}

/// Межа невдалих спроб, як її шле UI: 0 — без межі.
pub(crate) fn limit(times: u8) -> Option<u32> {
    Some(u32::from(times)).filter(|n| *n != 0)
}

const fn refusal(e: VaultError) -> GuardRefusal {
    match e {
        VaultError::PasswordInUse => GuardRefusal::InUse,
        // Одна відповідь на обидва: інакше прихований профіль казав би про себе сам.
        VaultError::NotMain | VaultError::NoFreeSlot => GuardRefusal::Unavailable,
        VaultError::DuressExists => GuardRefusal::DuressFirst,
        // Забороненого символу в поточному паролі немає ніколи: він про новий.
        VaultError::Password(PasswordError::Empty) => GuardRefusal::WrongPassword,
        e => match keeper::refusal(e) {
            Refusal::WrongPassword => GuardRefusal::WrongPassword,
            Refusal::TooEarly => GuardRefusal::TooEarly,
            Refusal::TooShort => GuardRefusal::TooShort,
            Refusal::TooLong => GuardRefusal::TooLong,
            Refusal::Forbidden => GuardRefusal::Forbidden,
            Refusal::NoSpace => GuardRefusal::NoSpace,
            _ => GuardRefusal::Failed,
        },
    }
}

const REMINDED: &[u8] = b"two-factor/reminded";

fn now() -> u64 {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    since.unwrap_or_default().as_secs()
}

/// Людина просила нагадати про хмарний пароль пізніше.
pub(crate) fn remind_later(profile: &mut Unlocked<FileDevice>) -> Option<()> {
    let (db, keys) = profile.parts().ok()?;
    let store = db.namespace(Namespace::new(KeyKind::PREFS, 0)?, &keys);
    let at = now().to_le_bytes();
    store.ok()?.put(REMINDED, &at, &mut OsEntropy).ok()
}

/// Чи час нагадати. Не прочиталось — час.
pub(crate) fn reminds(profile: &mut Unlocked<FileDevice>) -> bool {
    let mut read = || {
        let (db, keys) = profile.parts().ok()?;
        let store = db.namespace(Namespace::new(KeyKind::PREFS, 0)?, &keys);
        let saved = store.ok()?.get(REMINDED).ok()??;
        Some(u64::from_le_bytes(saved.value().try_into().ok()?))
    };
    read().is_none_or(|at| is_time(at, now()))
}

/// Годинник, переведений назад, нагадування не вимикає.
const fn is_time(asked: u64, now: u64) -> bool {
    match now.checked_sub(asked) {
        Some(passed) => passed >= REMIND.as_secs(),
        None => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hidden_profile_and_a_full_header_refuse_alike() {
        let refused = [VaultError::NotMain, VaultError::NoFreeSlot].map(refusal);
        assert_eq!(refused, [GuardRefusal::Unavailable; 2]);
        // Пароль іншого профілю сховище вже назвало хибним.
        let wrong = VaultError::WrongPassword { erase: true };
        assert_eq!(refusal(wrong), GuardRefusal::WrongPassword);
        assert_eq!(refusal(VaultError::Interrupted), GuardRefusal::Failed);
    }

    #[test]
    fn a_reminder_waits_a_week_and_survives_the_clock() {
        let week = REMIND.as_secs();
        assert!(!is_time(1_000, 1_000));
        assert!(!is_time(1_000, 999 + week));
        assert!(is_time(1_000, 1_000 + week));
        assert!(is_time(1_000, 5));
    }
}
