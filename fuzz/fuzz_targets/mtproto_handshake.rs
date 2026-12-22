//! Відповіді сервера під час обміну ключами: вони ще відкриті, тож підробити їх може будь-хто на
//! шляху. Жодної паніки й жодного кроку, що не закінчується.
#![no_main]

use grammers_mtproto::authentication::{KeyRequest, step1, step2, step3};
use grammers_mtproto::mtp::{Mtp, Plain};
use grammers_tl_types::{Deserializable, enums, types};
use libfuzzer_sys::fuzz_target;

const TEST_KEY: i64 = -5595554452916591101;

fuzz_target!(|bytes: &[u8]| {
    let _ = Plain::new().deserialize(&mut bytes.to_vec());

    let (request, data) = step1().unwrap();
    let Some((pq, answer)) = bytes.split_first_chunk::<8>() else {
        return;
    };
    // `nonce` мусить збігтись, інакше далі першої перевірки фазер не зайшов би.
    let response = types::ResPq {
        nonce: request.nonce,
        server_nonce: [5; 16],
        pq: pq.to_vec(),
        server_public_key_fingerprints: vec![TEST_KEY],
    };
    let key = KeyRequest::Temporary {
        dc: 2,
        expires_in: 3600,
    };
    let Ok((_, data)) = step2(data, response.into(), key) else {
        return;
    };
    let response = enums::ServerDhParams::from_bytes(answer).unwrap_or_else(|_| {
        types::ServerDhParamsOk {
            nonce: request.nonce,
            server_nonce: [5; 16],
            encrypted_answer: answer.to_vec(),
        }
        .into()
    });
    let _ = step3(data, response);
});
