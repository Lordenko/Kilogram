use super::*;
use crate::send::{avc_setup, hevc_setup};

/// Відео, яке знімає сам тест: по кадру за 100 мс, ключовий — кожен десятий, по п'ять кадрів і по
/// п'ять семплів звуку в шматку, шматки впереміш. Кожен шматок — сто байтів своєї мітки.
struct Reel {
    chunks: u32,
    /// Індекс — після даних.
    late: bool,
    wide: bool,
    /// Кадр, який стоїть п'ять секунд, як у записі екрана.
    held: Option<u32>,
}

const CHUNK: usize = 100;
/// Те, чого людина не збиралась казати: місце, час і назва.
const SECRET: &[u8] = b"+50.4501+030.5234/";
const WHEN: &[u8; 4] = b"when";

/// Профіль High, один SPS, один PPS і глибина кольору.
const H264: &[u8] = b"\x01\x64\0\x1f\xff\xe1\0\x03sps\x01\0\x03pps\xfd\xf8\xf8\0";
/// AAC-LC, 48 кГц, два канали.
const AAC: &[u8] = &[5, 2, 0x11, 0x90];

/// Опис звуку, а в ньому — ще й адреса.
fn sound_setup() -> Vec<u8> {
    let codec = [[4, 17, 0x40, 0x15].as_slice(), &[0; 11], AAC].concat();
    let url = [&[0, 1, 0x40, SECRET.len() as u8], SECRET].concat();
    let stream = [url.as_slice(), &codec, &[6, 1, 2]].concat();
    [&[0, 0, 0, 0, 3, 0x80, stream.len() as u8], &*stream].concat()
}

fn put(kind: &[u8; 4], content: &[u8]) -> Vec<u8> {
    let len = u32::try_from(content.len() + 8).unwrap();
    [&len.to_be_bytes(), kind.as_slice(), content].concat()
}

fn film_entry() -> Vec<u8> {
    let mut header = vec![0; 78];
    header[50..50 + SECRET.len()].copy_from_slice(SECRET);
    let setup = [H264, SECRET].concat();
    let boxes = [
        header,
        put(b"avcC", &setup),
        put(b"uuid", SECRET),
        put(b"colr", &[b"prof", SECRET].concat()),
        put(b"pasp", &[&[0, 0, 0, 1, 0, 0, 0, 1], SECRET].concat()),
    ];
    put(b"avc1", &boxes.concat())
}

/// Як пише `QuickTime`: опис ширший, а налаштування — на поверх глибше.
fn voice_entry() -> Vec<u8> {
    let mut header = vec![0; 44];
    header[9] = 1;
    header[17] = 2;
    let wave = put(
        b"wave",
        &[put(b"frma", b"mp4a"), put(b"esds", &sound_setup())].concat(),
    );
    put(b"mp4a", &[header, wave].concat())
}

/// Повна коробка: версія з прапорцями й таблиця з чисел, а за нею — дописане.
fn table(kind: &[u8; 4], count: u32, rows: &[u32]) -> Vec<u8> {
    let rows = rows.iter().flat_map(|row| row.to_be_bytes());
    let head = [0_u32, count].into_iter().flat_map(u32::to_be_bytes);
    let rows = head.chain(rows);
    put(
        kind,
        &rows.chain(SECRET.iter().copied()).collect::<Vec<u8>>(),
    )
}

impl Reel {
    fn track(&self, video: bool, data: u64) -> Vec<u8> {
        let count = self.chunks * 5;
        // Звук завжди трохи довший: AAC доповнює останній семпл.
        let long = if video { 100 } else { 101 };
        let first = if video { 0 } else { CHUNK as u64 };
        let offsets: Vec<u64> = (0..u64::from(self.chunks))
            .map(|number| data + first + number * 2 * CHUNK as u64)
            .collect();
        let offsets = if self.wide {
            let rows: Vec<u32> = offsets
                .iter()
                .flat_map(|at| [(at >> 32) as u32, *at as u32])
                .collect();
            table(b"co64", self.chunks, &rows)
        } else {
            let rows: Vec<u32> = offsets.iter().map(|at| *at as u32).collect();
            table(b"stco", self.chunks, &rows)
        };
        let entry = if video { film_entry() } else { voice_entry() };
        // Довжини семплів різні, а в шматку їх разом завжди сто.
        let sizes: Vec<u32> = (0..count)
            .map(|row| [10, 30, 20, 25, 15][row as usize % 5])
            .collect();
        let sizes: Vec<u32> = [0, count].into_iter().chain(sizes).collect();
        let sizes = sizes.iter().flat_map(|row| row.to_be_bytes());
        let sizes = [0; 4].into_iter().chain(sizes);
        let sizes = sizes.chain(SECRET.iter().copied()).collect::<Vec<u8>>();
        let times = match self.held.filter(|_| video) {
            Some(held) => vec![held, long, 1, 5000, count - held - 1, long],
            None => vec![count, long],
        };
        let mut samples = vec![
            put(
                b"stsd",
                &[&[0, 0, 0, 0, 0, 0, 0, 1], entry.as_slice()].concat(),
            ),
            put(b"stsz", &sizes),
            table(b"stts", times.len() as u32 / 2, &times),
            table(b"stsc", 1, &[1, 5, 1]),
            offsets,
        ];
        if video {
            let keys: Vec<u32> = (0..count).step_by(10).map(|key| key + 1).collect();
            samples.push(table(b"stss", keys.len() as u32, &keys));
        }
        let samples = put(b"stbl", &samples.concat());
        let handler: &[u8] = if video { b"vide" } else { b"soun" };
        let media = [
            put(
                b"mdhd",
                &[
                    &[0; 4],
                    WHEN.repeat(2).as_slice(),
                    1000_u32.to_be_bytes().as_slice(),
                    &[0; 8],
                ]
                .concat(),
            ),
            put(b"hdlr", &[&[0; 8], handler, &[0; 12], SECRET].concat()),
            put(b"minf", &samples),
        ];
        // Знято боком: матриця — чверть оберту, сторони — ще не повернуті.
        let turned = [0_u32, 0x1_0000, 0, 0xffff_0000, 0, 0, 0, 0, 0x4000_0000];
        let sides = [640_u32 << 16, 360 << 16];
        let place = turned.into_iter().chain(sides).flat_map(u32::to_be_bytes);
        let header = [0; 4].into_iter().chain(WHEN.repeat(2)).chain([0; 12]);
        let header = header.chain(WHEN.repeat(2)).chain([0; 8]);
        let header: Vec<u8> = header.chain(place).collect();
        let boxes = [
            put(b"tkhd", &header),
            put(b"edts", &table(b"elst", 1, &[20_000, 0, 0x1_0000])),
            put(b"meta", SECRET),
            put(b"mdia", &media.concat()),
        ];
        put(b"trak", &boxes.concat())
    }

    fn index(&self, data: u64) -> Vec<u8> {
        let mut header = vec![0; 100];
        header[4..12].copy_from_slice(&WHEN.repeat(2));
        header[12..16].copy_from_slice(&1000_u32.to_be_bytes());
        header[72..72 + SECRET.len()].copy_from_slice(SECRET);
        let boxes = [
            put(b"mvhd", &header),
            self.track(true, data),
            self.track(false, data),
            put(b"udta", SECRET),
        ];
        put(b"moov", &boxes.concat())
    }

    fn file(&self) -> Vec<u8> {
        let start = put(b"ftyp", b"isom0000");
        let mut data = Vec::new();
        for number in 0..self.chunks {
            for kind in *b"vs" {
                let mark = format!("{}{number:04}", char::from(kind));
                data.extend(mark.bytes().cycle().take(CHUNK));
            }
        }
        let data = put(b"mdat", &data);
        let len = self.index(0).len();
        let before = start.len() + 8 + if self.late { 0 } else { len };
        let index = self.index(before as u64);
        if self.late {
            [start, data, index].concat()
        } else {
            [start, index, data].concat()
        }
    }
}

fn find(file: &[u8]) -> Result<Movie, MovieError> {
    let size = file.len() as u64;
    let mut finder = Finder::new(size);
    let mut range = finder.first()?;
    loop {
        let bytes = file[range.start as usize..range.end as usize].to_vec();
        match finder.take(bytes)? {
            Next::Read(next) => range = next,
            Next::Found(index) => return Movie::read(index, size),
        }
    }
}

/// Що отримає декодер.
fn fed(file: &[u8], feed: &Feed) -> Vec<u8> {
    let mut all = feed.head.clone();
    for range in &feed.ranges {
        all.extend(&file[range.start as usize..range.end as usize]);
    }
    all
}

/// Мітка шматка в тому, що отримає декодер, — за переписаним індексом.
fn mark(fed: &[u8], video: bool, chunk: usize) -> Option<String> {
    let index = one_index(fed);
    let movie = Movie::read(index.to_vec(), fed.len() as u64).unwrap();
    let track = movie
        .tracks
        .iter()
        .find(|track| track.video == video)
        .unwrap();
    let at = track.chunk(&movie.index, chunk).unwrap() as usize;
    let bytes = fed.get(at..at + 5).filter(|_| at != 0)?;
    Some(String::from_utf8_lossy(bytes).into_owned())
}

fn one_index(fed: &[u8]) -> &[u8] {
    let len = narrow(fed, START.len()).unwrap() as usize;
    &fed[START.len()..START.len() + len]
}

#[test]
fn every_place_plays_from_its_own_key_frame() {
    for (late, wide) in [(false, false), (true, false), (true, true)] {
        // Шматок — півсекунди, ключовий кадр — щосекунди: 6000 шматків — це 50 хвилин.
        let reel = Reel {
            chunks: 6000,
            late,
            wide,
            held: None,
        };
        let file = reel.file();
        let movie = find(&file).unwrap();
        assert!(movie.has_video() && movie.has_sound());
        assert_eq!(movie.length(), 3_030_000);
        assert_eq!(movie.picture_length(), 3_000_000);

        let whole = movie.from(0).unwrap();
        assert!(whole.ranges.len() == 1 && !whole.jump);
        let all = fed(&file, &whole);
        assert_eq!(mark(&all, true, 0).unwrap(), "v0000");
        assert_eq!(mark(&all, false, 5999).unwrap(), "s5999");

        // 2000,7 с: ключовий кадр — о 2000 с, а це шматок 4000; звук — на півсекунди раніше.
        let feed = movie.from(2_000_700).unwrap();
        assert!(feed.jump);
        let all = fed(&file, &feed);
        assert_eq!(mark(&all, true, 4000).unwrap(), "v4000");
        assert_eq!(mark(&all, false, 3999).unwrap(), "s3999");
        assert_eq!(mark(&all, true, 5999).unwrap(), "v5999");
        // Перше — на місці, щоб декодер упізнав потоки, а середини в каналі немає.
        assert_eq!(mark(&all, true, 0).unwrap(), "v0000");
        assert_eq!(mark(&all, true, 3000), None);
        // Третина, початок і — коли індекс у кінці — ще раз він: декодер його пропустить.
        let index = feed.head.len();
        assert!(all.len() - index < file.len() / 3 + PROBE as usize + index);
        // Довжина в останньому заголовку — рівно те, що за ним.
        let data = feed.head.len() - DATA_HEADER;
        assert_eq!(big(&all, data + 8).unwrap() as usize, all.len() - data);

        // Далі кінця — останній ключовий.
        let end = movie.from(u32::MAX).unwrap();
        assert_eq!(mark(&fed(&file, &end), true, 5998).unwrap(), "v5998");
    }
}

#[test]
fn a_short_one_goes_whole() {
    let reel = Reel {
        chunks: 20,
        late: true,
        wide: false,
        held: None,
    };
    let file = reel.file();
    let feed = find(&file).unwrap().from(9000).unwrap();
    // Усе поруч: перемотка почала б із того, що декодер уже прочитав.
    assert!(feed.ranges.len() == 1 && !feed.jump);
    assert_eq!(mark(&fed(&file, &feed), true, 18).unwrap(), "v0018");
}

/// У відео, яке йде як відео, немає нічого, крім показуваного: ні місця, ні часу, ні того, що
/// лежало поміж кадрами.
#[test]
fn what_is_sent_has_only_what_is_shown() {
    for (late, wide) in [(false, false), (true, false), (true, true)] {
        let reel = Reel {
            chunks: 40,
            late,
            wide,
            held: None,
        };
        let mut file = reel.file();
        let has = |bytes: &[u8], word: &[u8]| bytes.windows(word.len()).any(|part| part == word);
        assert!(has(&file, SECRET) && has(&file, WHEN));
        let out = find(&file).unwrap().outgoing().unwrap();
        assert_eq!(
            (out.sides, out.length, out.sound),
            ((360, 640), 20_200, true)
        );
        let sent = fed(&file, &out.feed);
        assert_eq!(out.size(), Some(sent.len() as u64));
        assert!(!has(&sent, SECRET) && !has(&sent, WHEN) && !has(&sent, b"wave"));
        assert!(has(&sent, H264) && has(&sent, AAC));
        assert!(has(&sent, b"elst") && has(&sent, b"pasp") && !has(&sent, b"colr"));
        for (video, name) in [(true, 'v'), (false, 's')] {
            for chunk in [0, 17, 39] {
                let mark = mark(&sent, video, chunk);
                assert_eq!(mark, Some(format!("{name}{chunk:04}")));
            }
        }
        // Зібране — таке саме відео: ще раз крізь те саме воно не міняється.
        let again = find(&sent).unwrap().outgoing().unwrap();
        assert_eq!(fed(&sent, &again.feed), sent);

        // Третя доріжка — координати між кадрами: її байтів у надісланому немає.
        let sound = file.windows(4).position(|word| word == b"soun").unwrap();
        file[sound..sound + 4].copy_from_slice(b"meta");
        let out = find(&file).unwrap().outgoing().unwrap();
        assert_eq!((out.feed.ranges.len(), out.sound), (40, false));
        let sent = fed(&file, &out.feed);
        assert!(!has(&sent, b"s0007"));
        assert_eq!(mark(&sent, true, 39).as_deref(), Some("v0039"));
        // Шматками — той самий файл, хоч би якими.
        for len in [1, 777, 1 << 20] {
            let mut cut = Cut::new(out.feed.clone());
            let mut all = Vec::new();
            loop {
                let (head, ranges) = cut.next(len);
                let part = fed(
                    &file,
                    &Feed {
                        head,
                        ranges,
                        jump: false,
                    },
                );
                all.extend_from_slice(&part);
                if part.len() < len {
                    break;
                }
            }
            assert!(all == sent, "{len}");
        }
    }
}

/// Кодер HEVC розповідає про себе просто серед налаштувань: лишаються самі набори параметрів.
#[test]
fn setups_keep_only_what_starts_a_decoder() {
    let sets = |kind: u8, content: &[u8]| {
        let len = content.len() as u8;
        [&[kind | 0x80, 0, 1, 0, len], content].concat()
    };
    let start = [1; 22];
    let wanted = [sets(32, b"vps"), sets(33, b"sps"), sets(34, b"pps")].concat();
    let whole = [start.as_slice(), &[4], &wanted, &sets(39, SECRET), SECRET].concat();
    let kept = hevc_setup(&whole).unwrap();
    assert_eq!(kept, [start.as_slice(), &[3], &wanted].concat());
    assert_eq!(hevc_setup(&kept).unwrap(), kept);
    // Старі програми глибини кольору не писали, а обірване — не налаштування.
    let short = &H264[..H264.len() - 4];
    assert_eq!(avc_setup(short).unwrap(), short);
    let sound = send::sound_setup(&sound_setup()).unwrap();
    assert_eq!(send::sound_setup(&sound).unwrap(), sound);
    for len in 0..short.len() {
        assert_eq!(avc_setup(&short[..len]), None, "{len}");
    }
    for len in 0..kept.len() {
        assert_eq!(hevc_setup(&kept[..len]), None, "{len}");
    }
    for len in 0..sound.len() {
        assert_eq!(send::sound_setup(&sound[..len]), None, "{len}");
    }
}

/// Чого не вміємо зібрати без втрат, те йде файлом, а не відео без звуку чи без кадрів.
#[test]
fn what_cannot_be_kept_whole_is_not_a_video() {
    let reel = Reel {
        chunks: 20,
        late: false,
        wide: false,
        held: None,
    };
    for (word, new) in [
        (b"avc1", b"av01"),
        (b"avcC", b"xxxx"),
        (b"mp4a", b"sowt"),
        (b"esds", b"xxxx"),
        (b"stsz", b"stz2"),
        (b"udta", b"mvex"),
        (b"tkhd", b"xxxx"),
        (b"mvhd", b"xxxx"),
    ] {
        let mut file = reel.file();
        let at = file.windows(4).position(|part| part == word).unwrap();
        file[at..at + 4].copy_from_slice(new);
        let movie = find(&file).unwrap();
        assert!(movie.from(0).is_ok(), "{word:?}");
        assert_eq!(movie.outgoing(), None, "{word:?}");
    }
}

/// Кадр 4K більший за весь початок, а читає його декодер цілим: перемотуємо лише далі за нього.
#[test]
fn the_beginning_ends_after_a_whole_sample() {
    let reel = Reel {
        chunks: 6000,
        late: false,
        wide: false,
        held: None,
    };
    let mut file = reel.file();
    let first = find(&file).unwrap().from(2_000_700).unwrap();
    let edge = first.ranges[0].start + PROBE;
    // Семпл — двадцять байтів, і останній закінчується не раніше за межу.
    assert!((edge..edge + 20).contains(&first.ranges[0].end));
    // Ті самі шматки, але кожен семпл — сто тисяч байтів.
    let video = file.windows(4).position(|word| word == b"stsz").unwrap();
    file[video + 8..video + 12].copy_from_slice(&100_000_u32.to_be_bytes());
    let movie = find(&file).unwrap();
    let far = movie.from(2_900_000).unwrap();
    let end = far.ranges[0].end;
    assert!(far.jump && (edge + 99_000..edge + 100_000).contains(&end));
    // Місце одразу за межею — уже не далеке.
    let near = movie.from(1_500_000).unwrap();
    assert!(near.ranges.len() == 1 && !near.jump);
}

/// Після останнього кадру в файлі буває ще щось: декодер дочитав би й це, і довелось би його качати.
#[test]
fn nothing_after_the_last_sample_is_asked_for() {
    let reel = Reel {
        chunks: 400,
        late: false,
        wide: false,
        held: None,
    };
    let mut file = reel.file();
    let end = file.len() as u64;
    file.resize(file.len() + (3 << 20), 0);
    let movie = find(&file).unwrap();
    for at in [0, 20_000, 199_000] {
        assert_eq!(movie.from(at).unwrap().ranges.last().unwrap().end, end);
    }
}

/// Доріжка, якої не граємо, лишилась би зі старими зміщеннями й повела б декодер туди, куди в каналі
/// не повернутись.
#[test]
fn other_tracks_are_hidden() {
    let reel = Reel {
        chunks: 20,
        late: true,
        wide: false,
        held: None,
    };
    let mut file = reel.file();
    let sound = file.windows(4).position(|word| word == b"soun").unwrap();
    file[sound..sound + 4].copy_from_slice(b"meta");
    let feed = find(&file).unwrap().from(0).unwrap();
    let fed = fed(&file, &feed);
    let index = one_index(&fed);
    let count = |word: &[u8]| index.windows(4).filter(|four| *four == word).count();
    assert_eq!((count(b"trak"), count(b"free")), (1, 1));
    // Довжина та сама, і відео — на місці.
    assert_eq!(mark(&fed, true, 7).as_deref(), Some("v0007"));
    assert!(
        !Movie::read(index.to_vec(), fed.len() as u64)
            .unwrap()
            .has_sound()
    );
}

#[test]
fn a_spoiled_file_is_refused_and_never_leads_outside() {
    let reel = Reel {
        chunks: 40,
        late: false,
        wide: false,
        held: None,
    };
    let file = reel.file();
    let index = 16..16 + narrow(&file, 16).unwrap() as usize;
    for len in 0..index.end {
        assert!(find(&file[..len]).is_err(), "{len}");
    }
    // Індекс цілий, а даних бракує: зміщення за кінцем файла — не діапазон, а відмова.
    assert!(find(&file[..index.end + 8]).unwrap().from(0).is_err());
    assert_eq!(
        find(b"GIF89a, not a movie at all, really").err(),
        Some(MovieError::Damaged)
    );
    // Байт за байтом: розібралось чи ні, але жоден діапазон не виходить за файл.
    for at in index {
        for new in [0, 1, 0x7f, 0xff] {
            let mut broken = file.clone();
            broken[at] = new;
            let Ok(movie) = find(&broken) else {
                continue;
            };
            let _ = (movie.length(), movie.has_sound());
            for place in [0, 1700, u32::MAX] {
                let Ok(feed) = movie.from(place) else {
                    continue;
                };
                for range in feed.ranges {
                    assert!(range.start < range.end && range.end <= file.len() as u64);
                }
            }
            let trimmed = movie.outgoing_part(&(1700..4000)).map(|(out, _)| out);
            for out in movie.outgoing().into_iter().chain(trimmed) {
                for range in out.feed.ranges {
                    assert!(range.start < range.end && range.end <= file.len() as u64);
                }
            }
        }
    }
}

/// Доріжка надісланого: коли показати кожен семпл, мілісекунд, і чи він ключовий.
fn shown(sent: &[u8], video: bool) -> Vec<(i64, bool)> {
    crate::trim::shown(one_index(sent), video).unwrap()
}

/// Обрізане — це лише показуване: ні решти даних, ні рядка про неї в таблицях.
#[test]
fn a_trimmed_video_has_nothing_of_the_rest() {
    let has = |bytes: &[u8], word: &str| {
        let mut words = bytes.windows(word.len());
        words.any(|part| part == word.as_bytes())
    };
    for (late, wide) in [(false, false), (true, false), (true, true)] {
        // Двадцять секунд, ключовий кадр — щосекунди, шматок — пів.
        let reel = Reel {
            chunks: 40,
            late,
            wide,
            held: None,
        };
        let file = reel.file();
        let movie = find(&file).unwrap();
        let (out, part) = movie.outgoing_part(&(5700..9200)).unwrap();
        // Кінець — рівно там, де просили, а початок — на ключовому.
        assert_eq!(part, 5000..9200);
        assert_eq!((out.sides, out.sound), ((360, 640), true));
        assert_eq!(out.length, 4242);
        let sent = fed(&file, &out.feed);
        assert_eq!(out.size(), Some(sent.len() as u64));
        for (word, is_there) in [
            ("v0009", false),
            ("v0010", true),
            ("v0018", true),
            ("v0019", false),
            ("s0008", false),
            ("s0010", true),
            ("s0019", false),
        ] {
            assert_eq!(has(&sent, word), is_there, "{word}");
        }
        assert!(!sent.windows(SECRET.len()).any(|part| part == SECRET));
        let frames = shown(&sent, true);
        let expected = (0..42).map(|n| (n * 100, n % 10 == 0));
        assert_eq!(frames, expected.collect::<Vec<_>>());
        // Звук — із тим самим запізненням щодо кадрів, що й був: перший цілий семпл — о 5050.
        let sound = shown(&sent, false);
        assert_eq!((sound.first(), sound.len()), (Some(&(50, true)), 42));
        // Обрізане — звичайне відео, і різати його можна далі.
        let again = find(&sent).unwrap();
        let (_, whole) = again.outgoing_part(&(0..u32::MAX)).unwrap();
        assert_eq!(whole, 0..4200);
        let (out, part) = again.outgoing_part(&(1000..1100)).unwrap();
        assert_eq!((part, out.sound), (1000..1100, true));
        assert_eq!(shown(&fed(&sent, &out.feed), true), [(0, true)]);
        // Далі кінця — останній ключовий, а навпаки чи нічого — відмова.
        let (_, end) = again.outgoing_part(&(90_000..95_000)).unwrap();
        assert_eq!(end, 4000..4200);
        assert_eq!(again.outgoing_part(&(5..5)), None);
    }
}

/// Останній кадр може стояти й довше, ніж просили лишити, а сказане за цей час — уже відрізане.
#[test]
fn a_long_last_frame_keeps_no_later_sound() {
    let reel = Reel {
        chunks: 40,
        late: false,
        wide: false,
        held: Some(14),
    };
    let file = reel.file();
    let movie = find(&file).unwrap();
    let (out, part) = movie.outgoing_part(&(1000..2500)).unwrap();
    assert_eq!((part, out.sound), (1000..2500, true));
    let sent = fed(&file, &out.feed);
    let words = |word: &str| sent.windows(word.len()).any(|part| part == word.as_bytes());
    // Кадр стоїть до 6400, а звук п'ятого шматка — з 2525.
    assert!(words("v0002") && words("s0004") && !words("s0005"));
    let sound = shown(&sent, false);
    assert!(sound.last().unwrap().0 < 1500, "{sound:?}");
}

/// Індекс відео з кадрами по 100 мс у порядку розкодування `order`. Щоб жоден зсув не був
/// від'ємним, показ починається на два кадри пізніше; `negative` — навпаки.
fn ordered(order: &[i32], keys: &[u32], negative: bool) -> Vec<u8> {
    let count = order.len() as u32;
    let late = if negative { 0 } else { 200 };
    let shifts = (0..)
        .zip(order)
        .map(|(row, place)| (place - row) * 100 + late);
    let shifts: Vec<u32> = shifts
        .flat_map(|shift| [1, shift.cast_unsigned()])
        .collect();
    let sizes: Vec<u32> = [count].into_iter().chain(vec![10; order.len()]).collect();
    let samples = [
        put(
            b"stsd",
            &[&[0, 0, 0, 0, 0, 0, 0, 1], film_entry().as_slice()].concat(),
        ),
        table(b"stsz", 0, &sizes),
        table(b"stts", 1, &[count, 100]),
        table(b"ctts", count, &shifts),
        table(b"stsc", 1, &[1, count, 1]),
        table(b"stco", 1, &[1000]),
        table(b"stss", keys.len() as u32, keys),
    ];
    let mut clock = vec![0; 24];
    clock[12..16].copy_from_slice(&1000_u32.to_be_bytes());
    let media = [
        put(b"mdhd", &clock),
        put(b"hdlr", b"\0\0\0\0\0\0\0\0vide\0\0\0\0\0\0\0\0\0\0\0\0\0"),
        put(b"minf", &put(b"stbl", &samples.concat())),
    ];
    let mut header = vec![0; 84];
    // Матриця без повороту, 256 на 256.
    header[40..44].copy_from_slice(&0x1_0000_u32.to_be_bytes());
    header[76..84].copy_from_slice(&[1, 0, 0, 0, 1, 0, 0, 0]);
    let track = [
        put(b"tkhd", &header),
        put(
            b"edts",
            &table(b"elst", 1, &[0, late.cast_unsigned(), 0x1_0000]),
        ),
        put(b"mdia", &media.concat()),
    ];
    let mut header = vec![0; 100];
    header[12..16].copy_from_slice(&1000_u32.to_be_bytes());
    put(
        b"moov",
        &[put(b"mvhd", &header), put(b"trak", &track.concat())].concat(),
    )
}

/// Кадри, які чекають на пізніший, ідуть разом із ним, а ті, що чекали на викинутий, — теж.
#[test]
fn frames_out_of_order_stay_whole() {
    // Порядок розкодування: ключовий, далі за показом — 3 1 2, 6 4 5, ключовий 9 із 7 8 перед ним.
    let order = [0_i32, 3, 1, 2, 6, 4, 5, 9, 7, 8, 12, 10, 11];
    for negative in [false, true] {
        let movie = Movie::read(ordered(&order, &[1, 8], negative), 1 << 20).unwrap();
        let cut = |part: Range<u32>| {
            let (out, part) = movie.outgoing_part(&part).unwrap();
            let shown = shown(&out.feed.head, true);
            (
                part,
                shown.iter().map(|(at, _)| at / 100).collect::<Vec<_>>(),
            )
        };
        // Шостий — уже за межею, тож четвертого й п'ятого без нього немає.
        assert_eq!(cut(0..550), (0..400, vec![0, 3, 1, 2]));
        assert_eq!(cut(0..700), (0..700, vec![0, 3, 1, 2, 6, 4, 5]));
        // Сьомий і восьмий показані раніше за ключовий: їм бракувало б шостого.
        assert_eq!(cut(900..5000), (900..1300, vec![0, 3, 1, 2]));
        assert_eq!(cut(800..5000).0, 0..1300);
    }
}

/// Час ключового кадру рідко припадає на цілу мілісекунду. Повернуті назад межі дають той самий
/// відрізок: інакше кожна правка кінця вертала б із початку вже відрізане.
#[test]
fn the_same_bounds_keep_the_same_frames() {
    let order = [0_i32, 3, 1, 2, 6, 4, 5, 9, 7, 8, 12, 10, 11];
    let mut index = ordered(&order, &[1, 8], false);
    let clock = index.windows(4).position(|part| part == b"mdhd").unwrap() + 16;
    // Сім кадрів за десять мілісекунд: ключовий — о 128,57.
    index[clock..clock + 4].copy_from_slice(&7000_u32.to_be_bytes());
    let movie = Movie::read(index, 1 << 20).unwrap();
    let (out, part) = movie.outgoing_part(&(130..u32::MAX)).unwrap();
    assert_eq!(part, 128..186);
    let (again, same) = movie.outgoing_part(&part).unwrap();
    assert!(again == out && same == part);
    let (_, shorter) = movie.outgoing_part(&(part.start..150)).unwrap();
    // Десятий і одинадцятий без дванадцятого, який уже за межею, не розібрати.
    assert_eq!(shorter, 128..143);
    assert_eq!(movie.outgoing_part(&shorter).unwrap().1, shorter);
    // Нічого показати до межі.
    assert_eq!(movie.outgoing_part(&(0..0)), None);
}

/// Шматок FLV: вид, вміст і довжина ще раз.
fn tag(kind: u8, content: &[u8]) -> Vec<u8> {
    let len = (content.len() as u32).to_be_bytes();
    let after = (content.len() as u32 + 11).to_be_bytes();
    let head = [&[kind], &len[1..], &[0; 7]].concat();
    [&*head, content, &after].concat()
}

/// Частина кадру з довжиною попереду.
fn unit(kind: u8, content: &[u8]) -> Vec<u8> {
    let len = (content.len() as u32 + 1).to_be_bytes();
    [&len[..], &[kind], content].concat()
}

/// Кружечок із `frames` кадрів: перед кожним — розповідь кодувальника про себе.
fn camera(frames: u8) -> Vec<u8> {
    let mut all = b"FLV\x01\x05\0\0\0\x09\0\0\0\0".to_vec();
    all.extend(tag(18, b"onMetaData"));
    all.extend(tag(9, &[&[0x17, 0, 0, 0, 0], H264].concat()));
    all.extend(tag(8, &[&[0xaf, 0], &AAC[2..]].concat()));
    for n in 0..frames {
        all.extend(tag(8, &[0xaf, 1, b'a', n]));
        let key = n % 10 == 0;
        let units = [unit(6, SECRET), unit(if key { 5 } else { 1 }, &[b'v', n])].concat();
        let head = [if key { 0x17 } else { 0x27 }, 1, 0, 0, 0];
        all.extend(tag(9, &[&head[..], &units].concat()));
    }
    all
}

#[test]
fn a_round_is_a_plain_movie() {
    let file = round(&camera(25), 384).unwrap();
    let movie = find(&file).unwrap();
    assert!(movie.has_video() && movie.has_sound() && movie.length() == 1000);
    // Індекс — перший, а далі лише кадри й звук, у тому ж порядку; кодувальника не видно.
    assert_eq!(&file[36..40], b"moov");
    let place = |what: &[u8]| file.windows(what.len()).position(|w| w == what);
    let (sound, frame) = (place(&[b'a', 24]).unwrap(), place(&[1, b'v', 24]).unwrap());
    assert!(sound < frame && frame + 3 == file.len());
    assert!(place(SECRET).is_none());
    // Зібране заново для надсилання — те саме: іншим застосункам воно зрозуміле.
    let sent = movie.outgoing().unwrap();
    assert_eq!(
        (sent.sides, sent.length, sent.sound),
        ((384, 384), 1000, true)
    );
    // Перемотка бере кадр, від якого можна грати.
    let late = movie.from(900).unwrap();
    let from = late.ranges.first().unwrap().start as usize;
    assert!(from <= place(&[5, b'v', 20]).unwrap());
}

#[test]
fn a_broken_round_is_not_a_movie() {
    let whole = camera(3);
    assert!(round(&whole, 384).is_some());
    for len in 0..whole.len() {
        // Обірване посеред шматка — не файл, а не коротший файл.
        if let Some(cut) = round(&whole[..len], 384) {
            assert!(find(&cut).is_ok(), "{len}");
        }
    }
    assert!(round(&camera(0), 384).is_none());
    // Почалось не з ключового: перших кадрів ніхто не покаже.
    let late = [
        &whole[..13],
        &tag(9, &[&[0x27, 1, 0, 0, 0], &*unit(1, b"v")].concat()),
    ]
    .concat();
    assert!(round(&late, 384).is_none());
}

/// Вид музики — за байтами, а мітка перед ними не потрібна нікому: ні нам, ні декодерові.
#[test]
fn a_song_is_known_by_its_bytes() {
    let sorted = |bytes: &[u8]| song(bytes.to_vec(), 0).map(|song| (song.sort, song.bytes));
    for (head, sort) in [
        (&b"fLaC\0\0"[..], Sort::Flac),
        (b"OggS\0\x02", Sort::Ogg),
        (b"RIFF\x24\0\0\0WAVEfmt ", Sort::Wav),
        (b"\xff\xfb\x90\x64", Sort::Mp3),
        (b"\xff\xf3\x90\x64", Sort::Mp3),
        (b"\xff\xf1\x4c\x80", Sort::Aac),
    ] {
        assert_eq!(sorted(head), Some((sort, head.to_vec())));
        // 300 байтів мітки, а за нею — ще порожнє місце.
        for (flags, foot) in [(0, 0), (0x10, 10)] {
            let tag = [&b"ID3\x04\0"[..], &[flags, 0, 0, 2, 44]].concat();
            let rest = [vec![b'x'; 300 + foot], vec![0; 7], head.to_vec()].concat();
            let sorted = sorted(&[tag, rest].concat());
            assert_eq!(sorted, Some((sort, head.to_vec())));
        }
    }
    for wrong in [
        &b""[..],
        b"\xff",
        b"MZ\x90\0",
        b"\xff\xff",
        b"ID3\x04\0\0\x7f\x7f\x7f\x7f\xff\xfb",
        b"ID3\x04\0\0\0\0\0\x01x\0\0",
        b"\0\0\0\x08ftyp",
    ] {
        assert!(sorted(wrong).is_none(), "{wrong:?}");
    }
}

/// Індекс `.m4a` буває наприкінці: декодерові він іде першим.
#[test]
fn a_song_in_mp4_is_fed_from_its_place() {
    let reel = Reel {
        chunks: 40,
        late: true,
        wide: false,
        held: None,
    };
    let file = reel.file();
    let movie = find(&file).unwrap();
    for at in [0, 1500] {
        let feed = movie.from(at).unwrap();
        let mut bytes = feed.head;
        for range in feed.ranges {
            bytes.extend(&file[range.start as usize..range.end as usize]);
        }
        let song = song(file.clone(), at).unwrap();
        assert_eq!((song.sort, song.jump), (Sort::Mp4, feed.jump));
        assert!(song.bytes == bytes);
    }
}
