//! Дороги файлів: події й дії, без жодного вводу-виводу. Сховище, сервер і диск людини тут —
//! кілька масивів, і кожна відповідь приходить одразу.

use std::collections::BTreeMap;

use kg_store::chats::Load;

use super::*;
use crate::net::Remote;

const CHAT: i64 = 77;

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
    /// Готове й недописане.
    media: BTreeMap<i64, Vec<u8>>,
    drafts: BTreeMap<u32, Vec<u8>>,
    /// Місця немає.
    full: bool,
    /// Що віддає сервер і що йому вивантажили.
    server: Vec<u8>,
    uploaded: Vec<u8>,
    /// Сервер каже зачекати.
    flood: bool,
    /// Зв'язку немає: на прохання ніхто не відповідає.
    offline: bool,
    /// Сховище зайняте: його доручення чекають тут.
    stuck: Option<Vec<(u32, Shelf)>>,
    /// Файл людини, який вибрали, і той, що пишемо.
    source: Vec<u8>,
    target: Vec<u8>,
    /// UI не встигає читати.
    busy: bool,
    log: Vec<String>,
    picture: Vec<u8>,
    letters: Vec<Letter>,
    once: Vec<Vec<u8>>,
}

fn slice(bytes: &[u8], from: u64, len: usize) -> Vec<u8> {
    let from = from as usize;
    bytes[from..(from + len).min(bytes.len())].to_vec()
}

impl Bench {
    fn ask(&mut self, ask: FileAsk<'_>) -> Vec<String> {
        self.files.ask(ask);
        self.run()
    }

    fn choose(&mut self, choice: Choice) -> Vec<String> {
        self.files.chosen(choice);
        self.run()
    }

    fn run(&mut self) -> Vec<String> {
        loop {
            self.files.turn(!self.busy);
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

    fn say(&mut self, what: impl Into<String>) {
        self.log.push(what.into());
    }

    fn perform(&mut self, what: Do) {
        match what {
            Do::Shelf(job, shelf) if self.stuck.is_some() => {
                self.stuck.as_mut().unwrap().push((job, shelf));
            }
            Do::Net(_) if self.offline => self.say("ask"),
            Do::Shelf(job, shelf) => {
                if let Some(answer) = self.shelve(job, shelf) {
                    self.files.shelved(job, answer);
                }
            }
            Do::Net(Piece::Get { job, spot, from }) => {
                let passed = if self.flood {
                    Passed::Later(Duration::from_secs(9))
                } else {
                    self.say(format!("get {from}"));
                    let size = self.server.len() as u64;
                    let fresh = Remote::sample(1, size);
                    Passed::Got {
                        bytes: slice(&self.server, from, PART),
                        fresh: spot.remote.is_none().then(|| Box::new(fresh)),
                        seconds: 30,
                    }
                };
                self.files.passed(job, passed);
            }
            Do::Net(Piece::Put {
                job, part, bytes, ..
            }) => {
                assert_eq!(part as usize * PART, self.uploaded.len());
                self.uploaded.extend(bytes);
                self.files.passed(job, Passed::Taken);
            }
            Do::Outside(job, errand) => {
                let outcome = match errand {
                    Errand::Open(_) => Outcome::Opened {
                        name: "вибране".into(),
                        size: self.source.len() as u64,
                    },
                    Errand::Read { from, len } => Outcome::Read(slice(&self.source, from, len)),
                    Errand::Create(_) => Outcome::Created,
                    Errand::Write(bytes) => {
                        self.target.extend(bytes);
                        Outcome::Written
                    }
                    Errand::Finish => Outcome::Finished,
                    Errand::Close => return self.say("close"),
                    Errand::Abandon => return self.say("abandon"),
                };
                self.files.outcome(job, outcome);
            }
            Do::Tell(news) => self.hear(news),
            Do::Work(Work::Uploaded { random, file }) => {
                self.say(format!("uploaded {random} {} {}", file.parts, file.big));
            }
            Do::Work(Work::NotUploaded(random)) => self.say(format!("not uploaded {random}")),
            Do::Work(_) => panic!("unexpected work"),
            Do::Dialog(name) => self.say(format!("dialog {name:?}")),
            Do::CloseDialog => self.say("no dialog"),
        }
    }

    fn shelve(&mut self, job: u32, shelf: Shelf) -> Option<Shelved> {
        Some(match shelf {
            Shelf::Find { id, .. } => match self.shelf.get(&id) {
                Some(&(picture, openable, protected, stored)) => {
                    let size = stored.map_or(&self.server, |media| &self.media[&media]);
                    let size = if openable { 0 } else { size.len() as u64 };
                    Shelved::Found(Box::new(Found {
                        name: format!("файл {id}"),
                        size,
                        picture,
                        openable,
                        protected,
                        stored: stored.map(MediaId::from_raw),
                        spot: Some(Spot {
                            id: 1,
                            channel: None,
                            remote: (!openable).then(|| Remote::sample(id, size)),
                        }),
                    }))
                }
                None => Shelved::Failed(FileTrouble::Gone),
            },
            Shelf::Create { .. } if self.full => Shelved::Failed(FileTrouble::NoSpace),
            Shelf::Create { .. } => {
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
                Shelved::Kept(MediaId::from_raw(file))
            }
            Shelf::Send(letter) => {
                self.media.insert(900, self.drafts.remove(&job).unwrap());
                self.letters.push(*letter);
                Shelved::Sent
            }
            Shelf::SendOnce(letter, bytes) => {
                assert!(letter.content == Content::OneTime);
                if self.full {
                    return Some(Shelved::Failed(FileTrouble::Busy));
                }
                self.once.push(bytes);
                Shelved::Sent
            }
            Shelf::Opened { id, .. } => {
                self.say(format!("opened {id}"));
                Shelved::Ready
            }
            Shelf::Read { media, from, len } => {
                Shelved::Read(slice(&self.media[&media.get()], from, len))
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
            FileNews::Picked { name, picture, .. } => {
                self.say(format!("picked {name} {picture}"));
            }
            FileNews::NotPicked(why) => self.say(format!("not picked {why:?}")),
        }
    }
}

fn show(id: i64) -> FileAsk<'static> {
    FileAsk::Show { chat: CHAT, id }
}

fn out(random: i64, num: i64, media: Option<i64>, size: usize) -> Outgoing {
    Outgoing {
        num,
        random,
        chat: CHAT,
        text: String::new(),
        reply: 0,
        load: Some(Load {
            content: Content::File.code(),
            name: "вибране".into(),
            media: media.map(MediaId::from_raw),
            size: size as u64,
            sides: (0, 0),
        }),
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
        bench.files.turn(true);
    }
    // Зайвих прохань — не більше за чергу, а останнє — першим.
    bench.busy = false;
    bench.run();
    bench.busy = true;
    for id in 0..=LOOKS_MAX as i64 + 1 {
        bench.shelf.insert(id, (true, false, false, Some(5)));
        bench.files.ask(show(id));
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
    assert_eq!(bench.ask(save(5)), ["dialog Some(\"файл 5\")"]);
    assert_eq!(bench.ask(save(5)), ["moved 5 Some(Busy)"]);
    let log = bench.choose(Choice::Chosen("/x".into()));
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
    assert!(bench.choose(Choice::Chosen("/x".into())).is_empty());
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
    let log = bench.choose(Choice::Chosen("/x".into()));
    assert_eq!(log, ["get 0", "moved 5 None"]);
    // А захищене за цей час — уже ні.
    bench.ask(FileAsk::SaveFile { chat: CHAT, id: 5 });
    bench.shelf.insert(5, (true, false, true, None));
    let log = bench.choose(Choice::Chosen("/x".into()));
    assert_eq!(log, ["moved 5 Some(Forbidden)"]);
}

/// Картинка, якої тут немає, чекає на зв'язок, а решта — ні.
#[test]
fn pictures_from_the_store_do_not_wait_for_the_network() {
    let mut bench = Bench {
        offline: true,
        ..Bench::default()
    };
    bench.media.insert(5, bytes(20));
    for id in 1..=3 {
        bench.shelf.insert(id, (true, false, false, None));
    }
    bench.shelf.insert(5, (true, false, false, Some(5)));
    assert_eq!(bench.ask(show(1)), ["ask"]);
    assert!(bench.ask(show(2)).is_empty());
    assert_eq!(bench.ask(show(5)), ["picture Message"]);
    assert!(bench.ask(show(2)).is_empty() && bench.files.fetches.len() == 1);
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
        bench.ask(FileAsk::SendPhoto {
            chat: CHAT,
            reply: 0,
            width: 4,
            height: 3,
            once: false,
            text: "",
        });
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
    assert_eq!(bench.ask(FileAsk::Pick), ["dialog None"]);
    let log = bench.choose(Choice::Chosen("/x".into()));
    assert_eq!(log, ["picked вибране true", "picture Picked"]);
    let send = FileAsk::SendFile {
        chat: CHAT,
        reply: 4,
        text: "підпис",
    };
    assert_eq!(bench.ask(send), ["moved 0 None", "close"]);
    assert_eq!(bench.ask(send), ["moved 0 Some(Gone)"]);
    let letter = bench.letters.pop().unwrap();
    assert!(letter.content == Content::File && letter.name == "вибране" && letter.reply == 4);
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
    bench.ask(FileAsk::Pick);
    let log = bench.choose(Choice::Chosen("/x".into()));
    assert_eq!(log, ["picked вибране false"]);
    assert_eq!(bench.ask(FileAsk::Unpick), ["close"]);
    // Передумали ще до вибору: діалог зникає, а новий — трохи згодом, скільки не проси.
    bench.ask(FileAsk::Pick);
    assert_eq!(bench.ask(FileAsk::Unpick), ["no dialog"]);
    for _ in 0..3 {
        assert!(bench.ask(FileAsk::Pick).is_empty());
        assert!(bench.ask(FileAsk::Unpick).is_empty());
    }
    assert!(bench.ask(FileAsk::Pick).is_empty());
    let wait = bench.files.deadline().unwrap() - Instant::now();
    assert!(wait <= DIALOG_REST);
    std::thread::sleep(wait);
    assert_eq!(bench.run(), ["dialog None"]);
    assert_eq!(bench.choose(Choice::Failed), ["not picked NoDialog"]);
}

#[test]
fn a_photo_comes_in_parts_and_a_one_time_one_skips_the_store() {
    let mut bench = Bench::default();
    let photo = bytes(PART + 9);
    let send = |once| FileAsk::SendPhoto {
        chat: CHAT,
        reply: 0,
        width: 4,
        height: 3,
        once,
        text: "",
    };
    let parts = |bench: &mut Bench| {
        for part in photo.chunks(PART) {
            assert!(bench.ask(FileAsk::PhotoPart(part)).is_empty());
        }
    };
    parts(&mut bench);
    assert_eq!(bench.ask(send(false)), ["moved 0 None", "close"]);
    assert!(bench.media[&900] == photo);
    assert!(bench.letters.pop().unwrap().content == Content::Photo);
    bench.media.clear();
    parts(&mut bench);
    assert_eq!(bench.ask(send(true)), ["moved 0 None", "close"]);
    assert!(bench.media.is_empty() && bench.once == [photo.clone()]);
    let mut out = out(2, 1, None, photo.len());
    out.text = "підпис".into();
    bench.files.send(&out, bench.once.pop());
    // У базі підпису немає: після нового початку його повертає пам'ять.
    out.text.clear();
    assert_eq!(bench.run(), ["uploaded 2 2 false"]);
    assert!(bench.uploaded == photo);
    // Синхронізація почалась спочатку: файл уже там, а нового одноразового взяти нема де.
    bench.files.follow(std::slice::from_mut(&mut out));
    assert_eq!(bench.run(), ["uploaded 2 2 false"]);
    assert_eq!(out.text, "підпис");
    out.random = 3;
    bench.files.follow(&mut [out]);
    assert_eq!(bench.run(), ["not uploaded 3"]);
    assert!(bench.files.waiting.is_empty());
    // Чат відмовив: людина мусить про це дізнатись, поки фото ще в неї.
    bench.full = true;
    parts(&mut bench);
    assert_eq!(bench.ask(send(true)), ["close", "moved 0 Some(Busy)"]);
    // Частин немає чи це не JPEG.
    assert_eq!(bench.ask(send(false)), ["moved 0 Some(Unreadable)"]);
}

#[test]
fn lies_about_the_length_are_noticed() {
    let mut bench = Bench {
        server: bytes(PART),
        ..Bench::default()
    };
    bench.shelf.insert(5, (true, false, false, None));
    bench.files.ask(show(5));
    bench.files.turn(true);
    // Знайшли на повний шматок, а сервер віддав половину.
    let mut half = false;
    while let Some(what) = bench.files.next() {
        if !half && matches!(what, Do::Net(_)) {
            bench.server.truncate(PART / 2);
            half = true;
        }
        bench.perform(what);
        bench.files.turn(true);
    }
    assert_eq!(bench.log, ["get 0", "drop", "no picture Message Changed"]);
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
    bench.files.ask(FileAsk::PhotoPart(&bytes(10)));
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
