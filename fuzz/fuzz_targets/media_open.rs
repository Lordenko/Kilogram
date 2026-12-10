//! Довільні байти й довжини в розбір медіафайла: жодних панік, переповнень чи читання поза
//! буфером, а розкладка завжди сама з собою узгоджена.
#![no_main]

use kg_crypto::{
    KEY_LEN, MediaLayout, SEALED_CHUNK_LEN, first_sealed_len, open_chunk, open_media,
};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: (u64, u64, u32, &[u8])| {
    let (file_len, data_len, chunk, bytes) = input;
    let key = [7u8; KEY_LEN];
    let mut work = Box::new([0u8; SEALED_CHUNK_LEN]);

    if let Ok(first) = first_sealed_len(file_len) {
        assert!((17..=SEALED_CHUNK_LEN).contains(&first));
    }
    // Чужий тег не підробиш: відкриття довільних байтів успішним бути не може.
    assert!(open_media(&key, file_len, bytes, &mut work).is_err());
    assert!(work.iter().all(|b| *b == 0));

    if let Ok(layout) = MediaLayout::for_len(data_len) {
        assert!(open_chunk(&key, &layout, chunk, bytes, &mut work).is_err());
        let count = layout.chunk_count();
        assert!(count >= 1);
        assert_eq!(first_sealed_len(layout.file_len()), Ok(layout.sealed_len(0).unwrap()));
        let last = layout.chunk_file_range(count - 1).unwrap();
        assert_eq!(last.end, layout.file_len());
        assert!(layout.chunk_file_range(count).is_none());
        if let Some(range) = layout.chunk_data_range(chunk) {
            assert!(range.start <= range.end && range.end <= layout.len());
        }
        // Останній байт даних лежить у чанку, чий діапазон даних його містить.
        if let Some((at, within)) = layout.locate(data_len.wrapping_sub(1)) {
            let range = layout.chunk_data_range(at).unwrap();
            assert!(range.contains(&(data_len - 1)));
            assert!(within < kg_crypto::CHUNK_LEN);
        }
    }
});
