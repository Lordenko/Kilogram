//! Вигляд чату, люди в мережі й згадки ([`super::super::scene`]).

use kg_ipc::{ChatTheme, Paint, Presence, Scene, SceneNews, Wall, Wearing};
use kg_store::chats::Stirs;

use super::*;
use crate::net::{
    Allowed, Dress, DutyTold, DutyWork, Full, Hung, SceneTold, SceneWork, WallFile, Worn,
};

const THIRD: i64 = 77;

fn scenes(answer: &Answer) -> Vec<&SceneNews> {
    let found = answer.tell.iter().filter_map(|told| match told {
        ToUi::Scene(news) => Some(news),
        _ => None,
    });
    found.collect()
}

fn scene(answer: &Answer) -> Option<&Scene> {
    scenes(answer).into_iter().find_map(|news| match news {
        SceneNews::Scene { scene, .. } => Some(&**scene),
        _ => None,
    })
}

fn seen(answer: &Answer) -> Vec<(i64, Presence)> {
    let parts = scenes(answer).into_iter().filter_map(|news| match news {
        SceneNews::Presence(all) => Some(all.clone()),
        _ => None,
    });
    parts.flatten().collect()
}

fn hear(base: &mut Base, told: SceneTold) -> Answer {
    base.told(vec![Told::Scene(Box::new(told))])
}

fn theme(emoji: &str) -> ChatTheme {
    let paint = |accent| Paint {
        accent,
        bubble: vec![accent],
        wall: Wall {
            colors: vec![1, 2],
            pattern: true,
            ..Wall::default()
        },
    };
    ChatTheme {
        emoji: emoji.into(),
        light: paint(1),
        dark: paint(2),
    }
}

fn hung(id: i64) -> Hung {
    Hung {
        wall: Wall {
            id,
            photo: true,
            tiny: vec![1, 2, 3],
            ..Wall::default()
        },
        file: Some(WallFile {
            file: id,
            hash: 1,
            reference: vec![1],
            dc: 2,
            thumb: String::new(),
        }),
        ..Hung::default()
    }
}

fn full(online: u32, dress: Dress) -> Full {
    Full {
        about: String::new(),
        members: 10,
        dc: 0,
        risk: false,
        guards: (false, false),
        later: false,
        manager: None,
        allowed: Allowed::None,
        unique: 0,
        online,
        dress,
        helpers: Vec::new(),
    }
}

fn know(base: &mut Base, chat: i64, online: u32, dress: Dress) -> Answer {
    let full = Some(Box::new(full(online, dress)));
    base.told(vec![Told::Duty(Box::new(DutyTold::Full { chat, full }))])
}

fn works(answer: &Answer) -> Vec<&SceneWork> {
    let found = answer.works.iter().filter_map(|work| match work {
        Work::Scene(work) => Some(work),
        _ => None,
    });
    found.collect()
}

fn open(base: &mut Base, chat: i64) -> Answer {
    base.ask(Ask::Open {
        room: chat.into(),
        at: 0,
        peek: false,
    })
}

#[test]
fn people_are_told_about_only_once_the_window_shows_them() {
    let mut base = base();
    base.filled(PERSON, 1..5, 4);
    let online = Presence::Online(NOW + 60);
    let told = hear(
        &mut base,
        SceneTold::Seen(vec![(PERSON, online), (THIRD, online)]),
    );
    assert!(told.tell.is_empty());

    let mut list = base.ask(Ask::List {
        view: ChatView::All,
        first: 0,
        count: 10,
    });
    base.book.accompany(&mut list);
    assert_eq!(seen(&list), [(PERSON, online)]);
    // Крапка мусить бути вже в першому кадрі зі списком.
    let place = |found: fn(&ToUi) -> bool| list.tell.iter().position(found).unwrap();
    assert!(
        place(|t| matches!(t, ToUi::Scene(SceneNews::Presence(_))))
            < place(|t| matches!(t, ToUi::Chats(_)))
    );

    let left = Presence::Offline(NOW);
    let told = hear(
        &mut base,
        SceneTold::Seen(vec![(PERSON, left), (THIRD, left)]),
    );
    assert_eq!(seen(&told), [(PERSON, left)]);
    // Те саме вдруге — не новина.
    assert!(
        hear(&mut base, SceneTold::Seen(vec![(PERSON, left)]))
            .tell
            .is_empty()
    );
}

#[test]
fn a_theme_waits_for_the_list_and_stays_in_the_store() {
    let mut base = base();
    base.filled(PERSON, 1..5, 4);
    assert!(scene(&open(&mut base, PERSON)).unwrap() == &Scene::default());

    let dress = || Dress {
        theme: Worn::Emoji("🐥".into()),
        ..Dress::default()
    };
    let told = know(&mut base, PERSON, 0, dress());
    assert!(scene(&told).is_none());
    assert!(works(&told) == [&SceneWork::Themes]);

    let told = hear(
        &mut base,
        SceneTold::Themes(Some(vec![theme("🎄"), theme("🐥")])),
    );
    assert_eq!(scene(&told).unwrap().theme.as_ref().unwrap().emoji, "🐥");
    // Удруге те саме не пишеться й не повторюється.
    assert!(scene(&know(&mut base, PERSON, 0, dress())).is_none());

    base.ask(Ask::Close);
    let again = open(&mut base, PERSON);
    assert_eq!(scene(&again).unwrap().theme.as_ref().unwrap().emoji, "🐥");
    let told = know(&mut base, PERSON, 0, Dress::default());
    assert!(scene(&told).unwrap() == &Scene::default());
}

#[test]
fn a_photo_can_be_asked_only_after_the_window_heard_of_it() {
    let mut base = base();
    base.filled(PERSON, 1..5, 4);
    open(&mut base, PERSON);
    assert!(base.book.wall_file(5).is_none());
    let dress = Dress {
        wall: Some(Box::new(hung(5))),
        theirs: true,
        ..Dress::default()
    };
    let told = know(&mut base, PERSON, 0, dress.clone());
    let shown = scene(&told).unwrap();
    assert!(shown.theirs && shown.wall.as_ref().unwrap().photo);
    assert_eq!(base.book.wall_file(5).unwrap().file, 5);
    // Після перезапуску база каже про фото раніше, ніж відомо, де воно: тоді кажемо ще раз.
    assert!(scene(&know(&mut base, PERSON, 0, dress)).is_some());
}

#[test]
fn a_chosen_look_is_shown_at_once_and_asked_again_when_refused() {
    let mut base = base();
    base.filled(PERSON, 1..5, 4);
    base.filled(GROUP, 1..5, 4);
    open(&mut base, PERSON);
    let state = |answer: &Answer| {
        scenes(answer).into_iter().find_map(|news| match news {
            SceneNews::Outfits {
                state,
                themes,
                walls,
            } => Some((*state, themes.len(), walls.len())),
            _ => None,
        })
    };
    let asked = base.ask(Ask::Scene(Dressing::Outfits));
    assert_eq!(state(&asked), Some((Wearing::Loading, 0, 0)));
    assert!(works(&asked) == [&SceneWork::Themes, &SceneWork::Walls]);
    hear(&mut base, SceneTold::Themes(Some(vec![theme("🐥")])));
    let told = hear(&mut base, SceneTold::Walls(Some(vec![hung(5)])));
    assert_eq!(state(&told), Some((Wearing::Here, 1, 1)));

    let wear = |chat, emoji: &str| {
        Ask::Scene(Dressing::Wear {
            chat,
            emoji: emoji.into(),
        })
    };
    let answer = base.ask(wear(PERSON, "🐥"));
    assert_eq!(scene(&answer).unwrap().theme.as_ref().unwrap().emoji, "🐥");
    assert_eq!(works(&answer).len(), 1);
    // Чого немає в переліку чи не для груп, того не просимо.
    for ask in [wear(PERSON, "💣"), wear(GROUP, "🐥")] {
        let answer = base.ask(ask);
        assert!(answer.works.is_empty());
        assert!(matches!(answer.tell[..], [ToUi::ChatRefused { .. }]));
    }
    let hang = |wall| {
        Ask::Scene(Dressing::Hang {
            chat: PERSON,
            wall,
            both: false,
        })
    };
    let answer = base.ask(hang(5));
    let shown = scene(&answer).unwrap();
    assert!(shown.wall.is_some() && shown.theme.is_some());
    assert!(scene(&base.ask(hang(0))).unwrap().wall.is_none());
    // Сервер відмовив: який вигляд насправді, знає лише він.
    let answer = hear(&mut base, SceneTold::Changed(PERSON));
    assert!(matches!(
        answer.works[..],
        [Work::Duty(DutyWork::Full(PERSON))]
    ));
    assert!(hear(&mut base, SceneTold::Changed(GROUP)).works.is_empty());
}

#[test]
fn how_many_are_online_is_counted_while_the_group_is_open() {
    let mut base = base();
    base.filled(GROUP, 1..5, 4);
    open(&mut base, GROUP);
    let online = |answer: &Answer| {
        scenes(answer).into_iter().find_map(|news| match news {
            SceneNews::Crowd { online, .. } => Some(*online),
            _ => None,
        })
    };
    assert_eq!(
        online(&know(&mut base, GROUP, 7, Dress::default())),
        Some(7)
    );
    let stale = || Told::Duty(Box::new(DutyTold::Stale(GROUP)));
    let asked = |base: &mut Base| works(&base.told(vec![stale()])).len();
    assert_eq!(
        [asked(&mut base), asked(&mut base), asked(&mut base)],
        [0, 0, 1]
    );
    let told = SceneTold::Onlines {
        chat: GROUP,
        online: 9,
    };
    assert_eq!(online(&hear(&mut base, told)), Some(9));
    // Знову відкритий чат каже останнє відоме одразу.
    base.ask(Ask::Close);
    assert_eq!(online(&open(&mut base, GROUP)), Some(9));
}

#[test]
fn a_mention_counts_until_the_window_says_it_was_seen() {
    let mut base = base();
    base.filled(GROUP, 1..5, 4);
    let mut mention = row(GROUP, 5);
    mention.flags = message_flags::MENTION;
    base.apply(vec![Change::New(mention)]);
    let list = |base: &mut Base| {
        let answer = base.ask(Ask::List {
            view: ChatView::All,
            first: 0,
            count: 10,
        });
        let mut rows = answer.tell.iter().filter_map(|told| match told {
            ToUi::Chats(list) => Some(list.rows[0].mentions),
            _ => None,
        });
        rows.next().unwrap()
    };
    assert_eq!(list(&mut base), 1);
    let opened = open(&mut base, GROUP);
    assert!(history(&opened).messages.last().unwrap().stirs);

    let see = |id| Ask::Scene(Dressing::Seen { chat: GROUP, id });
    let answer = base.ask(see(5));
    assert!(matches!(
        answer.works[..],
        [Work::Heard { chat: GROUP, id: 5 }]
    ));
    assert!(!messages(&answer)[0].stirs);
    assert_eq!(list(&mut base), 0);
    // Удруге й про звичайне — нічого.
    assert!(base.ask(see(5)).works.is_empty() && base.ask(see(4)).works.is_empty());
    assert!(base.ask(see(-3)).works.is_empty());
}

#[test]
fn counters_of_the_server_reach_the_row() {
    let mut base = base();
    base.filled(PERSON, 1..5, 4);
    let Change::Dialog(told) = dialog(PERSON, 4, 4, 0) else {
        unreachable!()
    };
    base.apply(vec![Change::Dialog(Dialog {
        stirs: Stirs {
            mentions: 2,
            reactions: 3,
        },
        ..told
    })]);
    let answer = base.ask(Ask::List {
        view: ChatView::All,
        first: 0,
        count: 10,
    });
    let row = answer.tell.iter().find_map(|told| match told {
        ToUi::Chats(list) => list.rows.first(),
        _ => None,
    });
    let row = row.unwrap();
    assert_eq!((row.mentions, row.reactions), (2, 3));
}

#[test]
fn our_own_photo_is_told_as_soon_as_it_changes() {
    let mut base = base();
    base.book = std::mem::replace(&mut base.book, Book::new(base.arena.clone())).of(THIRD);
    let me = |photo| {
        let Change::Peer(peer) = peer(THIRD, ChatKind::Person, peer_flags::WRITE) else {
            unreachable!()
        };
        let face = Some(kg_store::chats::Photo {
            id: photo,
            dc: 2,
            hash: None,
            sure: true,
        });
        Change::Peer(Peer { face, ..peer })
    };
    let own = |answer: &Answer| {
        scenes(answer).into_iter().find_map(|news| match news {
            SceneNews::Me { chat, photo } => Some((*chat, *photo)),
            _ => None,
        })
    };
    assert_eq!(own(&base.apply(vec![me(7)])), Some((THIRD, 7)));
    let other = peer(PERSON, ChatKind::Person, peer_flags::WRITE);
    assert_eq!(own(&base.apply(vec![other])), None);
}
