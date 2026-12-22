//! Зображення з повідомлення чи файла: жодної паніки, а розібране не більше за дозволене й
//! переживає дорогу до сервера й назад.
//!
//! Перший байт каже, з чого почати: з нуля чи зі справжнього файла, в якому вхід змінює байти.
//! Без цього фазер не доходить далі за заголовок.
#![no_main]

use kg_media::{Limits, decode, tiny};
use libfuzzer_sys::fuzz_target;

const SEEDS: [&[u8]; 8] = [
    include_bytes!("../seeds/images/baseline.jpg"),
    include_bytes!("../seeds/images/progressive.jpg"),
    include_bytes!("../seeds/images/cmyk.jpg"),
    include_bytes!("../seeds/images/gray.jpg"),
    include_bytes!("../seeds/images/palette.png"),
    include_bytes!("../seeds/images/rgba.png"),
    include_bytes!("../seeds/images/gray16.png"),
    include_bytes!("../seeds/images/bits.png"),
];

const LIMITS: Limits = Limits {
    bytes: 1 << 20,
    side: 600,
    pixels: 120_000,
};

fn check(bytes: &[u8]) {
    let Ok(picture) = decode(bytes, &LIMITS) else {
        return;
    };
    let (width, height) = (picture.width(), picture.height());
    assert!(width.max(height) <= LIMITS.side);
    assert!(u64::from(width) * u64::from(height) <= LIMITS.pixels);
    assert_eq!(picture.rgba().len(), (width * height * 4) as usize);
    assert!(picture.rgba().chunks(4).all(|pixel| pixel[3] == 255));
    let small = picture.fit(40);
    assert!(small.width().max(small.height()) <= 40);
    let back = decode(&small.to_jpeg(87).unwrap(), &LIMITS).unwrap();
    assert_eq!(
        (back.width(), back.height()),
        (small.width(), small.height())
    );
}

fuzz_target!(|bytes: &[u8]| {
    let Some((what, bytes)) = bytes.split_first() else {
        return;
    };
    match usize::from(*what) {
        0 => check(bytes),
        1 => {
            if let Some(jpeg) = tiny(bytes) {
                check(&jpeg);
            }
        }
        seed => {
            let mut file = SEEDS[seed % SEEDS.len()].to_vec();
            let (patches, end) = bytes.as_chunks::<3>();
            for [high, low, value] in patches {
                let at = usize::from(u16::from_be_bytes([*high, *low])) % file.len();
                file[at] = *value;
            }
            // Зайвий байт у кінці — скільки відрізати.
            let cut = end.first().map_or(0, |cut| usize::from(*cut));
            file.truncate(file.len().saturating_sub(cut));
            check(&file);
        }
    }
});
