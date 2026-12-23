use std::io::Write;
use std::time::{Duration, Instant};

use flate2::Compression;
use flate2::write::GzEncoder;

use super::*;

const SEEDS: [&str; 3] = [
    include_str!("../../../../fuzz/seeds/vectors/shapes.json"),
    include_str!("../../../../fuzz/seeds/vectors/scenes.json"),
    include_str!("../../../../fuzz/seeds/vectors/old.json"),
];

fn packed(text: &str) -> Vec<u8> {
    let mut out = GzEncoder::new(Vec::new(), Compression::best());
    out.write_all(text.as_bytes()).unwrap();
    out.finish().unwrap()
}

fn read(text: &str) -> Result<Vector, MediaError> {
    Vector::read(&packed(text))
}

fn file(layers: &str, assets: &str) -> String {
    format!(
        r#"{{"tgs":1,"fr":60,"ip":0,"op":60,"w":512,"h":512,"layers":[{layers}],"assets":[{assets}]}}"#
    )
}

fn layer(more: &str, shapes: &str) -> String {
    format!(r#"{{"ty":4,"ip":0,"op":60,"st":0,{more}"shapes":[{shapes}]}}"#)
}

fn still(value: &str) -> String {
    format!(r#"{{"a":0,"k":{value}}}"#)
}

/// Прямокутник: середина, розмір, колір.
fn block(center: &str, size: &str, colour: &str) -> String {
    let (p, s, c) = (still(center), still(size), still(colour));
    format!(r#"{{"ty":"rc","p":{p},"s":{s}}},{{"ty":"fl","c":{c},"o":{{"k":100}}}}"#)
}

const RED: &str = "[1,0,0,1]";
const GREEN: &str = "[0,1,0,1]";

/// Один шар кольору `RED` у чверті, що ліворуч згори.
fn quarter(more: &str) -> String {
    layer(more, &block("[128,128]", "[256,256]", RED))
}

/// Колір у точці полотна 512×512, хоч який завеликий кадр.
fn at(sticker: &Vector, frame: u16, x: usize, y: usize) -> [u8; 4] {
    let picture = sticker.draw(frame, 128).unwrap();
    picture.rgba().as_chunks::<4>().0[y / 4 * 128 + x / 4]
}

#[track_caller]
fn sees(sticker: &Vector, frame: u16, spots: &[(usize, usize, [u8; 4])]) {
    for (x, y, wanted) in spots {
        let got = at(sticker, frame, *x, *y);
        let near = got.iter().zip(wanted).all(|(a, b)| a.abs_diff(*b) <= 3);
        assert!(near, "frame {frame}, {x}×{y}: {got:?}, not {wanted:?}");
    }
}

const NOTHING: [u8; 4] = [0; 4];
const FULL_RED: [u8; 4] = [255, 0, 0, 255];
const FULL_GREEN: [u8; 4] = [0, 255, 0, 255];

#[test]
fn every_seed_is_drawn() {
    for seed in SEEDS {
        let sticker = read(seed).unwrap();
        for frame in 0..sticker.frames() {
            let picture = sticker.draw(frame, 100).unwrap();
            assert_eq!((picture.width(), picture.height()), (100, 100));
            let pixels = picture.rgba().as_chunks::<4>().0;
            assert!(pixels.iter().all(|[r, g, b, a]| r.max(g).max(b) <= a));
            assert!(frame == 0 || pixels.iter().any(|pixel| pixel[3] > 0));
        }
    }
}

#[test]
fn layers_lie_and_live() {
    // Перший шар — найвищий; другого видно лише там, де немає першого, і лише свій час.
    let below = format!(
        r#"{{"ty":4,"ip":10,"op":20,"st":0,"shapes":[{}]}}"#,
        block("[256,256]", "[512,512]", GREEN)
    );
    let sticker = read(&file(&format!("{},{below}", quarter("")), "")).unwrap();
    assert_eq!((sticker.frames(), sticker.rate()), (60, 60.0));
    let top = (100, 100, FULL_RED);
    sees(&sticker, 9, &[top, (400, 400, NOTHING)]);
    sees(&sticker, 10, &[top, (400, 400, FULL_GREEN)]);
    sees(&sticker, 20, &[top, (400, 400, NOTHING)]);
}

#[test]
fn a_child_follows_its_parent() {
    let parent = |ks: &str| format!(r#"{{"ty":3,"ind":7,"ip":0,"op":60,"ks":{{{ks}}}}}"#);
    let moved = |ks: &str| {
        let layers = format!("{},{}", parent(ks), quarter(r#""parent":7,"#));
        read(&file(&layers, "")).unwrap()
    };
    let shifted = moved(r#""p":{"k":[256,0]}"#);
    sees(&shifted, 0, &[(100, 100, NOTHING), (400, 100, FULL_RED)]);
    // Поворот — за годинниковою, навколо опори, а розмір — у відсотках.
    let turned =
        moved(r#""a":{"k":[128,128]},"p":{"k":[384,128]},"r":{"k":90},"s":{"k":[100,50]}"#);
    let right = [
        (384, 20, FULL_RED),
        (384, 240, FULL_RED),
        (300, 128, NOTHING),
    ];
    sees(&turned, 0, &right);
    // Шар, що тримається сам за себе, не зависає.
    let own = quarter(r#""ind":1,"parent":1,"ks":{"p":{"k":[1,0]}},"#);
    assert!(read(&file(&own, "")).unwrap().draw(0, 100).is_ok());
}

#[test]
fn values_move_between_keys() {
    let moving = |keys: &str| {
        let ks = format!(r#""ks":{{"p":{{"a":1,"k":[{keys}]}}}},"#);
        read(&file(&quarter(&ks), "")).unwrap()
    };
    let line = moving(r#"{"t":0,"s":[0,0]},{"t":40,"s":[256,0]}"#);
    sees(
        &line,
        20,
        &[
            (100, 100, NOTHING),
            (160, 100, FULL_RED),
            (400, 100, NOTHING),
        ],
    );
    sees(&line, 59, &[(240, 100, NOTHING), (400, 100, FULL_RED)]);
    // Старий запис: кінець — у самому ключі, а в останнього лише час.
    let old = moving(r#"{"t":0,"s":[0,0],"e":[256,0]},{"t":40}"#);
    sees(&old, 59, &[(240, 100, NOTHING), (400, 100, FULL_RED)]);
    let hold = moving(r#"{"t":0,"s":[0,0],"h":1},{"t":40,"s":[256,0]}"#);
    sees(&hold, 39, &[(20, 100, FULL_RED), (300, 100, NOTHING)]);
    sees(&hold, 40, &[(20, 100, NOTHING), (300, 100, FULL_RED)]);
    // Повільний початок: на половині часу — ще майже на місці.
    let slow = r#""o":{"x":[0.9],"y":[0]},"i":{"x":[1],"y":[0.1]}"#;
    let slow = moving(&format!(
        r#"{{"t":0,"s":[0,0],{slow}}},{{"t":40,"s":[256,0]}}"#
    ));
    sees(&slow, 20, &[(40, 100, FULL_RED), (300, 100, NOTHING)]);
    // Дугою вниз: посередині шляху — нижче за обидва кінці.
    let bend = r#""to":[0,256],"ti":[0,256]"#;
    let bend = moving(&format!(
        r#"{{"t":0,"s":[0,0],{bend}}},{{"t":40,"s":[256,0]}}"#
    ));
    sees(&bend, 20, &[(256, 100, NOTHING), (256, 300, FULL_RED)]);
}

#[test]
fn gradients_and_their_transparency() {
    let filled = |more: &str| {
        let block = r#"{"ty":"rc","p":{"k":[256,256]},"s":{"k":[512,512]}}"#;
        let fill = format!(r#"{block},{{"ty":"gf","o":{{"k":100}},{more}}}"#);
        read(&file(&layer("", &fill), "")).unwrap()
    };
    let line = r#""t":1,"s":{"k":[0,0]},"e":{"k":[512,0]}"#;
    let two = filled(&format!(
        r#"{line},"g":{{"p":2,"k":{{"k":[0,1,0,0,1,0,0,1]}}}}"#
    ));
    sees(
        &two,
        0,
        &[(2, 256, [254, 0, 1, 255]), (258, 256, [126, 0, 129, 255])],
    );
    // Прозорість — своїм списком, з іншими місцями: до середини видно все, далі зникає.
    let fading = r#""g":{"p":2,"k":{"k":[0,1,0,0,1,1,0,0,0,1,0.5,1,1,0]}}"#;
    let fading = filled(&format!("{line},{fading}"));
    sees(
        &fading,
        0,
        &[(200, 9, FULL_RED), (386, 9, [126, 0, 0, 126])],
    );
    let round = r#""t":2,"s":{"k":[256,256]},"e":{"k":[512,256]}"#;
    let round = filled(&format!(
        r#"{round},"g":{{"p":2,"k":{{"k":[0,1,1,1,1,0,0,0]}}}}"#
    ));
    sees(
        &round,
        0,
        &[(256, 256, [252, 252, 252, 255]), (4, 4, [0, 0, 0, 255])],
    );
}

#[test]
fn one_layer_covers_another() {
    // Прикриває ліва половина; видно зелене на все полотно.
    let all = block("[256,256]", "[512,512]", GREEN);
    let cover = |colour| layer(r#""td":1,"#, &block("[128,256]", "[256,512]", colour));
    let shown = |colour, kind| {
        let top = layer(&format!(r#""tt":{kind},"#), &all);
        read(&file(&format!("{},{top}", cover(colour)), "")).unwrap()
    };
    let (left, right) = ((100, 100), (400, 100));
    let half = |(x, y): (usize, usize), colour| (x, y, colour);
    sees(
        &shown(RED, 1),
        0,
        &[half(left, FULL_GREEN), half(right, NOTHING)],
    );
    sees(
        &shown(RED, 2),
        0,
        &[half(left, NOTHING), half(right, FULL_GREEN)],
    );
    sees(
        &shown("[1,1,1,1]", 3),
        0,
        &[half(left, FULL_GREEN), half(right, NOTHING)],
    );
    sees(
        &shown("[0,0,0,1]", 3),
        0,
        &[half(left, NOTHING), half(right, NOTHING)],
    );
    sees(
        &shown("[1,1,1,1]", 4),
        0,
        &[half(left, NOTHING), half(right, FULL_GREEN)],
    );
}

#[test]
fn a_scene_inside_a_scene() {
    let inner = format!(r#"{{"id":"a","layers":[{}]}}"#, {
        let both = format!(
            "{},{}",
            quarter(""),
            layer("", &block("[256,256]", "[512,512]", GREEN))
        );
        both.replace(r#""op":60"#, r#""op":10"#)
    });
    let scene =
        r#"{"ty":0,"refId":"a","ip":0,"op":60,"st":20,"w":200,"h":512,"ks":{"o":{"k":50}}}"#;
    let sticker = read(&file(scene, &inner)).unwrap();
    // Свій час, свій край, а прозорість — на все разом: зелене крізь червоне не просвічує.
    sees(&sticker, 19, &[(100, 100, NOTHING)]);
    let half = [(100, 100, [128, 0, 0, 128]), (100, 400, [0, 128, 0, 128])];
    sees(&sticker, 20, &half);
    sees(
        &sticker,
        29,
        &[(230, 100, NOTHING), (400, 400, NOTHING), half[0]],
    );
    sees(&sticker, 30, &[(100, 100, NOTHING)]);
    // Сцена, що містить сама себе, кінчається помилкою, а не зависанням.
    let own = r#"{"id":"a","layers":[{"ty":0,"refId":"a","ip":0,"op":60,"w":512,"h":512}]}"#;
    let own = read(&file(&scene.replace(r#""st":20"#, r#""st":0"#), own)).unwrap();
    assert_eq!(own.draw(0, 100).unwrap_err(), MediaError::TooLarge);
}

#[test]
fn lines_are_trimmed_and_dashed() {
    let line = |more: &str| {
        let path = r#"{"i":[[0,0],[0,0]],"o":[[0,0],[0,0]],"v":[[0,256],[512,256]],"c":false}"#;
        let stroke = r#""c":{"k":[1,0,0,1]},"o":{"k":100},"w":{"k":40},"lc":1"#;
        let shapes = format!(r#"{{"ty":"sh","ks":{{"k":{path}}}}},{{"ty":"st",{stroke}{more}"#);
        read(&file(&layer("", &shapes), "")).unwrap()
    };
    let spots = |sticker: &Vector| [60, 200, 320, 460].map(|x| at(sticker, 0, x, 256)[3] > 128);
    assert_eq!(spots(&line("}")), [true; 4]);
    // Обрізання діє й на пензель, що стоїть перед ним.
    let trim = |s, e, o| {
        format!(r#"}},{{"ty":"tm","s":{{"k":{s}}},"e":{{"k":{e}}},"o":{{"k":{o}}},"m":1}}"#)
    };
    assert_eq!(spots(&line(&trim(25, 75, 0))), [false, true, true, false]);
    assert_eq!(spots(&line(&trim(75, 25, 0))), [false, true, true, false]);
    // Зсув на пів кола — через кінець на початок.
    assert_eq!(spots(&line(&trim(25, 75, 180))), [true, false, false, true]);
    assert_eq!(spots(&line(&trim(50, 50, 0))), [false; 4]);
    let dash = r#","d":[{"n":"d","v":{"k":128}},{"n":"g","v":{"k":128}}]}"#;
    assert_eq!(spots(&line(dash)), [true, false, true, false]);
}

#[test]
fn corners_and_holes() {
    let outer = r#"{"ty":"rc","p":{"k":[256,256]},"s":{"k":[512,512]}}"#;
    let hole = |d| format!(r#"{{"ty":"el","d":{d},"p":{{"k":[256,256]}},"s":{{"k":[200,200]}}}}"#);
    let fill = |r| format!(r#"{{"ty":"fl","r":{r},"c":{{"k":[1,0,0,1]}},"o":{{"k":100}}}}"#);
    let drawn = |shapes: String| read(&file(&layer("", &shapes), "")).unwrap();
    let (middle, corner) = ((256, 256), (4, 4));
    let spot = |(x, y): (usize, usize), colour| (x, y, colour);
    // Дірка — від обходу в інший бік або від правила парності.
    let whole = drawn(format!("{outer},{},{}", hole(1), fill(1)));
    sees(&whole, 0, &[spot(middle, FULL_RED), spot(corner, FULL_RED)]);
    for shapes in [(hole(3), fill(1)), (hole(1), fill(2))] {
        let holed = drawn(format!("{outer},{},{}", shapes.0, shapes.1));
        sees(&holed, 0, &[spot(middle, NOTHING), spot(corner, FULL_RED)]);
    }
    let round = r#"{"ty":"rd","r":{"k":100}}"#;
    let round = drawn(format!("{outer},{},{round}", fill(1)));
    sees(&round, 0, &[spot(middle, FULL_RED), spot(corner, NOTHING)]);
}

#[test]
fn a_bad_sticker_is_an_error() {
    let error = |text: &str| read(text).map(|_| ()).unwrap_err();
    let good = file(&quarter(""), "");
    assert!(read(&good).is_ok());
    assert_eq!(
        Vector::read(good.as_bytes()).unwrap_err(),
        MediaError::Unknown
    );
    let mut cut = packed(&good);
    cut.truncate(60);
    assert_eq!(Vector::read(&cut).unwrap_err(), MediaError::Damaged);
    for (what, instead) in [
        (r#""fr":60"#, r#""fr":0"#),
        (r#""fr":60"#, r#""fr":1e39"#),
        (r#""w":512"#, r#""w":513"#),
        (r#""op":60,"w""#, r#""op":0,"w""#),
        (r#""k":[128,128]"#, r#""k":[1e7,128]"#),
        (r#""k":[128,128]"#, r#""k":[NaN,128]"#),
        (r#""assets":[]"#, r#""assets":[]}"#),
        (r#""assets":[]"#, r#""assets":["#),
    ] {
        assert_eq!(good.matches(what).count(), 1, "{what}");
        assert_eq!(
            error(&good.replace(what, instead)),
            MediaError::Damaged,
            "{instead}"
        );
    }
    let long = good.replace(r#""op":60,"w""#, r#""op":601,"w""#);
    assert_eq!(error(&long), MediaError::TooLarge);
    assert_eq!(error(&"[".repeat(10_000)), MediaError::Damaged);
    assert_eq!(
        error(&format!("[{}0]", "0,".repeat(500_000))),
        MediaError::Damaged
    );
}

/// Бомби: мало байтів, багато пам'яті чи роботи.
#[test]
fn a_bomb_does_not_go_off() {
    let bomb = packed(&" ".repeat(40 << 20));
    assert!(bomb.len() < PACKED);
    assert_eq!(Vector::read(&bomb).unwrap_err(), MediaError::TooLarge);
    assert_eq!(
        Vector::read(&[0x1f, 0x8b, 8].repeat(PACKED)).unwrap_err(),
        MediaError::TooLarge
    );
    let whole = block("[256,256]", "[512,512]", RED);
    let many = file(&layer("", &vec![whole; 5000].join(",")), "");
    // Сцени, кожна з яких містить дві наступні: 2⁹ разів те саме.
    let scene = |n: usize| {
        let inside = format!(
            r#"{{"ty":0,"refId":"{}","ip":0,"op":60,"w":512,"h":512}}"#,
            n + 1
        );
        format!(r#"{{"id":"{n}","layers":[{inside},{inside}]}}"#)
    };
    let last = format!(
        r#"{{"id":"9","layers":[{}]}}"#,
        vec![quarter(""); 9].join(",")
    );
    let scenes: Vec<String> = (0..9).map(scene).chain([last]).collect();
    let nested = r#"{"ty":0,"refId":"0","ip":0,"op":60,"w":512,"h":512}"#;
    let nested = file(nested, &scenes.join(","));
    let round = r#"{"ty":"rd","r":{"k":1}},"#.repeat(60);
    let dots = r#"{"i":[[0,0],[0,0]],"o":[[0,0],[0,0]],"v":[[0,0],[0,0]],"c":true}"#;
    let dots = format!(r#"{{"ty":"sh","ks":{{"k":{dots}}}}},{round}"#);
    let dots = file(&layer("", dots.trim_end_matches(',')), "");
    for bomb in [many, nested, dots] {
        let sticker = read(&bomb).unwrap();
        let begin = Instant::now();
        assert_eq!(sticker.draw(0, 512).unwrap_err(), MediaError::TooLarge);
        assert!(
            begin.elapsed() < Duration::from_secs(5),
            "{:?}",
            begin.elapsed()
        );
    }
}
