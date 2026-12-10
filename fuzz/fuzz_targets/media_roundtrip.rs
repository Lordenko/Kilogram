//! Запис, зміна й читання медіафайла: файл відкривається тоді й лише тоді, коли його не змінено,
//! і тоді дає рівно записані дані.
#![no_main]

use kg_crypto::{
    CryptoError, Entropy, KEY_LEN, MEDIA_SALT_LEN, MediaWriter, SEALED_CHUNK_LEN, derive_media_key,
    first_sealed_len, open_chunk, open_media,
};
use libfuzzer_sys::fuzz_target;

const FK: [u8; KEY_LEN] = [0x42; KEY_LEN];
const MAX_LEN: u32 = 300 * 1024;

struct Salt(u8);

impl Entropy for Salt {
    fn fill(&mut self, out: &mut [u8]) -> Result<(), CryptoError> {
        out.fill(self.0);
        Ok(())
    }
}

fn key(salt: &[u8; MEDIA_SALT_LEN]) -> [u8; KEY_LEN] {
    let mut key = [0u8; KEY_LEN];
    derive_media_key(&FK, salt, &mut key).unwrap();
    key
}

fn seal(data: &[u8], salt: u8) -> Vec<u8> {
    let mut writer = MediaWriter::new(data.len() as u64, &mut Salt(salt)).unwrap();
    let key = key(writer.salt());
    let mut file = writer.salt().to_vec();
    let mut work = Box::new([0u8; SEALED_CHUNK_LEN]);
    let mut rest = data;
    while let Some(take) = writer.next_data_len() {
        let (now, later) = rest.split_at(take);
        let n = writer.seal_next(&key, now, &mut work).unwrap();
        file.extend_from_slice(&work[..n]);
        rest = later;
    }
    file
}

fn open(file: &[u8]) -> Result<Vec<u8>, CryptoError> {
    let salt = file
        .first_chunk::<MEDIA_SALT_LEN>()
        .ok_or(CryptoError::Malformed)?;
    let key = key(salt);
    let file_len = file.len() as u64;
    let first = first_sealed_len(file_len)?;
    let sealed = &file[MEDIA_SALT_LEN..MEDIA_SALT_LEN + first];
    let mut work = Box::new([0u8; SEALED_CHUNK_LEN]);
    let (layout, range) = open_media(&key, file_len, sealed, &mut work)?;
    let mut out = work[range].to_vec();
    for i in 1..layout.chunk_count() {
        let at = layout.chunk_file_range(i).unwrap();
        let sealed = &file[at.start as usize..at.end as usize];
        let range = open_chunk(&key, &layout, i, sealed, &mut work)?;
        out.extend_from_slice(&work[range]);
    }
    Ok(out)
}

fuzz_target!(|input: (u32, u8, u8, u32, u32)| {
    let (len, fill, mutation, x, y) = input;
    let data: Vec<u8> = (0..len % MAX_LEN).map(|i| (i as u8) ^ fill).collect();
    let original = seal(&data, fill);
    let mut file = original.clone();
    let n = file.len();
    let x = x as usize;
    let y = y as usize;
    match mutation % 6 {
        0 => {}
        1 => file[x % n] ^= 1 << (y % 8),
        2 => file.truncate(n - 1 - x % (n - 1)),
        3 => file.extend(std::iter::repeat_n(y as u8, 1 + x % 70_000)),
        4 => {
            let chunks = (n - MEDIA_SALT_LEN).div_ceil(SEALED_CHUNK_LEN);
            let (a, b) = (x % chunks, y % chunks);
            let at = |i: usize| MEDIA_SALT_LEN + i * SEALED_CHUNK_LEN;
            if a != b && at(a.max(b)) + SEALED_CHUNK_LEN <= n {
                let lo = a.min(b);
                let hi = a.max(b);
                let (left, right) = file.split_at_mut(at(hi));
                left[at(lo)..at(lo) + SEALED_CHUNK_LEN].swap_with_slice(&mut right[..SEALED_CHUNK_LEN]);
            }
        }
        _ => {
            let cut = SEALED_CHUNK_LEN.min(n - MEDIA_SALT_LEN - 1);
            file.truncate(n - cut);
        }
    }
    let opened = open(&file);
    if file == original {
        assert_eq!(opened, Ok(data));
    } else {
        assert!(opened.is_err(), "changed file opened");
    }
});
