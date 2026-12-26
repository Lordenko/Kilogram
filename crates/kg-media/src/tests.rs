use super::*;

fn picture(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 3]) -> Picture {
    let pixels = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
    let rgba = pixels.flat_map(|(x, y)| {
        let [r, g, b] = pixel(x, y);
        [r, g, b, 255]
    });
    Picture {
        width,
        height,
        rgba: rgba.collect(),
    }
}

/// Ліва верхня чверть червона, права верхня зелена, ліва нижня синя, права нижня біла.
fn quarters(width: u32, height: u32) -> Picture {
    picture(width, height, |x, y| {
        match (x * 2 < width, y * 2 < height) {
            (true, true) => [255, 0, 0],
            (false, true) => [0, 255, 0],
            (true, false) => [0, 0, 255],
            (false, false) => [255, 255, 255],
        }
    })
}

fn at(p: &Picture, x: u32, y: u32) -> [u8; 3] {
    let start = ((y * p.width + x) * 4) as usize;
    assert_eq!(p.rgba[start + 3], 255);
    [p.rgba[start], p.rgba[start + 1], p.rgba[start + 2]]
}

/// Кути: зліва згори, справа згори, зліва знизу, справа знизу — назвою найяскравішого.
fn corners(p: &Picture) -> [char; 4] {
    let (right, low) = (p.width - 1 - p.width / 8, p.height - 1 - p.height / 8);
    let (left, high) = (p.width / 8, p.height / 8);
    [(left, high), (right, high), (left, low), (right, low)].map(|(x, y)| {
        match at(p, x, y).map(|c| c > 128) {
            [true, false, false] => 'r',
            [false, true, false] => 'g',
            [false, false, true] => 'b',
            _ => 'w',
        }
    })
}

fn png_of(width: u32, height: u32, color: png::ColorType, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(color);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(data)
        .unwrap();
    out
}

/// JPEG з поворотом у EXIF.
fn turned_jpeg(p: &Picture, turn: u16, little: bool) -> Vec<u8> {
    let short = |n: u16| {
        if little {
            n.to_le_bytes()
        } else {
            n.to_be_bytes()
        }
    };
    let long = |n: u32| {
        if little {
            n.to_le_bytes()
        } else {
            n.to_be_bytes()
        }
    };
    let mut exif = b"Exif\0\0".to_vec();
    exif.extend(if little { b"II\x2a\x00" } else { b"MM\x00\x2a" });
    exif.extend(long(8));
    exif.extend(short(2));
    // Чужий тег попереду.
    exif.extend([short(0x010f), short(2)].concat());
    exif.extend([long(1), long(0)].concat());
    exif.extend([short(0x0112), short(3)].concat());
    exif.extend(long(1));
    exif.extend([short(turn), short(0)].concat());
    let jpeg = p.to_jpeg(95).unwrap();
    let mut out = jpeg[..2].to_vec();
    out.extend([0xff, 0xe1]);
    out.extend((exif.len() as u16 + 2).to_be_bytes());
    out.extend(exif);
    out.extend(&jpeg[2..]);
    out
}

#[test]
fn a_photo_survives_the_way_to_the_server_and_back() {
    let jpeg = quarters(120, 80).to_jpeg(90).unwrap();
    assert_eq!(kind(&jpeg), Some(Kind::Jpeg));
    let back = decode(&jpeg, &Limits::RECEIVED).unwrap();
    assert_eq!((back.width(), back.height()), (120, 80));
    assert_eq!(corners(&back), ['r', 'g', 'b', 'w']);
    assert_eq!(format!("{back:?}"), "Picture(..)");
}

#[test]
fn a_photo_taken_sideways_stands_up() {
    let source = quarters(120, 80);
    let expected = [
        (1, "rgbw"),
        (2, "grwb"),
        (3, "wbgr"),
        (4, "bwrg"),
        (5, "rbgw"),
        (6, "brwg"),
        (7, "wgbr"),
        (8, "gwrb"),
        // Такого немає: лишається, як є.
        (9, "rgbw"),
        (0, "rgbw"),
    ];
    for (turn, corner) in expected {
        for little in [true, false] {
            let jpeg = turned_jpeg(&source, turn, little);
            let back = decode(&jpeg, &Limits::PICKED).unwrap();
            let on_side = (5..=8).contains(&turn);
            let sides = if on_side { (80, 120) } else { (120, 80) };
            assert_eq!((back.width(), back.height()), sides);
            assert_eq!(corners(&back).iter().collect::<String>(), corner, "{turn}");
            // Далі поворот ніде не записаний: ні його, ні решти EXIF.
            let sent = back.to_jpeg(87).unwrap();
            assert!(!sent.windows(4).any(|w| w == b"Exif"));
        }
    }
}

#[test]
fn every_png_becomes_opaque() {
    let any = &Limits::PICKED;
    let clear = [10, 20, 30, 0, 10, 20, 30, 255, 0, 0, 0, 128, 255, 0, 0, 51];
    let p = decode(&png_of(4, 1, png::ColorType::Rgba, &clear), any).unwrap();
    let row = [0, 1, 2, 3].map(|x| at(&p, x, 0));
    assert_eq!(row, [[255; 3], [10, 20, 30], [127; 3], [255, 204, 204]]);
    let p = decode(&png_of(2, 1, png::ColorType::Rgb, &[1, 2, 3, 4, 5, 6]), any).unwrap();
    assert_eq!([at(&p, 0, 0), at(&p, 1, 0)], [[1, 2, 3], [4, 5, 6]]);
    let p = decode(&png_of(2, 1, png::ColorType::Grayscale, &[0, 9]), any).unwrap();
    assert_eq!([at(&p, 0, 0), at(&p, 1, 0)], [[0; 3], [9; 3]]);
    let gray = png_of(2, 1, png::ColorType::GrayscaleAlpha, &[0, 0, 9, 255]);
    let p = decode(&gray, any).unwrap();
    assert_eq!([at(&p, 0, 0), at(&p, 1, 0)], [[255; 3], [9; 3]]);
}

fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut crc = !0_u32;
    for byte in kind.iter().chain(data) {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                crc >> 1 ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    let len = (data.len() as u32).to_be_bytes();
    [&len[..], kind, data, &(!crc).to_be_bytes()].concat()
}

/// Файл, на якому `png` 0.18.1 панікує (`AUDIT.md` D66).
#[test]
fn a_palette_with_half_a_color_is_refused() {
    let png = |palette: &[u8]| {
        let head = [
            &2_u32.to_be_bytes()[..],
            &1_u32.to_be_bytes(),
            &[8, 3, 0, 0, 0],
        ]
        .concat();
        // Рядок без фільтра: пікселі 0 і 1; zlib без стиснення.
        let row = [0, 0, 1];
        let zlib = [
            0x78, 0x01, 1, 3, 0, 0xfc, 0xff, row[0], row[1], row[2], 0, 3, 0, 2,
        ];
        let parts = [
            chunk(b"IHDR", &head),
            chunk(b"PLTE", palette),
            chunk(b"IDAT", &zlib),
            chunk(b"IEND", &[]),
        ];
        [b"\x89PNG\r\n\x1a\n".to_vec(), parts.concat()].concat()
    };
    let whole = decode(&png(&[1, 2, 3, 4, 5, 6]), &Limits::PICKED).unwrap();
    assert_eq!([at(&whole, 0, 0), at(&whole, 1, 0)], [[1, 2, 3], [4, 5, 6]]);
    for palette in [&[1, 2, 3, 4][..], &[1, 2, 3, 4, 5]] {
        let broken = decode(&png(palette), &Limits::PICKED);
        assert_eq!(broken.unwrap_err(), MediaError::Damaged);
    }
}

#[test]
fn limits_come_before_memory() {
    let any = &Limits::RECEIVED;
    assert_eq!(decode(b"GIF89a", any).unwrap_err(), MediaError::Unknown);
    assert_eq!(decode(&[], any).unwrap_err(), MediaError::Unknown);
    let jpeg = quarters(120, 80).to_jpeg(90).unwrap();
    let png = png_of(120, 80, png::ColorType::Grayscale, &[0; 120 * 80]);
    for (file, name) in [(&jpeg, "jpeg"), (&png, "png")] {
        for limits in [
            Limits { side: 119, ..*any },
            Limits {
                pixels: 9599,
                ..*any
            },
            Limits {
                bytes: file.len() - 1,
                ..*any
            },
        ] {
            let refused = decode(file, &limits).unwrap_err();
            let wide = name == "jpeg" && limits.side == 119;
            // Сторони JPEG звіряє сам декодер.
            let why = if wide {
                MediaError::Damaged
            } else {
                MediaError::TooLarge
            };
            assert_eq!(refused, why, "{name}");
        }
        assert!(decode(file, any).is_ok());
    }
    // Заголовок обіцяє більше, ніж дозволено, а самих даних немає.
    let head = [
        &60_000_u32.to_be_bytes()[..],
        &60_000_u32.to_be_bytes(),
        &[8, 6, 0, 0, 0],
    ];
    let huge = [
        b"\x89PNG\r\n\x1a\n".to_vec(),
        chunk(b"IHDR", &head.concat()),
    ]
    .concat();
    assert!(decode(&huge, any).is_err());
}

/// Обрізане чи зіпсоване де завгодно — помилка або картинка, але не паніка.
#[test]
fn broken_files_do_not_panic() {
    let source = quarters(64, 48);
    let jpeg = turned_jpeg(&source, 6, true);
    let png = png_of(64, 48, png::ColorType::Rgba, &source.rgba);
    for file in [jpeg, png] {
        for end in 0..file.len() {
            // Недописане — непрозоре, як і решта (знайдено фазингом 22/12/2026).
            if let Ok(p) = decode(&file[..end], &Limits::RECEIVED) {
                assert!(p.rgba().chunks(4).all(|pixel| pixel[3] == 255));
            }
        }
        for at in 0..file.len() {
            let mut broken = file.clone();
            broken[at] ^= 0x55;
            let _ = decode(&broken, &Limits::RECEIVED);
        }
    }
}

#[test]
fn shrinking_keeps_the_picture() {
    let p = quarters(300, 200).fit(100);
    assert_eq!((p.width(), p.height()), (100, 67));
    assert_eq!(corners(&p), ['r', 'g', 'b', 'w']);
    assert_eq!(p.rgba().len(), 100 * 67 * 4);
    // Менше не росте, а тонке не зникає.
    assert_eq!(quarters(30, 20).fit(100), quarters(30, 20));
    let thin = quarters(4000, 2).fit(100);
    assert_eq!((thin.width(), thin.height()), (100, 1));
    // Середнє: шахівниця стає сірою.
    let gray = picture(200, 200, |x, y| [((x + y) % 2 * 255) as u8; 3]).fit(50);
    assert!(
        gray.rgba()
            .chunks(4)
            .all(|p| p[..3].iter().all(|c| (126..=129).contains(c)))
    );
    // Ціле не розмивається: чорний край лишається чорним.
    let edge = picture(99, 3, |x, _| [if x < 33 { 0 } else { 255 }; 3]).fit(33);
    assert_eq!((at(&edge, 10, 0), at(&edge, 11, 0)), ([0; 3], [255; 3]));
}

/// Мініатюра з повідомлення: `tiny_sample.bin` — JPEG Pillow з якістю 20 без сталого початку.
/// Скільки коштує показати фото в чаті: найбільше, як було до 25/12/2026, і менше під його місце.
/// `cargo test --release -p kg-media -- --ignored --nocapture a_photo_costs`.
#[test]
#[ignore = "лише замір"]
fn a_photo_costs() {
    for (width, height, side) in [(2560, 1920, 960), (800, 600, 360)] {
        let noise = |x: u32, y: u32| {
            let rough = (x.wrapping_mul(31) ^ y.wrapping_mul(17)) % 23;
            [x / 11 + rough, y / 9 + rough, (x + y) / 19].map(|c| u8::try_from(c % 256).unwrap())
        };
        let jpeg = picture(width, height, noise).to_jpeg(87).unwrap();
        let mut spent: Vec<_> = (0..20)
            .map(|_| {
                let from = std::time::Instant::now();
                let shown = decode(&jpeg, &Limits::RECEIVED).unwrap().fit(side);
                assert_eq!(shown.width(), side);
                from.elapsed()
            })
            .collect();
        spent.sort_unstable();
        println!(
            "{width}×{height} → {side}: {} КіБ стиснуте, {} КіБ у пам'яті, {:.1?} (медіана)",
            jpeg.len() / 1024,
            side * side * height / width * 4 / 1024,
            spent[10],
        );
    }
}

#[test]
fn a_tiny_preview_gets_its_header_back() {
    let sample = include_bytes!("tiny_sample.bin");
    let p = decode(&tiny(sample).unwrap(), &Limits::RECEIVED).unwrap();
    assert_eq!((p.width(), p.height()), (40, 30));
    // x · 6, y · 8: ліворуч згори темно, праворуч знизу яскраво.
    assert!(at(&p, 2, 2)[0] < 60 && at(&p, 37, 2)[0] > 170 && at(&p, 2, 27)[1] > 170);
    for bad in [&[][..], &[1, 30], &[2, 30, 40, 0]] {
        assert!(tiny(bad).is_none());
    }
    assert!(decode(&tiny(&[1, 0, 0]).unwrap(), &Limits::RECEIVED).is_err());
}

fn seed(name: &str) -> Vec<u8> {
    std::fs::read(format!("../../fuzz/seeds/stickers/{name}.webp")).unwrap()
}

/// Піксель посередині кожної чверті.
fn middles(p: &Picture) -> [[u8; 4]; 4] {
    let (w, h) = (p.width / 4, p.height / 4);
    [(w, h), (w * 3, h), (w, h * 3), (w * 3, h * 3)].map(|(x, y)| {
        let start = ((y * p.width + x) * 4) as usize;
        p.rgba[start..start + 4].try_into().unwrap()
    })
}

#[test]
fn a_sticker_keeps_its_transparency() {
    let clear = [
        [255, 0, 0, 255],
        [0, 128, 0, 128],
        [0, 0, 255, 255],
        [0, 0, 0, 0],
    ];
    let solid = [
        [255, 0, 0, 255],
        [0, 255, 0, 255],
        [0, 0, 255, 255],
        [255, 255, 255, 255],
    ];
    for (name, expected, slack) in [
        ("lossless", clear, 0),
        ("alpha", clear, 12),
        ("opaque", solid, 12),
        ("opaque_lossless", solid, 0),
    ] {
        let picture = sticker(&seed(name)).unwrap();
        assert_eq!((picture.width(), picture.height()), (32, 32));
        for (got, want) in middles(&picture).iter().zip(expected) {
            let near = got.iter().zip(want).all(|(a, b)| a.abs_diff(b) <= slack);
            assert!(near, "{name}: {got:?} instead of {want:?}");
        }
        // Зменшений лишається прозорим, а не лягає на біле.
        let small = picture.fit(8);
        assert_eq!(middles(&small)[3][3], expected[3][3], "{name}");
    }
}

#[test]
fn only_a_still_webp_of_a_sane_size_is_a_sticker() {
    let refused = |bytes: &[u8]| sticker(bytes).err();
    assert_eq!(refused(&seed("moving")), Some(MediaError::Unknown));
    let jpeg = quarters(8, 8).to_jpeg(90).unwrap();
    assert_eq!(refused(&jpeg), Some(MediaError::Unknown));
    assert_eq!(refused(&vec![0; (1 << 20) + 1]), Some(MediaError::TooLarge));
    // Кадр бреше про розмір: до декодера, який виділив би за ним пам'ять, не доходить.
    let mut huge = seed("alpha");
    let at = huge.windows(4).position(|w| w == b"VP8 ").unwrap() + 8 + 6;
    huge[at..at + 4].copy_from_slice(&[0xff, 0x3f, 0xff, 0x3f]);
    assert_eq!(refused(&huge), Some(MediaError::TooLarge));
    // Полотно бреше так само.
    let mut huge = seed("alpha");
    huge[24..30].copy_from_slice(&[0xff, 3, 0, 0xff, 3, 0]);
    assert_eq!(refused(&huge), Some(MediaError::TooLarge));
    for name in ["lossless", "alpha", "opaque", "opaque_lossless"] {
        let whole = seed(name);
        for end in 0..whole.len() {
            let _ = sticker(&whole[..end]);
        }
    }
}

#[test]
fn a_frame_is_multiplied_and_packed() {
    let raw = [[200, 100, 0, 128], [255; 4]].concat();
    assert!(Picture::from_frame(2, 2, raw.clone()).is_none());
    assert!(Picture::from_frame(0, 2, Vec::new()).is_none());
    let frame = Picture::from_frame(2, 1, raw).unwrap();
    assert_eq!(frame.rgba(), [[100, 50, 0, 128], [255; 4]].concat());
    let long = frame.rgba().repeat(1000);
    let packed = pack(&long);
    assert!(packed.len() < long.len() / 10);
    let mut back = vec![0; long.len()];
    assert!(unpack(&packed, &mut back));
    assert_eq!(back, long);
    back.push(0);
    assert!(!unpack(&packed, &mut back) && !unpack(&[], &mut back));
}

#[test]
fn an_edited_photo_turns_the_way_it_looked() {
    let turned = |flip, quarters| {
        let picture = quarters_of(flip, quarters);
        corners(&picture).iter().collect::<String>()
    };
    assert_eq!(turned(false, 0), "rgbw");
    assert_eq!(turned(false, 1), "brwg");
    assert_eq!(turned(false, 2), "wbgr");
    assert_eq!(turned(false, 3), "gwrb");
    // Дзеркало — раніше за поворот.
    assert_eq!(turned(true, 0), "grwb");
    assert_eq!(turned(true, 1), "wgbr");
    assert_eq!(turned(true, 2), "bwrg");
    assert_eq!(turned(true, 3), "rbgw");
    assert_eq!(turned(false, 5), turned(false, 1));
}

fn quarters_of(flip: bool, turns: u8) -> Picture {
    let picture = quarters(120, 80).turned(flip, turns).unwrap();
    let sides = if turns % 2 == 1 { (80, 120) } else { (120, 80) };
    assert_eq!((picture.width(), picture.height()), sides);
    picture
}

#[test]
fn what_is_cropped_away_is_gone() {
    let frame = |left, top, width, height| Frame {
        left,
        top,
        width,
        height,
    };
    let kept = quarters(120, 80).cropped(frame(60, 0, 60, 40)).unwrap();
    assert_eq!((kept.width(), kept.height()), (60, 40));
    assert_eq!(corners(&kept), ['g'; 4]);
    assert_eq!(kept.rgba().len(), 60 * 40 * 4);
    let whole = quarters(120, 80).cropped(frame(0, 0, 120, 80)).unwrap();
    assert!(whole == quarters(120, 80));
    for wrong in [
        frame(0, 0, 0, 80),
        frame(1, 0, 120, 80),
        frame(0, 80, 1, 1),
        frame(u32::MAX, 0, 2, 2),
    ] {
        let cropped = quarters(120, 80).cropped(wrong);
        assert_eq!(cropped, Err(MediaError::Damaged), "{wrong:?}");
    }
}

#[test]
fn ink_lies_over_the_photo() {
    let mut photo = picture(4, 1, |_, _| [200, 100, 0]);
    // Нічого, суцільне, напівпрозоре біле й зайва яскравість, якої множення не дало б.
    let ink = [
        [0, 0, 0, 0],
        [1, 2, 3, 255],
        [128, 128, 128, 128],
        [255, 255, 255, 128],
    ];
    assert!(photo.inked(ink.as_flattened()));
    assert_eq!(at(&photo, 0, 0), [200, 100, 0]);
    assert_eq!(at(&photo, 1, 0), [1, 2, 3]);
    assert_eq!(at(&photo, 2, 0), [228, 178, 128]);
    assert_eq!(at(&photo, 3, 0), [255, 255, 255]);
    let before = photo.clone();
    assert!(!photo.inked(&[255; 12]));
    assert!(photo == before);
}
