#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::panic
)]

use std::collections::BTreeMap;

use grammers_crypto::dh::DH_LEN;
use kg_crypto::OsEntropy;

use super::*;
use crate::dh::tests::group;

const NOW: i64 = 1_800_000_000;

/// Один бік чату разом із тим, що ядро тримає в базі.
struct Peer<'a> {
    group: &'a Group,
    arena: Arena,
    now: i64,
    chat: Chat,
    /// Надіслане й ще не підтверджене.
    kept: BTreeMap<u32, Packet>,
    /// Прийшло зарано.
    early: BTreeMap<u32, Vec<u8>>,
    /// Що побачила людина.
    texts: Vec<String>,
    actions: Vec<Action>,
    /// Що піде на сервер.
    out: Vec<Packet>,
}

impl<'a> Peer<'a> {
    fn new(group: &'a Group, key: &[u8; DH_LEN], created: bool) -> Self {
        let arena = Arena::new(64 * 1024).unwrap();
        let key = SharedKey::from_bytes(&arena, key).unwrap();
        let mut peer = Self {
            group,
            chat: Chat::new(key, created, NOW),
            arena,
            now: NOW,
            kept: BTreeMap::new(),
            early: BTreeMap::new(),
            texts: Vec::new(),
            actions: Vec::new(),
            out: Vec::new(),
        };
        peer.run(|chat, context| chat.hello(context)).unwrap();
        peer
    }

    fn run(
        &mut self,
        what: impl FnOnce(&mut Chat, &mut Context<'_, OsEntropy>) -> Result<Vec<Effect>, ChatError>,
    ) -> Result<(), ChatError> {
        self.step(what)?;
        while let Some(bytes) = self.early.remove(&self.chat.expects()) {
            self.step(|chat, context| chat.resume(context, &bytes))?;
        }
        Ok(())
    }

    fn step(
        &mut self,
        what: impl FnOnce(&mut Chat, &mut Context<'_, OsEntropy>) -> Result<Vec<Effect>, ChatError>,
    ) -> Result<(), ChatError> {
        let mut context = Context {
            group: self.group,
            arena: &self.arena,
            entropy: &mut OsEntropy,
            now: self.now,
        };
        let effects = what(&mut self.chat, &mut context)?;
        // Кожна дія переживає перезапуск: стан іде в байти й назад.
        let saved = self.chat.save(&self.arena)?;
        self.chat = Chat::load(saved.expose(), self.group, &self.arena)?;
        drop(saved);
        for effect in effects {
            match effect {
                Effect::Send(packet) => {
                    self.kept.insert(packet.number, packet.clone());
                    self.out.push(packet);
                }
                Effect::Again(from, to) => {
                    for number in from..=to {
                        self.out.push(self.kept[&number].clone());
                    }
                }
                Effect::Seen(number) => self.kept = self.kept.split_off(&number),
                Effect::Early(number, bytes) => {
                    self.early.entry(number).or_insert(bytes);
                }
                Effect::Message(message) => self.texts.push(message.text),
                Effect::Action(_, action) => self.actions.push(action),
            }
        }
        Ok(())
    }

    fn write(&mut self, text: &str) {
        let message = message(text);
        self.run(|chat, context| chat.send(context, message))
            .unwrap();
    }

    fn act(&mut self, action: Action) {
        self.run(|chat, context| chat.act(context, action)).unwrap();
    }

    fn hear(&mut self, packet: &Packet) -> Result<(), ChatError> {
        self.run(|chat, context| chat.receive(context, &packet.bytes))
    }
}

fn message(text: &str) -> Message {
    let mut id = [0; 8];
    OsEntropy.fill(&mut id).unwrap();
    Message {
        random_id: i64::from_le_bytes(id),
        ttl: 0,
        text: text.into(),
        spans: Vec::new(),
        media: Media::None,
        reply_to: None,
    }
}

fn pair(group: &Group) -> (Peer<'_>, Peer<'_>) {
    let arena = crate::dh::tests::arena();
    let a = group.secret(&arena, &mut OsEntropy, &[]).unwrap();
    let b = group.secret(&arena, &mut OsEntropy, &[]).unwrap();
    let g_b = *b.public();
    let key = a.agree(group, &arena, &g_b).unwrap();
    (
        Peer::new(group, key.expose(), true),
        Peer::new(group, key.expose(), false),
    )
}

/// Доставляє все, доки обидва не замовкнуть.
fn settle<'a>(a: &mut Peer<'a>, b: &mut Peer<'a>) {
    for _ in 0..50 {
        let (from_a, from_b) = (std::mem::take(&mut a.out), std::mem::take(&mut b.out));
        if from_a.is_empty() && from_b.is_empty() {
            return;
        }
        for (to, packets) in [(&mut *b, from_a), (&mut *a, from_b)] {
            for packet in packets {
                match to.hear(&packet) {
                    Ok(()) | Err(ChatError::Old) => {}
                    Err(error) => panic!("{error}"),
                }
            }
        }
    }
    panic!("чат не замовкає");
}

fn texts(range: std::ops::Range<usize>) -> Vec<String> {
    range.map(|n| n.to_string()).collect()
}

#[test]
fn both_sides_read_each_other() {
    let group = group();
    let (mut a, mut b) = pair(&group);
    a.write("привіт");
    b.write("і тобі");
    settle(&mut a, &mut b);
    assert_eq!(
        (a.texts, b.texts),
        (vec!["і тобі".into()], vec!["привіт".into()])
    );
    assert_eq!((a.chat.layer(), b.chat.layer()), (LAYER, LAYER));
}

#[test]
fn only_what_a_person_sees_is_shown() {
    let group = group();
    let (mut a, mut b) = pair(&group);
    a.act(Action::Timer(60));
    a.act(Action::Nothing);
    a.act(Action::Read(vec![5]));
    settle(&mut a, &mut b);
    assert!(b.actions == [Action::Timer(60), Action::Read(vec![5])]);
    // Вітання з шаром людині теж ні до чого.
    assert!(a.actions.is_empty());
}

#[test]
fn lost_and_shuffled_messages_come_in_order() {
    let group = group();
    let (mut a, mut b) = pair(&group);
    settle(&mut a, &mut b);
    for n in 0..12 {
        a.write(&n.to_string());
        b.write(&n.to_string());
    }
    // В обох губиться кожне третє, а решта йде навпаки: обидва просять повторити водночас.
    for peer in [&mut a, &mut b] {
        let mut left = 0;
        peer.out.retain(|_| {
            left += 1;
            left % 3 != 0
        });
        peer.out.reverse();
    }
    settle(&mut a, &mut b);
    a.write("12");
    b.write("12");
    settle(&mut a, &mut b);
    assert_eq!((a.texts, b.texts), (texts(0..13), texts(0..13)));
    assert!(a.early.is_empty() && b.early.is_empty());
}

#[test]
fn one_gap_is_asked_for_once() {
    let group = group();
    let (mut a, mut b) = pair(&group);
    settle(&mut a, &mut b);
    for n in 0..6 {
        a.write(&n.to_string());
    }
    let packets = std::mem::take(&mut a.out);
    for late in [3, 4, 2, 5, 3] {
        b.hear(&packets[late]).unwrap();
    }
    // Не вистачає 0 і 1: і 2 тим часом прийшло саме.
    assert_eq!(b.out.len(), 1);
    a.hear(&b.out.remove(0)).unwrap();
    assert_eq!(a.out.len(), 3);
    settle(&mut a, &mut b);
    assert_eq!(b.texts, texts(0..6));
}

#[test]
fn keys_change_and_nothing_is_lost() {
    let group = group();
    let (mut a, mut b) = pair(&group);
    let first = a.chat.key.fingerprint();
    let mut seen = vec![first];
    for n in 0..200 {
        a.write(&n.to_string());
        b.write(&n.to_string());
        // Доставка раз на кілька повідомлень: старий і новий ключі їдуть упереміш.
        if n % 7 == 0 {
            settle(&mut a, &mut b);
        }
        if seen.last() != Some(&a.chat.key.fingerprint()) {
            seen.push(a.chat.key.fingerprint());
        }
    }
    settle(&mut a, &mut b);
    a.write("200");
    b.write("200");
    settle(&mut a, &mut b);
    assert_eq!((&a.texts, &b.texts), (&texts(0..201), &texts(0..201)));
    assert!(seen.len() >= 3, "ключ змінено {} р.", seen.len() - 1);
    assert_eq!(a.chat.key.expose(), b.chat.key.expose());
    // Старого ключа вже немає ні в кого: інакше захоплений телефон відкрив би старі пакети.
    assert!(a.chat.other.is_none() && b.chat.other.is_none());
}

#[test]
fn an_old_key_changes_with_time() {
    let group = group();
    let (mut a, mut b) = pair(&group);
    settle(&mut a, &mut b);
    let old = a.chat.key.fingerprint();
    a.now += KEY_SECONDS + 1;
    b.now = a.now;
    a.write("0");
    settle(&mut a, &mut b);
    assert_ne!(a.chat.key.fingerprint(), old);
    assert_eq!(a.chat.key.fingerprint(), b.chat.key.fingerprint());
}

#[test]
fn two_requests_for_a_key_give_one_key() {
    let group = group();
    let (mut a, mut b) = pair(&group);
    settle(&mut a, &mut b);
    let old = a.chat.key.fingerprint();
    a.now += KEY_SECONDS + 1;
    b.now = a.now;
    a.write("0");
    b.write("0");
    assert!(a.chat.asked.is_some() && b.chat.asked.is_some());
    settle(&mut a, &mut b);
    assert_ne!(a.chat.key.fingerprint(), old);
    assert_eq!(a.chat.key.expose(), b.chat.key.expose());
}

#[test]
fn a_deleted_message_is_not_sent_again() {
    let group = group();
    let (mut a, mut b) = pair(&group);
    settle(&mut a, &mut b);
    a.write("таємне");
    a.write("далі");
    let lost = a.out.remove(0);
    // Поки повтору не просили, `b` ще й написав: лічильники в новому пакеті мусять бути старі.
    b.write("0");
    let from_b = b.out.remove(0);
    a.hear(&from_b).unwrap();
    let mut context = Context {
        group: &group,
        arena: &a.arena,
        entropy: &mut OsEntropy,
        now: NOW,
    };
    let bare = Packet {
        bytes: Vec::new(),
        ..lost.clone()
    };
    let blank = a
        .chat
        .blank(&mut context, lost.key(), bare)
        .unwrap()
        .unwrap();
    assert_eq!(
        (blank.number, blank.random_id),
        (lost.number, lost.random_id)
    );
    a.kept.insert(blank.number, blank);
    settle(&mut a, &mut b);
    assert_eq!(b.texts, ["далі"]);
    assert!(b.actions == [Action::Delete(vec![lost.random_id])]);
}

#[test]
fn a_foreign_packet_changes_nothing() {
    let group = group();
    let (mut a, mut b) = pair(&group);
    a.write("0");
    let packet = a.out.last().unwrap().clone();
    for at in [0, 8, 24, packet.bytes.len() - 1] {
        let mut bad = packet.clone();
        bad.bytes[at] ^= 1;
        assert_eq!(b.hear(&bad), Err(ChatError::Packet));
    }
    for len in [0, 7, 8, 24, 40, packet.bytes.len() - 16] {
        let mut short = packet.clone();
        short.bytes.truncate(len);
        assert_eq!(b.hear(&short), Err(ChatError::Packet));
    }
    // Своє ж, повернуте сервером: ключ той, але сторона не та.
    assert_eq!(a.hear(&packet), Err(ChatError::Packet));
    settle(&mut a, &mut b);
    assert_eq!(b.texts, ["0"]);
    assert_eq!(b.hear(&packet), Err(ChatError::Old));
}

/// Пакет із будь-якими числами, зашифрований справжнім ключем.
fn forged(from: &Peer<'_>, layer: i32, seen: i32, number: i32, body: Body) -> Packet {
    let layer = Layer {
        layer,
        seen,
        number,
        body,
    };
    let bytes = layer.write(&Layer::random());
    Packet {
        number: 0,
        seen: 0,
        random_id: 0,
        service: false,
        bytes: cipher::seal(&from.chat.key, from.chat.side, &bytes, &mut OsEntropy).unwrap(),
    }
}

#[test]
fn broken_numbers_break_the_chat() {
    let group = group();
    let nothing = || Body::Action(1, Action::Nothing);
    // `a` створив чат: свої номери — непарні, чужі — парні. `b` прийняв одне й надіслав одне.
    for (seen, number, expected) in [
        (0, 3, Ok(())),
        (2, 3, Ok(())),
        (1, 3, Err(ChatError::Broken)),
        (0, 2, Err(ChatError::Broken)),
        (-2, 3, Err(ChatError::Broken)),
        (0, -1, Err(ChatError::Broken)),
        (4, 3, Err(ChatError::Broken)),
        (0, 1, Err(ChatError::Old)),
        (0, 2005, Err(ChatError::Broken)),
    ] {
        let (mut a, mut b) = pair(&group);
        let hello = a.out.remove(0);
        b.hear(&hello).unwrap();
        // Android починає із шару 46.
        let packet = forged(&a, 46, seen, number, nothing());
        assert_eq!(b.hear(&packet), expected, "{seen} {number}");
    }
}

#[test]
fn nobody_makes_us_resend_what_is_not_there() {
    let group = group();
    for (from, to) in [(0, 100), (2, 2), (4, 0), (-2, 0)] {
        let (mut a, b) = pair(&group);
        let body = Body::Action(1, Action::Resend(from, to));
        assert_eq!(
            a.hear(&forged(&b, LAYER, 1, 0, body)),
            Err(ChatError::Broken)
        );
    }
}

#[test]
fn keys_nobody_agreed_on_are_refused() {
    let group = group();
    for action in [
        Action::AcceptKey(1, vec![2; DH_LEN], 3),
        Action::CommitKey(1, 2),
        Action::AskKey(1, vec![0; DH_LEN]),
        Action::AskKey(1, vec![]),
    ] {
        let (mut a, b) = pair(&group);
        let packet = forged(&b, LAYER, 1, 0, Body::Action(1, action));
        assert_eq!(a.hear(&packet), Err(ChatError::Broken));
    }
    // Чужий обмін, якого не було, скасувати не страшно.
    let (mut a, b) = pair(&group);
    let packet = forged(&b, LAYER, 1, 0, Body::Action(1, Action::AbortKey(1)));
    assert_eq!(a.hear(&packet), Ok(()));
}

#[test]
fn what_is_not_understood_still_counts() {
    let group = group();
    let (mut a, mut b) = pair(&group);
    settle(&mut a, &mut b);
    let known = forged(&a, 200, 2, 3, Body::Message(message("майбутнє")));
    let bytes = cipher::open(&a.chat.key, a.chat.side, &known.bytes).unwrap();
    // Конструктор повідомлення — після шапки: 4 + 32 + 3 · 4.
    let mut strange = bytes.clone();
    strange[48] ^= 0xff;
    let mut tail = bytes;
    tail.extend_from_slice(&[0; 4]);
    let mut ids = Vec::new();
    for (n, body) in [strange, tail].into_iter().enumerate() {
        let mut body = body;
        body[44] += u8::try_from(2 * n).unwrap();
        if let Some(Body::Message(message)) = Layer::read(&body).map(|layer| layer.body) {
            ids.push(message.random_id);
        }
        let bytes = cipher::seal(&a.chat.key, a.chat.side, &body, &mut OsEntropy).unwrap();
        let packet = Packet {
            bytes,
            ..known.clone()
        };
        b.hear(&packet).unwrap();
        assert_eq!(b.texts.pop().as_deref(), Some(""));
    }
    assert_eq!(b.chat.expects(), 3);
    // З однаковим числом друге злилось би з першим.
    assert!(ids.len() == 2 && ids[0] != ids[1]);
    // Співрозмовник новіший за нас, але пишемо тим, що вміємо самі.
    assert_eq!(b.chat.layer(), LAYER);
}

#[test]
fn short_messages_have_one_length() {
    let group = group();
    let (mut a, _) = pair(&group);
    let mut lens = Vec::new();
    for text in ["ні", "так", "зустрінемось о сьомій біля входу"] {
        a.write(text);
        lens.push(a.out.pop().unwrap().bytes.len());
    }
    assert!(lens.iter().all(|len| *len == lens[0]), "{lens:?}");
    let long = "ж".repeat(4096);
    a.write(&long);
    let len = a.out.pop().unwrap().bytes.len();
    assert!(len < 8192 + 1024 + 200 && len % 16 == 8, "{len}");
}

#[test]
fn files_and_actions_survive_the_trip() {
    let group = group();
    let (a, b) = pair(&group);
    let note = |kind| FileNote {
        kind,
        size: 5 << 30,
        key: FileKey {
            key: [1; 32],
            iv: [2; 32],
        },
        name: "звіт.pdf".into(),
        mime: "application/pdf".into(),
        sides: (0, 0),
        seconds: 0,
        wave: Vec::new(),
        thumb: vec![9; 3],
    };
    let photo = FileNote {
        size: 100,
        sides: (30, 40),
        name: String::new(),
        mime: "image/jpeg".into(),
        ..note(Kind::Photo)
    };
    let back = |body: Body| {
        let packet = forged(&a, LAYER, 0, 1, body);
        let bytes = cipher::open(&b.chat.key, Side::Client, &packet.bytes).unwrap();
        Layer::read(&bytes).unwrap().body
    };
    let voice = FileNote {
        seconds: 7,
        wave: vec![0b0110_1001; 63],
        ..note(Kind::Voice)
    };
    let film = |kind| FileNote {
        seconds: 12,
        sides: (640, 480),
        ..note(kind)
    };
    let films = [Kind::Video, Kind::Round, Kind::Animation].map(film);
    for note in [note(Kind::File), photo, voice].into_iter().chain(films) {
        let sent = Body::Message(Message {
            ttl: 30,
            media: Media::File(Box::new(note)),
            reply_to: Some(-7),
            ..message("ось")
        });
        assert!(back(sent.clone()) == sent);
    }
    for action in [
        Action::Timer(60),
        Action::Read(vec![1, -2]),
        Action::Delete(vec![3]),
        Action::Screenshot,
        Action::Flush,
        Action::Resend(2, 4),
        Action::Layer(144),
        Action::Typing,
        Action::AskKey(5, vec![1; 256]),
        Action::AcceptKey(6, vec![2; 256], 7),
        Action::AbortKey(8),
        Action::CommitKey(9, 10),
        Action::Nothing,
    ] {
        let sent = Body::Action(11, action);
        assert!(back(sent.clone()) == sent);
    }
}

fn span(style: Style) -> Span {
    Span {
        style,
        start: 1,
        len: 2,
    }
}

/// Старіший застосунок не зрозумів би всього повідомлення через один незнайомий йому вид.
#[test]
fn formatting_goes_as_far_as_the_other_side_knows() {
    let group = group();
    let (a, b) = pair(&group);
    let sent = [
        Style::Bold,
        Style::Italic,
        Style::Code,
        Style::Pre("rust".into()),
        Style::Link("https://example.com".into()),
        Style::Underline,
        Style::Strike,
        Style::Spoiler,
        Style::Emoji(7),
        // Цього не шле й TDLib: решту співрозмовник знайде в тексті сам.
        Style::Quote,
        Style::Mention,
    ];
    let sent = sent.map(span).to_vec();
    for (layer, known) in [(73, 5), (100, 5), (101, 7), (143, 7), (144, 9), (LAYER, 9)] {
        let body = Body::Message(Message {
            spans: sent.clone(),
            ..message("слово")
        });
        let packet = forged(&a, layer, 0, 1, body);
        let bytes = cipher::open(&b.chat.key, Side::Client, &packet.bytes).unwrap();
        let Body::Message(message) = Layer::read(&bytes).unwrap().body else {
            panic!("не повідомлення");
        };
        assert!(message.spans == sent[..known], "{layer}");
    }
}

/// Сховане, яке співрозмовник побачив би одразу, не йде зовсім — і номера не займає.
#[test]
fn hidden_words_are_not_sent_open() {
    let group = group();
    let (mut a, mut b) = pair(&group);
    let hidden = || Message {
        spans: vec![span(Style::Spoiler)],
        ..message("слово")
    };
    let written = a.out.len();
    let refused = a.run(|chat, context| chat.send(context, hidden()));
    assert_eq!(refused, Err(ChatError::Unhidden));
    assert_eq!(a.out.len(), written);
    settle(&mut a, &mut b);
    b.write("хто я");
    settle(&mut a, &mut b);
    assert_eq!(a.chat.layer(), LAYER);
    a.run(|chat, context| chat.send(context, hidden())).unwrap();
    settle(&mut a, &mut b);
    assert_eq!(b.texts.pop().as_deref(), Some("слово"));
}

#[test]
fn a_damaged_state_is_not_loaded() {
    let group = group();
    let (mut a, mut b) = pair(&group);
    a.now += KEY_SECONDS + 1;
    a.write("0");
    let saved = a.chat.save(&a.arena).unwrap();
    let bytes = saved.expose().to_vec();
    let load = |bytes: &[u8]| Chat::load(bytes, &group, &b.arena).err();
    assert_eq!(load(&bytes), None);
    for len in 0..bytes.len() {
        assert_eq!(load(&bytes[..len]), Some(ChatError::Broken));
    }
    let mut long = bytes.clone();
    long.push(0);
    assert_eq!(load(&long), Some(ChatError::Broken));
    for (at, value) in [(0, 2), (1, 0xff)] {
        let mut bad = bytes.clone();
        bad[at] = value;
        assert_eq!(load(&bad), Some(ChatError::Broken));
    }
    b.write("0");
}

#[test]
fn the_picture_is_made_of_the_first_key() {
    let arena = crate::dh::tests::arena();
    let key = SharedKey::from_bytes(&arena, &[7; DH_LEN]).unwrap();
    let print = key_print(&key);
    assert_eq!(print[..16], sha1!([7; DH_LEN])[..16]);
    assert_eq!(print[16..], sha256!([7; DH_LEN])[..20]);
}

/// Файл, у якому видно кожну частину.
fn note(kind: Kind, size: i64) -> FileNote {
    FileNote {
        kind,
        size,
        key: FileKey {
            key: [0xa7; 32],
            iv: [0xb8; 32],
        },
        name: String::new(),
        mime: "image/jpeg".into(),
        sides: (4, 3),
        seconds: 0,
        wave: Vec::new(),
        thumb: vec![0xc9; 64],
    }
}

/// Одноразове, яке прийшло зарано, чекає на диску — без підпису й мініатюри (інваріант 15), але з
/// ключем: без нього його вже не відкрити.
#[test]
fn one_time_media_waits_without_its_content() {
    let group = group();
    let (mut a, mut b) = pair(&group);
    settle(&mut a, &mut b);
    // Кружечок і анімацію офіційні застосунки ховають так само, як фото, а голосове й файл — ні.
    let all = [
        (Kind::Photo, ONCE_MAX, false),
        (Kind::Video, 1, false),
        (Kind::Round, ONCE_MAX, false),
        (Kind::Animation, 5, false),
        (Kind::Photo, ONCE_MAX + 1, true),
        (Kind::Round, 0, true),
        (Kind::Voice, 5, true),
        (Kind::File, 5, true),
    ];
    for (n, (kind, ttl, kept)) in all.into_iter().enumerate() {
        assert_eq!(kind.is_once(ttl), !kept);
        let mut message = message("підпис");
        message.ttl = ttl;
        // Те, що відправник приписав сам: ім'я, хвилю й тип, якого немає.
        let named = FileNote {
            name: "паспорт.mp4".to_owned(),
            mime: "вигаданий тип".to_owned(),
            wave: vec![0xd5; 63],
            ..note(kind, 5)
        };
        message.media = Media::File(Box::new(named));
        let number = 5 + 2 * i32::try_from(n).unwrap();
        let packet = forged(&a, LAYER, 2, number, Body::Message(message));
        b.hear(&packet).unwrap();
        let (_, bytes) = b.early.pop_last().unwrap();
        let has = |secret: &[u8]| bytes.windows(secret.len()).any(|part| part == secret);
        for shown in [&[0xc9; 32][..], "підпис".as_bytes()] {
            assert_eq!(has(shown), kept, "{kind:?} {ttl}");
        }
        for said in ["паспорт".as_bytes(), "вигаданий".as_bytes(), &[0xd5; 32]] {
            assert!(kept || !has(said), "{kind:?} {ttl}");
        }
        assert!(has(&[0xa7; 32]) && has(&[0xb8; 32]));
        let Some(Body::Message(read)) = Layer::read(&bytes).map(|layer| layer.body) else {
            panic!("не повідомлення");
        };
        assert_eq!(read.ttl, ttl);
        assert!(matches!(read.media, Media::File(note) if note.kind == kind));
    }
}

/// Старіший застосунок не знає запису з 64-бітним розміром: такий файл він побачив би порожнім.
#[test]
fn a_file_is_written_the_way_the_other_side_reads_it() {
    let group = group();
    let (mut a, mut b) = pair(&group);
    settle(&mut a, &mut b);
    let (old, new) = (0x7afe_8ae2_u32.to_le_bytes(), 0x6abd_9782_u32.to_le_bytes());
    let long = i64::from(i32::MAX) + 1;
    for (layer, id) in [(LAYER_MIN, old), (142, old), (143, new), (LAYER, new)] {
        let mut message = message("");
        message.media = Media::File(Box::new(note(Kind::File, 5)));
        let packet = Layer {
            layer,
            seen: 0,
            number: 1,
            body: Body::Message(message),
        };
        let bytes = packet.write(&Layer::random());
        assert!(bytes.windows(4).any(|part| part == id), "{layer}");
        let Some(Body::Message(read)) = Layer::read(&bytes).map(|layer| layer.body) else {
            panic!("не повідомлення");
        };
        assert!(read.media == Media::File(Box::new(note(Kind::File, 5))));

        let mut message = self::message("");
        message.media = Media::File(Box::new(note(Kind::File, long)));
        a.chat.layer = layer;
        let sent = a.run(|chat, context| chat.send(context, message));
        assert_eq!(sent.err(), (id == old).then_some(ChatError::TooLong));
    }
}
