//! Ключі авторизації в арені й строки тимчасових ключів.
//!
//! Весь трафік шифрують тимчасові ключі (PFS). Перший — робочий. Другий чекає на блокування:
//! сервер не прив'язує ключ довше ніж на 36 годин, а онлайн при блокуванні — 48 (`AUDIT.md` C3).

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use grammers_crypto::{AuthKey, KeyBytes};
use grammers_mtproto::pfs::{Binding, msg_id_at, random_i64};
use kg_secmem::{Arena, SecMemError, SecretArray};

struct Locked(SecretArray<256>);

impl KeyBytes for Locked {
    fn expose(&self) -> &[u8; 256] {
        self.0.expose()
    }
}

/// Той самий ключ, але в заблокованій пам'яті.
pub(crate) fn account_key(arena: &Arena, key: &[u8; 256]) -> Result<AuthKey, SecMemError> {
    let mut place = arena.array()?;
    place.expose_mut().copy_from_slice(key);
    Ok(AuthKey::new(Arc::new(Locked(place))))
}

/// Секунди: як довго що діє.
pub(super) struct Times {
    /// На скільки прив'язується робочий ключ. Сервер дозволяє до 36 годин.
    pub(super) life: i32,
    /// Лишилось менше — новий робочий ключ. Доки прив'язати запасний ще не можна
    /// ([`Self::hold`] мінус 36 годин), блокування живе на робочому.
    pub(super) fresh: i32,
    /// Скільки сервер пам'ятає запасний ключ.
    pub(super) spare: i32,
    /// Скільки ядро на зв'язку після блокування (рішення власника 22/12/2026).
    pub(super) hold: i32,
    /// Коли після блокування запасний ключ уже можна прив'язати.
    pub(super) first: i32,
    /// Крок між прив'язками, підписаними наперед. Сервер приймає `msg_id`, не старший за 300
    /// секунд, тож менший крок накриває весь час без проміжків: комп'ютер може спати будь-коли.
    pub(super) step: i32,
    /// Як часто дивитись на годинник: у сні таймери стоять.
    pub(super) tick: Duration,
}

const HOUR: i32 = 60 * 60;

pub(super) const TIMES: Times = Times {
    life: 35 * HOUR,
    fresh: 25 * HOUR,
    spare: 72 * HOUR,
    hold: 48 * HOUR,
    first: 12 * HOUR + 10 * 60,
    step: 240,
    tick: Duration::from_secs(30),
};

/// Те саме за хвилини — для живої перевірки.
#[cfg_attr(not(feature = "dev"), allow(dead_code))]
pub(super) const HASTY: Times = Times {
    life: 120,
    fresh: 80,
    spare: 600,
    hold: 90,
    first: 20,
    step: 10,
    tick: Duration::from_secs(2),
};

/// Тимчасовий ключ.
#[derive(Clone)]
pub(super) struct Temporary {
    pub(super) key: AuthKey,
    pub(super) salt: i64,
    /// Коли сервер його забуде, за годинником сервера.
    pub(super) ends: i32,
}

/// Час сервера в секундах, якщо його годинник іде на `offset` попереду нашого.
pub(super) fn server_now(offset: i32) -> i32 {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    // Як у протоколі: час — молодші 32 біти.
    let now = u32::try_from(now & u64::from(u32::MAX)).unwrap_or(0);
    now.cast_signed().wrapping_add(offset)
}

/// Запасний ключ і прив'язки до постійного, підписані до блокування.
pub(super) struct Reserve {
    pub(super) key: Temporary,
    /// Коли перестане діяти, якщо його прив'язати: раніше, ніж забуде сервер.
    pub(super) ends: i32,
    /// За часом.
    bindings: Vec<Binding>,
    /// Першу з них надіслано, а чи дійшла вона — невідомо.
    pub(super) uncertain: bool,
}

impl Reserve {
    /// Підписує все, що знадобиться до кінця `hold`; після цього постійний ключ не потрібен.
    ///
    /// `working` — кінець строку робочого ключа. Не доживе він до звичайної першої прив'язки —
    /// запасний береться одразу, хоч і на коротше: півдня без зв'язку гірше.
    pub(super) fn sign(
        key: Temporary,
        permanent: &AuthKey,
        now: i32,
        working: i32,
        times: &Times,
    ) -> Self {
        let lives = working > now.saturating_add(times.first).saturating_add(times.step);
        let from = if lives { times.first } else { 0 };
        let longest = times.hold.saturating_sub(times.first);
        let end = now.saturating_add(from.saturating_add(longest));
        let end = end.min(key.ends);
        let mut bindings = Vec::new();
        let mut at = now.saturating_add(from);
        while at < end {
            // Сесія в кожної прив'язки своя: повтор після обриву — з чистого аркуша.
            bindings.push(Binding::sign(
                permanent,
                &key.key,
                random_i64(),
                msg_id_at(at),
                end,
            ));
            at = at.saturating_add(times.step);
        }
        Self {
            key,
            ends: end,
            bindings,
            uncertain: false,
        }
    }

    /// Прив'язка, яку сервер прийме зараз. Старіші вже нікому не потрібні.
    pub(super) fn ready(&mut self, now: i32) -> Option<Binding> {
        // Годинник сервера ми знаємо з точністю до секунди.
        let soon = i64::from(now).saturating_add(2);
        let past = self.bindings.iter().filter(|b| b.sent_at() <= soon).count();
        self.bindings.drain(..past.saturating_sub(1));
        self.bindings
            .first()
            .filter(|b| b.sent_at() <= soon)
            .cloned()
    }

    /// Перша прив'язка не спрацювала; наступна — за крок.
    pub(super) fn skip(&mut self) {
        self.uncertain = false;
        if !self.bindings.is_empty() {
            self.bindings.remove(0);
        }
    }

    /// Чи від ключа вже нічого не дочекатись.
    pub(super) const fn is_over(&self, now: i32) -> bool {
        self.ends <= now || self.bindings.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reserve(times: &Times) -> Reserve {
        let key = Temporary {
            key: AuthKey::from_bytes([1; 256]),
            salt: 0,
            ends: times.spare.saturating_add(1_000_000),
        };
        let working = times.fresh.saturating_add(1_000_000);
        Reserve::sign(
            key,
            &AuthKey::from_bytes([2; 256]),
            1_000_000,
            working,
            times,
        )
    }

    /// Робочий ключ от-от скінчиться, а нового без мережі не взяти: запасний — одразу.
    #[test]
    fn spare_takes_over_at_once_when_the_working_key_is_ending() {
        for working in [0, 1_000_000 + TIMES.first] {
            let spare = reserve(&TIMES).key;
            let permanent = AuthKey::from_bytes([2; 256]);
            let mut reserve = Reserve::sign(spare, &permanent, 1_000_000, working, &TIMES);
            assert!(reserve.ready(1_000_000).is_some());
            assert_eq!(reserve.ends, 1_000_000 + TIMES.hold - TIMES.first);
        }
    }

    /// Хоч коли комп'ютер прокинеться, є прив'язка, яку сервер ще прийме.
    #[test]
    fn bindings_cover_the_hold_without_gaps() {
        for times in [&TIMES, &HASTY] {
            let mut reserve = reserve(times);
            assert_eq!(reserve.ends, 1_000_000 + times.hold);
            assert!(reserve.ready(1_000_000 + times.first - 60).is_none());
            for passed in times.first..times.hold - 2 {
                let now = 1_000_000 + passed;
                let sent = reserve.ready(now).unwrap().sent_at();
                let age = i64::from(now) - sent;
                assert!((-2..=240).contains(&age), "{passed}: {age}");
            }
        }
    }

    /// Прив'язка дозволяє строк не довший, ніж приймає сервер.
    #[test]
    fn expiry_is_within_what_the_server_binds() {
        const {
            assert!(TIMES.hold - TIMES.first <= 36 * HOUR);
            assert!(TIMES.life <= 36 * HOUR);
            // Робочий ключ доживе до першої прив'язки запасного.
            assert!(TIMES.fresh > TIMES.first);
            // Запасного, створеного разом із робочим, вистачає до кінця строку.
            assert!(TIMES.spare - TIMES.life + TIMES.fresh > TIMES.hold);
        }
    }

    #[test]
    fn skipped_binding_gives_way_to_the_next() {
        let mut reserve = reserve(&TIMES);
        let now = 1_000_000 + TIMES.first;
        let first = reserve.ready(now).unwrap().sent_at();
        reserve.skip();
        assert!(reserve.ready(now).is_none());
        let next = reserve.ready(now + TIMES.step).unwrap().sent_at();
        assert_eq!(next, first + i64::from(TIMES.step));
        assert!(!reserve.is_over(now) && reserve.is_over(reserve.ends));
        while !reserve.bindings.is_empty() {
            reserve.skip();
        }
        assert!(reserve.is_over(now));
    }

    #[test]
    fn locked_key_is_the_same_key() {
        let arena = Arena::new(4096).unwrap();
        let plain = AuthKey::from_bytes([7; 256]);
        let key = account_key(&arena, plain.expose()).unwrap();
        assert_eq!(key.key_id(), plain.key_id());
        assert!(arena.in_use() > 0);
        drop(key);
        assert_eq!(arena.in_use(), 0);
    }
}
