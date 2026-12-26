//! Дороги файлів: події й дії, без жодного вводу-виводу. Сховище, сервер і диск людини тут —
//! кілька масивів, і кожна відповідь приходить одразу.

mod faces;
mod walls;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use kg_ipc::LoadLimit;
use kg_store::chats::Load;

use super::*;
use crate::net::Remote;

const CHAT: i64 = 77;
const SEEN: Need = Need::Seen;

fn bytes(len: usize) -> Vec<u8> {
    let mut bytes: Vec<u8> = (0..len).map(|i| (i / 7 % 251) as u8).collect();
    bytes[..3].copy_from_slice(&JPEG);
    bytes
}

#[derive(Default)]
struct Bench {
    files: Files,
    /// Повідомлення, які знає сховище: ім'я, чи картинка, чи одноразове, чи захищене, і де файл.
    shelf: BTreeMap<i64, (bool, bool, bool, Option<i64>)>,
    /// Те з них, що грають, а не показують.
    kinds: BTreeMap<i64, MediaKind>,
    /// Готове й недописане.
    media: BTreeMap<i64, Vec<u8>>,
    drafts: BTreeMap<u32, Vec<u8>>,
    /// Те, що лежить у самій базі.
    small: BTreeMap<i64, Vec<u8>>,
    /// В усіх повідомленнях — той самий файл.
    same: Option<i64>,
    /// Місця немає.
    full: bool,
    /// Що віддає сервер і що йому вивантажили.
    server: Vec<u8>,
    uploaded: Vec<u8>,
    /// Сервер каже зачекати.
    flood: bool,
    /// Чат секретний: чим зашифровано те, що на сервері.
    key: Option<FileKey>,
    /// Скільки триває й скільки показувати, якщо про це знає сховище.
    length: u32,
    seconds: u32,
    /// Стільки перших шматків сервер не взяв.
    stumbles: usize,
    /// Замки, з якими файли лягали в сховище й читались.
    locks: Vec<Option<Lock>>,
    /// Зв'язку немає: на прохання ніхто не відповідає, доки не скаже перевірка.
    offline: bool,
    asked: VecDeque<Piece>,
    /// Сховище зайняте: його доручення чекають тут.
    stuck: Option<Vec<(u32, Shelf)>>,
    /// Файл людини, який вибрали, і той, що пишемо.
    source: Vec<u8>,
    places: BTreeSet<u8>,
    target: Vec<u8>,
    /// UI не встигає читати.
    busy: bool,
    /// Автозавантаження вимкнено.
    manual: bool,
    /// А ввімкнене — за цими правилами.
    rules: LoadRules,
    crowd: Option<Crowd>,
    log: Vec<String>,
    picture: Vec<u8>,
    envelopes: Vec<Envelope>,
    letters: Vec<Letter>,
    once: Vec<Vec<u8>>,
    reels: Vec<Reel>,
    prints: Vec<Print>,
    parts: Vec<Result<Vec<u8>, FileTrouble>>,
    /// Робота, що чекає на обкладинку.
    cover: Option<u32>,
    /// Фото чатів у сховищі: номер фото й байти, якщо їх забрали.
    faces: BTreeMap<i64, (i64, Vec<u8>)>,
}

fn slice(bytes: &[u8], from: u64, len: usize) -> Vec<u8> {
    let from = from as usize;
    bytes[from..(from + len).min(bytes.len())].to_vec()
}

impl Bench {
    fn ask(&mut self, ask: FileAsk<'_>) -> Vec<String> {
        self.files.ask(ask, 0);
        self.run()
    }

    fn choose(&mut self, choice: Choice) -> Vec<String> {
        self.files.chosen(choice);
        self.run()
    }

    fn run(&mut self) -> Vec<String> {
        loop {
            let auto = (!self.manual).then_some(self.rules);
            self.files.turn(!self.busy, auto);
            let mut idle = true;
            while let Some(what) = self.files.next() {
                idle = false;
                self.perform(what);
            }
            if idle {
                return std::mem::take(&mut self.log);
            }
        }
    }

    /// Сервер відповідає на найдавніше прохання.
    fn answer(&mut self) -> Vec<String> {
        let piece = self.asked.pop_front().unwrap();
        self.offline = false;
        self.perform(Do::Net(piece));
        self.offline = true;
        self.run()
    }

    fn say(&mut self, what: impl Into<String>) {
        self.log.push(what.into());
    }

    fn perform(&mut self, what: Do) {
        match what {
            Do::Shelf(job, shelf) if self.stuck.is_some() => {
                self.stuck.as_mut().unwrap().push((job, shelf));
            }
            Do::Net(piece) if self.offline => {
                self.say("ask");
                self.asked.push_back(piece);
            }
            Do::Shelf(job, shelf) => {
                if let Some(answer) = self.shelve(job, shelf) {
                    self.files.shelved(job, answer);
                }
            }
            Do::Net(Piece::Get {
                job, spot, from, ..
            }) => {
                let passed = if self.flood {
                    Passed::Later(Duration::from_secs(9))
                } else {
                    self.say(format!("get {from}"));
                    let size = self.server.len() as u64;
                    let kind = self.kinds.get(&1).copied();
                    let fresh = match kind {
                        Some(kind) => Remote::film(1, size, kind),
                        None => Remote::sample(1, size),
                    };
                    Passed::Got {
                        bytes: slice(&self.server, from, PART),
                        fresh: spot.remote.is_none().then(|| Box::new(fresh)),
                        seconds: 30,
                    }
                };
                self.files.passed(job, passed);
            }
            Do::Net(Piece::Face { job, face }) => {
                self.say(format!("get face {}", face.peer));
                let passed = if self.flood {
                    Passed::Later(Duration::from_secs(9))
                } else {
                    Passed::Got {
                        bytes: self.server.clone(),
                        fresh: None,
                        seconds: 0,
                    }
                };
                self.files.passed(job, passed);
            }
            Do::Net(Piece::Wall { job, file }) => {
                self.say(format!("get wall {}", file.file));
                let passed = if self.flood {
                    Passed::Later(Duration::from_secs(9))
                } else {
                    Passed::Got {
                        bytes: self.server.clone(),
                        fresh: None,
                        seconds: 0,
                    }
                };
                self.files.passed(job, passed);
            }
            Do::Net(Piece::Put {
                job, part, bytes, ..
            }) => {
                assert_eq!(part as usize * PART, self.uploaded.len());
                if self.stumbles > 0 {
                    self.stumbles -= 1;
                    self.files.passed(job, Passed::Later(Duration::ZERO));
                    // Чекати насправді нема чого.
                    self.files.jobs.get_mut(&job).unwrap().again = Some(Instant::now());
                    return;
                }
                self.uploaded.extend(bytes);
                self.files.passed(job, Passed::Taken);
            }
            Do::Outside(job, errand) => {
                let outcome = match errand {
                    Errand::Open { path, .. } if path == Path::new("/gone") => {
                        Outcome::Failed(Trouble::Failed)
                    }
                    Errand::Open { place, .. } => {
                        self.places.insert(place);
                        Outcome::Opened {
                            name: "вибране".into(),
                            size: self.source.len() as u64,
                        }
                    }
                    Errand::Hold { place, bytes } => {
                        self.places.insert(place);
                        let size = bytes.len() as u64;
                        self.source = bytes;
                        Outcome::Opened {
                            name: "скопійоване".into(),
                            size,
                        }
                    }
                    Errand::Read { place, from, len } => {
                        assert!(self.places.contains(&place));
                        Outcome::Read(slice(&self.source, from, len))
                    }
                    Errand::Gather {
                        place,
                        mut bytes,
                        ranges,
                    } => {
                        assert!(self.places.contains(&place));
                        for range in ranges {
                            bytes.extend(&self.source[range.start as usize..range.end as usize]);
                        }
                        Outcome::Read(bytes)
                    }
                    Errand::Create(_) => Outcome::Created,
                    Errand::Write(bytes) => {
                        self.target.extend(bytes);
                        Outcome::Written
                    }
                    Errand::Finish => Outcome::Finished,
                    Errand::Close => {
                        self.places.clear();
                        return self.say("close");
                    }
                    Errand::Abandon => return self.say("abandon"),
                    Errand::Take { .. } => panic!("only a design is taken whole"),
                };
                self.files.outcome(job, outcome);
            }
            Do::Tell(news) => self.hear(news),
            Do::Hang(SceneNews::Photo { wall, data }) => {
                self.say(format!("wall {wall} {}", data.len()));
            }
            Do::Hang(_) => panic!("unexpected news"),
            Do::Work(Work::Uploaded { random, file }) => {
                self.say(format!("uploaded {random} {} {}", file.parts, file.big));
            }
            Do::Work(Work::NotUploaded(random)) => self.say(format!("not uploaded {random}")),
            Do::Work(_) => panic!("unexpected work"),
            Do::Play(reel) => {
                self.say(format!("play {} {:?} {:?}", reel.id, reel.kind, reel.sides));
                self.reels.push(*reel);
            }
            Do::Film(print) => {
                let tape = match print.tape {
                    Tape::Store(_) => "store",
                    Tape::Net(..) => "net",
                    Tape::Memory(_) => "memory",
                    Tape::Outside(_) => "outside",
                };
                self.say(format!("film {} {:?} {tape}", print.id, print.kind));
                self.prints.push(*print);
            }
            Do::NotFilmed { id, why, .. } => self.say(format!("not filmed {id} {why:?}")),
            Do::Part {
                film, from, part, ..
            } => {
                self.say(format!("part {film} {from}"));
                self.parts.push(part);
            }
            Do::NotPlayed { id, why, .. } => self.say(format!("not played {id} {why:?}")),
            Do::Cover { job, place, .. } => {
                self.say(format!("cover {place}"));
                self.cover = Some(job);
            }
            Do::NoCover => self.say("no cover"),
            Do::Trimmed { place, part } => {
                let part = part.map(|part| (part.from, part.to, part.size, part.whole));
                self.say(format!("trimmed {place} {part:?}"));
            }
            Do::VoiceSent(why) => self.say(format!("voice {why:?}")),
            Do::Dialog(wish) => self.say(format!("dialog {wish:?}")),
            Do::CloseDialog => self.say("no dialog"),
        }
    }

    fn shelve(&mut self, job: u32, shelf: Shelf) -> Option<Shelved> {
        Some(match shelf {
            Shelf::Find { id, .. } => match self.shelf.get(&id) {
                Some(&(picture, openable, protected, stored)) => {
                    let file = self.same.unwrap_or(id);
                    let size = stored.map_or(&self.server, |media| &self.media[&media]);
                    let size = if openable { 0 } else { size.len() as u64 };
                    let keys = self.key.clone();
                    let secret = keys.is_some();
                    let keys = keys.map(|file| Box::new(Keys { file, lock: LOCK }));
                    let lock = keys.as_ref().map(|keys| keys.lock);
                    let size = if stored.is_none() && keys.is_some() {
                        SECRET as u64
                    } else {
                        size
                    };
                    Shelved::Found(Box::new(Found {
                        name: format!("файл {id}"),
                        size,
                        kind: self.kinds.get(&id).copied().unwrap_or(if picture {
                            MediaKind::Picture
                        } else {
                            MediaKind::File
                        }),
                        sides: (4, 3),
                        length: self.length,
                        seconds: self.seconds,
                        openable,
                        protected,
                        stored: stored.map(|media| Stash {
                            media: MediaId::from_raw(media),
                            lock,
                        }),
                        bytes: self.small.get(&file).cloned().unwrap_or_default(),
                        keys,
                        crowd: self.crowd,
                        spot: Some(Spot {
                            id: 1,
                            channel: None,
                            // Де одноразове хмарного чату, скаже сервер.
                            remote: (!openable || secret).then(|| Remote::sample(file, size)),
                        }),
                    }))
                }
                None => Shelved::Failed(FileTrouble::Gone),
            },
            Shelf::Create { .. } if self.full => Shelved::Failed(FileTrouble::NoSpace),
            Shelf::Create { lock, .. } => {
                self.locks.push(lock);
                self.drafts.insert(job, Vec::new());
                Shelved::Ready
            }
            Shelf::Put(bytes) => {
                self.drafts.get_mut(&job).unwrap().extend(bytes);
                Shelved::Ready
            }
            Shelf::Keep { file, size } => {
                let draft = self.drafts.remove(&job).unwrap();
                assert_eq!(draft.len() as u64, size);
                self.media.insert(file, draft);
                self.shelf.get_mut(&file).unwrap().3 = Some(file);
                Shelved::Kept(Box::new(Stash {
                    media: MediaId::from_raw(file),
                    lock: self.locks.last().copied().flatten(),
                }))
            }
            Shelf::KeepSmall { .. } if self.full => Shelved::Failed(FileTrouble::Failed),
            Shelf::KeepSmall { file, bytes } => {
                assert!(bytes.len() <= SMALL_MAX && self.key.is_none());
                self.small.insert(file, bytes);
                Shelved::Saved
            }
            Shelf::Face { chat } => Shelved::Face(self.faces.get(&chat).map(|(photo, data)| {
                Box::new(Face {
                    peer: chat,
                    photo: *photo,
                    dc: 2,
                    hash: 3,
                    data: data.clone(),
                })
            })),
            Shelf::Wall(wall) => Shelved::Wall((wall > 0).then(|| {
                Box::new(WallFile {
                    file: wall * 10,
                    hash: 1,
                    reference: vec![1],
                    dc: 2,
                    thumb: String::new(),
                })
            })),
            Shelf::KeepFace { .. } if self.full => Shelved::Failed(FileTrouble::NoSpace),
            Shelf::KeepFace { peer, photo, bytes } => {
                self.say(format!("keep face {peer}"));
                self.faces.insert(peer, (photo, bytes));
                Shelved::Saved
            }
            Shelf::Send(envelope, letters) => {
                self.envelopes.push(*envelope);
                for (place, (number, letter)) in (0..).zip(letters) {
                    let draft = self.drafts.remove(&number).unwrap();
                    assert_eq!(draft.len() as u64, letter.size);
                    self.media.insert(900 + place, draft);
                    self.letters.push(letter);
                }
                Shelved::Sent
            }
            Shelf::SendOnce(_, letter, bytes) => {
                assert!(letter.content == Content::OneTime);
                if self.full {
                    return Some(Shelved::Failed(FileTrouble::Busy));
                }
                self.once.push(bytes);
                self.letters.push(letter);
                Shelved::Sent
            }
            Shelf::Opened { id, .. } => {
                self.say(format!("opened {id}"));
                Shelved::Ready
            }
            Shelf::Loaded { id, upload, .. } => {
                let parts = upload.map(|upload| (upload.parts, upload.big));
                self.say(format!("loaded {id} {parts:?}"));
                Shelved::Sent
            }
            Shelf::Read { stash, from, len } => {
                self.locks.push(stash.lock);
                match self.media.get(&stash.media.get()) {
                    Some(media) => Shelved::Read(slice(media, from, len)),
                    None => Shelved::Failed(FileTrouble::Gone),
                }
            }
            Shelf::Drop => {
                self.drafts.remove(&job);
                self.say("drop");
                return None;
            }
        })
    }

    fn hear(&mut self, news: FileNews) {
        match news {
            FileNews::Picture {
                of,
                offset,
                total,
                data,
                ..
            } => {
                if offset == 0 {
                    self.picture.clear();
                }
                assert_eq!(offset as usize, self.picture.len());
                self.picture.extend(data);
                if self.picture.len() == total as usize {
                    self.say(format!("picture {of:?}"));
                }
            }
            FileNews::NoPicture { of, why, .. } => self.say(format!("no picture {of:?} {why:?}")),
            FileNews::Once { seconds, .. } => self.say(format!("once {seconds}")),
            // Скільки їх, залежить від годинника.
            FileNews::Moving { .. } => {}
            FileNews::Moved { id, trouble, .. } => self.say(format!("moved {id} {trouble:?}")),
            FileNews::Picked {
                place,
                count,
                name,
                picture,
                raw,
                ..
            } => {
                let raw = if raw { " raw" } else { "" };
                self.say(format!("picked {place}/{count} {name} {picture}{raw}"));
            }
            FileNews::NotPicked(why) => self.say(format!("not picked {why:?}")),
            FileNews::Cache { .. } => panic!("not from here"),
            FileNews::Face { chat, photo, data } => {
                self.say(format!("face {chat} {photo}"));
                self.picture = data;
            }
            FileNews::NoFace { chat, why } => self.say(format!("no face {chat} {why:?}")),
        }
    }
}

const LOCK: Lock = [7; 32];
/// Довжина файла секретного чату: останній шматок — не цілий блок.
const SECRET: usize = 2 * PART + 10;

fn key() -> FileKey {
    FileKey {
        key: [1; 32],
        iv: [2; 32],
    }
}

fn unloaded(random: i64, id: i32) -> Unloaded {
    Unloaded {
        chat: CHAT,
        id,
        random,
        size: SECRET as u64,
        stash: Stash {
            media: MediaId::from_raw(40),
            lock: Some(LOCK),
        },
        key: Box::new(key()),
    }
}

fn show(id: i64) -> FileAsk<'static> {
    want(id, SEEN)
}

fn want(id: i64, need: Need) -> FileAsk<'static> {
    FileAsk::Show {
        chat: CHAT,
        id,
        full: false,
        need,
    }
}

fn out(random: i64, num: i64, media: Option<i64>, size: usize) -> Outgoing {
    Outgoing {
        edit: 0,
        excerpt: String::new(),
        quote: None,
        num,
        random,
        chat: CHAT,
        topic: 0,
        text: String::new(),
        marks: Vec::new(),
        reply: 0,
        forward: None,
        load: Some(Load {
            content: Content::File.code(),
            name: "вибране".into(),
            media: media.map(MediaId::from_raw),
            size: size as u64,
            sides: (0, 0),
            seconds: 0,
            length: 0,
            wave: Vec::new(),
            cover: Vec::new(),
            doc: None,
            spoiler: false,
        }),
        album: None,
        quiet: false,
        later: 0,
    }
}

const PICK: FileAsk<'static> = FileAsk::Pick { many: false };
const TAKE: FileAsk<'static> = FileAsk::Photo {
    place: 0,
    width: 4,
    height: 3,
};
const PICK_MANY: FileAsk<'static> = FileAsk::Pick { many: true };

fn picked(count: usize) -> Choice {
    Choice::Chosen(vec!["/x".into(); count])
}

fn send(once: Option<OnceFor>) -> FileAsk<'static> {
    FileAsk::SendPicked {
        chat: CHAT,
        reply: 4_i64.into(),
        once,
        quiet: false,
        later: 0,
        marks: &[],
        text: "підпис",
    }
}

#[test]
fn a_picture_is_fetched_once_and_shown_from_the_store() {
    let mut bench = Bench {
        server: bytes(2 * PART + 10),
        ..Bench::default()
    };
    bench.shelf.insert(5, (true, false, false, None));
    let log = bench.ask(show(5));
    let (second, third) = (PART, 2 * PART);
    assert_eq!(
        log,
        [
            "get 0",
            &format!("get {second}"),
            &format!("get {third}"),
            "picture Message"
        ]
    );
    assert!(bench.picture == bench.server && bench.drafts.is_empty());
    bench.picture.clear();
    assert_eq!(bench.ask(show(5)), ["picture Message"]);
    assert!(bench.picture == bench.server);
    assert_eq!(bench.ask(show(6)), ["no picture Message Gone"]);
    // Без місця картинка однаково на екрані.
    bench.full = true;
    bench.shelf.insert(7, (true, false, false, None));
    assert_eq!(bench.ask(show(7)).last().unwrap(), "picture Message");
    assert!(!bench.media.contains_key(&7));
}

/// Декодер дістає файл цілим і лише той, який уміє; удруге — вже зі сховища.
#[test]
fn a_voice_is_brought_whole() {
    let mut bench = Bench {
        server: bytes(PART + 10),
        // UI не читає: голосовому це байдуже.
        busy: true,
        ..Bench::default()
    };
    for (id, kind) in [
        (5, MediaKind::Voice),
        (6, MediaKind::Clip),
        (7, MediaKind::Vector),
    ] {
        bench.shelf.insert(id, (false, false, false, None));
        bench.kinds.insert(id, kind);
    }
    bench.files.play(CHAT, 5, SEEN);
    let second = format!("get {PART}");
    let log = bench.run();
    assert_eq!(log, ["get 0", &second, "play 5 Voice (4, 3)"]);
    bench.files.play(CHAT, 5, SEEN);
    assert_eq!(bench.run(), ["play 5 Voice (4, 3)"]);
    assert!(bench.reels.iter().all(|reel| reel.bytes == bench.server));
    bench.files.play(CHAT, 6, SEEN);
    assert_eq!(bench.run().last().unwrap(), "play 6 Clip (4, 3)");
    // Картинкою голосове не показати, а анімований стікер малює сам UI.
    for id in [7, 9] {
        bench.files.play(CHAT, id, SEEN);
        assert_eq!(bench.run(), [format!("not played {id} Gone")]);
    }
    bench.busy = false;
    assert_eq!(bench.ask(show(5)), ["no picture Message Gone"]);
    assert_eq!(bench.ask(show(7)).last().unwrap(), "picture Message");
}

/// Мале відео лягає в сховище цілим, велике грає просто із сервера, а чого тут немає — того немає.
#[test]
fn a_film_is_read_by_parts() {
    let size = PART * 2 + 10;
    let mut bench = Bench {
        server: bytes(size),
        ..Bench::default()
    };
    for id in [5, 6] {
        bench.shelf.insert(id, (false, false, false, None));
    }
    bench.kinds.insert(5, MediaKind::Video);
    bench.files.film(CHAT, 5, SEEN);
    // Двоє просять одне — відповідь одна.
    bench.files.film(CHAT, 5, SEEN);
    let log = bench.run();
    assert_eq!(log.len(), 4, "{log:?}");
    assert_eq!(log.last().unwrap(), "film 5 Video store");
    bench.files.film(CHAT, 5, SEEN);
    assert_eq!(bench.run(), ["film 5 Video store"]);
    bench.files.film(CHAT, 6, SEEN);
    assert_eq!(bench.run(), ["not filmed 6 Gone"]);
    // Голосове відео не покажеш, а відео голосовим не послухаєш.
    bench.files.play(CHAT, 5, SEEN);
    assert_eq!(bench.run(), ["not played 5 Gone"]);

    let print = bench.prints.pop().unwrap();
    assert_eq!(print.size, size as u64);
    let last = PART as u64 * 2;
    bench.files.read(9, print.tape.clone(), last, 10);
    assert_eq!(bench.run(), [format!("part 9 {last}")]);
    let part = bench.parts.pop().unwrap().unwrap();
    assert!(part == bench.server[last as usize..]);
    // Коротше, ніж обіцяно, — не той файл.
    bench.files.read(9, print.tape.clone(), last, 11);
    bench.run();
    assert_eq!(bench.parts.pop().unwrap(), Err(FileTrouble::Changed));
    // Закрите відео відповіді вже не чекає.
    bench.stuck = Some(Vec::new());
    bench.files.read(9, print.tape, 0, PART);
    bench.run();
    bench.files.unread(9);
    for (job, shelf) in bench.stuck.take().unwrap() {
        let answer = bench.shelve(job, shelf).unwrap();
        bench.files.shelved(job, answer);
    }
    assert!(bench.run().is_empty());

    let mut bench = Bench {
        server: bytes(FILM_WHOLE as usize + 1),
        ..Bench::default()
    };
    bench.shelf.insert(5, (false, false, false, None));
    bench.kinds.insert(5, MediaKind::Video);
    bench.files.film(CHAT, 5, SEEN);
    assert_eq!(bench.run(), ["film 5 Video net"]);
    let tape = bench.prints.pop().unwrap().tape;
    bench.files.read(3, tape.clone(), PART as u64, PART);
    assert_eq!(
        bench.run(),
        [format!("get {PART}"), format!("part 3 {PART}")]
    );
    // Сервер просить зачекати: відповідь буде, але згодом.
    bench.flood = true;
    bench.files.read(3, tape, 0, PART);
    assert!(bench.run().is_empty());
    let wait = bench.files.deadline().unwrap() - Instant::now();
    assert!(wait > Duration::from_secs(8), "{wait:?}");
}

/// Відео, на яке місця в сховищі немає, грає із сервера; спинене — не лишає недописаного.
#[test]
fn a_film_does_not_need_room() {
    let mut bench = Bench {
        server: bytes(PART + 10),
        full: true,
        ..Bench::default()
    };
    bench.shelf.insert(5, (false, false, false, None));
    bench.kinds.insert(5, MediaKind::Round);
    bench.files.film(CHAT, 5, SEEN);
    assert_eq!(bench.run(), ["film 5 Round net"]);
    (bench.full, bench.offline) = (false, true);
    bench.files.film(CHAT, 5, SEEN);
    assert_eq!(bench.run(), ["ask"]);
    // Картинки його не чекають.
    bench.shelf.insert(8, (true, false, false, None));
    assert_eq!(bench.ask(show(8)), ["ask"]);
    bench.files.unfilm(CHAT, 5);
    assert_eq!(bench.run(), ["drop"]);
    // Картинка сховища ще не чіпала: спершу екран.
    assert!(bench.drafts.is_empty());
}

/// Одноразове, яке грає, чекає в пам'яті, доки його не закриють; у сховище воно не лягає.
#[test]
fn a_one_time_film_stays_in_memory() {
    let mut bench = Bench {
        server: bytes(PART + 10),
        ..Bench::default()
    };
    bench.shelf.insert(5, (false, true, false, None));
    bench.kinds.insert(1, MediaKind::Round);
    bench.files.film(CHAT, 5, SEEN);
    assert_eq!(bench.run(), ["not filmed 5 Gone"]);
    let open = FileAsk::OpenOnce { chat: CHAT, id: 5 };
    let log = bench.ask(open);
    assert_eq!(log.last().unwrap(), "once 30");
    assert!(log.contains(&"opened 5".to_owned()));
    for _ in 0..2 {
        bench.files.film(CHAT, 5, SEEN);
        assert_eq!(bench.run(), ["film 5 Round memory"]);
    }
    let tape = bench.prints.pop().unwrap().tape;
    bench.prints.clear();
    bench.files.read(1, tape, PART as u64, 10);
    assert_eq!(bench.run(), [format!("part 1 {PART}")]);
    assert_eq!(bench.parts.pop().unwrap().unwrap().len(), 10);
    bench.files.play(CHAT, 5, SEEN);
    assert_eq!(bench.run(), ["not played 5 Gone"]);
    bench.ask(FileAsk::CloseOnce);
    bench.files.film(CHAT, 5, SEEN);
    assert_eq!(bench.run(), ["not filmed 5 Gone"]);
    assert!(bench.media.is_empty() && bench.drafts.is_empty());

    // Попросили й закрили за один раз: до програвача воно вже не дійде.
    bench.ask(open);
    assert_eq!(bench.files.once(), Some((CHAT, 5)));
    bench.files.film(CHAT, 5, SEEN);
    bench.files.ask(FileAsk::CloseOnce, 0);
    assert_eq!(bench.files.once(), None);
    assert!(bench.run().is_empty() && bench.prints.is_empty());
    bench.kinds.insert(1, MediaKind::Voice);
    bench.ask(open);
    bench.files.play(CHAT, 5, SEEN);
    bench.files.ask(FileAsk::CloseOnce, 0);
    assert!(bench.run().is_empty() && bench.reels.is_empty());

    // Те, чого показати не вміємо, відкритим не вважається: людина ще побачить його в телефоні.
    bench.kinds.insert(1, MediaKind::File);
    let log = bench.ask(FileAsk::OpenOnce { chat: CHAT, id: 5 });
    assert_eq!(log.last().unwrap(), "no picture Once Unreadable");
    assert!(!log.contains(&"opened 5".to_owned()));
}

/// Сервер назвав голосове маленьким, а під тим самим номером у сховищі — великий файл людини.
#[test]
fn a_stored_file_cannot_pose_as_a_sticker() {
    let mut bench = Bench::default();
    let most = usize::try_from(played_max(MediaKind::Clip)).unwrap();
    for (id, len, answer) in [
        (5, most, "play 5 Clip (4, 3)"),
        (6, most + 1, "not played 6 TooLarge"),
    ] {
        bench.shelf.insert(id, (false, false, false, Some(id)));
        bench.kinds.insert(id, MediaKind::Clip);
        bench.media.insert(id, bytes(len));
        bench.files.play(CHAT, id, SEEN);
        assert_eq!(bench.run(), [answer]);
    }
}

/// Вимкнули, доки файл ішов: недописаного не лишається, а нове прохання починає спочатку.
#[test]
fn an_unwanted_voice_is_dropped() {
    let mut bench = Bench {
        server: bytes(PART + 10),
        offline: true,
        ..Bench::default()
    };
    bench.shelf.insert(5, (false, false, false, None));
    bench.kinds.insert(5, MediaKind::Voice);
    bench.files.play(CHAT, 5, SEEN);
    assert_eq!(bench.run(), ["ask"]);
    assert!(bench.drafts.is_empty());
    // Перший шматок уже в сховищі, другий ще в дорозі.
    assert_eq!(bench.answer(), ["get 0", "ask"]);
    assert_eq!(bench.drafts.len(), 1);
    bench.files.unplay(CHAT, 5);
    assert_eq!(bench.run(), ["drop"]);
    assert!(bench.drafts.is_empty() && bench.files.jobs.is_empty());
    bench.offline = false;
    bench.files.play(CHAT, 5, SEEN);
    assert_eq!(bench.run().last().unwrap(), "play 5 Voice (4, 3)");
}

/// Записане голосове й вибрані файли одне одному не заважають.
#[test]
fn a_recorded_voice_is_queued() {
    let recorded = |ms| Recorded {
        bytes: bytes(PART + 5),
        ms,
        wave: vec![9; 63],
        round: None,
    };
    let envelope = Envelope {
        chat: CHAT,
        topic: 0,
        reply: 4_i64.into(),
        edit: 0,
        text: String::new(),
        once: None,
        quiet: false,
        later: 0,
        marks: Vec::new(),
    };
    let mut bench = Bench {
        source: bytes(20),
        ..Bench::default()
    };
    let post = |bench: &mut Bench, ms| bench.files.send_voice(envelope.clone(), recorded(ms));
    assert!(post(&mut bench, 2600).is_ok());
    // Доки перше лягає в сховище, друге повертається тому, хто його записав.
    assert!(post(&mut bench, 10).is_err_and(|voice| voice == recorded(10)));
    // «Скасувати вибране» — не про голосове.
    assert_eq!(bench.ask(FileAsk::Unpick), ["voice None"]);
    assert_eq!(bench.envelopes.len(), 1);
    let letter = bench.letters.pop().unwrap();
    assert!(letter.content == Content::Voice && letter.name.is_empty());
    assert_eq!((letter.length, letter.wave.len()), (3, 63));
    assert!(bench.media[&900] == bytes(PART + 5));
    // Коротше за секунду — однаково секунда. А вибраного файла голосове не чіпає.
    bench.ask(PICK);
    bench.choose(picked(1));
    assert!(post(&mut bench, 700).is_ok());
    assert_eq!(bench.run(), ["voice None"]);
    assert_eq!(bench.letters.pop().unwrap().length, 1);
    assert_eq!(bench.ask(send(None)), ["moved 0 None", "close"]);
    assert!(bench.letters.pop().unwrap().content == Content::File);
    // Одноразове сховища не торкається.
    let envelope = Envelope {
        once: Some(OnceFor::View),
        ..envelope.clone()
    };
    bench.media.clear();
    assert!(bench.files.send_voice(envelope, recorded(2600)).is_ok());
    assert_eq!(bench.run(), ["voice None"]);
    assert!(bench.media.is_empty() && bench.once.pop() == Some(bytes(PART + 5)));
    let letter = bench.letters.pop().unwrap();
    assert_eq!((letter.length, letter.wave.len()), (3, 63));
    assert_eq!(letter.seconds, OnceFor::View.seconds());
    bench.full = true;
    assert!(post(&mut bench, 700).is_ok());
    assert_eq!(bench.run(), ["drop", "voice Some(NoSpace)"]);
}

/// Кружечок іде тією ж дорогою, що й голосове, лише зі сторонами й обкладинкою. За хвилею його
/// впізнають і одноразовим: про вид такого черга не знає.
#[test]
fn a_recorded_round_is_queued() {
    let recorded = Recorded {
        bytes: bytes(PART + 5),
        ms: 2600,
        wave: vec![9; 63],
        round: Some(bytes(40)),
    };
    let envelope = Envelope {
        chat: CHAT,
        topic: 0,
        reply: 4_i64.into(),
        edit: 0,
        text: String::new(),
        once: None,
        quiet: false,
        later: 0,
        marks: Vec::new(),
    };
    let mut bench = Bench::default();
    for once in [None, Some(OnceFor::View)] {
        let envelope = Envelope {
            once,
            ..envelope.clone()
        };
        assert!(bench.files.send_voice(envelope, recorded.clone()).is_ok());
        assert_eq!(bench.run(), ["voice None"]);
        let letter = bench.letters.pop().unwrap();
        let content = match once {
            None => Content::VideoNote,
            Some(_) => Content::OneTime,
        };
        assert!(letter.content == content && letter.cover == bytes(40));
        assert_eq!((letter.sides, letter.length), ((384, 384), 3));
        assert_eq!(letter.wave.len(), 63);
        assert_eq!(bench.once.pop().is_some(), once.is_some());
    }
}

/// Дорога у сховище одна, але вибране через це не губиться.
#[test]
fn picked_files_wait_for_a_voice() {
    for (unpicked, left) in [(false, false), (true, false), (false, true)] {
        let mut bench = Bench {
            source: bytes(20),
            ..Bench::default()
        };
        bench.ask(PICK);
        bench.choose(picked(1));
        bench.stuck = Some(Vec::new());
        let voice = Recorded {
            bytes: bytes(9),
            ms: 900,
            wave: Vec::new(),
            round: None,
        };
        let envelope = Envelope {
            chat: CHAT,
            topic: 0,
            reply: 0_i64.into(),
            edit: 0,
            text: String::new(),
            once: None,
            quiet: false,
            later: 0,
            marks: Vec::new(),
        };
        let post = |bench: &mut Bench| bench.files.send_voice(envelope.clone(), voice.clone());
        assert!(post(&mut bench).is_ok());
        for _ in 0..2 {
            assert!(bench.ask(send(None)).is_empty());
        }
        let mut expected = vec!["voice None", "moved 0 None", "close"];
        if unpicked {
            let log = bench.ask(FileAsk::Unpick);
            assert_eq!(log, ["moved 0 Some(Cancelled)", "close"]);
            expected.truncate(1);
        }
        if left {
            // На екрані вже інший акаунт, а «надіслати» людина натиснула раніше.
            bench.files.leave();
        }
        while let Some((job, shelf)) = bench.stuck.as_mut().unwrap().pop() {
            // Наступне голосове не обганяє вибраного.
            assert!(post(&mut bench).is_err());
            if let Some(answer) = bench.shelve(job, shelf) {
                bench.files.shelved(job, answer);
            }
            let log = bench.run();
            let rest = expected.split_off(log.len());
            assert_eq!(log, std::mem::replace(&mut expected, rest));
        }
        assert!(expected.is_empty(), "{expected:?}");
        assert_eq!(bench.letters.len(), if unpicked { 1 } else { 2 });
    }
}

#[test]
fn a_slow_window_gets_one_piece_at_a_time() {
    let mut bench = Bench {
        busy: true,
        ..Bench::default()
    };
    bench.shelf.insert(5, (true, false, false, Some(5)));
    bench.media.insert(5, bytes(3 * PART));
    for piece in 1..=3 {
        bench.ask(show(5));
        assert_eq!(bench.picture.len(), piece * PART);
        bench.files.turn(true, Some(LoadRules::default()));
    }
    // Зайвих прохань — не більше за чергу, а останнє — першим.
    bench.busy = false;
    bench.run();
    bench.busy = true;
    for id in 0..=LOOKS_MAX as i64 + 1 {
        bench.shelf.insert(id, (true, false, false, Some(5)));
        bench.files.ask(show(id), 0);
    }
    assert_eq!(bench.files.looks.len(), LOOKS_MAX);
    let refused = "no picture Message Busy".to_owned();
    assert_eq!(bench.run(), [refused.clone(), refused]);
    let newest = LOOKS_MAX as i64 + 1;
    assert!(bench.files.jobs.values().any(|job| job.id == newest));
}

/// Одноразове: на диск — нічого, а відправник дізнається раніше, ніж фото побачать.
#[test]
fn a_one_time_photo_stays_in_memory() {
    let mut bench = Bench {
        server: bytes(PART + 5),
        ..Bench::default()
    };
    bench.shelf.insert(5, (false, true, false, None));
    let open = FileAsk::OpenOnce { chat: CHAT, id: 5 };
    let log = bench.ask(open);
    let second = format!("get {PART}");
    assert_eq!(
        log,
        ["get 0", &second, "opened 5", "once 30", "picture Once"]
    );
    assert!(bench.picture == bench.server);
    assert!(bench.media.is_empty() && bench.files.jobs.is_empty());
    // Звичайний показ і збереження його не беруть.
    assert_eq!(bench.ask(show(5)), ["no picture Message Gone"]);
    let save = FileAsk::SaveFile { chat: CHAT, id: 5 };
    assert_eq!(bench.ask(save), ["moved 5 Some(Forbidden)"]);
    // Закрили, поки фото ще йде: показувати нічого.
    bench.flood = true;
    assert!(bench.ask(open).is_empty());
    bench.ask(FileAsk::CloseOnce);
    assert!(bench.files.jobs.is_empty());
    // Звичайне повідомлення одноразовим не відкрити.
    bench.shelf.insert(6, (true, false, false, None));
    let open = FileAsk::OpenOnce { chat: CHAT, id: 6 };
    assert_eq!(bench.ask(open), ["no picture Once Gone"]);
}

#[test]
fn a_file_is_saved_without_a_copy_in_the_store() {
    let mut bench = Bench {
        server: bytes(PART + 5),
        ..Bench::default()
    };
    bench.shelf.insert(5, (false, false, false, None));
    bench.shelf.insert(6, (false, false, true, None));
    let save = |id| FileAsk::SaveFile { chat: CHAT, id };
    assert_eq!(bench.ask(save(5)), ["dialog Save(\"файл 5\")"]);
    assert_eq!(bench.ask(save(5)), ["moved 5 Some(Busy)"]);
    let log = bench.choose(picked(1));
    let second = format!("get {PART}");
    assert_eq!(log, ["get 0", &second, "moved 5 None"]);
    assert!(bench.target == bench.server);
    assert!(bench.media.is_empty() && bench.drafts.is_empty());
    assert_eq!(bench.ask(save(6)), ["moved 6 Some(Forbidden)"]);
    bench.ask(save(5));
    assert_eq!(bench.choose(Choice::Cancelled), ["moved 5 Some(Cancelled)"]);
    // Сервер просить зачекати, а людина передумала.
    bench.flood = true;
    bench.ask(save(5));
    assert!(bench.choose(picked(1)).is_empty());
    let pause = bench.files.deadline().unwrap() - Instant::now();
    assert!(pause > Duration::from_secs(8) && pause <= Duration::from_secs(9));
    let stop = FileAsk::StopFile { chat: CHAT, id: 5 };
    assert_eq!(bench.ask(stop), ["abandon", "moved 5 Some(Cancelled)"]);
}

/// Поки людина вибирала, куди зберегти, копію забрали: файл дасть сервер.
#[test]
fn a_file_is_looked_for_again_after_the_dialog() {
    let mut bench = Bench {
        server: bytes(20),
        ..Bench::default()
    };
    bench.shelf.insert(5, (true, false, false, Some(5)));
    bench.media.insert(5, bytes(20));
    bench.ask(FileAsk::SaveFile { chat: CHAT, id: 5 });
    bench.media.clear();
    bench.shelf.insert(5, (true, false, false, None));
    let log = bench.choose(picked(1));
    assert_eq!(log, ["get 0", "moved 5 None"]);
    // А захищене за цей час — уже ні.
    bench.ask(FileAsk::SaveFile { chat: CHAT, id: 5 });
    bench.shelf.insert(5, (true, false, true, None));
    let log = bench.choose(picked(1));
    assert_eq!(log, ["moved 5 Some(Forbidden)"]);
}

/// Картинка, якої тут немає, чекає на зв'язок, а решта — ні.
#[test]
fn pictures_from_the_store_do_not_wait_for_the_network() {
    let mut bench = Bench {
        server: bytes(9),
        offline: true,
        ..Bench::default()
    };
    bench.media.insert(5, bytes(20));
    for id in [1, 2, 3, 4, 6] {
        bench.shelf.insert(id, (true, false, false, None));
    }
    bench.shelf.insert(5, (true, false, false, Some(5)));
    for id in 1..=AT_ONCE as i64 {
        assert_eq!(bench.ask(show(id)), ["ask"]);
    }
    assert!(bench.ask(show(6)).is_empty());
    assert_eq!(bench.ask(show(5)), ["picture Message"]);
    assert!(bench.ask(show(6)).is_empty() && bench.files.fetches.len() == 1);
    // Одна доїхала — її місце бере наступна.
    assert_eq!(bench.answer(), ["get 0", "picture Message", "ask"]);
}

/// Екран не чекає на сховище: повільне чи повне, воно картинки не затримує й не псує.
#[test]
fn a_picture_is_on_the_screen_before_it_is_on_the_disk() {
    let mut bench = Bench {
        server: bytes(SMALL_MAX + 1),
        ..Bench::default()
    };
    for id in 1..=3 {
        bench.shelf.insert(id, (true, false, false, None));
    }
    // Знайшли, а тоді сховище зайняте.
    bench.files.ask(show(1), 0);
    bench.files.turn(true, Some(LoadRules::default()));
    for _ in 0..2 {
        let what = bench.files.next().unwrap();
        bench.perform(what);
        bench.files.turn(true, Some(LoadRules::default()));
    }
    bench.stuck = Some(Vec::new());
    assert_eq!(bench.run(), ["get 0", "picture Message"]);
    // UI просить те саме ще раз, доки копія пишеться: відповідь буде.
    assert!(bench.ask(show(1)).is_empty());
    for (job, shelf) in bench.stuck.take().unwrap() {
        bench.perform(Do::Shelf(job, shelf));
    }
    assert_eq!(bench.run().last().unwrap(), "picture Message");
    assert!(bench.media[&1] == bench.server && bench.drafts.is_empty());
    // Місця забракло посеред файла: недописане зникає, а картинка на екрані.
    (bench.server, bench.offline) = (bytes(PART + 1), true);
    bench.ask(show(2));
    bench.answer();
    assert_eq!(bench.drafts.len(), 1);
    bench.stuck = Some(Vec::new());
    assert_eq!(bench.answer(), [&format!("get {PART}"), "picture Message"]);
    let (job, _) = bench.stuck.take().unwrap().pop().unwrap();
    bench
        .files
        .shelved(job, Shelved::Failed(FileTrouble::NoSpace));
    assert_eq!(bench.run(), ["drop"]);
    assert!(bench.files.jobs.is_empty() && bench.drafts.is_empty());
    // Дрібне йде одним записом, без контейнера.
    (bench.server, bench.offline) = (bytes(SMALL_MAX), false);
    assert_eq!(bench.ask(show(3)), ["get 0", "picture Message"]);
    assert!(bench.small[&3] == bench.server && !bench.media.contains_key(&3));
    bench.offline = true;
    assert_eq!(bench.ask(show(3)), ["picture Message"]);
}

/// Той самий стікер у кількох повідомленнях їде раз.
#[test]
fn equal_files_travel_once() {
    let mut bench = Bench {
        server: bytes(9),
        offline: true,
        ..Bench::default()
    };
    for id in 1..=3 {
        bench.shelf.insert(id, (true, false, false, None));
    }
    bench.same = Some(1);
    for id in 1..=3 {
        bench.ask(show(id));
    }
    assert_eq!((bench.asked.len(), bench.files.fetches.len()), (1, 2));
    let log = bench.answer();
    assert_eq!(log[0], "get 0");
    assert_eq!(log[1..], ["picture Message"; 3]);
    assert!(bench.asked.is_empty() && bench.files.jobs.is_empty());
}

/// Наперед — лише коли на екрані вже все, лише в межах своїх місць і лише для цього чату.
#[test]
fn what_is_ahead_waits_for_what_is_seen() {
    let mut bench = Bench {
        server: bytes(9),
        offline: true,
        ..Bench::default()
    };
    for id in 1..=9 {
        bench.shelf.insert(id, (true, false, false, None));
    }
    for id in 1..=4 {
        bench.ask(want(id, Need::Ahead));
    }
    assert_eq!((bench.asked.len(), bench.files.fetches.len()), (2, 2));
    // Видимі займають решту місць, а п'яте йде раніше за те, що лише буде.
    for id in 5..=7 {
        bench.ask(show(id));
    }
    assert_eq!((bench.asked.len(), bench.files.fetches.len()), (4, 3));
    let queued = |bench: &Bench| {
        let order = bench.files.fetches.iter().map(|look| (look.id, look.need));
        order.collect::<Vec<_>>()
    };
    assert_eq!(bench.answer(), ["get 0", "picture Message", "ask"]);
    let left = [(3, Need::Ahead), (4, Need::Ahead)];
    assert_eq!(queued(&bench), left);
    // Дійшло до екрана — те саме прохання вже не «наперед».
    bench.ask(show(4));
    assert_eq!(queued(&bench), [(3, Need::Ahead), (4, SEEN)]);
    // Чат закрили: чого не видно, того не беремо.
    bench.files.attend(Some(CHAT));
    assert!(bench.run().is_empty());
    bench.files.attend(None);
    assert_eq!(bench.run(), ["no picture Message Busy"]);
    assert_eq!(queued(&bench), [(4, SEEN)]);
}

/// Пауза, яку просить сервер, — про всі картинки, а не лише про ту, на яку він відповідав.
#[test]
fn a_pause_is_for_every_picture() {
    let mut bench = Bench {
        server: bytes(PART + 9),
        offline: true,
        ..Bench::default()
    };
    for id in 1..=4 {
        bench.shelf.insert(id, (true, false, false, None));
    }
    bench.ask(show(1));
    bench.ask(show(2));
    bench.ask(want(3, Need::Ahead));
    bench.flood = true;
    assert!(bench.answer().is_empty());
    bench.flood = false;
    // Друга дістала шматок, але по наступний не йде; нових не починаємо.
    assert_eq!(bench.answer(), ["get 0"]);
    assert!(bench.ask(show(4)).is_empty());
    let wait = bench.files.deadline().unwrap() - Instant::now();
    assert!(wait > Duration::from_secs(8), "{wait:?}");
    bench.flood = true;
    assert_eq!(bench.answer(), ["no picture Message Busy"]);
    assert!(bench.asked.is_empty());
    let past = Some(Instant::now());
    bench.files.calm = past;
    for job in bench.files.jobs.values_mut() {
        job.again = past;
    }
    assert_eq!(bench.run(), ["ask"; 3]);
}

/// F450: із вимкненим автозавантаженням сервера просять лише після натиску.
#[test]
fn nothing_is_fetched_without_a_tap() {
    let mut bench = Bench {
        server: bytes(9),
        manual: true,
        ..Bench::default()
    };
    for id in 1..=6 {
        bench.shelf.insert(id, (true, false, false, None));
    }
    bench.kinds.insert(2, MediaKind::Clip);
    bench.kinds.insert(3, MediaKind::Video);
    assert_eq!(bench.ask(show(1)), ["no picture Message Off"]);
    let ahead = want(1, Need::Ahead);
    assert_eq!(bench.ask(ahead), ["no picture Message Off"]);
    bench.files.play(CHAT, 2, SEEN);
    assert_eq!(bench.run(), ["not played 2 Off"]);
    bench.files.film(CHAT, 3, SEEN);
    assert_eq!(bench.run(), ["not filmed 3 Off"]);
    let tapped = want(1, Need::Tapped);
    assert_eq!(bench.ask(tapped), ["get 0", "picture Message"]);
    bench.files.play(CHAT, 2, Need::Tapped);
    assert_eq!(bench.run(), ["get 0", "play 2 Clip (4, 3)"]);
    // Те, що вже тут, показуємо й так.
    assert_eq!(bench.ask(show(1)), ["picture Message"]);

    // Вимкнули, коли картинки вже в дорозі: їх кидаємо, крім натиснутої.
    (bench.manual, bench.offline) = (false, true);
    for id in [4, 5] {
        assert_eq!(bench.ask(show(id)), ["ask"]);
    }
    assert_eq!(bench.ask(want(6, Need::Tapped)), ["ask"]);
    bench.manual = true;
    assert_eq!(bench.run(), ["no picture Message Off"; 2]);
    bench.manual = false;
    for _ in 0..2 {
        assert_eq!(bench.answer(), ["get 0"]);
    }
    assert_eq!(bench.answer(), ["get 0", "picture Message"]);
}

/// Вимкнули, коли частину картинки вже показано: решти не просимо. Анімації, яку через брак місця
/// грають просто із сервера, — так само (`AUDIT.md` S262).
#[test]
fn what_is_half_way_stops_without_a_tap() {
    let mut bench = Bench {
        server: bytes(PART + 9),
        busy: true,
        full: true,
        ..Bench::default()
    };
    bench.shelf.insert(1, (true, false, false, None));
    bench.shelf.insert(2, (false, false, false, None));
    bench.kinds.insert(2, MediaKind::Gif);
    assert_eq!(bench.ask(show(1)), ["get 0", "drop"]);
    (bench.manual, bench.busy) = (true, false);
    assert_eq!(bench.run(), ["no picture Message Off"]);

    bench.manual = false;
    for (need, part) in [
        (SEEN, Err(FileTrouble::Off)),
        (Need::Tapped, Ok(bytes(PART))),
    ] {
        bench.files.film(CHAT, 2, need);
        assert_eq!(bench.run(), ["film 2 Gif net"]);
        bench.manual = true;
        let tape = bench.prints.pop().unwrap().tape;
        bench.run();
        bench.files.read(7, tape, 0, PART);
        bench.run();
        assert!(bench.parts.pop() == Some(part));
        bench.manual = false;
        bench.run();
    }
}

/// Без натиску йде лише те, що дозволяє правило цього виду чатів; натиснуте й уже забране — завжди.
#[test]
fn a_rule_weighs_what_was_not_asked_for() {
    let rules = LoadRules {
        people: LoadLimit::Any,
        groups: LoadLimit::Mib1,
        channels: LoadLimit::Nothing,
    };
    let small = [Crowd::People, Crowd::Groups, Crowd::Channels];
    let big = (1 << 20) + 9;
    for (crowd, size, goes) in small
        .into_iter()
        .zip([true, true, false])
        .map(|(crowd, goes)| (Some(crowd), 9, goes))
        .chain([
            (Some(Crowd::People), big, true),
            (Some(Crowd::Groups), big, false),
            // Стікер із панелі нічийний: його тримає лише загальний вимикач.
            (None, big, true),
        ])
    {
        let mut bench = Bench {
            server: bytes(size),
            rules,
            crowd,
            ..Bench::default()
        };
        bench.shelf.insert(1, (true, false, false, None));
        let shown = |log: Vec<String>| log.last().unwrap() == "picture Message";
        assert_eq!(shown(bench.ask(show(1))), goes, "{size}");
        assert!(shown(bench.ask(want(1, Need::Tapped))), "{size}");
        // Тепер воно тут, і показати його можна й так.
        bench.offline = true;
        assert!(shown(bench.ask(show(1))), "{size}");
        // А загальний вимикач сильніший за будь-яке правило (F450).
        bench.shelf.insert(2, (true, false, false, None));
        (bench.manual, bench.offline) = (true, false);
        assert_eq!(bench.ask(show(2)), ["no picture Message Off"]);
    }
}

/// Правило змінили, коли файли вже в дорозі: те, чого воно більше не дозволяє, далі не йде.
#[test]
fn a_new_rule_stops_what_is_on_its_way() {
    let mut bench = Bench {
        server: bytes(PART + 9),
        offline: true,
        crowd: Some(Crowd::Groups),
        ..Bench::default()
    };
    for id in 1..=6 {
        bench.shelf.insert(id, (true, false, false, None));
    }
    for id in 1..=5 {
        bench.ask(show(id));
    }
    bench.ask(want(6, Need::Tapped));
    // Інших чатів зміна не чіпає.
    bench.rules.channels = LoadLimit::Nothing;
    assert!(bench.run().is_empty());
    bench.rules.groups = LoadLimit::Nothing;
    let mut log = bench.run();
    log.retain(|line| line != "ask");
    assert_eq!(log, ["no picture Message Off"; 5]);
    // Натиснуте доходить до кінця.
    log.clear();
    while !bench.asked.is_empty() {
        log.extend(bench.answer());
    }
    let shown = log.iter().filter(|line| *line == "picture Message");
    assert_eq!(shown.count(), 1, "{log:?}");
}

/// «Очистити», поки копія ще пишеться: показане лишається на екрані, а копії вже не буде.
#[test]
fn a_cleared_storage_gets_no_late_copy() {
    for size in [9, SMALL_MAX + 9] {
        let mut bench = Bench {
            server: bytes(size),
            stuck: Some(Vec::new()),
            ..Bench::default()
        };
        bench.shelf.insert(1, (true, false, false, None));
        bench.ask(show(1));
        // Знайшли, а далі сховище знову зайняте.
        let free = |bench: &mut Bench| {
            for (job, shelf) in bench.stuck.replace(Vec::new()).unwrap() {
                let answer = bench.shelve(job, shelf);
                if let Some(answer) = answer {
                    bench.files.shelved(job, answer);
                }
            }
            bench.run()
        };
        let mut frees = (0..4).flat_map(|_| free(&mut bench));
        assert!(frees.any(|line| line == "picture Message"));
        drop(frees);
        // Чистили інше: копія лишається.
        bench
            .files
            .forget_copies(&[CacheKind::Films, CacheKind::Faces]);
        assert!(bench.files.jobs.values().all(|job| !job.vain));
        bench.files.forget_copies(&[CacheKind::Photos]);
        for _ in 0..4 {
            free(&mut bench);
        }
        assert!(bench.media.is_empty() && bench.files.jobs.is_empty());
        // Дрібне вже було в дорозі до сховища: «очистити» дійде туди слідом.
        assert_eq!(bench.small.is_empty(), size > SMALL_MAX);
    }
}

/// На весь екран і в чаті — два різні показані файли, і прохання їх не плутають.
#[test]
fn the_whole_picture_is_another_picture() {
    let mut bench = Bench {
        server: bytes(9),
        ..Bench::default()
    };
    bench.shelf.insert(1, (true, false, false, None));
    bench.files.ask(show(1), 0);
    bench.files.ask(
        FileAsk::Show {
            chat: CHAT,
            id: 1,
            full: true,
            need: Need::Tapped,
        },
        0,
    );
    let log = bench.run();
    let pictures: BTreeSet<_> = log.iter().filter(|line| line.starts_with("p")).collect();
    assert_eq!(pictures.len(), 2, "{log:?}");
    let sides = |show| find(CHAT, 1, show);
    assert!(matches!(
        sides(Goal::Full.show()),
        Shelf::Find {
            show: Some(Show::Full),
            ..
        }
    ));
}

/// Зламаний UI відкриває й закриває без упину: черга сховища не росте.
#[test]
fn a_mad_window_does_not_flood_the_store() {
    let mut bench = Bench {
        stuck: Some(Vec::new()),
        ..Bench::default()
    };
    bench.shelf.insert(5, (false, true, false, None));
    let photo = bytes(9);
    for _ in 0..1000 {
        bench.ask(FileAsk::OpenOnce { chat: CHAT, id: 5 });
        bench.ask(FileAsk::CloseOnce);
        bench.ask(FileAsk::PhotoPart(&photo));
        bench.ask(TAKE);
        bench.ask(send(None));
        bench.ask(FileAsk::Unpick);
        bench.ask(FileAsk::SaveFile { chat: CHAT, id: 5 });
    }
    let stuck = bench.stuck.take().unwrap();
    assert!(stuck.len() <= 2 * OWED_MAX, "{}", stuck.len());
    // Сховище відповіло — усе знову працює.
    for (job, shelf) in stuck {
        bench.perform(Do::Shelf(job, shelf));
    }
    bench.run();
    bench.server = bytes(9);
    let log = bench.ask(FileAsk::OpenOnce { chat: CHAT, id: 5 });
    assert_eq!(log, ["get 0", "opened 5", "once 30", "picture Once"]);
}

#[test]
fn a_picked_file_is_shown_kept_and_uploaded() {
    let mut bench = Bench {
        source: bytes(PART + 9),
        ..Bench::default()
    };
    assert_eq!(bench.ask(PICK), ["dialog Open { many: false }"]);
    let log = bench.choose(picked(1));
    assert_eq!(log, ["picked 0/1 вибране true", "picture Picked"]);
    assert_eq!(bench.ask(send(None)), ["moved 0 None", "close"]);
    assert_eq!(bench.ask(send(None)), ["moved 0 Some(Gone)"]);
    let letter = bench.letters.pop().unwrap();
    assert!(letter.content == Content::File && letter.name == "вибране");
    let envelope = bench.envelopes.pop().unwrap();
    assert!(envelope.reply == 4_i64.into() && envelope.text == "підпис");
    assert!(bench.media[&900] == bench.source);
    bench.files.send(&out(1, 3, Some(900), PART + 9), None);
    assert_eq!(bench.run(), ["uploaded 1 2 false"]);
    assert!(bench.uploaded == bench.source);
    // Сервер його забув, а тоді повідомлення дійшло.
    bench.uploaded.clear();
    bench.files.again(1);
    assert_eq!(bench.run(), ["uploaded 1 2 false"]);
    bench.files.settled(1);
    bench.files.again(1);
    assert!(bench.run().is_empty() && bench.files.waiting.is_empty());
    // Не картинка: показувати нічого.
    bench.source[0] = 0;
    bench.ask(PICK);
    let log = bench.choose(picked(1));
    assert_eq!(log, ["picked 0/1 вибране false"]);
    assert_eq!(bench.ask(FileAsk::Unpick), ["close"]);
    // Передумали ще до вибору: діалог зникає, а новий — трохи згодом, скільки не проси.
    bench.ask(PICK);
    assert_eq!(bench.ask(FileAsk::Unpick), ["no dialog"]);
    for _ in 0..3 {
        assert!(bench.ask(PICK).is_empty());
        assert!(bench.ask(FileAsk::Unpick).is_empty());
    }
    assert!(bench.ask(PICK_MANY).is_empty());
    let wait = bench.files.deadline().unwrap() - Instant::now();
    assert!(wait <= DIALOG_REST);
    std::thread::sleep(wait);
    assert_eq!(bench.run(), ["dialog Open { many: true }"]);
    assert_eq!(bench.choose(Choice::Failed), ["not picked NoDialog"]);
}

fn give(bench: &mut Bench, place: u8, photo: &[u8]) {
    for part in photo.chunks(PART) {
        assert!(bench.ask(FileAsk::PhotoPart(part)).is_empty());
    }
    let (width, height) = (4, 3);
    let take = FileAsk::Photo {
        place,
        width,
        height,
    };
    assert!(bench.ask(take).is_empty());
}

fn pick(bench: &mut Bench, count: usize) -> Vec<String> {
    bench.ask(PICK_MANY);
    bench.choose(picked(count))
}

/// Скопійована картинка — такий самий вибраний файл, лише її немає на диску.
#[test]
fn a_copied_picture_is_picked_like_a_file() {
    let mut bench = Bench::default();
    assert!(bench.files.expect());
    // Поки вона в дорозі, діалогу поруч не буде, і другої теж.
    assert!(!bench.files.expect() && bench.ask(PICK) == ["not picked Busy"]);
    bench.files.given(Ok(Given::Picture(bytes(30))));
    assert_eq!(
        bench.run(),
        ["picked 0/1 скопійоване true", "picture Picked"]
    );
    assert!(bench.picture == bytes(30));
    // Вибраного перетягнуте не заміняє: людина його бачить.
    assert!(!bench.files.expect());
    let label = Label {
        spoiler: true,
        text: "свій".into(),
        marks: Vec::new(),
    };
    bench.files.label(0, label.clone());
    bench.files.label(9, Label::default());
    assert_eq!(bench.ask(send(None)), ["moved 0 None", "close"]);
    let letter = bench.letters.pop().unwrap();
    assert!(letter.name == "скопійоване" && letter.label == label);
    assert!(bench.media[&900] == bytes(30));
}

#[test]
fn dropped_files_come_only_when_expected() {
    let mut bench = Bench {
        source: bytes(20),
        ..Bench::default()
    };
    let two = || Ok(Given::Files(vec!["/a".into(), "/b".into()]));
    bench.files.given(two());
    assert!(bench.run().is_empty());
    assert!(bench.files.expect());
    bench.files.given(Err(FileTrouble::Unreadable));
    assert_eq!(bench.run(), ["not picked Unreadable"]);
    // Людина відмовилась, поки вони їхали.
    assert!(bench.files.expect());
    bench.ask(FileAsk::Unpick);
    bench.files.given(two());
    assert!(bench.run().is_empty());
    assert!(bench.files.expect());
    bench.files.given(two());
    let log = bench.run();
    assert!(log.contains(&"picked 1/2 вибране true".into()), "{log:?}");
}

#[test]
fn several_files_are_sent_together_or_not_at_all() {
    let mut bench = Bench {
        source: bytes(PART + 9),
        ..Bench::default()
    };
    let log = pick(&mut bench, 3);
    let one = |place| {
        [
            format!("picked {place}/3 вибране true"),
            "picture Picked".into(),
        ]
    };
    assert_eq!(log, [one(0), one(1), one(2)].concat());
    give(&mut bench, 0, &bytes(20));
    give(&mut bench, 2, &bytes(PART + 1));
    assert_eq!(bench.ask(send(None)), ["moved 0 None", "close"]);
    let contents: Vec<_> = bench.letters.iter().map(|letter| letter.content).collect();
    assert!(contents == [Content::Photo, Content::File, Content::Photo]);
    assert!(bench.media[&900] == bytes(20) && bench.media[&901] == bench.source);
    assert!(bench.drafts.is_empty() && bench.files.batch.is_none());
    // Місця забракло на другому: першого теж немає.
    bench.media.clear();
    pick(&mut bench, 2);
    bench.files.ask(send(None), 0);
    while bench.drafts.is_empty() || bench.files.batch.as_ref().unwrap().ready.is_empty() {
        bench.files.turn(true, Some(LoadRules::default()));
        let what = bench.files.next().unwrap();
        bench.perform(what);
    }
    bench.full = true;
    let log = bench.run();
    assert!(log.ends_with(&[
        "drop".into(),
        "close".into(),
        "moved 0 Some(NoSpace)".into()
    ]));
    assert!(bench.drafts.is_empty() && bench.media.is_empty());
    bench.full = false;
    // Один не відкрився — не беремо жодного.
    bench.ask(PICK_MANY);
    let log = bench.choose(Choice::Chosen(vec!["/x".into(), "/gone".into()]));
    assert_eq!(log.last().unwrap(), "not picked Failed");
    assert_eq!(bench.ask(send(None)), ["moved 0 Some(Gone)"]);
    // Забагато.
    bench.ask(PICK_MANY);
    assert_eq!(bench.choose(Choice::TooMany), ["not picked TooMany"]);
}

#[test]
fn a_photo_comes_in_parts_and_a_one_time_one_skips_the_store() {
    let mut bench = Bench {
        source: bytes(30),
        ..Bench::default()
    };
    let photo = bytes(PART + 9);
    pick(&mut bench, 1);
    give(&mut bench, 0, &photo);
    assert_eq!(bench.ask(send(None)), ["moved 0 None", "close"]);
    assert!(bench.media[&900] == photo);
    let letter = bench.letters.pop().unwrap();
    // Справжнє ім'я картинки в повідомлення не йде.
    assert!(letter.content == Content::Photo && letter.name.is_empty() && letter.seconds == 0);
    bench.media.clear();
    pick(&mut bench, 1);
    give(&mut bench, 0, &photo);
    let once = send(Some(OnceFor::Ten));
    assert_eq!(bench.ask(once), ["moved 0 None", "close"]);
    assert!(bench.media.is_empty() && bench.once == [photo.clone()]);
    let mut out = out(2, 1, None, photo.len());
    out.text = "підпис".into();
    out.load.as_mut().unwrap().wave = vec![9; 63];
    bench.files.send(&out, bench.once.pop());
    // У базі ні підпису, ні хвилі немає: після нового початку їх повертає пам'ять.
    out.text.clear();
    out.load.as_mut().unwrap().wave.clear();
    assert_eq!(bench.run(), ["uploaded 2 2 false"]);
    assert!(bench.uploaded == photo);
    // Синхронізація почалась спочатку: файл уже там, а нового одноразового взяти нема де.
    bench
        .files
        .follow(std::slice::from_mut(&mut out), Vec::new());
    assert_eq!(bench.run(), ["uploaded 2 2 false"]);
    assert_eq!(out.text, "підпис");
    assert_eq!(out.load.as_ref().unwrap().wave, [9; 63]);
    out.random = 3;
    bench.files.follow(&mut [out], Vec::new());
    assert_eq!(bench.run(), ["not uploaded 3"]);
    assert!(bench.files.waiting.is_empty());
    // Чат відмовив: людина мусить про це дізнатись, поки фото ще в неї.
    bench.full = true;
    pick(&mut bench, 1);
    give(&mut bench, 0, &photo);
    assert_eq!(bench.ask(once), ["close", "moved 0 Some(Busy)"]);
    bench.full = false;
    // Одноразовим буває лише одне фото, а не файл і не кілька.
    pick(&mut bench, 1);
    assert_eq!(bench.ask(once), ["close", "moved 0 Some(Forbidden)"]);
    pick(&mut bench, 2);
    give(&mut bench, 0, &photo);
    give(&mut bench, 1, &photo);
    assert_eq!(bench.ask(once), ["close", "moved 0 Some(Forbidden)"]);
}

/// Документ із панелі сервер уже має: вивантажувати нема чого, а «не вийшло» прибрало б його з
/// черги ще до відправки. Знайшла жива перевірка `stock`.
#[test]
fn a_sticker_from_the_panel_is_not_uploaded() {
    let mut bench = Bench::default();
    let mut sticker = out(4, 1, None, 100);
    if let Some(load) = &mut sticker.load {
        let place = Vec::new();
        load.doc = Some(kg_store::chats::File { id: 9, place });
    }
    bench.files.send(&sticker, None);
    assert!(bench.run().is_empty());
    bench.files.follow(&mut [sticker], Vec::new());
    assert!(bench.run().is_empty());
}

/// Файл вибрано, а чи відео він — ще робиться.
const COVERING: [&str; 2] = ["picked 0/1 вибране true", "cover 0"];

/// Файл, схожий на MP4.
fn film_file() -> Vec<u8> {
    let mut source = bytes(3 * PART);
    source[4..8].copy_from_slice(b"ftyp");
    source
}

/// З нього береться лише середина, а попереду — новий індекс.
fn shot() -> Shot {
    let end = 3 * PART as u64 - 5;
    Shot {
        cover: bytes(40),
        film: kg_movie::Outgoing {
            feed: kg_movie::Feed {
                head: vec![7; 100],
                ranges: vec![10..20, 700..end],
                jump: false,
            },
            sides: (640, 360),
            length: 61_400,
            sound: true,
        },
        part: None,
    }
}

/// Його відрізок.
fn cut_shot() -> Shot {
    let mut shot = shot();
    shot.cover = bytes(50);
    shot.film.feed.ranges.remove(0);
    shot.film.feed.ranges[0].end = 5000;
    shot.film.length = 20_000;
    shot.part = Some(9_000..29_000);
    shot
}

fn film_sent(source: &[u8]) -> Vec<u8> {
    let tail = &source[700..3 * PART - 5];
    [&[7; 100], &source[10..20], tail].concat()
}

impl Bench {
    /// Вибирає відео й дає йому обкладинку.
    fn pick_film(&mut self, shot: Option<Shot>) -> Vec<String> {
        assert_eq!(pick(self, 1), COVERING);
        // Доки не ясно, що це, надіслати його не можна.
        self.files.covered(self.cover.unwrap(), shot);
        self.run()
    }
}

#[test]
fn a_picked_video_is_built_anew_and_goes_after_its_cover() {
    let mut bench = Bench {
        source: film_file(),
        ..Bench::default()
    };
    let log = bench.pick_film(Some(shot()));
    assert_eq!(log, ["picked 0/1 вибране true", "picture Picked"]);
    assert!(bench.picture == bytes(40));
    give(&mut bench, 0, &bytes(20));
    assert_eq!(bench.ask(send(None)), ["moved 0 None", "close"]);
    let sent = film_sent(&bench.source);
    assert!(bench.media[&900] == sent);
    let letter = bench.letters.pop().unwrap();
    assert!(letter.content == Content::Video && letter.name.is_empty());
    assert_eq!((letter.sides, letter.length), ((640, 360), 61));
    assert!(letter.cover == bytes(20) && letter.size == sent.len() as u64);

    // На сервер — спершу обкладинка, і забуте ним вивантажується разом із нею.
    let mut out = out(2, 1, Some(900), sent.len());
    out.load.as_mut().unwrap().cover = letter.cover;
    bench.files.send(&out, None);
    let whole = [bytes(20), sent].concat();
    for _ in 0..2 {
        bench.uploaded.clear();
        bench.files.turn(true, Some(LoadRules::default()));
        while let Some(what) = bench.files.next() {
            if matches!(what, Do::Net(Piece::Put { part: 0, .. })) && bench.uploaded.len() == 20 {
                bench.uploaded.clear();
                assert!(bench.files.waiting[&2].thumb.is_some());
            }
            bench.perform(what);
            bench.files.turn(true, Some(LoadRules::default()));
        }
        assert_eq!(bench.log.pop().unwrap(), "uploaded 2 3 false");
        assert!(whole.ends_with(&bench.uploaded) && bench.uploaded.len() == whole.len() - 20);
        bench.files.again(2);
        assert!(bench.files.waiting[&2].thumb.is_none());
    }
}

#[test]
fn only_the_chosen_part_of_a_video_goes() {
    let mut bench = Bench {
        source: film_file(),
        ..Bench::default()
    };
    // Різати ще чи вже нема чого.
    bench.files.trim(0, 0, 5);
    assert_eq!(bench.run(), ["trimmed 0 None"]);
    bench.pick_film(Some(shot()));
    for (place, from, to) in [(1, 0, 5), (0, 5, 5)] {
        bench.files.trim(place, from, to);
        assert_eq!(bench.run(), [format!("trimmed {place} None")]);
    }
    let trim = |bench: &mut Bench, shot: Option<Shot>| {
        bench.files.trim(0, 10_000, 29_500);
        assert_eq!(bench.run(), ["cover 0"]);
        // Доки відрізок не готовий, ні надіслати, ні різати далі.
        bench.files.trim(0, 0, 9);
        assert_eq!(bench.run(), ["trimmed 0 None"]);
        let envelope = Envelope {
            chat: CHAT,
            topic: 0,
            reply: 0.into(),
            text: String::new(),
            once: None,
            quiet: false,
            edit: 0,
            later: 0,
            marks: Vec::new(),
        };
        assert_eq!(bench.files.send_picked(envelope), Err(FileTrouble::Busy));
        bench.files.covered(bench.cover.unwrap(), shot);
        bench.run()
    };
    let done = [
        "trimmed 0 Some((9000, 29000, 4400, false))",
        "picture Picked",
    ];
    assert_eq!(trim(&mut bench, Some(cut_shot())), done);
    assert!(bench.picture == bytes(50));
    // Без обкладинки воно пішло б файлом, тобто цілим.
    let log = bench.ask(send(None));
    assert_eq!(log, ["close", "moved 0 Some(Forbidden)"]);

    // Не вийшло — лишається те, що було, разом з обкладинкою.
    bench.pick_film(Some(shot()));
    assert_eq!(trim(&mut bench, Some(cut_shot())), done);
    give(&mut bench, 0, &bytes(20));
    assert_eq!(trim(&mut bench, None), ["trimmed 0 None"]);
    assert_eq!(bench.ask(send(None)), ["moved 0 None", "close"]);
    let letter = bench.letters.pop().unwrap();
    assert_eq!((letter.length, letter.size), (20, 4400));
    let sent = [&[7; 100], &bench.source[700..5000]].concat();
    assert!(bench.media[&900] == sent);

    // Знову ціле: можна й файлом.
    bench.pick_film(Some(shot()));
    trim(&mut bench, Some(cut_shot()));
    let log = trim(&mut bench, Some(shot()));
    let whole = log[0].starts_with("trimmed 0 Some((0, 61400, ") && log[0].ends_with(" true))");
    assert!(whole, "{log:?}");
    assert_eq!(bench.ask(send(None)), ["moved 0 None", "close"]);
    assert!(bench.media[&900] == bench.source);
}

/// Вибране видно й до надсилання: просто з файла людини.
#[test]
fn a_picked_video_plays_from_its_file() {
    let mut bench = Bench {
        source: film_file(),
        ..Bench::default()
    };
    bench.files.film(PICKED, 0, Need::Tapped);
    assert_eq!(bench.run(), ["not filmed 0 Gone"]);
    bench.pick_film(Some(shot()));
    bench.files.film(PICKED, 0, Need::Tapped);
    assert_eq!(bench.run(), ["film 0 Video outside"]);
    bench.files.read(5, Tape::Outside(0), 0, PART);
    assert_eq!(bench.run(), ["part 5 0"]);
    assert!(bench.parts.pop().unwrap().is_ok());
    // Вибраного більше немає, а програвач чекає: відповідь мусить бути.
    bench.files.read(5, Tape::Outside(0), 0, PART);
    let log = bench.ask(FileAsk::Unpick);
    assert_eq!(log, ["part 5 0", "close"]);
    assert_eq!(bench.parts.pop(), Some(Err(FileTrouble::Cancelled)));
}

#[test]
fn a_video_that_cannot_be_built_is_a_file() {
    let mut bench = Bench {
        source: film_file(),
        ..Bench::default()
    };
    assert_eq!(bench.pick_film(None), ["picked 0/1 вибране false raw"]);
    assert_eq!(bench.ask(send(None)), ["moved 0 None", "close"]);
    assert!(bench.letters.pop().unwrap().content == Content::File);
    assert!(bench.media[&900] == bench.source);
    // Обкладинка тут, але людина просила саме файл.
    bench.pick_film(Some(shot()));
    assert_eq!(bench.ask(send(None)), ["moved 0 None", "close"]);
    assert!(bench.letters.pop().unwrap().content == Content::File);
    // Обкладинка завелика: зламаний UI.
    bench.pick_film(Some(shot()));
    let large = [bytes(PART), bytes(9)].concat();
    give(&mut bench, 0, &large);
    let log = bench.ask(send(None));
    assert_eq!(log, ["close", "moved 0 Some(Unreadable)"]);
    // Обкладинка, про яку ще не питали: теж він.
    pick(&mut bench, 1);
    bench.files.ask(FileAsk::PhotoPart(&bytes(20)), 0);
    bench.files.ask(TAKE, 0);
    bench.files.covered(bench.cover.unwrap(), Some(shot()));
    bench.run();
    let log = bench.ask(send(None));
    assert_eq!(log, ["close", "moved 0 Some(Unreadable)"]);
    // Передумали, доки вона робиться: запізніла вже нічия, а надіслати нема чого.
    assert_eq!(pick(&mut bench, 1), COVERING);
    assert_eq!(
        bench.ask(send(None)),
        ["no cover", "close", "moved 0 Some(Busy)"]
    );
    assert_eq!(pick(&mut bench, 1), COVERING);
    let late = bench.cover.unwrap();
    assert_eq!(bench.ask(FileAsk::Unpick), ["no cover", "close"]);
    bench.files.covered(late, Some(shot()));
    assert!(bench.run().is_empty());
    // Файл зник, доки програвач його читав.
    assert_eq!(pick(&mut bench, 1), COVERING);
    bench.files.read(1, Tape::Outside(0), 0, PART);
    let number = bench.files.last;
    assert!(matches!(bench.files.next(), Some(Do::Outside(..))));
    bench
        .files
        .outcome(number, Outcome::Failed(Trouble::Changed));
    let log = bench.run();
    assert_eq!(log, ["part 1 0", "no cover", "close", "not picked Changed"]);
}

#[test]
fn a_one_time_video_stays_in_memory() {
    let mut bench = Bench {
        source: film_file(),
        ..Bench::default()
    };
    bench.pick_film(Some(shot()));
    give(&mut bench, 0, &bytes(20));
    let once = send(Some(OnceFor::Ten));
    assert_eq!(bench.ask(once), ["moved 0 None", "close"]);
    assert!(bench.media.is_empty() && bench.drafts.is_empty());
    assert!(bench.once.pop() == Some(film_sent(&bench.source)));
    let letter = bench.letters.pop().unwrap();
    assert!(letter.content == Content::OneTime && letter.cover.is_empty());
    assert_eq!((letter.seconds, letter.length), (10, 61));
    // Довше за те, що вміщає пам'ять, одноразовим не буває.
    let mut long = shot();
    long.film.feed.ranges = vec![0..10, 20..1 << 30];
    bench.pick_film(Some(long));
    give(&mut bench, 0, &bytes(20));
    assert_eq!(bench.ask(once), ["close", "moved 0 Some(TooLarge)"]);
}

/// Фото від UI зіпсоване: надіслати замість нього файл не можна — у ньому могли лишитись
/// координати, а людина про це не знала б.
#[test]
fn a_spoiled_photo_does_not_turn_into_a_file() {
    let mut bench = Bench {
        source: bytes(30),
        ..Bench::default()
    };
    let refused = ["close", "moved 0 Some(Unreadable)"];
    // Не JPEG, немає байтів, немає такого місця.
    for (place, photo) in [(0, vec![0; 9]), (0, Vec::new()), (1, bytes(9))] {
        pick(&mut bench, 1);
        give(&mut bench, place, &photo);
        assert_eq!(bench.ask(send(None)), refused);
        assert!(bench.letters.is_empty() && bench.once.is_empty());
    }
    // Наступний вибір від цього не залежить, як і від фото, що прийшло без вибору.
    give(&mut bench, 0, &bytes(9));
    pick(&mut bench, 1);
    assert_eq!(bench.ask(send(None)), ["moved 0 None", "close"]);
}

#[test]
fn lies_about_the_length_are_noticed() {
    let mut bench = Bench {
        server: bytes(PART),
        ..Bench::default()
    };
    bench.shelf.insert(5, (true, false, false, None));
    bench.files.ask(show(5), 0);
    bench.files.turn(true, Some(LoadRules::default()));
    // Знайшли на повний шматок, а сервер віддав половину.
    let mut half = false;
    while let Some(what) = bench.files.next() {
        if !half && matches!(what, Do::Net(_)) {
            bench.server.truncate(PART / 2);
            half = true;
        }
        bench.perform(what);
        bench.files.turn(true, Some(LoadRules::default()));
    }
    assert_eq!(bench.log, ["get 0", "no picture Message Changed"]);
}

/// Акаунта вже немає на екрані: картинок і вибраного файла теж, а надсилання їде далі.
#[test]
fn an_account_off_the_screen_goes_on_sending() {
    let mut bench = Bench {
        offline: true,
        ..Bench::default()
    };
    bench.shelf.insert(5, (true, false, false, None));
    bench.server = bytes(10);
    bench.ask(show(5));
    bench.files.ask(FileAsk::PhotoPart(&bytes(10)), 0);
    bench.files.send(&out(1, 1, None, 10), Some(bytes(10)));
    bench.run();
    let fetch = bench.files.find(Lane::Fetch).unwrap();
    let upload = bench.files.find(Lane::Upload).unwrap();
    bench.files.leave();
    assert!(bench.files.photo.is_empty());
    let left: Vec<_> = bench.files.jobs.keys().copied().collect();
    assert_eq!(left, [upload]);
    // Запізніла картинка нікому не потрібна.
    let late = Passed::Got {
        bytes: bytes(10),
        fresh: None,
        seconds: 0,
    };
    bench.files.passed(fetch, late);
    bench.files.passed(upload, Passed::Taken);
    let told = bench.run();
    assert!(told.contains(&"uploaded 1 1 false".into()), "{told:?}");
    assert!(bench.picture.is_empty() && bench.drafts.is_empty());
}

/// Відео того, кого вже немає на екрані, не читається й не чекає: програвач про нього забув.
#[test]
fn an_account_off_the_screen_shows_no_films() {
    let mut bench = Bench {
        server: bytes(PART * 2 + 10),
        ..Bench::default()
    };
    for id in [1, 2, 3] {
        bench.shelf.insert(id, (false, false, false, None));
        bench.kinds.insert(id, MediaKind::Video);
    }
    bench.shelf.insert(4, (false, true, false, None));
    bench.kinds.insert(4, MediaKind::Video);
    bench.ask(FileAsk::OpenOnce { chat: CHAT, id: 4 });
    bench.files.film(CHAT, 1, SEEN);
    bench.run();
    assert!(bench.files.once().is_some() && !bench.prints.is_empty());
    let tape = bench.prints.last().unwrap().tape.clone();
    bench.offline = true;
    bench.stuck = Some(Vec::new());
    bench.files.film(CHAT, 2, SEEN);
    bench.files.film(CHAT, 3, SEEN);
    bench.files.read(7, tape, 0, 10);
    bench.run();
    bench.files.leave();
    bench.log.clear();
    assert!(bench.files.once().is_none() && bench.files.films.is_empty());
    assert!(bench.files.jobs.is_empty() && bench.files.reads.is_empty());
    // Запізніла відповідь сховища вже ні для кого.
    for (job, shelf) in bench.stuck.take().unwrap() {
        if let Some(answer) = bench.shelve(job, shelf) {
            bench.files.shelved(job, answer);
        }
    }
    bench.log.clear();
    let log = bench.run();
    assert!(log.is_empty(), "{log:?}");
}

/// Файл секретного чату на сервері зашифрований одним ланцюгом. У сховище він лягає вже відкритим,
/// але під замком, а доповнення в кінці, хоч би яке довге, не лягає ніколи.
#[test]
fn a_secret_file_is_opened_on_the_way() {
    let plain = bytes(SECRET);
    for spare in [0, 48] {
        let mut server = plain.clone();
        server.resize(SECRET.next_multiple_of(FILE_BLOCK) + spare, 9);
        assert!(key().seal(&mut server));
        let mut bench = Bench {
            server,
            key: Some(key()),
            ..Bench::default()
        };
        bench.shelf.insert(5, (true, false, false, None));
        assert_eq!(bench.ask(show(5)).last().unwrap(), "picture Message");
        assert!(bench.picture == plain && bench.media[&5] == plain);
        assert!(bench.locks.iter().all(|lock| *lock == Some(LOCK)));
        // Без місця — теж, хоч сховища він тоді не бачить.
        bench.full = true;
        bench.shelf.insert(7, (true, false, false, None));
        assert_eq!(bench.ask(show(7)).last().unwrap(), "picture Message");
        assert!(bench.picture == plain);
        // Обірваний файл — не той, що обіцяли.
        bench.server.truncate(SECRET);
        bench.full = false;
        let log = bench.ask(show(7));
        assert_eq!(log.last().unwrap(), "no picture Message Changed");
    }
}

/// Одноразове секретного чату: розшифроване лише в пам'яті, а показане лише після запису. Скільки
/// його показувати, сервер не знає: це каже повідомлення.
#[test]
fn a_one_time_file_of_a_secret_chat_stays_in_memory() {
    let plain = bytes(SECRET);
    let mut server = plain.clone();
    server.resize(SECRET.next_multiple_of(FILE_BLOCK), 9);
    assert!(key().seal(&mut server));
    let mut bench = Bench {
        server,
        key: Some(key()),
        length: 4,
        seconds: 7,
        ..Bench::default()
    };
    bench.shelf.insert(5, (true, true, true, None));
    assert_eq!(bench.ask(show(5)), ["no picture Message Gone"]);
    bench.files.save(CHAT, 5);
    assert_eq!(bench.run().last().unwrap(), "moved 5 Some(Forbidden)");
    let open = FileAsk::OpenOnce { chat: CHAT, id: 5 };
    let log = bench.ask(open);
    assert_eq!(log[log.len() - 3..], ["opened 5", "once 7", "picture Once"]);
    assert!(bench.picture == plain);
    assert!(bench.media.is_empty() && bench.drafts.is_empty());

    bench.kinds.insert(5, MediaKind::Video);
    let log = bench.ask(open);
    assert_eq!(log[log.len() - 2..], ["opened 5", "once 7"]);
    bench.files.film(CHAT, 5, SEEN);
    assert_eq!(bench.run(), ["film 5 Video memory"]);
    let Tape::Memory(held) = &bench.prints[0].tape else {
        panic!("not from memory");
    };
    assert!(held.bytes() == plain);
    assert!(bench.media.is_empty() && bench.drafts.is_empty());
}

/// Зашифрованого не перемотати, тож відео спершу приходить цілим, хоч би скільки важило.
#[test]
fn a_secret_film_never_plays_from_the_server() {
    let mut bench = Bench {
        key: Some(key()),
        full: true,
        ..Bench::default()
    };
    bench.server = bytes(SECRET.next_multiple_of(FILE_BLOCK));
    bench.shelf.insert(1, (false, false, false, None));
    bench.kinds.insert(1, MediaKind::Video);
    bench.files.film(CHAT, 1, SEEN);
    assert_eq!(bench.run(), ["drop", "not filmed 1 NoSpace"]);
    bench.full = false;
    bench.files.film(CHAT, 1, SEEN);
    assert_eq!(bench.run().last().unwrap(), "film 1 Video store");
    let Tape::Store(stash) = bench.prints[0].tape else {
        panic!("not from the store");
    };
    assert_eq!(stash.lock, Some(LOCK));
}

/// Шматок, якого сервер не взяв, шифрується ще раз від того самого місця.
#[test]
fn a_file_leaves_for_a_secret_chat_sealed() {
    let plain = bytes(SECRET);
    let mut bench = Bench {
        stumbles: 2,
        ..Bench::default()
    };
    bench.media.insert(40, plain.clone());
    bench.files.load(unloaded(8, 3));
    bench.files.load(unloaded(8, 3));
    assert_eq!(bench.run(), ["loaded 3 Some((3, false))"]);
    assert!(bench.files.waiting.is_empty() && bench.files.jobs.is_empty());
    assert_eq!(bench.uploaded.len(), SECRET.next_multiple_of(FILE_BLOCK));
    assert!(bench.uploaded[..64] != plain[..64]);
    assert!(key().open(&mut bench.uploaded));
    assert!(bench.uploaded[..SECRET] == plain);

    // Файла вже немає: повідомлення стане невдалим, а мережа про нього й не чула.
    bench.media.clear();
    bench.files.load(unloaded(9, 4));
    assert_eq!(bench.run(), ["loaded 4 None"]);
    assert!(bench.files.waiting.is_empty());
}

#[test]
fn unloaded_files_start_from_the_oldest_and_follow_the_base() {
    let mut bench = Bench {
        offline: true,
        ..Bench::default()
    };
    bench.media.insert(40, bytes(SECRET));
    for (random, id) in [(1, 9), (2, 3), (3, 5)] {
        bench.files.load(unloaded(random, id));
    }
    bench.run();
    let moving = |bench: &Bench| {
        let job = bench.files.jobs.values().next().map(|job| job.id);
        (job, bench.files.waiting.len())
    };
    assert_eq!(moving(&bench), (Some(3), 3));
    // Повідомлення видалено, доки його файл ішов.
    bench.files.settled(2);
    bench.run();
    assert_eq!(moving(&bench), (Some(5), 2));
    // Після перезапуску синхронізації база каже, чого ще чекати.
    bench.files.follow(&mut [], vec![unloaded(3, 5)]);
    bench.run();
    assert_eq!(moving(&bench), (Some(5), 1));
    bench.files.follow(&mut [], Vec::new());
    assert_eq!(moving(&bench), (None, 0));
}
