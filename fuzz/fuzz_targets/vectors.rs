//! Векторний стікер: жодної паніки й жодного кадру, що рахувався б довго, а намальоване — правильно
//! помножене на прозорість. Перший байт: з нуля — усе, що після нього, як файл; інакше — справжній
//! стікер із латками. Стискає ціль сама: gzip із контрольною сумою фазер не вгадав би.
#![no_main]

use std::io::Write;

use flate2::Compression;
use flate2::write::GzEncoder;
use kg_media::Vector;
use libfuzzer_sys::fuzz_target;

const SEEDS: [&[u8]; 3] = [
    include_bytes!("../seeds/vectors/shapes.json"),
    include_bytes!("../seeds/vectors/scenes.json"),
    include_bytes!("../seeds/vectors/old.json"),
];

fn check(packed: &[u8]) {
    let Ok(sticker) = Vector::read(packed) else {
        return;
    };
    assert!(sticker.frames() > 0);
    for frame in [0, sticker.frames() / 2, sticker.frames() - 1] {
        let Ok(picture) = sticker.draw(frame, 48) else {
            return;
        };
        assert_eq!(picture.rgba().len(), 48 * 48 * 4);
        let sound = |[r, g, b, a]: &[u8; 4]| r.max(g).max(b) <= a;
        assert!(picture.rgba().as_chunks::<4>().0.iter().all(sound));
    }
}

fn packed(text: &[u8]) -> Vec<u8> {
    let mut out = GzEncoder::new(Vec::new(), Compression::fast());
    out.write_all(text).unwrap();
    out.finish().unwrap()
}

fuzz_target!(|bytes: &[u8]| {
    let Some((what, bytes)) = bytes.split_first() else {
        return;
    };
    if *what == 0 {
        check(bytes);
        return check(&packed(bytes));
    }
    // Латка — місце, скільки прибрати, і чим замінити: числа в JSON міняють довжину.
    let mut file = SEEDS[usize::from(*what) % SEEDS.len()].to_vec();
    let mut rest = bytes;
    while let [high, low, cut, len, tail @ ..] = rest {
        let at = usize::from(u16::from_be_bytes([*high, *low])) % file.len();
        let end = (at + usize::from(cut % 32)).min(file.len());
        let (new, tail) = tail.split_at(usize::from(len % 32).min(tail.len()));
        file.splice(at..end, new.iter().copied());
        file.push(b' ');
        rest = tail;
    }
    check(&packed(&file));
});
