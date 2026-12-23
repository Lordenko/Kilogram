//! Обмін Діффі — Геллмана з `messages.getDhConfig`
//! (<https://core.telegram.org/api/end-to-end#sending-a-request>).

use std::fmt;

use grammers_crypto::dh::{DH_LEN, DhNumber, Modulus, check_dh_prime, check_dh_range, pad};
use grammers_crypto::sha1;
use kg_crypto::{Entropy, wipe_call_stack};
use kg_secmem::{Arena, SecretArray, wipe};

/// Чому ключа немає.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum E2eError {
    /// Сервер дав групу, у якій обмін небезпечний.
    Group,
    /// Число співрозмовника поза дозволеними межами: такий ключ міг би знати й сторонній.
    Range,
    /// Число не те, яке обіцяли, або відбиток ключа інший: хтось став між співрозмовниками.
    Mismatch,
    /// Немає випадкових байтів або місця в арені.
    Memory,
}

impl fmt::Display for E2eError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Group => "небезпечна група",
            Self::Range => "число поза межами",
            Self::Mismatch => "відбиток не збігся",
            Self::Memory => "немає пам'яті для ключа",
        })
    }
}

impl std::error::Error for E2eError {}

/// Перевірена група: просте число й твірна. Одна на всі обміни, доки сервер не дасть іншої.
pub struct Group {
    version: i32,
    p: DhNumber,
    g: DhNumber,
    modulus: Modulus,
}

impl Group {
    /// Перевіряє групу від сервера. На незнайомому простому числі — десяті частки секунди.
    ///
    /// # Errors
    /// [`E2eError::Group`].
    pub fn new(version: i32, p: &[u8], g: i32) -> Result<Self, E2eError> {
        if !check_dh_prime(p, g) {
            return Err(E2eError::Group);
        }
        let p = pad(p).ok_or(E2eError::Group)?;
        Ok(Self {
            version,
            g: pad(&g.to_be_bytes()).ok_or(E2eError::Group)?,
            modulus: Modulus::new(&p).ok_or(E2eError::Group)?,
            p,
        })
    }

    /// Номер групи для наступного `messages.getDhConfig`.
    pub const fn version(&self) -> i32 {
        self.version
    }

    /// Новий секрет. `random` від сервера лише домішується: сам він не знає ні нашого числа, ні
    /// того, що вийшло.
    ///
    /// # Errors
    /// [`E2eError::Memory`].
    pub fn secret(
        &self,
        arena: &Arena,
        entropy: &mut impl Entropy,
        random: &[u8],
    ) -> Result<Secret, E2eError> {
        let mut exponent = arena.array::<DH_LEN>().map_err(|_| E2eError::Memory)?;
        // Клієнти шлють число по-різному: хто з нулями на початку, хто без. Хеш від нього в
        // дзвінку й емодзі тоді розійшлися б, тож беремо лише таке, де нулів немає. Другий прохід
        // потрібен раз на 256 обмінів.
        for _ in 0..64 {
            entropy
                .fill(exponent.expose_mut())
                .map_err(|_| E2eError::Memory)?;
            for (own, theirs) in exponent.expose_mut().iter_mut().zip(random) {
                *own ^= theirs;
            }
            let public = *self.modulus.pow(&self.g, exponent.expose());
            wipe_call_stack();
            if public.first() != Some(&0) && check_dh_range(&public, &self.p) {
                return Ok(Secret { exponent, public });
            }
        }
        // Стільки невдач поспіль — це не випадок, а зламане джерело.
        Err(E2eError::Memory)
    }
}

/// Своя половина обміну. Витрачається першим же обміном: вдруге той самий секрет не потрібен
/// нікому, крім нападника.
pub struct Secret {
    exponent: SecretArray<DH_LEN>,
    public: DhNumber,
}

impl Secret {
    /// g_a чи g_b — те, що йде співрозмовнику.
    pub const fn public(&self) -> &DhNumber {
        &self.public
    }

    /// Секрет, записаний раніше: на відповідь чекають і години.
    ///
    /// # Errors
    /// [`E2eError::Range`], [`E2eError::Memory`].
    pub fn from_bytes(
        group: &Group,
        arena: &Arena,
        bytes: &[u8; DH_LEN],
    ) -> Result<Self, E2eError> {
        let mut exponent = arena.array::<DH_LEN>().map_err(|_| E2eError::Memory)?;
        exponent.expose_mut().copy_from_slice(bytes);
        let public = *group.modulus.pow(&group.g, exponent.expose());
        wipe_call_stack();
        if !check_dh_range(&public, &group.p) {
            return Err(E2eError::Range);
        }
        Ok(Self { exponent, public })
    }

    /// Сам секрет — лише щоб записати його під ключем чату.
    pub fn expose(&self) -> &[u8; DH_LEN] {
        self.exponent.expose()
    }

    /// Спільний ключ із числом співрозмовника.
    ///
    /// # Errors
    /// [`E2eError::Range`], [`E2eError::Memory`].
    pub fn agree(self, group: &Group, arena: &Arena, theirs: &[u8]) -> Result<SharedKey, E2eError> {
        let theirs = pad(theirs).ok_or(E2eError::Range)?;
        if !check_dh_range(&theirs, &group.p) {
            return Err(E2eError::Range);
        }
        let mut key = arena.array::<DH_LEN>().map_err(|_| E2eError::Memory)?;
        let shared = group.modulus.pow(&theirs, self.exponent.expose());
        key.expose_mut().copy_from_slice(shared.as_slice());
        drop(shared);
        wipe_call_stack();
        Ok(SharedKey(key))
    }
}

/// Спільний ключ, 2048 біт.
pub struct SharedKey(SecretArray<DH_LEN>);

impl SharedKey {
    /// Ключ, записаний раніше.
    ///
    /// # Errors
    /// [`E2eError::Memory`].
    pub fn from_bytes(arena: &Arena, bytes: &[u8; DH_LEN]) -> Result<Self, E2eError> {
        let mut key = arena.array::<DH_LEN>().map_err(|_| E2eError::Memory)?;
        key.expose_mut().copy_from_slice(bytes);
        Ok(Self(key))
    }

    /// Байти ключа — на місці, без копії.
    pub fn expose(&self) -> &[u8; DH_LEN] {
        self.0.expose()
    }

    /// Відбиток: молодші 64 біти SHA-1. Сервер ним лише звіряє, що обидва порахували однаково;
    /// людину посередині він не викриває.
    pub fn fingerprint(&self) -> i64 {
        let mut hash = sha1!(self.0.expose());
        let low = hash.last_chunk().copied().unwrap_or_default();
        wipe(&mut hash);
        i64::from_le_bytes(low)
    }
}

#[cfg(test)]
// Заблокованої пам'яті на Windows іще немає (`kg-secmem`).
#[cfg(unix)]
#[allow(clippy::indexing_slicing, clippy::arithmetic_side_effects)]
pub(crate) mod tests {
    use grammers_crypto::AuthKey;
    use grammers_crypto::dh::TELEGRAM_PRIME;
    use kg_crypto::{CryptoError, OsEntropy};

    use super::*;

    pub(crate) fn arena() -> Arena {
        Arena::new(64 * 1024).unwrap()
    }

    pub(crate) fn group() -> Group {
        Group::new(1, &TELEGRAM_PRIME, 3).unwrap()
    }

    /// Байти по черзі: спершу ті, що дали.
    struct Script(Vec<[u8; DH_LEN]>);

    impl Entropy for Script {
        fn fill(&mut self, out: &mut [u8]) -> Result<(), CryptoError> {
            let next = self.0.pop().ok_or(CryptoError::Entropy)?;
            out.copy_from_slice(&next[..out.len()]);
            Ok(())
        }
    }

    #[test]
    fn both_sides_get_the_same_key() {
        let (arena, group) = (arena(), group());
        let a = group.secret(&arena, &mut OsEntropy, &[7; 256]).unwrap();
        let b = group.secret(&arena, &mut OsEntropy, &[]).unwrap();
        let (g_a, g_b) = (*a.public(), *b.public());
        assert_ne!(g_a, g_b);
        let ours = a.agree(&group, &arena, &g_b).unwrap();
        let theirs = b.agree(&group, &arena, &g_a).unwrap();
        assert_eq!(ours.expose(), theirs.expose());
        // Той самий відбиток, що в ключа авторизації: його рахує перевірений код форку.
        let known = AuthKey::from_bytes(*ours.expose()).key_id();
        assert_eq!(ours.fingerprint(), i64::from_le_bytes(known));
    }

    #[test]
    fn the_server_alone_does_not_choose_the_secret() {
        let (arena, group) = (arena(), group());
        let own = [0x5a; DH_LEN];
        let secret = |random: &[u8]| {
            let secret = group.secret(&arena, &mut Script(vec![own; 1]), random);
            *secret.unwrap().public()
        };
        // Із нульовим `random` лишається наше число, а з іншим — виходить інше.
        assert_eq!(secret(&[0; DH_LEN]), secret(&[]));
        assert_ne!(secret(&[0x5b; DH_LEN]), secret(&[]));
    }

    #[test]
    fn bad_groups_and_numbers_are_refused() {
        let arena = arena();
        let refused = |p: &[u8], g| Group::new(1, p, g).err();
        assert_eq!(refused(&TELEGRAM_PRIME, 2), Some(E2eError::Group));
        assert_eq!(refused(&TELEGRAM_PRIME[1..], 3), Some(E2eError::Group));
        let mut even = TELEGRAM_PRIME;
        even[DH_LEN - 1] ^= 1;
        assert_eq!(refused(&even, 4), Some(E2eError::Group));

        let group = group();
        let mut last = TELEGRAM_PRIME;
        last[DH_LEN - 1] -= 1;
        let long = [1; DH_LEN + 1];
        for theirs in [&[][..], &[1], &[0; DH_LEN], &last, &TELEGRAM_PRIME, &long] {
            let secret = group.secret(&arena, &mut OsEntropy, &[]).unwrap();
            let refused = secret.agree(&group, &arena, theirs).err();
            assert_eq!(refused, Some(E2eError::Range));
        }
    }

    #[test]
    fn a_broken_source_gives_no_secret() {
        let (arena, group) = (arena(), group());
        // g^1 = 3: поза межами, і так щоразу.
        let mut one = [0; DH_LEN];
        one[DH_LEN - 1] = 1;
        for script in [vec![], vec![one; 64]] {
            let secret = group.secret(&arena, &mut Script(script), &[]);
            assert_eq!(secret.err(), Some(E2eError::Memory));
        }
        assert_eq!(arena.in_use(), 0);
    }
}
