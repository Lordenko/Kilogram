//! Довільні байти сервера в усіх транспортах MTProto: жодної паніки, а знайдений пакет лежить у
//! буфері й рухає розбір уперед — інакше цикл читання не закінчився б.
#![no_main]

use grammers_mtproto::transport::{Abridged, Full, Intermediate, Transport};
use libfuzzer_sys::fuzz_target;

fn unpack(transport: &mut dyn Transport, bytes: &[u8]) {
    let mut buffer = bytes.to_vec();
    let mut head = 0;
    while head < buffer.len() {
        let Ok(offset) = transport.unpack(&mut buffer[head..]) else {
            return;
        };
        assert!(offset.next_offset > 0 && offset.data_range.end <= offset.next_offset);
        head += offset.next_offset;
        assert!(head <= buffer.len());
    }
}

fuzz_target!(|bytes: &[u8]| {
    unpack(&mut Full::new(), bytes);
    unpack(&mut Abridged::new(), bytes);
    unpack(&mut Intermediate::new(), bytes);
});
