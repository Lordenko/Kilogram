//! Акаунти Telegram у базі профілю: у кожного — простір `KeyKind::AUTH` зі своїм ключем, тож вихід
//! з акаунта — криптографічне стирання (інваріант 5).

use std::time::{SystemTime, UNIX_EPOCH};

use grammers_crypto::AuthKey;
use kg_crypto::{KeyKind, Namespace, OsEntropy};
use kg_secmem::Arena;
use kg_store::FileDevice;
use kg_vault::Accounts;

use crate::net::{Account, Dc, account_key};

const KEY: &[u8] = b"kg/auth-key";
const RECORD: &[u8] = b"kg/account";
/// Далі — номер датацентру.
const LINE: &[u8] = b"kg/line/";
/// Скільки датацентрів буває.
const LINES: i32 = 5;
const VERSION: u8 = 2;
/// Без «преміума» й часу додавання: так писала фаза 2.
const FIRST_VERSION: u8 = 1;

/// Скільки акаунтів тримає профіль: як у Telegram Desktop, три і ще один за кожен Premium, але не
/// більше шести (`ARCHITECTURE.md` §1.11).
pub(crate) fn limit(premiums: usize) -> usize {
    premiums.saturating_add(3).min(6)
}

/// Записує новий акаунт; `None` — не вдалося, і в профілі його немає.
///
/// Той самий акаунт тут уже є — значить, його не вдалося стерти після виходу: новий його заступає.
pub(crate) fn save(mut profile: Accounts<'_, FileDevice>, account: &Account) -> Option<u32> {
    for old in profile.spaces().ok()? {
        if owner(&mut profile, old) == Some((account.dc.test, account.user_id)) {
            profile.remove(old.id()).ok()?;
        }
    }
    let ns = profile.add(&mut OsEntropy).ok()?;
    if write(&mut profile, ns, account).is_none() {
        let _ = profile.remove(ns.id());
        return None;
    }
    Some(ns.id())
}

fn write(profile: &mut Accounts<'_, FileDevice>, ns: Namespace, account: &Account) -> Option<()> {
    let (db, keys) = profile.parts().ok()?;
    let store = db.namespace(ns, &keys).ok()?;
    store.put(KEY, account.key.expose(), &mut OsEntropy).ok()?;
    let record = encode(account)?;
    store.put(RECORD, &record, &mut OsEntropy).ok()
}

/// Чий це простір: тестовий чи справжній сервер і номер людини.
fn owner(profile: &mut Accounts<'_, FileDevice>, ns: Namespace) -> Option<(bool, i64)> {
    let (db, keys) = profile.parts().ok()?;
    let store = db.namespace(ns, &keys).ok()?;
    let record = decode(store.get(RECORD).ok()??.value())?;
    Some((record.dc.test, record.user_id))
}

/// Нове ім'я чи Premium: не вдалося — сервер скаже знову.
pub(crate) fn rename(mut profile: Accounts<'_, FileDevice>, space: u32, name: &str, premium: bool) {
    let mut save = || {
        let ns = Namespace::new(KeyKind::AUTH, space)?;
        let (db, keys) = profile.parts().ok()?;
        let store = db.namespace(ns, &keys).ok()?;
        let old = decode(store.get(RECORD).ok()??.value())?;
        let new = Record {
            name: name.to_owned(),
            premium,
            ..old
        };
        store.put(RECORD, &new.encode()?, &mut OsEntropy).ok()
    };
    let _ = save();
}

/// Записує постійний ключ чужого датацентру. Не вдалося — сервер дасть новий.
pub(crate) fn save_line(mut profile: Accounts<'_, FileDevice>, space: u32, dc: i32, key: &AuthKey) {
    let mut save = || {
        let ns = profile.spaces().ok()?;
        let ns = ns.into_iter().find(|ns| ns.id() == space)?;
        let (db, keys) = profile.parts().ok()?;
        let store = db.namespace(ns, &keys).ok()?;
        let name = line(dc)?;
        store.put(&name, key.expose(), &mut OsEntropy).ok()
    };
    let _ = save();
}

fn line(dc: i32) -> Option<Vec<u8>> {
    Some([LINE, &[u8::try_from(dc).ok()?]].concat())
}

/// Стирає акаунт. Не вдалося — наступне з'єднання знову скаже, що входу немає, і спробуємо ще.
pub(crate) fn remove(mut profile: Accounts<'_, FileDevice>, space: u32) {
    let _ = profile.remove(space);
}

/// Акаунти профілю та їхні простори, від доданого першим; ключі — одразу в `arena`. Простір без
/// запису — слід обірваного входу: ключ у ньому вже нікому не потрібен.
pub(crate) fn load(mut profile: Accounts<'_, FileDevice>, arena: &Arena) -> Vec<(u32, Account)> {
    let mut found = Vec::new();
    // Вихід, обірваний між ключем і чатами: ключа вже немає, а текст лишився.
    let _ = profile.drop_stray_chats();
    for ns in profile.spaces().unwrap_or_default() {
        match read(&mut profile, ns, arena) {
            Some(Read::Whole(added, account)) => found.push((added, ns.id(), account)),
            Some(Read::Torn) => {
                let _ = profile.remove(ns.id());
            }
            None => {}
        }
    }
    // Номер простору — випадковий: він лише робить порядок однаковим щоразу.
    found.sort_by_key(|(added, space, _)| (*added, *space));
    let found = found.into_iter();
    found.map(|(_, space, account)| (space, account)).collect()
}

enum Read {
    /// Коли додано і сам акаунт.
    Whole(u64, Account),
    Torn,
}

/// `None` — не прочитати: збій диска чи запис новішої версії, тож і стирати не можна.
fn read(profile: &mut Accounts<'_, FileDevice>, ns: Namespace, arena: &Arena) -> Option<Read> {
    let (db, keys) = profile.parts().ok()?;
    let store = db.namespace(ns, &keys).ok()?;
    let (Some(record), Some(key)) = (store.get(RECORD).ok()?, store.get(KEY).ok()?) else {
        return Some(Read::Torn);
    };
    let record = decode(record.value())?;
    let mut lines = Vec::new();
    for other in (1..=LINES).filter(|id| *id != record.dc.id) {
        if let Some(key) = store.get(&line(other)?).ok().flatten()
            && let Ok(key) = key.value().try_into()
            && let Ok(key) = account_key(arena, key)
        {
            lines.push((other, key));
        }
    }
    let account = Account {
        dc: record.dc,
        user_id: record.user_id,
        name: record.name,
        premium: record.premium,
        key: account_key(arena, key.value().try_into().ok()?).ok()?,
        lines,
    };
    Some(Read::Whole(record.added, account))
}

/// Усе про акаунт, крім ключів.
#[derive(Debug, PartialEq, Eq)]
struct Record {
    dc: Dc,
    user_id: i64,
    premium: bool,
    /// Коли додано, мілісекунди Unix-часу: з цього — порядок у перемикачі.
    added: u64,
    name: String,
}

fn encode(account: &Account) -> Option<Vec<u8>> {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    let record = Record {
        dc: account.dc,
        user_id: account.user_id,
        premium: account.premium,
        added: u64::try_from(since.unwrap_or_default().as_millis()).unwrap_or(u64::MAX),
        name: account.name.clone(),
    };
    record.encode()
}

impl Record {
    /// Версія, датацентр, чи тестовий, чи Premium, id, коли додано, ім'я до кінця.
    fn encode(&self) -> Option<Vec<u8>> {
        let mut out = vec![
            VERSION,
            u8::try_from(self.dc.id).ok()?,
            u8::from(self.dc.test),
            u8::from(self.premium),
        ];
        out.extend(self.user_id.to_le_bytes());
        out.extend(self.added.to_le_bytes());
        out.extend(self.name.as_bytes());
        Some(out)
    }
}

fn decode(record: &[u8]) -> Option<Record> {
    let (&[version, dc, test @ 0..=1], rest) = record.split_first_chunk()? else {
        return None;
    };
    let (premium, rest) = match version {
        VERSION => {
            let (premium @ 0..=1, rest) = rest.split_first()? else {
                return None;
            };
            (*premium == 1, rest)
        }
        FIRST_VERSION => (false, rest),
        _ => return None,
    };
    let (user_id, rest) = rest.split_first_chunk()?;
    let (added, name) = match version {
        VERSION => {
            let (added, name) = rest.split_first_chunk()?;
            (u64::from_le_bytes(*added), name)
        }
        _ => (0, rest),
    };
    Some(Record {
        dc: Dc::known(i32::from(dc), test == 1)?,
        user_id: i64::from_le_bytes(*user_id),
        premium,
        added,
        name: str::from_utf8(name).ok()?.to_owned(),
    })
}

/// Який акаунт був на екрані востаннє: з нього й починати. Лише свій: про резервний тут не
/// пам'ятаємо.
pub(crate) mod active {
    use kg_crypto::{KeyKind, Namespace, OsEntropy};
    use kg_store::FileDevice;
    use kg_vault::Unlocked;

    const NAME: &[u8] = b"accounts/active";

    pub(crate) fn put(profile: &mut Unlocked<FileDevice>, space: u32) -> Option<()> {
        let (db, keys) = profile.parts().ok()?;
        let store = db.namespace(Namespace::new(KeyKind::PREFS, 0)?, &keys);
        let space = space.to_le_bytes();
        store.ok()?.put(NAME, &space, &mut OsEntropy).ok()
    }

    pub(crate) fn get(profile: &mut Unlocked<FileDevice>) -> Option<u32> {
        let (db, keys) = profile.parts().ok()?;
        let store = db.namespace(Namespace::new(KeyKind::PREFS, 0)?, &keys);
        let store = store.ok()?;
        let saved = store.get(NAME).ok()??;
        Some(u32::from_le_bytes(saved.value().try_into().ok()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_round_trip() {
        let record = Record {
            dc: Dc { id: 4, test: false },
            user_id: 0x0102_0304_0506_0708,
            premium: true,
            added: 1_798_000_000_123,
            name: "Ім'я Прізвище".into(),
        };
        let bytes = record.encode().unwrap();
        assert_eq!(decode(&bytes).as_ref(), Some(&record));
        for bad in [bytes.get(..19).unwrap(), &[3, 4, 0], &[2, 4, 0, 2], &[]] {
            assert!(decode(bad).is_none());
        }
        // Датацентру, якого немає, не буде й у з'єднанні.
        let dc = Dc { id: 9, test: false };
        assert!(decode(&Record { dc, ..record }.encode().unwrap()).is_none());
    }

    /// Запис фази 2 лишається читабельним.
    #[test]
    fn the_first_version_is_read() {
        let bytes = [&[1, 2, 1][..], &7i64.to_le_bytes(), "Я".as_bytes()].concat();
        let expected = Record {
            dc: Dc { id: 2, test: true },
            user_id: 7,
            premium: false,
            added: 0,
            name: "Я".into(),
        };
        assert_eq!(decode(&bytes), Some(expected));
    }

    #[test]
    fn premium_adds_places_up_to_six() {
        assert_eq!([0, 1, 3, 9].map(limit), [3, 4, 6, 6]);
    }
}
