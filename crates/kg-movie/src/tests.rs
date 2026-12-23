use super::*;

/// Відео, яке знімає сам тест: по кадру за 100 мс, ключовий — кожен десятий, по п'ять кадрів і по
/// п'ять семплів звуку в шматку, шматки впереміш. Кожен шматок — сто байтів своєї мітки.
struct Reel {
    chunks: u32,
    /// Індекс — після даних.
    late: bool,
    wide: bool,
}

const CHUNK: usize = 100;

fn put(kind: &[u8; 4], content: &[u8]) -> Vec<u8> {
    let len = u32::try_from(content.len() + 8).unwrap();
    [&len.to_be_bytes(), kind.as_slice(), content].concat()
}

/// Повна коробка: версія з прапорцями й таблиця з чисел.
fn table(kind: &[u8; 4], count: u32, rows: &[u32]) -> Vec<u8> {
    let rows = rows.iter().flat_map(|row| row.to_be_bytes());
    let head = [0_u32, count].into_iter().flat_map(u32::to_be_bytes);
    put(kind, &head.chain(rows).collect::<Vec<u8>>())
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
        let mut samples = vec![
            table(b"stts", 1, &[count, long]),
            table(b"stsc", 1, &[1, 5, 1]),
            table(b"stsz", CHUNK as u32 / 5, &[count]),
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
                &[&[0; 12], 1000_u32.to_be_bytes().as_slice(), &[0; 8]].concat(),
            ),
            put(b"hdlr", &[&[0; 8], handler, &[0; 13]].concat()),
            put(b"minf", &samples),
        ];
        put(b"trak", &put(b"mdia", &media.concat()))
    }

    fn index(&self, data: u64) -> Vec<u8> {
        let other = put(b"udta", b"title");
        let tracks = [self.track(true, data), self.track(false, data), other];
        put(b"moov", &tracks.concat())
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
    let len = narrow(fed, 16).unwrap() as usize;
    &fed[16..16 + len]
}

#[test]
fn every_place_plays_from_its_own_key_frame() {
    for (late, wide) in [(false, false), (true, false), (true, true)] {
        // Шматок — півсекунди, ключовий кадр — щосекунди: 6000 шматків — це 50 хвилин.
        let reel = Reel {
            chunks: 6000,
            late,
            wide,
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
    };
    let file = reel.file();
    let feed = find(&file).unwrap().from(9000).unwrap();
    // Усе поруч: перемотка почала б із того, що декодер уже прочитав.
    assert!(feed.ranges.len() == 1 && !feed.jump);
    assert_eq!(mark(&fed(&file, &feed), true, 18).unwrap(), "v0018");
}

/// Кадр 4K більший за весь початок, а читає його декодер цілим: перемотуємо лише далі за нього.
#[test]
fn the_beginning_ends_after_a_whole_sample() {
    let reel = Reel {
        chunks: 6000,
        late: false,
        wide: false,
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

/// Доріжка, якої не граємо, лишилась би зі старими зміщеннями й повела б декодер туди, куди в каналі
/// не повернутись.
/// Після останнього кадру в файлі буває ще щось: декодер дочитав би й це, і довелось би його качати.
#[test]
fn nothing_after_the_last_sample_is_asked_for() {
    let reel = Reel {
        chunks: 400,
        late: false,
        wide: false,
    };
    let mut file = reel.file();
    let end = file.len() as u64;
    file.resize(file.len() + (3 << 20), 0);
    let movie = find(&file).unwrap();
    for at in [0, 20_000, 199_000] {
        assert_eq!(movie.from(at).unwrap().ranges.last().unwrap().end, end);
    }
}

#[test]
fn other_tracks_are_hidden() {
    let reel = Reel {
        chunks: 20,
        late: true,
        wide: false,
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
        }
    }
}
