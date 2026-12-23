//! Ключ дзвінка (<https://core.telegram.org/api/end-to-end/voice-calls>).
//!
//! Хто дзвонить, спершу показує лише хеш свого числа, і саме число — коли вже отримав чуже. Інакше
//! людина посередині могла б підібрати свої числа так, щоб чотири емодзі збіглись: їх лише
//! 333⁴ ≈ 2³³.
//!
//! Кожен крок забирає себе самого: друге оновлення з тим самим дзвінком уже нікуди застосувати
//! (сервер чи людина посередині могли б інакше спробувати кілька чисел).

use grammers_crypto::dh::DhNumber;
use grammers_crypto::sha256;
use kg_crypto::{Entropy, wipe_call_stack};
use kg_secmem::{Arena, wipe};

use crate::{E2eError, Group, Secret, SharedKey};

/// Скільки емодзі звіряють.
pub const EMOJI: usize = 4;

/// Таблиця однакова в усіх клієнтів: звірено з TDLib (`td/telegram/misc.cpp`) і Telegram Desktop
/// (`calls_emoji_fingerprint.cpp`) 22/12/2026.
const TABLE: &str = include_str!("emoji.txt");
const TABLE_LEN: u64 = 333;

/// Ключ, про який домовились.
pub struct CallKey {
    /// Сам ключ: його отримує лише процес рушія.
    pub key: SharedKey,
    /// Відбиток для сервера.
    pub fingerprint: i64,
    /// Що показати людині: у співрозмовника мусить бути те саме.
    pub emoji: [&'static str; EMOJI],
}

impl CallKey {
    fn new(key: SharedKey, g_a: &[u8]) -> Self {
        Self {
            fingerprint: key.fingerprint(),
            emoji: emoji(&key, g_a),
            key,
        }
    }
}

/// Дзвінок, який починаємо ми.
pub struct Caller {
    secret: Secret,
}

impl Caller {
    /// Бере нове число.
    ///
    /// # Errors
    /// [`E2eError::Memory`].
    pub fn new(
        group: &Group,
        arena: &Arena,
        entropy: &mut impl Entropy,
        random: &[u8],
    ) -> Result<Self, E2eError> {
        let secret = group.secret(arena, entropy, random)?;
        Ok(Self { secret })
    }

    /// `g_a_hash` для `phone.requestCall`.
    pub fn promise(&self) -> [u8; 32] {
        sha256!(self.secret.public())
    }

    /// Співрозмовник відповів числом `g_b`. Повертає ключ і `g_a` для `phone.confirmCall`.
    ///
    /// # Errors
    /// [`E2eError::Range`], [`E2eError::Memory`].
    pub fn accepted(
        self,
        group: &Group,
        arena: &Arena,
        g_b: &[u8],
    ) -> Result<(CallKey, DhNumber), E2eError> {
        let g_a = *self.secret.public();
        let key = self.secret.agree(group, arena, g_b)?;
        Ok((CallKey::new(key, &g_a), g_a))
    }
}

/// Дзвінок, на який відповідаємо.
pub struct Callee {
    promise: [u8; 32],
    secret: Secret,
}

impl Callee {
    /// `promise` — `g_a_hash` із запиту.
    ///
    /// # Errors
    /// [`E2eError::Mismatch`] — це не хеш; [`E2eError::Memory`].
    pub fn new(
        group: &Group,
        arena: &Arena,
        entropy: &mut impl Entropy,
        random: &[u8],
        promise: &[u8],
    ) -> Result<Self, E2eError> {
        let promise = promise.try_into().map_err(|_| E2eError::Mismatch)?;
        let secret = group.secret(arena, entropy, random)?;
        Ok(Self { promise, secret })
    }

    /// `g_b` для `phone.acceptCall`.
    pub const fn answer(&self) -> &DhNumber {
        self.secret.public()
    }

    /// Той, хто дзвонить, розкрив `g_a`.
    ///
    /// # Errors
    /// [`E2eError::Mismatch`] — число не те, яке обіцяли, чи відбиток інший; [`E2eError::Range`],
    /// [`E2eError::Memory`].
    pub fn confirmed(
        self,
        group: &Group,
        arena: &Arena,
        g_a: &[u8],
        fingerprint: i64,
    ) -> Result<CallKey, E2eError> {
        if sha256!(g_a) != self.promise {
            return Err(E2eError::Mismatch);
        }
        let key = CallKey::new(self.secret.agree(group, arena, g_a)?, g_a);
        if key.fingerprint == fingerprint {
            Ok(key)
        } else {
            Err(E2eError::Mismatch)
        }
    }
}

/// SHA-256 від ключа й `g_a`, чотири числа по 8 байтів, кожне без старшого біта — за модулем 333.
fn emoji(key: &SharedKey, g_a: &[u8]) -> [&'static str; EMOJI] {
    let mut hash = sha256!(key.expose(), g_a);
    wipe_call_stack();
    let mut out = [""; EMOJI];
    for (out, part) in out.iter_mut().zip(hash.as_chunks::<8>().0) {
        *out = pick(u64::from_be_bytes(*part));
    }
    wipe(&mut hash);
    out
}

fn pick(number: u64) -> &'static str {
    let place = (number & (u64::MAX >> 1)) % TABLE_LEN;
    let place = usize::try_from(place).unwrap_or(0);
    TABLE.lines().nth(place).unwrap_or("")
}

#[cfg(test)]
// Заблокованої пам'яті на Windows іще немає (`kg-secmem`).
#[cfg(unix)]
#[allow(clippy::indexing_slicing, clippy::arithmetic_side_effects)]
mod tests {
    use std::collections::BTreeSet;

    use kg_crypto::OsEntropy;

    use super::*;
    use crate::dh::tests::{arena, group};

    #[test]
    fn a_call_ends_with_one_key_and_the_same_emoji() {
        let (arena, group) = (arena(), group());
        let caller = Caller::new(&group, &arena, &mut OsEntropy, &[1; 256]).unwrap();
        let promise = caller.promise();
        let callee = Callee::new(&group, &arena, &mut OsEntropy, &[2; 256], &promise).unwrap();
        let g_b = *callee.answer();
        let (ours, g_a) = caller.accepted(&group, &arena, &g_b).unwrap();
        let theirs = callee.confirmed(&group, &arena, &g_a, ours.fingerprint);
        let theirs = theirs.unwrap();
        assert_eq!(ours.key.expose(), theirs.key.expose());
        assert_eq!(ours.emoji, theirs.emoji);
        assert!(ours.emoji.iter().all(|emoji| !emoji.is_empty()));
        drop((ours, theirs));
        assert_eq!(arena.in_use(), 0);
    }

    #[test]
    fn a_changed_number_or_fingerprint_stops_the_call() {
        let (arena, group) = (arena(), group());
        let new = |random: u8| Caller::new(&group, &arena, &mut OsEntropy, &[random; 256]).unwrap();
        let (caller, other) = (new(1), new(2));
        let callee = |promise: &[u8]| Callee::new(&group, &arena, &mut OsEntropy, &[], promise);
        let promise = caller.promise();
        assert_eq!(callee(&promise[1..]).err(), Some(E2eError::Mismatch));

        // Інше число, ніж обіцяли, навіть зі своїм правильним відбитком.
        let answering = callee(&promise).unwrap();
        let (key, g_a) = other.accepted(&group, &arena, answering.answer()).unwrap();
        let refused = answering.confirmed(&group, &arena, &g_a, key.fingerprint);
        assert_eq!(refused.err(), Some(E2eError::Mismatch));

        let answering = callee(&promise).unwrap();
        let (key, g_a) = caller.accepted(&group, &arena, answering.answer()).unwrap();
        let refused = answering.confirmed(&group, &arena, &g_a, key.fingerprint ^ 1);
        assert_eq!(refused.err(), Some(E2eError::Mismatch));
    }

    #[test]
    fn the_table_is_the_one_everybody_has() {
        let all: Vec<&str> = TABLE.lines().collect();
        assert_eq!(all.len(), usize::try_from(TABLE_LEN).unwrap());
        assert_eq!(all.iter().collect::<BTreeSet<_>>().len(), all.len());
        assert_eq!((pick(0), pick(332), pick(333)), ("😉", "🔷", "😉"));
        // Старший біт відкидається, а не міняє залишок.
        assert_eq!(pick(1 << 63), "😉");
        let sum = sha256!(TABLE.as_bytes());
        let sum: String = sum.iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(
            sum,
            "78541e0416a2c2f691a00b43be69fe98e588955e9dc425134f86831a0bc49904"
        );
    }
}
