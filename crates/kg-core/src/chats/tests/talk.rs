//! Теми, папки, закріплене, пересилання й чернетки.

use kg_ipc::{
    Bare, ChatAct, ChatPrefs, DraftInfo, FolderAsk, FolderList, MarkKind, Numbers, PinAct, PinList,
    Places, TalkAsk, TalkNews, TopicAct, TopicList, TypingAct, TypingInfo, WarmNews, folder_bits,
};
use kg_store::chats::{Draft, Folder, GENERAL, Hush, Rings, Topic, folder_flags, topic_flags};

use super::*;
use crate::net::{self, TalkWork, TopicEdit};

const FORUM: i64 = -1_000_000_000_009;
const RIGHTS: u32 = peer_flags::WRITE | peer_flags::FORUM | peer_flags::TOPICS;

const fn room(topic: i32) -> Room {
    Room { chat: FORUM, topic }
}

fn topic(id: i32, top: i32, unread: u32, flags: u32) -> Change {
    Change::Topic(Topic {
        room: room(id),
        title: format!("Тема {id}"),
        color: 1,
        icon: 0,
        flags,
        top,
        read_in: 0,
        read_out: 0,
        unread,
        stirs: Stirs::default(),
        pinned: false,
        muted: None,
    })
}

fn said(topic: i32, id: i32) -> Row {
    Row {
        topic,
        ..row(FORUM, id)
    }
}

/// Група з темами «General» і 4; у четвертій — 5 і 7, у «General» — 6.
fn forum(flags: u32) -> Base {
    let mut base = base();
    base.apply(vec![
        peer(FORUM, ChatKind::Group, flags),
        Change::Top(said(4, 7)),
        dialog(FORUM, 7, 0, 3),
        topic(GENERAL, 6, 1, 0),
        topic(4, 7, 2, 0),
        Change::Topics {
            chat: FORUM,
            all: vec![GENERAL, 4],
        },
        Change::Page {
            room: FORUM.into(),
            lo: 0,
            next: 8,
            messages: vec![said(4, 5), said(0, 6), said(4, 7)],
        },
        Change::AllPinned {
            chat: FORUM,
            messages: Vec::new(),
        },
    ]);
    base
}

fn talk(base: &mut Base, ask: TalkAsk<'_>) -> Answer {
    base.ask(ask.into())
}

fn news(answer: &Answer) -> Vec<&TalkNews> {
    let told = answer.tell.iter().filter_map(|told| match told {
        ToUi::Talk(news) => Some(news),
        _ => None,
    });
    told.collect()
}

fn topics(answer: &Answer) -> &TopicList {
    let mut all = news(answer).into_iter().filter_map(|news| match news {
        TalkNews::Topics(list) => Some(list),
        _ => None,
    });
    all.next().unwrap()
}

fn folders(answer: &Answer) -> Option<&FolderList> {
    news(answer).into_iter().find_map(|news| match news {
        TalkNews::Folders(list) => Some(list),
        _ => None,
    })
}

fn pins(answer: &Answer) -> Option<&PinList> {
    news(answer).into_iter().find_map(|news| match news {
        TalkNews::Pins(list) => Some(list),
        _ => None,
    })
}

fn drafts(answer: &Answer) -> Vec<&DraftInfo> {
    let found = news(answer).into_iter().filter_map(|news| match news {
        TalkNews::Draft(draft) => Some(draft),
        _ => None,
    });
    found.collect()
}

fn info(answer: &Answer) -> &ChatInfo {
    let found = answer.tell.iter().find_map(|told| match told {
        ToUi::Chat(info) => Some(info),
        _ => None,
    });
    found.unwrap()
}

fn work(answer: &Answer) -> &TalkWork {
    let [Work::Talk(work)] = plain(answer)[..] else {
        panic!();
    };
    work
}

const fn opened(topic: i32) -> TalkAsk<'static> {
    let (chat, at) = (FORUM, 0);
    TalkAsk::OpenTopic { chat, topic, at }
}

#[test]
fn a_topic_shows_only_its_own_messages() {
    let mut base = forum(RIGHTS);
    let answer = talk(&mut base, opened(4));
    let shown = history(&answer);
    assert_eq!((shown.topic, ids(&shown.messages)), (4, vec![5, 7]));
    let about = info(&answer);
    assert!(about.forum && about.unread == 2);
    assert_eq!(about.topic.as_ref().unwrap().title, "Тема 4");
    // Без теми — «General»: цілою таку групу не показуємо.
    let answer = base.ask(open(FORUM, 0));
    assert_eq!((history(&answer).topic, info(&answer).unread), (GENERAL, 1));
    assert_eq!(ids(&history(&answer).messages), [6]);

    // Нове в сусідній темі сюди не потрапляє, а своє — так.
    let answer = base.apply(vec![Change::New(said(4, 8))]);
    assert!(messages(&answer).is_empty());
    let answer = base.apply(vec![Change::New(said(0, 9))]);
    let told = messages(&answer);
    assert_eq!((told.len(), told[0].id, told[0].topic), (1, 9, GENERAL));
}

#[test]
fn reading_a_topic_is_told_about_the_topic() {
    let mut base = forum(RIGHTS);
    talk(&mut base, opened(4));
    let read = |chat, id| Ask::Read { chat, id };
    let answer = base.ask(read(FORUM, 7));
    let upto = 7;
    assert!(
        answer.works
            == [Work::Read {
                room: room(4),
                upto
            }]
    );
    assert_eq!(info(&answer).unread, 0);
    // Чиї повідомлення прочитано в групі, якої не відкрито, невідомо.
    base.ask(Ask::Close);
    assert!(base.ask(read(FORUM, 7)).works.is_empty());
}

#[test]
fn a_letter_goes_to_the_open_topic_and_not_to_a_closed_one() {
    let mut base = forum(RIGHTS);
    let write = |topic| Ask::Send {
        room: room(topic),
        reply: ReplyTo::default(),
        quiet: false,
        text: "лист".into(),
        marks: Vec::new(),
    };
    let answer = base.ask(write(4));
    assert!(matches!(&answer.works[..], [Work::Send(out)] if out.topic == 4));
    let answer = base.ask(write(0));
    assert!(matches!(&answer.works[..], [Work::Send(out)] if out.topic == GENERAL));

    base.apply(vec![topic(4, 7, 0, topic_flags::CLOSED)]);
    let forbidden = Some(ChatRefusal::Forbidden);
    assert_eq!(refusal(&base.ask(write(4))), forbidden);
    assert!(!info(&talk(&mut base, opened(4))).can_write);
    // Закриту пишуть її автор і ті, хто керує темами.
    let own = topic_flags::CLOSED | topic_flags::MINE;
    base.apply(vec![topic(4, 7, 0, own)]);
    assert_eq!(base.ask(write(4)).works.len(), 1);
}

#[test]
fn an_erased_topic_closes() {
    let mut base = forum(RIGHTS);
    talk(&mut base, opened(4));
    let answer = base.apply(vec![Change::TopicGone(room(4))]);
    assert_eq!(refusal(&answer), Some(ChatRefusal::Gone));
    assert!(base.book.open.is_none());
    // А щойно створена, про яку ще не розповіли, — відкривається й перепитує.
    let answer = talk(&mut base, opened(9));
    assert_eq!(refusal(&answer), None);
    let peek = TalkWork::TopicPeek(vec![room(9)]);
    assert!(answer.works.contains(&Work::Talk(peek)));
}

/// Закрита тема зникла — копію геть; а закрита група без теми — під тим номером, який знає UI.
#[test]
fn a_closed_topic_is_forgotten_with_its_topic() {
    let forgets = |answer: &Answer, topic| {
        answer
            .tell
            .contains(&ToUi::Warm(WarmNews::Forget { chat: FORUM, topic }))
    };
    let mut base = forum(RIGHTS);
    talk(&mut base, opened(4));
    base.ask(open(FORUM, 0));
    base.ask(Ask::Close);
    let answer = base.apply(vec![Change::TopicGone(room(4))]);
    assert!(forgets(&answer, 4) && !forgets(&answer, 0));
    let answer = base.apply(vec![Change::Left(FORUM)]);
    assert!(forgets(&answer, 0) && !forgets(&answer, GENERAL));
}

#[test]
fn the_list_of_topics_follows_the_changes() {
    let mut base = forum(RIGHTS | peer_flags::ALL_TOPICS);
    let ask = |count| TalkAsk::Topics {
        chat: FORUM,
        first: 0,
        count,
    };
    let answer = talk(&mut base, ask(50));
    let list = topics(&answer);
    assert!(!list.loading && list.can_create && list.can_manage);
    let seen: Vec<_> = list.rows.iter().map(|r| (r.info.topic, r.unread)).collect();
    assert_eq!(seen, [(4, 2), (GENERAL, 1)]);
    assert!(answer.works.is_empty());

    let answer = base.apply(vec![Change::New(said(0, 8))]);
    let first = &topics(&answer).rows[0];
    assert_eq!(
        (first.info.topic, first.text.as_str()),
        (GENERAL, "текст 8")
    );
    // Втрачено різницю: список треба завантажити знову.
    let answer = base.apply(vec![Change::Forget(Some(FORUM))]);
    assert!(topics(&answer).loading);
    let load = Work::Talk(TalkWork::Topics(FORUM));
    assert!(answer.works.contains(&load));
    assert!(base.all_unanswered().contains(&load));
    // Список закрито — і зміни більше не цікаві.
    talk(&mut base, ask(0));
    let answer = base.apply(vec![topic(4, 7, 0, 0)]);
    assert!(news(&answer).is_empty() && base.all_unanswered().is_empty());

    let ask = TalkAsk::Topics {
        chat: PERSON,
        first: 0,
        count: 5,
    };
    assert_eq!(refusal(&talk(&mut base, ask)), Some(ChatRefusal::Gone));
}

#[test]
fn topics_are_changed_by_those_who_may() {
    let act = |base: &mut Base, topic, act| {
        let chat = FORUM;
        let answer = talk(base, TalkAsk::Topic { chat, topic, act });
        refusal(&answer).map_or_else(|| Ok(work(&answer).clone()), Err)
    };
    let create = TopicAct::Create {
        title: " Збори\n",
        color: 1,
        icon: 0,
    };
    let forbidden = Err(ChatRefusal::Forbidden);
    let mut base = forum(peer_flags::WRITE | peer_flags::FORUM);
    for (topic, what) in [
        (0, create),
        (4, TopicAct::Close(true)),
        (4, TopicAct::Pin(true)),
        (4, TopicAct::Delete),
        (GENERAL, TopicAct::Hide(true)),
    ] {
        assert!(act(&mut base, topic, what) == forbidden);
    }
    // Свою тему міняє й звичайний учасник, але не закріплює.
    base.apply(vec![topic(4, 7, 0, topic_flags::MINE)]);
    assert!(act(&mut base, 4, TopicAct::Close(true)).is_ok());
    assert!(act(&mut base, 4, TopicAct::Pin(true)) == forbidden);

    let all = peer_flags::ALL_TOPICS | peer_flags::DELETE;
    let mut base = forum(RIGHTS | all);
    let made = act(&mut base, 0, create);
    let Ok(TalkWork::Topic {
        edit: TopicEdit::Create { title, random, .. },
        ..
    }) = made
    else {
        panic!();
    };
    assert!(title == "Збори" && random != 0);
    for (topic, what) in [
        (4, TopicAct::Pin(true)),
        (4, TopicAct::Delete),
        (GENERAL, TopicAct::Hide(true)),
    ] {
        assert!(act(&mut base, topic, what).is_ok());
    }
    // «General» не видалити, а решту — не сховати.
    assert!(act(&mut base, GENERAL, TopicAct::Delete) == forbidden);
    assert!(act(&mut base, 4, TopicAct::Hide(true)) == forbidden);
    let gone = Err(ChatRefusal::Gone);
    assert!(act(&mut base, 77, TopicAct::Close(true)) == gone);
    let nameless = TopicAct::Rename {
        title: " ",
        icon: 0,
    };
    assert!(act(&mut base, 4, nameless) == Err(ChatRefusal::Failed));
}

fn save<'a>(id: i32, local: bool, title: &'a str, chats: &'a [u8]) -> TalkAsk<'a> {
    TalkAsk::Folders(FolderAsk::Save {
        id,
        local,
        flags: 0,
        title,
        emoticon: "",
        chats: Places::new(chats).unwrap(),
    })
}

#[test]
fn a_local_folder_never_reaches_the_server() {
    let mut base = base();
    base.filled(PERSON, 1..4, 1);
    base.filled(GROUP, 1..3, 2);
    let answer = talk(&mut base, TalkAsk::Folders(FolderAsk::Watch));
    assert!(folders(&answer).unwrap().folders.is_empty());

    let chats = Places::pack(&[(PERSON, 0)]);
    let answer = talk(&mut base, save(0, true, "Своя", &chats));
    assert!(answer.works.is_empty());
    let [folder] = folders(&answer).unwrap().folders.as_slice() else {
        panic!();
    };
    let id = folder.id;
    assert!(id < 0 && folder.title == "Своя" && folder.unread == 1);
    // Закріпити в ній чат — теж справа цього пристрою.
    let view = ChatView::Folder(id);
    let (chat, on) = (GROUP, true);
    let answer = talk(&mut base, TalkAsk::Arrange(ChatAct::Pin { view, chat, on }));
    assert!(answer.works.is_empty() && answer.list);
    let (first, count) = (0, 10);
    let answer = base.ask(Ask::List { view, first, count });
    let ToUi::Chats(list) = &answer.tell[0] else {
        panic!();
    };
    let rows: Vec<_> = list.rows.iter().map(|r| (r.chat, r.pinned)).collect();
    assert_eq!(
        (list.view, rows),
        (view, vec![(GROUP, true), (PERSON, false)])
    );
    // Про лічильники кажемо, лише коли вони інші.
    let read = base.ask(Ask::Read {
        chat: PERSON,
        id: 3,
    });
    assert_eq!(folders(&read).unwrap().folders[0].unread, 0);
    assert!(folders(&base.apply(vec![Change::New(row(GROUP, 3))])).is_some());
    let mut own = row(GROUP, 4);
    own.out = true;
    assert!(folders(&base.apply(vec![Change::New(own)])).is_none());

    let answer = talk(&mut base, TalkAsk::Folders(FolderAsk::Delete(id)));
    assert!(answer.works.is_empty());
    assert!(folders(&answer).unwrap().folders.is_empty());

    // Список папок мусить улізти в один кадр, а рахувати ці нікому, крім нас.
    for _ in 0..100 {
        talk(&mut base, save(0, true, "Своя", &chats));
    }
    let refused = |answer: &Answer| {
        let why = answer.tell.iter().find_map(|told| match told {
            ToUi::ChatRefused { why, .. } => Some(*why),
            _ => None,
        });
        why == Some(ChatRefusal::TooMany)
    };
    assert!(refused(&talk(&mut base, save(0, true, "Зайва", &chats))));
    let many: Vec<(i64, i32)> = (1..=1000).map(|chat| (chat, 0)).collect();
    let many = Places::pack(&many);
    assert!(!refused(&talk(&mut base, save(-1, true, "Повна", &many))));
    let view = ChatView::Folder(-1);
    let (chat, on) = (GROUP, true);
    let pin = TalkAsk::Arrange(ChatAct::Pin { view, chat, on });
    assert!(refused(&talk(&mut base, pin)));
}

#[test]
fn a_shared_folder_changes_at_once_and_goes_to_the_server() {
    let mut base = base();
    base.filled(PERSON, 1..4, 1);
    base.filled(GROUP, 1..4, 1);
    let folder = |id, title: &str| Folder {
        color: None,
        id,
        title: title.into(),
        emoticon: String::new(),
        flags: folder_flags::BOTS,
        tl: vec![9],
        chats: vec![(PERSON, 0)],
    };
    talk(&mut base, TalkAsk::Folders(FolderAsk::Watch));
    base.apply(vec![Change::Folders(vec![
        folder(0, ""),
        folder(2, "Робота"),
    ])]);
    let chats = Places::pack(&[(PERSON, 0)]);
    let answer = talk(&mut base, save(2, false, "Дім", &chats));
    let TalkWork::Folder(asked) = work(&answer) else {
        panic!();
    };
    assert_eq!(
        (asked.id, asked.title.as_str(), asked.tl.as_slice()),
        (2, "Дім", &[9][..])
    );
    assert_eq!(folders(&answer).unwrap().folders[1].title, "Дім");
    // Друга зміна йде від першої, хоч сервер на ту ще не відповів.
    let (view, chat, on) = (ChatView::Folder(2), GROUP, true);
    let add = TalkAsk::Arrange(ChatAct::Pin { view, chat, on });
    let answer = talk(&mut base, add);
    let TalkWork::Folder(asked) = work(&answer) else {
        panic!();
    };
    assert_eq!((asked.title.as_str(), asked.chats.len()), ("Дім", 2));
    // Нова — під найменшим вільним номером.
    let answer = talk(&mut base, save(0, false, "Ще", &chats));
    assert!(matches!(work(&answer), TalkWork::Folder(new) if new.id == 3 && new.tl.is_empty()));
    let answer = talk(&mut base, save(0, false, "І ще", &chats));
    assert!(matches!(work(&answer), TalkWork::Folder(new) if new.id == 4));
    let answer = talk(&mut base, TalkAsk::Folders(FolderAsk::Delete(4)));
    assert!(work(&answer) == &TalkWork::FolderGone(4));
    assert_eq!(folders(&answer).unwrap().folders.len(), 3);
    for (title, chats, why) in [
        ("", chats.as_slice(), ChatRefusal::Failed),
        ("Порожня", &[][..], ChatRefusal::Failed),
        ("Задовга назва", chats.as_slice(), ChatRefusal::TooLong),
    ] {
        let answer = talk(&mut base, save(0, false, title, chats));
        assert_eq!(refusal(&answer), Some(why), "{title}");
    }
    // Свої папки між серверними сервера не стосуються.
    talk(&mut base, save(0, true, "Своя", &chats));
    let order = |base: &mut Base, ids: &[i64]| {
        let ids = Numbers::pack(ids);
        let ids = Numbers::new(&ids).unwrap();
        talk(base, TalkAsk::Folders(FolderAsk::Order(ids)))
    };
    let answer = order(&mut base, &[0, -1, 2, 3]);
    assert!(answer.works.is_empty());
    let places: Vec<_> = folders(&answer)
        .unwrap()
        .folders
        .iter()
        .map(|f| f.id)
        .collect();
    assert_eq!(places, [0, -1, 2, 3]);
    let answer = order(&mut base, &[2, 0, -1, 3]);
    assert!(work(&answer) == &TalkWork::FolderOrder(vec![2, 0, -1, 3]));
}

#[test]
fn a_question_does_not_replace_a_choice() {
    use crate::chats::search::Seek;
    let prefs = ChatPrefs {
        confirm: true,
        for_all: true,
        previews: false,
    };
    let choice = || Talking::Prefs(Some(prefs));
    let question = || Talking::Prefs(None);
    assert!(choice().replaces(&question()) && choice().replaces(&choice()));
    assert!(question().replaces(&question()) && !question().replaces(&choice()));
    let more = || Talking::Search(Seek::More(1));
    let stop = || Talking::Search(Seek::Stop);
    assert!(more().replaces(&more()) && !more().replaces(&stop()));
    assert!(stop().replaces(&more()));
}

#[test]
fn the_flags_of_a_folder_mean_the_same_everywhere() {
    use folder_flags as store;
    for (ipc, store) in [
        (folder_bits::NO_MUTED, store::NO_MUTED),
        (folder_bits::NO_READ, store::NO_READ),
        (folder_bits::NO_ARCHIVED, store::NO_ARCHIVED),
        (folder_bits::SHARED, store::SHARED),
        (folder_bits::CONTACTS, store::CONTACTS),
        (folder_bits::STRANGERS, store::STRANGERS),
        (folder_bits::GROUPS, store::GROUPS),
        (folder_bits::BROADCASTS, store::BROADCASTS),
        (folder_bits::BOTS, store::BOTS),
    ] {
        assert_eq!(ipc, store);
    }
}

fn forward<'a>(from: i64, to: i64, bare: Bare, ids: &'a [u8]) -> TalkAsk<'a> {
    TalkAsk::Forward {
        from,
        to,
        topic: 0,
        bare,
        ids: Numbers::new(ids).unwrap(),
    }
}

#[test]
fn a_forwarded_message_waits_like_a_letter() {
    let mut base = base();
    base.filled(CHANNEL, 1..5, 4);
    base.filled(PERSON, 1..3, 2);
    let mut photo = row(CHANNEL, 5);
    photo.content = Content::Photo.code();
    base.apply(vec![Change::New(photo)]);
    base.ask(open(PERSON, 0));
    let ids = Numbers::pack(&[5, 3, 3]);
    let answer = talk(&mut base, forward(CHANNEL, PERSON, Bare::Caption, &ids));
    let sent: Vec<_> = answer
        .works
        .iter()
        .map(|work| match work {
            Work::Send(out) => (out.forward.unwrap().id, out.text.as_str(), out.chat),
            _ => panic!(),
        })
        .collect();
    // За порядком у джерелі, без повторів, а підпис знято лише з фото.
    assert_eq!(sent, [(3, "текст 3", PERSON), (5, "", PERSON)]);
    let shown = messages(&answer);
    assert!(
        shown
            .iter()
            .all(|m| m.id < 0 && m.delivery == Delivery::Pending)
    );
}

#[test]
fn the_core_knows_which_chat_is_saved() {
    const OWN: i64 = 77;
    let mut base = base();
    base.filled(PERSON, 1..5, 4);
    let ids = Numbers::pack(&[4]);
    // Доки «Збереженого» у списку немає, про відмову чує чат, звідки несли, а не папки (чат 0).
    let answer = talk(&mut base, forward(PERSON, 0, Bare::Whole, &ids));
    assert!(answer.works.is_empty());
    assert!(matches!(
        answer.tell.as_slice(),
        [ToUi::ChatRefused { chat: PERSON, why, .. }] if *why == ChatRefusal::Failed
    ));
    base.apply(vec![peer(OWN, ChatKind::Saved, peer_flags::WRITE)]);
    base.filled(OWN, 1..2, 1);
    let answer = talk(&mut base, forward(PERSON, 0, Bare::Whole, &ids));
    assert!(matches!(answer.works.as_slice(), [Work::Send(out)] if out.chat == OWN));
}

#[test]
fn what_is_protected_is_not_forwarded() {
    let mut base = base();
    base.filled(PERSON, 1..5, 4);
    base.filled(CHANNEL, 1..5, 4);
    let mut once = row(PERSON, 5);
    once.content = Content::OneTime.code();
    let mut guarded = row(PERSON, 6);
    guarded.flags = message_flags::PROTECTED;
    let mut service = row(PERSON, 7);
    service.flags = message_flags::SERVICE;
    base.apply(vec![
        Change::New(once),
        Change::New(guarded),
        Change::New(service),
    ]);
    let try_it = |base: &mut Base, from, to, id| {
        let ids = Numbers::pack(&[id]);
        let answer = talk(base, forward(from, to, Bare::Author, &ids));
        assert!(answer.works.is_empty() || refusal(&answer).is_none());
        refusal(&answer)
    };
    let forbidden = Some(ChatRefusal::Forbidden);
    for id in [5, 6, 7] {
        assert_eq!(try_it(&mut base, PERSON, PERSON, id), forbidden, "{id}");
    }
    assert_eq!(try_it(&mut base, PERSON, PERSON, 4), None);
    assert_eq!(try_it(&mut base, PERSON, CHANNEL, 4), forbidden);
    let gone = Some(ChatRefusal::Gone);
    assert_eq!(try_it(&mut base, PERSON, PERSON, 99), gone);
    base.apply(vec![peer(
        CHANNEL,
        ChatKind::Channel,
        peer_flags::PROTECTED,
    )]);
    assert_eq!(try_it(&mut base, CHANNEL, PERSON, 2), forbidden);
}

#[test]
fn a_draft_follows_its_chat() {
    let mut base = base();
    base.filled(PERSON, 1..3, 2);
    let write = |text| TalkAsk::Draft {
        chat: PERSON,
        topic: 0,
        reply: 2_i64.into(),
        marks: &[],
        text,
    };
    let answer = talk(&mut base, write("не дописав"));
    assert!(answer.list && news(&answer).is_empty());
    assert!(matches!(work(&answer), TalkWork::Draft(draft) if draft.date >= NOW));
    // Те саме вдруге — нічого.
    assert!(talk(&mut base, write("не дописав")).works.is_empty());
    let answer = base.ask(open(PERSON, 0));
    let [draft] = drafts(&answer)[..] else {
        panic!();
    };
    assert_eq!(
        (draft.text.as_str(), draft.reply),
        ("не дописав", 2_i64.into())
    );
    // На іншому пристрої дописали: відкритий чат про це знає.
    let told = |text: &str, date| {
        Change::Draft(Draft {
            quote: None,
            room: PERSON.into(),
            text: text.into(),
            marks: Vec::new(),
            reply: 0,
            date,
        })
    };
    base.apply(vec![Change::DraftTold {
        room: PERSON.into(),
        date: NOW,
    }]);
    let answer = base.apply(vec![told("дописав", NOW + 5)]);
    assert_eq!(drafts(&answer)[0].text, "дописав");
    let answer = base.apply(vec![told("", NOW + 6)]);
    assert_eq!(drafts(&answer)[0].text, "");
    // Відкритому чату кажемо й порожню: UI міг лишити в пам'яті попередню.
    assert_eq!(drafts(&base.ask(open(PERSON, 0)))[0].text, "");
}

#[test]
fn pinned_messages_belong_to_the_open_topic() {
    let rights = RIGHTS | peer_flags::PIN;
    let mut base = forum(rights);
    let answer = talk(&mut base, opened(4));
    assert!(info(&answer).can_pin && pins(&answer).is_none_or(|list| list.total == 0));
    let pinned = |ids, on| Change::PinnedMessages {
        chat: FORUM,
        ids,
        on,
    };
    let answer = base.apply(vec![pinned(vec![5, 6], true)]);
    let list = pins(&answer).unwrap();
    assert_eq!((list.topic, list.total, list.messages[0].id), (4, 1, 5));
    assert_eq!(pins(&talk(&mut base, opened(4))).unwrap().total, 1);

    let act = |base: &mut Base, id, act| {
        let chat = FORUM;
        talk(base, TalkAsk::Pin { chat, id, act })
    };
    let quiet = PinAct::Pin {
        loud: false,
        both: true,
    };
    let answer = act(&mut base, 7, quiet);
    assert!(matches!(
        work(&answer),
        TalkWork::Pin {
            id: 7,
            on: true,
            loud: false,
            ..
        }
    ));
    let answer = act(&mut base, 0, PinAct::UnpinAll);
    assert!(
        work(&answer)
            == &TalkWork::UnpinAll {
                room: room(4),
                within: Within::Topic,
            }
    );
    base.apply(vec![peer(FORUM, ChatKind::Group, RIGHTS)]);
    let forbidden = Some(ChatRefusal::Forbidden);
    assert_eq!(refusal(&act(&mut base, 7, quiet)), forbidden);
    assert_eq!(refusal(&act(&mut base, 0, PinAct::UnpinAll)), forbidden);
}

/// Теми показано одним чатом: набране лежить у «General», а видно його там, де писали.
#[test]
fn topics_shown_as_one_chat_keep_what_is_typed() {
    let mut base = forum(RIGHTS);
    base.apply(vec![Change::Flat {
        chat: FORUM,
        on: true,
    }]);
    base.ask(open(FORUM, 0));
    let typed = TalkAsk::Draft {
        chat: FORUM,
        topic: 0,
        reply: 0.into(),
        marks: &[],
        text: "для всіх",
    };
    talk(&mut base, typed);
    let shown = |answer: &Answer| {
        let [draft] = drafts(answer)[..] else {
            return None;
        };
        Some((draft.topic, draft.text.clone()))
    };
    let answer = base.ask(open(FORUM, 0));
    assert_eq!(shown(&answer), Some((0, "для всіх".into())));
    // Дописане на іншому пристрої приходить туди ж.
    let room = Room::from(FORUM);
    base.apply(vec![Change::DraftTold { room, date: NOW }]);
    let answer = base.apply(vec![Change::Draft(Draft {
        quote: None,
        room,
        text: "дописав".into(),
        marks: Vec::new(),
        reply: 0,
        date: NOW + 5,
    })]);
    assert_eq!(shown(&answer), Some((0, "дописав".into())));
}

/// Прочитане раніше, ніж сервер назвав теми, серверу кажуть, щойно вони відомі.
#[test]
fn what_is_read_before_the_topics_are_known_is_told_later() {
    let mut base = base();
    base.apply(vec![
        peer(FORUM, ChatKind::Group, RIGHTS),
        Change::Top(said(4, 7)),
        dialog(FORUM, 7, 0, 2),
        Change::Flat {
            chat: FORUM,
            on: true,
        },
        Change::Page {
            room: FORUM.into(),
            lo: 0,
            next: 8,
            messages: vec![said(4, 5), said(4, 7)],
        },
    ]);
    let answer = base.ask(open(FORUM, 0));
    let asks = |work: &Work| matches!(work, Work::Talk(TalkWork::Topics(FORUM)));
    assert!(answer.works.iter().any(asks));
    let read = Ask::Read { chat: FORUM, id: 7 };
    assert!(base.ask(read).works.is_empty());
    let named = vec![
        topic(4, 7, 2, 0),
        Change::Topics {
            chat: FORUM,
            all: vec![4],
        },
    ];
    let answer = base.apply(named.clone());
    let (room, upto) = (room(4), 7);
    let tells = |work: &Work| *work == Work::Read { room, upto };
    assert!(answer.works.iter().any(tells));
    // І лише раз.
    assert!(!base.apply(named).works.iter().any(tells));
}

#[test]
fn unknown_pins_are_asked_once() {
    let mut base = base();
    base.apply(vec![Change::Top(row(PERSON, 1)), dialog(PERSON, 1, 1, 0)]);
    let ask = Work::Talk(TalkWork::Pins(PERSON));
    assert!(base.ask(open(PERSON, 0)).works.contains(&ask));
    base.apply(vec![Change::AllPinned {
        chat: PERSON,
        messages: Vec::new(),
    }]);
    assert!(!base.ask(open(PERSON, 0)).works.contains(&ask));
}

#[test]
fn typing_names_the_person_only_where_it_matters() {
    let mut base = forum(RIGHTS);
    base.filled(PERSON, 1..3, 2);
    let mut typing = |chat: i64| {
        let room = chat.into();
        let (who, act) = (PERSON, TypingAct::Voice);
        let answer = base.told(vec![Told::Typing { room, who, act }]);
        match news(&answer)[..] {
            [TalkNews::Typing(TypingInfo { topic, name, .. })] => Some((*topic, name.clone())),
            _ => None,
        }
    };
    assert_eq!(typing(PERSON), Some((0, String::new())));
    assert_eq!(typing(FORUM), Some((GENERAL, "Чат 5".into())));
    // Чату, якого в списку немає, людина не побачить.
    assert_eq!(typing(CHANNEL), None);
}

#[test]
fn formatting_stays_on_its_words() {
    let mark = |start, len| Mark::plain(MarkKind::Bold, start, len);
    let clean = |text: &str, marks: Vec<Mark>| {
        let (bytes, _) = pack(text, marks);
        let (text, bytes) = super::clean(text, &bytes, TEXT_MAX).unwrap();
        let marks = unpack(&text, &bytes).unwrap();
        (text, marks)
    };
    // Пробіли на початку зникли — мітки зсунулись; з кінця — вкоротились.
    let (text, marks) = clean(" \n😀слово  ", vec![mark(4, 5), mark(0, 11)]);
    assert_eq!(text, "😀слово");
    assert!(marks == [mark(0, 7), mark(2, 5)]);
    // Мітка на самих пробілах зникає, а знайдене сервером він знайде знову.
    let found = Mark::plain(MarkKind::Url, 2, 3);
    assert!(clean("  abc", vec![mark(0, 2), found]).1.is_empty());
}

#[test]
fn a_spoiler_is_never_quoted() {
    let mut base = base();
    base.filled(PERSON, 1..3, 2);
    let mut secret = row(PERSON, 3);
    let spoiler = Mark::plain(MarkKind::Spoiler, 0, 5);
    secret.marks = pack(&secret.text, vec![spoiler]).0;
    let mut answered = row(PERSON, 4);
    answered.reply = Some(3);
    base.apply(vec![Change::New(secret)]);
    let (view, first, count) = (ChatView::All, 0, 9);
    let answer = base.ask(Ask::List { view, first, count });
    let ToUi::Chats(list) = &answer.tell[0] else {
        panic!();
    };
    assert_eq!(list.rows[0].text, "▒▒▒▒▒ 3");
    base.apply(vec![Change::New(answered)]);
    let answer = base.ask(open(PERSON, 0));
    let shown = &history(&answer).messages;
    assert_eq!(shown[3].reply.as_ref().unwrap().text, "▒▒▒▒▒ 3");
    // У самому повідомленні схованим його показує UI: текст і мітка — поруч.
    assert_eq!(
        (shown[2].text.as_str(), shown[2].marks.len()),
        ("текст 3", 1)
    );
}

#[test]
fn a_draft_in_the_list_hides_what_a_spoiler_hides() {
    let mut base = base();
    base.filled(PERSON, 1..3, 2);
    let text = "вбивця — Джон";
    let (marks, _) = pack(text, vec![Mark::plain(MarkKind::Spoiler, 9, 4)]);
    let typed = TalkAsk::Draft {
        chat: PERSON,
        topic: 0,
        reply: 0_i64.into(),
        marks: &marks,
        text,
    };
    talk(&mut base, typed);
    let (view, first, count) = (ChatView::All, 0, 9);
    let answer = base.ask(Ask::List { view, first, count });
    let ToUi::Chats(list) = &answer.tell[0] else {
        panic!();
    };
    assert_eq!(list.rows[0].draft, "вбивця — ▒▒▒▒");
}

fn seek(base: &mut Base, chat: i64, query: &str) -> Answer {
    let filter = kg_ipc::SearchFilter::All;
    let ask = kg_ipc::SearchAsk::Start {
        search: 5,
        chat,
        topic: 0,
        filter,
        query,
    };
    talk(base, TalkAsk::Search(ask))
}

fn found(answer: &Answer) -> &kg_ipc::Found {
    let mut all = news(answer).into_iter().filter_map(|news| match news {
        TalkNews::Found(found) => Some(found),
        _ => None,
    });
    all.next().unwrap()
}

#[test]
fn own_chats_are_found_at_once_and_the_rest_later() {
    let mut base = base();
    base.filled(PERSON, 1..3, 2);
    let friend = 77;
    let contact = peer(friend, ChatKind::Person, peer_flags::CONTACT);
    let answer = seek(&mut base, 0, "ЧАТ");
    let list = found(&answer);
    let known: Vec<_> = list.chats.iter().map(|c| (c.chat, c.known)).collect();
    assert!(list.loading && known == [(PERSON, true)]);
    assert!(matches!(work(&answer), TalkWork::Search(_)));
    // Контакти прийшли, поки шукали.
    base.apply(vec![contact]);
    let answer = base.told(vec![Told::Contacts]);
    assert_eq!(found(&answer).chats[0].chat, friend);

    let far = -1_000_000_000_077;
    let Change::Peer(stranger) = peer(far, ChatKind::Channel, peer_flags::HIDDEN) else {
        panic!();
    };
    let mut hit = row(far, 9);
    hit.text = "текст із словом «чат» посередині".into();
    let mut found_there = net::Found {
        number: 5,
        more: true,
        total: Some(1),
        peers: vec![stranger],
        chats: vec![(PERSON, "own".into(), true), (far, "far".into(), false)],
        messages: vec![hit],
        ..net::Found::default()
    };
    let answer = base.told(vec![Told::Found(Box::new(found_there.clone()))]);
    let list = found(&answer);
    // Уже назване вдруге не називаємо.
    let names: Vec<_> = list
        .chats
        .iter()
        .map(|c| (c.chat, c.name.as_str()))
        .collect();
    assert_eq!(names, [(far, "far")]);
    let message = &list.messages[0];
    assert_eq!((message.chat, message.id), (far, 9));
    assert!(message.author.is_empty() && message.title == format!("Чат {far}"));
    // Ще один контакт приходить по сторінці: про наступну він забути не дає.
    base.apply(vec![peer(
        friend + 1,
        ChatKind::Person,
        peer_flags::CONTACT,
    )]);
    assert!(found(&base.told(vec![Told::Contacts])).more);
    found_there.number = 4;
    assert!(
        base.told(vec![Told::Found(Box::new(found_there))])
            .tell
            .is_empty()
    );

    // Знайдене в базу потрапляє лише відкрите, а в список — ні.
    let answer = base.ask(open(far, 0));
    assert!(info(&answer).can_join && !info(&answer).can_write);
    assert!(answer.works.contains(&Work::Peek(vec![far])));
    // Порожнє вікно каже «завантажується», а не «тут ні слова».
    let shown = history(&answer);
    assert!(shown.messages.is_empty() && !shown.start);
    assert_eq!(asked_page(&answer).room, far.into());
    let answer = base.apply(vec![page(far, 0, 10, 9..10)]);
    assert_eq!(history(&answer).messages.len(), 1);
    let (view, first, count) = (ChatView::All, 0, 9);
    let listed = base.ask(Ask::List { view, first, count });
    assert!(matches!(&listed.tell[0], ToUi::Chats(list) if list.total == 1));
}

#[test]
fn a_stranger_joins_the_list_with_the_first_word() {
    let mut base = base();
    let ask = |base: &mut Base| {
        let (view, first, count) = (ChatView::All, 0, 9);
        let answer = base.ask(Ask::List { view, first, count });
        match &answer.tell[0] {
            ToUi::Chats(list) => list.rows.iter().map(|r| r.chat).collect::<Vec<_>>(),
            _ => panic!(),
        }
    };
    let answer = base.ask(open(PERSON, 0));
    assert!(info(&answer).can_write && answer.works.contains(&Work::Peek(vec![PERSON])));
    // Сервер каже, що розмови ще немає: чат лишається відкритим.
    let answer = base.apply(vec![dialog(PERSON, 0, 0, 0)]);
    assert_eq!(refusal(&answer), None);
    assert!(ask(&mut base).is_empty() && base.book.open.is_some());
    base.ask(send(PERSON, 0, "вітаю"));
    assert_eq!(ask(&mut base), [PERSON]);
    // Подивились інший чат — попередній, де нічого не сталось, зник.
    base.ask(open(GROUP, 0));
    base.ask(open(CHANNEL, 0));
    assert!(base.db.chats(1, None).header(GROUP).unwrap().is_none());
    assert_eq!(ask(&mut base), [PERSON]);
}

#[test]
fn what_cannot_be_searched_is_told() {
    let mut base = base();
    base.filled(PERSON, 1..3, 2);
    let answer = seek(&mut base, 999, "слово");
    assert_eq!(found(&answer).trouble, Some(ChatRefusal::Gone));
    let answer = seek(&mut base, PERSON, "  ");
    assert!(answer.works.is_empty() && !found(&answer).loading);
    let answer = seek(&mut base, PERSON, "слово");
    assert!(found(&answer).chats.is_empty() && answer.works.len() == 1);
}

#[test]
fn only_channels_are_joined_and_left() {
    let mut base = base();
    base.filled(PERSON, 1..3, 2);
    base.filled(CHANNEL, 1..3, 2);
    let mut join = |chat, on| {
        let answer = talk(&mut base, TalkAsk::Arrange(ChatAct::Join { chat, on }));
        refusal(&answer).is_none()
    };
    assert!(join(CHANNEL, false) && !join(CHANNEL, true));
    assert!(!join(PERSON, false) && !join(PERSON, true));
}

/// Вимкнена тема мовчить і в гучній групі, а ввімкнена дзвонить і в тихій; сповіщення — одне.
#[test]
fn a_topic_is_hushed_apart_from_its_group() {
    let mut base = forum(RIGHTS);
    let mut id = 7;
    let mut news = |base: &mut Base, topics: &[(i32, bool)], hush: Vec<Change>| {
        let mut changes = hush;
        for &(topic, mentioned) in topics {
            id += 1;
            let how = Rings {
                loud: topic == 4,
                mentioned,
            };
            changes.push(Change::New(said(topic, id)));
            changes.push(Change::Ring {
                chat: FORUM,
                id,
                how,
            });
        }
        let answer = base.apply(changes);
        let rings = answer.rings.iter().map(|ring| (ring.chat, ring.loud));
        rings.collect::<Vec<_>>()
    };
    let topic = |until| Change::TopicHush {
        room: room(4),
        until,
    };
    let group = |until| Change::Hush {
        whom: Hush::Chat(FORUM),
        until,
    };
    let plain = [(0, false), (4, false)];
    assert_eq!(news(&mut base, &plain, Vec::new()), [(FORUM, true)]);
    let quiet = vec![topic(Some(i32::MAX))];
    assert_eq!(news(&mut base, &plain, quiet), [(FORUM, false)]);
    // Звертання до людини чути й звідти.
    assert_eq!(news(&mut base, &[(4, true)], Vec::new()), [(FORUM, true)]);
    let loud = vec![group(Some(i32::MAX)), topic(Some(0))];
    assert_eq!(news(&mut base, &plain, loud), [(FORUM, true)]);
    assert!(news(&mut base, &[(0, false)], Vec::new()).is_empty());
}
