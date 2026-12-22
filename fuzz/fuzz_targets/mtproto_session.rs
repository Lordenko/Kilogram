//! Довільне повідомлення сервера, зашифроване справжнім ключем: шифр фазер сам не пройшов би, а
//! байтам за ним сервер — господар. Перший байт обирає, що прийде другим повідомленням.
#![no_main]

use grammers_crypto::{AuthKey, aes, sha256};
use grammers_mtproto::DequeBuffer;
use grammers_mtproto::mtp::{Encrypted, Mtp};
use libfuzzer_sys::fuzz_target;

const SESSION: i64 = 7;

fn from_server(key: &AuthKey, msg_id: i64, body: &[u8]) -> Vec<u8> {
    let mut data = Vec::new();
    data.extend(0i64.to_le_bytes());
    data.extend(SESSION.to_le_bytes());
    data.extend(msg_id.to_le_bytes());
    data.extend(1i32.to_le_bytes());
    data.extend((body.len() as i32).to_le_bytes());
    data.extend(body);
    data.resize((data.len() + 12).next_multiple_of(16), 0);

    let bytes = key.expose();
    let msg_key = &sha256!(&bytes[96..128], &data)[8..24];
    let a = sha256!(msg_key, &bytes[8..44]);
    let b = sha256!(&bytes[48..84], msg_key);
    let (mut aes_key, mut iv) = ([0; 32], [0; 32]);
    aes_key[..8].copy_from_slice(&a[..8]);
    aes_key[8..24].copy_from_slice(&b[8..24]);
    aes_key[24..].copy_from_slice(&a[24..]);
    iv[..8].copy_from_slice(&b[..8]);
    iv[8..24].copy_from_slice(&a[8..24]);
    iv[24..].copy_from_slice(&b[24..]);
    aes::ige_encrypt(&mut data, &aes_key, &iv);
    [&key.key_id()[..], msg_key, &data].concat()
}

fuzz_target!(|bytes: &[u8]| {
    let Some((split, bytes)) = bytes.split_first() else {
        return;
    };
    let body = &bytes[..bytes.len() / 4 * 4];
    let (first, second) = body.split_at((usize::from(*split) * 4).min(body.len()));

    let key = AuthKey::from_bytes([3; 256]);
    let mut session = Encrypted::build().session_id(SESSION).finish(key.clone());
    let mut buffer = DequeBuffer::with_capacity(1024, 64);
    let _ = session.push(&mut buffer, &[1, 2, 3, 4]);
    let _ = session.finalize(&mut buffer);

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    for (i, body) in [first, second].into_iter().enumerate() {
        let msg_id = (now << 32) | ((i as i64) << 2) | 1;
        let _ = session.deserialize(&mut from_server(&key, msg_id, body));
        // Стан після чужих даних мусить лишитись придатним для відправлення.
        let mut buffer = DequeBuffer::with_capacity(1024, 64);
        let _ = session.push(&mut buffer, &[1, 2, 3, 4]);
        let _ = session.finalize(&mut buffer);
    }
});
