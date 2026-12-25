//! Закриті розмови, які UI тримає в пам'яті: стерте мусить зникнути й там.

use kg_ipc::WarmNews;

use super::super::held::HELD_MAX;
use super::*;

const fn forget(chat: i64, topic: i32) -> ToUi {
    ToUi::Warm(WarmNews::Forget { chat, topic })
}

fn edited(chat: i64, id: i32) -> Change {
    let mut row = row(chat, id);
    row.text = "інакше".into();
    row.edited = true;
    Change::Edited(row)
}

fn gone(ids: &[i32]) -> Change {
    Change::Deleted {
        channel: None,
        ids: ids.to_vec(),
    }
}

/// Розмову відкрили й закрили: копія лишилась у UI.
fn closed() -> Base {
    let mut base = base();
    base.filled(PERSON, 1..11, 10);
    base.filled(GROUP, 20..31, 30);
    base.ask(open(PERSON, 0));
    base.ask(Ask::Close);
    base
}

#[test]
fn what_is_deleted_leaves_a_closed_chat_too() {
    let mut base = closed();
    let told = base.apply(vec![gone(&[5, 25])]).tell;
    let ids = vec![5];
    // Про чат, якого не відкривали, — нічого.
    assert!(told == [ToUi::Gone { chat: PERSON, ids }]);
    // І коли на екрані вже інший.
    base.ask(open(GROUP, 0));
    let told = base.apply(vec![gone(&[6, 26])]).tell;
    for (chat, id) in [(PERSON, 6), (GROUP, 26)] {
        assert!(told.contains(&ToUi::Gone {
            chat,
            ids: vec![id]
        }));
    }
}

#[test]
fn what_expires_leaves_a_closed_chat_too() {
    let mut base = base();
    base.filled(PERSON, 1..11, 10);
    let mut short = row(PERSON, 11);
    short.expires = Some(NOW + 5);
    base.apply(vec![Change::New(short)]);
    base.ask(open(PERSON, 0));
    base.ask(Ask::Close);
    let mut chats = base.db.chats(1, base.ring.as_ref());
    let (answer, next) = base.book.expire(&mut chats, NOW).unwrap();
    assert!(answer.tell.is_empty() && next == Some(NOW + 5));
    let (answer, _) = base.book.expire(&mut chats, NOW + 5).unwrap();
    let ids = vec![11];
    assert!(answer.tell == [ToUi::Gone { chat: PERSON, ids }]);
}

/// Уривок стертого лежить і у відповіді на нього: копії з ним не лишаємо.
#[test]
fn an_answer_to_what_is_deleted_takes_the_copy_along() {
    let mut base = base();
    base.filled(PERSON, 1..11, 10);
    let mut answer = row(PERSON, 11);
    answer.reply = Some(4);
    base.apply(vec![Change::New(answer)]);
    base.ask(open(PERSON, 0));
    base.ask(Ask::Close);
    // На це ніхто не відповідав.
    let ids = vec![5];
    assert!(base.apply(vec![gone(&[5])]).tell == [ToUi::Gone { chat: PERSON, ids }]);
    assert!(base.apply(vec![gone(&[4])]).tell == [forget(PERSON, 0)]);
}

#[test]
fn an_answer_on_the_screen_loses_the_excerpt_too() {
    let mut base = base();
    base.filled(PERSON, 1..11, 10);
    let mut answer = row(PERSON, 11);
    answer.reply = Some(4);
    base.apply(vec![Change::New(answer)]);
    let excerpt = |answer: &Answer| {
        let told = messages(answer).into_iter();
        let reply = told.filter(|m| m.id == 11).find_map(|m| m.reply.clone());
        reply.map(|reply| (reply.content.is_some(), reply.text))
    };
    base.ask(open(PERSON, 0));
    let told = base.apply(vec![edited(PERSON, 4)]);
    assert_eq!(excerpt(&told), Some((true, "інакше".into())));
    let told = base.apply(vec![gone(&[4])]);
    assert_eq!(excerpt(&told), Some((false, String::new())));
}

/// Тексту закритої розмови ядро не шле, лише велить забути — раз.
#[test]
fn a_changed_chat_is_forgotten_and_not_shown() {
    let mut base = closed();
    assert!(base.apply(vec![edited(PERSON, 4)]).tell == [forget(PERSON, 0)]);
    assert!(
        base.apply(vec![edited(PERSON, 4), gone(&[5])])
            .tell
            .is_empty()
    );
}

#[test]
fn news_after_the_end_do_not_spoil_the_copy() {
    let mut base = closed();
    let told = base.apply(vec![Change::New(row(PERSON, 11))]).tell;
    assert!(told.is_empty());
    assert!(base.apply(vec![edited(PERSON, 4)]).tell == [forget(PERSON, 0)]);
}

#[test]
fn a_chat_that_is_gone_is_forgotten() {
    let mut base = closed();
    assert!(base.apply(vec![Change::Left(PERSON)]).tell == [forget(PERSON, 0)]);

    let mut base = closed();
    let told = base.apply(vec![Change::Forget(None)]).tell;
    assert!(told.contains(&forget(PERSON, 0)));

    // UI міг закрити чат, про який це саме кажуть як про відкритий.
    let mut base = closed();
    base.ask(open(GROUP, 0));
    let told = base.apply(vec![Change::Left(GROUP)]).tell;
    assert!(told.contains(&forget(GROUP, 0)));
}

/// Знову відкрита розмова — не закрита: про неї каже відповідь.
#[test]
fn an_opened_chat_is_not_held() {
    let mut base = closed();
    base.ask(open(PERSON, 0));
    let told = base.apply(vec![edited(PERSON, 4)]).tell;
    assert!(!told.contains(&forget(PERSON, 0)) && told.len() == 1);
}

/// З розмови пішли раніше, ніж дійшла відповідь: у UI лишилось усе, що він мав до неї.
#[test]
fn a_chat_left_at_once_is_followed_as_before() {
    for again in 0..3 {
        let mut base = base();
        base.filled(PERSON, 1..301, 300);
        base.ask(open(PERSON, 0));
        let (chat, newer) = (PERSON, false);
        for _ in 0..3 {
            let from = base.book.open.as_ref().unwrap().first;
            base.ask(Ask::Page { chat, from, newer });
        }
        let first = i32::try_from(base.book.open.as_ref().unwrap().first).unwrap();
        base.ask(Ask::Close);
        for _ in 0..again {
            base.ask(open(PERSON, 0));
            base.ask(Ask::Close);
        }
        let told = base.apply(vec![edited(PERSON, first)]).tell;
        assert!(told == [forget(PERSON, 0)], "{again}");
    }
}

/// За чим ядро не стежить, того UI не тримає.
#[test]
fn the_oldest_chat_is_forgotten_when_there_are_too_many() {
    let mut base = base();
    let mut told = Vec::new();
    for chat in (1..).take(HELD_MAX + 1) {
        // Номери повідомлень в особистих чатах — одні на акаунт.
        let first = chat * 10;
        base.apply(vec![peer(chat.into(), ChatKind::Person, 0)]);
        base.filled(chat.into(), first..first + 2, first + 1);
        told.extend(base.ask(open(chat.into(), 0)).tell);
        told.extend(base.ask(Ask::Close).tell);
    }
    told.retain(|told| matches!(told, ToUi::Warm(_)));
    assert!(told == [forget(1, 0)]);
}
