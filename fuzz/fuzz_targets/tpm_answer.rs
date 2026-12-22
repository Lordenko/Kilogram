//! Відповіді TPM: між ним і нами — шина плати, а на ній може бути й підставний чип. Жодної паніки, а
//! прочитане займає рівно відведене місце.
#![no_main]

use kg_platform_linux::{TpmError, answer_body, nv_data, nv_public};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    for sessions in [false, true] {
        match answer_body(bytes, sessions) {
            Ok(body) => assert!(body.len() + 10 <= bytes.len()),
            Err(TpmError::Refused(code)) => assert_ne!(code, 0),
            Err(TpmError::Malformed) => {}
        }
    }
    let _ = nv_public(bytes);
    let mut out = [0xA5; 32];
    if nv_data(bytes, &mut out).is_err() {
        assert_eq!(out, [0xA5; 32]);
    }
});
