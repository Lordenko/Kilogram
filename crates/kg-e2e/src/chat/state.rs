//! Стан чату байтами: у базу він іде цілим, разом із ключами, і лише в арені.
//!
//! Версія 1: `1 ‖ прапорці ‖ шар i32 ‖ прийнято, надіслано, бачено, прошено, лічильник ключа u32 ‖
//! час ключа i64 ‖ ключ 256`, далі — що є за прапорцями: другий ключ з його межею, свій обмін,
//! прийнятий обмін. Числа — little-endian. Зайвий байт — помилка.

use grammers_crypto::Side;
use grammers_crypto::dh::DH_LEN;
use kg_secmem::{Arena, SecretBuf};

use super::{Asked, Chat, ChatError, Other};
use crate::dh::{Group, Secret, SharedKey};

const VERSION: u8 = 1;
const CREATED: u8 = 1;
const OTHER: u8 = 1 << 1;
/// Другий ключ — попередній, а не наступний.
const UNTIL: u8 = 1 << 2;
const ASKED: u8 = 1 << 3;
const ACCEPTED: u8 = 1 << 4;
const FLAGS: u8 = CREATED | OTHER | UNTIL | ASKED | ACCEPTED;
/// Найдовший стан: три ключі й усі числа.
const STATE_MAX: usize = 1024;

struct Writer(SecretBuf);

impl Writer {
    fn put(&mut self, bytes: &[u8]) -> Result<(), ChatError> {
        self.0
            .extend_from_slice(bytes)
            .map_err(|_| ChatError::Memory)
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take<const N: usize>(&mut self) -> Option<&'a [u8; N]> {
        let (head, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(head)
    }

    fn u32(&mut self) -> Option<u32> {
        self.take().map(|b| u32::from_le_bytes(*b))
    }

    fn i64(&mut self) -> Option<i64> {
        self.take().map(|b| i64::from_le_bytes(*b))
    }
}

impl Chat {
    /// Стан, який треба записати після кожної дії.
    ///
    /// # Errors
    /// [`ChatError::Memory`].
    pub fn save(&self, arena: &Arena) -> Result<SecretBuf, ChatError> {
        let buf = arena.buf(STATE_MAX).map_err(|_| ChatError::Memory)?;
        let mut to = Writer(buf);
        let bit = |on: bool, bit: u8| if on { bit } else { 0 };
        let until = self.other.as_ref().and_then(|other| other.until);
        let flags = bit(self.side == Side::Client, CREATED)
            | bit(self.other.is_some(), OTHER)
            | bit(until.is_some(), UNTIL)
            | bit(self.asked.is_some(), ASKED)
            | bit(self.accepted.is_some(), ACCEPTED);
        to.put(&[VERSION, flags])?;
        to.put(&self.layer.to_le_bytes())?;
        for number in [
            self.received,
            self.sent,
            self.seen,
            self.asked_to,
            self.key_count,
        ] {
            to.put(&number.to_le_bytes())?;
        }
        to.put(&self.key_time.to_le_bytes())?;
        to.put(self.key.expose())?;
        if let Some(other) = &self.other {
            to.put(other.key.expose())?;
        }
        if let Some(until) = until {
            to.put(&until.to_le_bytes())?;
        }
        if let Some(asked) = &self.asked {
            to.put(&asked.exchange.to_le_bytes())?;
            to.put(asked.secret.expose())?;
        }
        if let Some(exchange) = self.accepted {
            to.put(&exchange.to_le_bytes())?;
        }
        Ok(to.0)
    }

    /// Стан із бази.
    ///
    /// # Errors
    /// [`ChatError::Broken`] — це не він, [`ChatError::Memory`].
    pub fn load(bytes: &[u8], group: &Group, arena: &Arena) -> Result<Self, ChatError> {
        let mut from = Reader(bytes);
        let key = |from: &mut Reader<'_>| {
            let key = from.take::<DH_LEN>().ok_or(ChatError::Broken)?;
            SharedKey::from_bytes(arena, key).map_err(ChatError::from)
        };
        let broken = ChatError::Broken;
        let [version, flags] = *from.take::<2>().ok_or(broken)?;
        let has = |bit: u8| flags & bit != 0;
        if version != VERSION || flags & !FLAGS != 0 || has(UNTIL) && !has(OTHER) {
            return Err(broken);
        }
        let layer = i32::from_le_bytes(*from.take().ok_or(broken)?);
        let mut number = || from.u32().ok_or(broken);
        let (received, sent, seen) = (number()?, number()?, number()?);
        let (asked_to, key_count) = (number()?, number()?);
        let key_time = from.i64().ok_or(broken)?;
        let current = key(&mut from)?;
        let mut other = None;
        if has(OTHER) {
            let key = key(&mut from)?;
            let until = if has(UNTIL) {
                Some(from.u32().ok_or(broken)?)
            } else {
                None
            };
            other = Some(Other { key, until });
        }
        let mut asked = None;
        if has(ASKED) {
            let exchange = from.i64().ok_or(broken)?;
            let exponent = from.take::<DH_LEN>().ok_or(broken)?;
            let secret = Secret::from_bytes(group, arena, exponent)?;
            asked = Some(Asked { exchange, secret });
        }
        let accepted = if has(ACCEPTED) {
            Some(from.i64().ok_or(broken)?)
        } else {
            None
        };
        if !from.0.is_empty() || seen > sent {
            return Err(broken);
        }
        Ok(Self {
            side: if has(CREATED) {
                Side::Client
            } else {
                Side::Server
            },
            layer,
            received,
            sent,
            seen,
            asked_to,
            key: current,
            other,
            asked,
            accepted,
            key_count,
            key_time,
        })
    }
}
