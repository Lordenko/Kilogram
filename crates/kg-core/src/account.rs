//! Акаунт Telegram у базі профілю: простір `KeyKind::AUTH` зі своїм ключем, тож вихід з акаунта —
//! криптографічне стирання (інваріант 5). Схема — на кілька акаунтів, UI — на один
//! (`ARCHITECTURE.md` §1.10).

use grammers_crypto::AuthKey;
use kg_crypto::{Namespace, OsEntropy};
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
const VERSION: u8 = 1;

/// Записує новий акаунт; `None` — не вдалося, і в профілі його немає.
///
/// UI — на один акаунт, тож попереднього тут бути не мусить. Лишився — його не вдалося стерти, і
/// після наступного розблокування він міг би заступити новий.
pub(crate) fn save(mut profile: Accounts<'_, FileDevice>, account: &Account) -> Option<u32> {
    for old in profile.spaces().ok()? {
        profile.remove(old.id()).ok()?;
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

/// Акаунт профілю і його простір; ключ — одразу в `arena`. Простір без запису — слід обірваного
/// входу: ключ у ньому вже нікому не потрібен.
pub(crate) fn load(mut profile: Accounts<'_, FileDevice>, arena: &Arena) -> Option<(u32, Account)> {
    let mut found = None;
    // Вихід, обірваний між ключем і чатами: ключа вже немає, а текст лишився.
    let _ = profile.drop_stray_chats();
    for ns in profile.spaces().ok()? {
        match read(&mut profile, ns, arena) {
            Some(Read::Whole(account)) => found = found.or(Some((ns.id(), account))),
            Some(Read::Torn) => {
                let _ = profile.remove(ns.id());
            }
            None => {}
        }
    }
    found
}

enum Read {
    Whole(Account),
    Torn,
}

/// `None` — не прочитати: збій диска чи запис новішої версії, тож і стирати не можна.
fn read(profile: &mut Accounts<'_, FileDevice>, ns: Namespace, arena: &Arena) -> Option<Read> {
    let (db, keys) = profile.parts().ok()?;
    let store = db.namespace(ns, &keys).ok()?;
    let (Some(record), Some(key)) = (store.get(RECORD).ok()?, store.get(KEY).ok()?) else {
        return Some(Read::Torn);
    };
    let (dc, user_id, name) = decode(record.value())?;
    let mut lines = Vec::new();
    for other in (1..=LINES).filter(|id| *id != dc.id) {
        if let Some(key) = store.get(&line(other)?).ok().flatten()
            && let Ok(key) = key.value().try_into()
            && let Ok(key) = account_key(arena, key)
        {
            lines.push((other, key));
        }
    }
    Some(Read::Whole(Account {
        dc,
        user_id,
        name,
        key: account_key(arena, key.value().try_into().ok()?).ok()?,
        lines,
    }))
}

/// Версія, датацентр, чи тестовий, id, ім'я до кінця.
fn encode(account: &Account) -> Option<Vec<u8>> {
    let mut out = vec![
        VERSION,
        u8::try_from(account.dc.id).ok()?,
        u8::from(account.dc.test),
    ];
    out.extend(account.user_id.to_le_bytes());
    out.extend(account.name.as_bytes());
    Some(out)
}

fn decode(record: &[u8]) -> Option<(Dc, i64, String)> {
    let (&[VERSION, dc, test @ 0..=1], rest) = record.split_first_chunk()? else {
        return None;
    };
    let (user_id, name) = rest.split_first_chunk()?;
    let dc = Dc::known(i32::from(dc), test == 1)?;
    let name = str::from_utf8(name).ok()?.to_owned();
    Some((dc, i64::from_le_bytes(*user_id), name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_round_trip() {
        let mut account = Account {
            dc: Dc { id: 4, test: false },
            user_id: 0x0102_0304_0506_0708,
            name: "Ім'я Прізвище".into(),
            key: AuthKey::from_bytes([1; 256]),
            lines: Vec::new(),
        };
        let bytes = encode(&account).unwrap();
        let read = decode(&bytes).unwrap();
        assert_eq!(read, (account.dc, account.user_id, account.name.clone()));
        for bad in [bytes.get(..10).unwrap(), &[2, 4, 0], &[]] {
            assert!(decode(bad).is_none());
        }
        // Датацентру, якого немає, не буде й у з'єднанні.
        account.dc.id = 9;
        assert!(decode(&encode(&account).unwrap()).is_none());
    }
}
