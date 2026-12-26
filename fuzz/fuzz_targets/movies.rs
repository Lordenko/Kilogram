//! Розкладка MP4: жодної паніки, а діапазони — лише в межах файла й не порожні. Перший байт: парний —
//! усе, що після нього, як файл; непарний — справжнє відео з латками. Третє з них — FLV кружечка, яким
//! його дає кодувальник.
#![no_main]

use kg_movie::{Finder, Movie, Next, Outgoing};
use libfuzzer_sys::fuzz_target;

const SEEDS: [&[u8]; 3] = [
    include_bytes!("../seeds/movies/late.mp4"),
    include_bytes!("../seeds/movies/early.mp4"),
    include_bytes!("../seeds/movies/round.flv"),
];

fn read(file: &[u8]) -> Option<Movie> {
    let size = file.len() as u64;
    let mut finder = Finder::new(size);
    let mut range = finder.first().ok()?;
    loop {
        assert!(range.start < range.end && range.end <= size);
        let bytes = file[range.start as usize..range.end as usize].to_vec();
        match finder.take(bytes).ok()? {
            Next::Read(next) => range = next,
            Next::Found(index) => return Movie::read(index, size).ok(),
        }
    }
}

fn check(file: &[u8]) {
    let song = kg_movie::song(file.to_vec(), 700);
    assert!(song.is_none_or(|song| !song.bytes.is_empty()));
    if file.starts_with(b"FLV") {
        if let Some(round) = kg_movie::round(file, 384) {
            // Зібране — справжнє відео, яке ми самі й покажемо.
            let movie = read(&round).expect("a round is broken");
            assert!(movie.has_video());
        }
        return;
    }
    let Some(movie) = read(file) else {
        return;
    };
    assert!(movie.has_video() || movie.has_sound());
    let length = movie.length();
    for at in [0, length / 2, length, u32::MAX] {
        let Ok(feed) = movie.from(at) else {
            continue;
        };
        for range in &feed.ranges {
            assert!(range.start < range.end && range.end <= file.len() as u64);
        }
        // Діапазони не перекриваються: інакше декодеру пішло б більше, ніж є у файлі.
        assert!(feed.ranges.is_sorted_by(|one, next| one.end <= next.start));
    }
    let Some(out) = movie.outgoing() else {
        return;
    };
    rebuilt(file, &out);
    for part in [0..length / 2, length / 3..length, length / 2..u32::MAX] {
        if let Some((cut, shown)) = movie.outgoing_part(&part) {
            assert!(shown.start <= shown.end);
            assert!(cut.size() <= out.size().map(|size| size + 4096));
            rebuilt(file, &cut);
        }
    }
}

fn rebuilt(file: &[u8], out: &Outgoing) {
    assert!(out.feed.ranges.is_sorted_by(|one, next| one.end < next.start));
    let mut sent = out.feed.head.clone();
    for range in &out.feed.ranges {
        assert!(range.start < range.end && range.end <= file.len() as u64);
        sent.extend(&file[range.start as usize..range.end as usize]);
    }
    assert_eq!(out.size(), Some(sent.len() as u64));
    // Надіслане розбирається так само, і тривалість у ньому та сама.
    let again = read(&sent).expect("the sent movie is broken");
    assert_eq!(again.length(), out.length);
}

fuzz_target!(|bytes: &[u8]| {
    let Some((what, bytes)) = bytes.split_first() else {
        return;
    };
    if what % 2 == 0 {
        return check(bytes);
    }
    // Латка — місце й чотири нові байти: числа в індексі — саме такі, а довжина файла та сама.
    let mut file = SEEDS[usize::from(what / 2) % SEEDS.len()].to_vec();
    for patch in bytes.chunks_exact(6) {
        let at = usize::from(u16::from_be_bytes([patch[0], patch[1]])) % (file.len() - 4);
        file[at..at + 4].copy_from_slice(&patch[2..]);
    }
    check(&file);
});
