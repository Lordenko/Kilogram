//! Аватари: видиме — раз, решта — ніколи.

use super::*;

const PHOTO: i64 = 41;

fn face(chat: i64, need: Need) -> FileAsk<'static> {
    FileAsk::Face { chat, need }
}

/// Скількох чатів фото знає сховище; самих картинок у ньому ще немає.
fn bench(chats: i64) -> Bench {
    Bench {
        server: bytes(9000),
        faces: (1..=chats)
            .map(|chat| (chat, (PHOTO, Vec::new())))
            .collect(),
        ..Bench::default()
    }
}

#[test]
fn a_face_is_fetched_once() {
    let mut bench = bench(1);
    let log = bench.ask(face(1, SEEN));
    // На екран — раніше, ніж на диск.
    assert_eq!(log, ["get face 1", "face 1 41", "keep face 1"]);
    assert!(bench.picture == bench.server && bench.faces[&1].1 == bench.server);
    // Після пароля — без мережі.
    bench.files = Files::default();
    assert_eq!(bench.ask(face(1, SEEN)), ["face 1 41"]);
    // Фото немає чи чату не знаємо: літери лишаються.
    assert_eq!(bench.ask(face(9, SEEN)), ["no face 9 Gone"]);
    // Немає де лишити — однаково на екрані.
    bench.faces.insert(2, (7, Vec::new()));
    bench.full = true;
    assert_eq!(bench.ask(face(2, SEEN)), ["get face 2", "face 2 7"]);
}

/// Список чатів не має ні засипати сервер, ні забрати місця в картинок.
#[test]
fn only_two_faces_travel_at_once() {
    let mut bench = bench(100);
    bench.offline = true;
    for chat in 1..=3 {
        bench.files.ask(face(chat, SEEN), 0);
        // Удруге про того самого — те саме прохання.
        bench.files.ask(face(chat, SEEN), 0);
    }
    assert_eq!(bench.run(), ["ask", "ask"]);
    bench.shelf.insert(5, (true, false, false, None));
    assert_eq!(bench.ask(show(5)), ["ask"]);
    // Першими — ті, кого просили останніми: вони на екрані зараз.
    let log = bench.answer();
    assert_eq!(log, ["get face 3", "face 3 41", "keep face 3", "ask"]);
    let log = bench.answer();
    assert_eq!(log, ["get face 2", "face 2 41", "keep face 2"]);
    // Дуже довгий список забуває тих, хто вже давно поза екраном.
    let mut bench = self::bench(100);
    for chat in 1..=100 {
        bench.files.ask(face(chat, SEEN), 0);
    }
    let log = bench.run();
    let busy = log.iter().filter(|line| line.ends_with("Busy")).count();
    assert_eq!(busy, 36);
    assert!(log.contains(&"face 100 41".into()) && !log.contains(&"face 36 41".into()));
}

/// Роздуті до межі фото переповнили б чергу до UI, якби ядро не чекало, доки він прочитає.
#[test]
fn a_face_waits_for_the_window() {
    let mut bench = bench(1);
    bench.busy = true;
    assert_eq!(bench.ask(face(1, SEEN)), [""; 0]);
    bench.busy = false;
    assert_eq!(bench.run(), ["get face 1", "face 1 41", "keep face 1"]);
}

#[test]
fn nobody_is_fetched_without_a_tap() {
    let mut bench = bench(3);
    bench.manual = true;
    bench.faces.insert(3, (PHOTO, bytes(50)));
    assert_eq!(bench.ask(face(1, SEEN)), ["no face 1 Off"]);
    // Своє — показуємо: сервера це не стосується.
    assert_eq!(bench.ask(face(3, SEEN)), ["face 3 41"]);
    let log = bench.ask(face(1, Need::Tapped));
    assert_eq!(log, ["get face 1", "face 1 41", "keep face 1"]);
    // Вимкнули, доки вони чекали: лишається лише те, на що людина натиснула.
    let mut bench = self::bench(4);
    bench.offline = true;
    for (chat, need) in [(1, SEEN), (2, Need::Tapped), (3, SEEN), (4, SEEN)] {
        bench.files.ask(face(chat, need), 0);
    }
    assert_eq!(bench.run(), ["ask", "ask"]);
    bench.manual = true;
    assert_eq!(bench.run(), ["no face 1 Off"]);
    assert_eq!(bench.answer()[..2], ["get face 4", "face 4 41"]);
}

#[test]
fn a_pause_is_for_everyone() {
    let mut bench = bench(3);
    bench.flood = true;
    assert_eq!(bench.ask(face(1, SEEN)), ["get face 1"]);
    // Сервер просив зачекати: нових запитів немає ні про чати, ні про фото.
    bench.shelf.insert(5, (true, false, false, None));
    assert!(bench.ask(face(2, SEEN)).is_empty() && bench.ask(show(5)).is_empty());
    let wait = bench.files.deadline().unwrap() - Instant::now();
    assert!(wait > Duration::from_secs(8) && wait <= Duration::from_secs(9));
    bench.flood = false;
    bench.files.calm = Some(Instant::now());
    let log = bench.run();
    assert!(log.contains(&"face 2 41".into()) && !log.contains(&"face 1 41".into()));
}

/// Строк, який минув, а місця немає: головний цикл не має крутитись, доки воно з'явиться.
#[test]
fn a_past_pause_does_not_wake_anyone() {
    let mut bench = bench(3);
    bench.offline = true;
    for chat in 1..=3 {
        bench.files.ask(face(chat, SEEN), 0);
    }
    assert_eq!(bench.run(), ["ask", "ask"]);
    let waiting = &mut bench.files.faces.fetches;
    assert_eq!(waiting.len(), 1);
    waiting[0].again = Some(Instant::now());
    assert!(bench.files.deadline().is_some());
    assert!(bench.run().is_empty());
    assert!(bench.files.deadline().is_none() && bench.files.faces.fetches.len() == 1);
}

/// «Очистити» й пізнє фото не розминаються: на екрані воно є, у сховищі — ні.
#[test]
fn a_cleared_storage_gets_no_late_face() {
    let mut bench = bench(1);
    bench.offline = true;
    assert_eq!(bench.ask(face(1, SEEN)), ["ask"]);
    bench.files.forget_copies(&[CacheKind::Photos]);
    assert!(bench.files.faces.coming.values().all(|fetch| !fetch.vain));
    bench.files.forget_copies(&[CacheKind::Faces]);
    assert_eq!(bench.answer(), ["get face 1", "face 1 41"]);
    // Чужий акаунт на екрані: про фото цього вже ніхто не чекає.
    bench.faces.insert(2, (PHOTO, Vec::new()));
    assert_eq!(bench.ask(face(2, SEEN)), ["ask"]);
    bench.files.leave();
    assert_eq!(bench.answer(), ["get face 2"]);
}

/// Сервер віддає те, що надіслала людина: завелике чи порожнє не береться.
#[test]
fn a_face_has_a_size() {
    for (len, ok) in [(SMALL_MAX, true), (SMALL_MAX + 1, false), (0, false)] {
        let mut bench = bench(1);
        bench.server = vec![1; len];
        let log = bench.ask(face(1, SEEN));
        assert_eq!(log.contains(&"face 1 41".into()), ok);
        assert_eq!(log.contains(&"no face 1 Unreadable".into()), !ok);
    }
}
