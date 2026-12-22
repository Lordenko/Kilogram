//! Пакет секретного чату: MTProto 2.0 із ключем, якого сервер не знає
//! (<https://core.telegram.org/api/end-to-end#serialization-and-encryption-of-outgoing-messages>).
//!
//! `відбиток ключа i64 ‖ msg_key 16 ‖ шифротекст`, а в шифротексті — `довжина u32 ‖ тіло ‖
//! доповнення`. MTProto 1.0 не вміємо й не пробуємо: його брали лише клієнти, старіші за шар 73.

use grammers_crypto::{Side, open_v2, seal_v2};
use kg_crypto::{Entropy, padme, wipe_call_stack};
use kg_secmem::wipe;

use super::ChatError;
use crate::dh::SharedKey;

const HEAD: usize = 8 + 16;
const LEN: usize = 4;
const PAD_MIN: usize = 12;
const PAD_MAX: usize = 1024;
/// Коротші за це не розрізняються за довжиною: «так» і «ні» мають однакову.
const SHORT: usize = 256;

/// Відбиток ключа, яким зашифровано пакет.
pub(super) fn key_of(packet: &[u8]) -> Option<i64> {
    packet.first_chunk().map(|id| i64::from_le_bytes(*id))
}

pub(super) fn seal(
    key: &SharedKey,
    side: Side,
    body: &[u8],
    entropy: &mut impl Entropy,
) -> Result<Vec<u8>, ChatError> {
    let len = u32::try_from(body.len()).map_err(|_| ChatError::TooLong)?;
    let least = LEN
        .checked_add(body.len())
        .ok_or(ChatError::TooLong)?
        .checked_add(PAD_MIN)
        .ok_or(ChatError::TooLong)?;
    // Padmé лишає серверу щонайбільше 12 % невизначеності в довжині, але протокол дозволяє
    // доповнити не більше ніж на кілобайт.
    let wanted = u64::try_from(least).ok().and_then(padme);
    let wanted = wanted
        .and_then(|w| usize::try_from(w).ok())
        .unwrap_or(least);
    let most = least.saturating_add(PAD_MAX - PAD_MIN - 16);
    let total = wanted.clamp(least, most).max(SHORT.min(most));
    let total = total.next_multiple_of(16);

    let mut packet = vec![0; HEAD.saturating_add(total)];
    let (head, inner) = packet.split_at_mut(HEAD);
    let (start, rest) = inner.split_at_mut(LEN);
    let (place, padding) = rest.split_at_mut(body.len());
    start.copy_from_slice(&len.to_le_bytes());
    place.copy_from_slice(body);
    entropy.fill(padding).map_err(|_| ChatError::Memory)?;
    let msg_key = seal_v2(inner, key.expose(), side);
    wipe_call_stack();
    let (id, slot) = head.split_at_mut(8);
    id.copy_from_slice(&key.fingerprint().to_le_bytes());
    slot.copy_from_slice(&msg_key);
    Ok(packet)
}

/// Тіло пакета. `side` — хто його шифрував.
pub(super) fn open(key: &SharedKey, side: Side, packet: &[u8]) -> Result<Vec<u8>, ChatError> {
    let msg_key = packet.get(8..HEAD).and_then(|k| k.first_chunk::<16>());
    let msg_key = msg_key.ok_or(ChatError::Packet)?;
    let mut inner = packet.get(HEAD..).ok_or(ChatError::Packet)?.to_vec();
    let opened = open_v2(&mut inner, key.expose(), msg_key, side);
    wipe_call_stack();
    let body = opened.ok().and_then(|()| body(&inner)).map(<[u8]>::to_vec);
    wipe(&mut inner);
    body.ok_or(ChatError::Packet)
}

fn body(inner: &[u8]) -> Option<&[u8]> {
    let (len, rest) = inner.split_first_chunk::<LEN>()?;
    let len = usize::try_from(u32::from_le_bytes(*len)).ok()?;
    let padding = rest.len().checked_sub(len)?;
    // Довше чи коротше доповнення — не з цього протоколу (Security Guidelines Telegram).
    ((PAD_MIN..=PAD_MAX).contains(&padding) && len.is_multiple_of(4)).then_some(())?;
    rest.get(..len)
}
