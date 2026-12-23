//! Відповідь проксі на привітання «TLS» і записи після нього підробить будь-хто на шляху. Жодної
//! паніки, без секрету не повіримо нікому, а з записів виходить рівно те, що в них лежить.
#![no_main]

use std::pin::pin;
use std::task::{Context, Poll, Waker};

use libfuzzer_sys::fuzz_target;
use tokio::io::{AsyncReadExt, join};

// Модуль у крейті закритий, і відкривати його лише заради фазера не варто.
#[allow(dead_code, unreachable_pub)]
#[path = "../../third_party/grammers/grammers-mtsender/src/net/tls.rs"]
mod tls;

const SECRET: [u8; 16] = [7; 16];

/// Усе лежить у пам'яті, тож чекати ні на що.
fn now<T>(work: impl Future<Output = T>) -> T {
    match pin!(work).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(done) => done,
        Poll::Pending => panic!("nothing to wait for"),
    }
}

fn shake(answer: &[u8]) {
    let mut wire = join(answer, Vec::new());
    assert!(now(tls::shake(&mut wire, &SECRET, b"site.example", 0)).is_err());
}

/// Те саме, що [`tls::Reader`], але все одразу; `false` — далі був не запис із даними.
fn records(mut wire: &[u8]) -> (Vec<u8>, bool) {
    let mut data = Vec::new();
    while let Some(([a, b, c, high, low], rest)) = wire.split_first_chunk() {
        if [*a, *b, *c] != [0x17, 3, 3] {
            return (data, false);
        }
        let len = usize::from(u16::from_be_bytes([*high, *low])).min(rest.len());
        data.extend(&rest[..len]);
        wire = &rest[len..];
    }
    (data, true)
}

fuzz_target!(|bytes: &[u8]| {
    shake(bytes);
    // Правильні заголовки: до перевірки секрету фазер інакше доходив би рідко.
    if let Some((first, rest)) = bytes.split_first() {
        let (hello, data) = rest.split_at(usize::from(*first).min(rest.len()));
        let mut answer = vec![0x16, 3, 3];
        answer.extend((hello.len() as u16).to_be_bytes());
        answer.extend(hello);
        answer.extend([0x14, 3, 3, 0, 1, 1, 0x17, 3, 3]);
        answer.extend((data.len() as u16).to_be_bytes());
        answer.extend(data);
        shake(&answer);
    }

    let mut state = tls::Incoming::default();
    let mut read = Vec::new();
    let mut reader = tls::Reader {
        stream: bytes,
        state: &mut state,
    };
    let whole = now(reader.read_to_end(&mut read)).is_ok();
    assert_eq!((read, whole), records(bytes));
});
