//! Стікер WebP: жодної паніки, а розібране не більше за дозволене й лишається правильно помноженим
//! на прозорість. Перший байт — як у `images`: з нуля чи зі справжнього файла зі змінами.
#![no_main]

use kg_media::sticker;
use libfuzzer_sys::fuzz_target;

const SEEDS: [&[u8]; 5] = [
    include_bytes!("../seeds/stickers/alpha.webp"),
    include_bytes!("../seeds/stickers/lossless.webp"),
    include_bytes!("../seeds/stickers/opaque.webp"),
    include_bytes!("../seeds/stickers/opaque_lossless.webp"),
    include_bytes!("../seeds/stickers/moving.webp"),
];

fn check(bytes: &[u8]) {
    let Ok(picture) = sticker(bytes) else {
        return;
    };
    let (width, height) = (picture.width(), picture.height());
    assert!(width.max(height) <= 512 && width.min(height) > 0);
    assert_eq!(picture.rgba().len(), (width * height * 4) as usize);
    let sound = |[r, g, b, a]: &[u8; 4]| r.max(g).max(b) <= a;
    assert!(picture.rgba().as_chunks::<4>().0.iter().all(sound));
    let small = picture.fit(40);
    assert!(small.width().max(small.height()) <= 40);
}

fuzz_target!(|bytes: &[u8]| {
    let Some((what, bytes)) = bytes.split_first() else {
        return;
    };
    if *what == 0 {
        return check(bytes);
    }
    let mut file = SEEDS[usize::from(*what) % SEEDS.len()].to_vec();
    let (patches, end) = bytes.as_chunks::<3>();
    for [high, low, value] in patches {
        let at = usize::from(u16::from_be_bytes([*high, *low])) % file.len();
        file[at] = *value;
    }
    let cut = end.first().map_or(0, |cut| usize::from(*cut));
    file.truncate(file.len().saturating_sub(cut));
    check(&file);
});
