//! Довільний потік від UI-процесу (`kg-ipc`): жодної паніки, тіло ніколи не більше за ліміт
//! свого виду, а кадри не залежать від того, якими шматками прийшли байти.
#![no_main]

use std::io::{self, Read};

use kg_ipc::{Heap, Receiver, Step, ToCore};
use libfuzzer_sys::fuzz_target;

/// Віддає не більше `1 + перший байт` за раз.
struct Pieces<'a>(&'a [u8], usize);

impl Read for Pieces<'_> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let n = self.1.min(out.len()).min(self.0.len());
        let (now, later) = self.0.split_at(n);
        out[..n].copy_from_slice(now);
        self.0 = later;
        Ok(n)
    }
}

fn frames(from: &mut impl Read) -> Vec<(u16, Vec<u8>)> {
    let mut receiver = Receiver::new(Heap(ToCore::limit));
    let mut frames = Vec::new();
    while let Ok(Step::Frame(kind, body)) = receiver.read(from) {
        assert!(ToCore::limit(kind).is_some_and(|limit| body.len() <= limit));
        frames.push((kind, body));
    }
    frames
}

fuzz_target!(|bytes: &[u8]| {
    let Some((piece, stream)) = bytes.split_first() else {
        return;
    };
    let whole = frames(&mut &*stream);
    let pieces = frames(&mut Pieces(stream, usize::from(*piece) + 1));
    assert_eq!(whole, pieces);
});
