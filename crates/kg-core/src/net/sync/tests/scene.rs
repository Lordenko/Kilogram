//! Вигляд чату й хто в мережі.

use kg_ipc::Presence;

use super::*;
use crate::net::sync::scene::{SceneTold, SceneWork};

const FRIEND: i64 = 6;

fn heard(sync: &mut Sync, updates: Vec<enums::Update>) {
    let state = || grammers_session::updates::State {
        date: 0,
        seq: 0,
        message_box: None,
    };
    let updates = updates.into_iter().map(|update| (update, state()));
    sync.learn(updates.collect(), &[], &[]);
}

fn told(sync: &mut Sync) -> Vec<SceneTold> {
    let told = sync.told().into_iter();
    let scenes = told.filter_map(|told| match told {
        Told::Scene(told) => Some(*told),
        _ => None,
    });
    scenes.collect()
}

fn ask(sync: &mut Sync, work: SceneWork) -> (Ask, Vec<u8>) {
    sync.add(work.into());
    is_work(sync.next())
}

fn status(user_id: i64, status: enums::UserStatus) -> enums::Update {
    types::UpdateUserStatus { user_id, status }.into()
}

#[test]
fn a_status_is_told_and_our_own_is_not() {
    let mut sync = settled(known());
    let online = types::UserStatusOnline { expires: 100 };
    let recently = types::UserStatusRecently { by_me: false };
    let me = sync.me;
    heard(
        &mut sync,
        vec![
            status(PERSON, online.into()),
            status(me, enums::UserStatus::Empty),
            status(FRIEND, recently.into()),
        ],
    );
    // Одним словом: зі списку чатів їх приходить і сотня.
    let all = vec![
        (PERSON, Presence::Online(100)),
        (FRIEND, Presence::Recently),
    ];
    assert!(told(&mut sync) == [SceneTold::Seen(all)]);
}

#[test]
fn an_incomplete_person_says_nothing_about_being_online() {
    let mut sync = settled(known());
    let named = |min| {
        let enums::User::User(mut user) = person(PERSON) else {
            unreachable!()
        };
        user.min = min;
        user.status = Some(types::UserStatusOffline { was_online: 7 }.into());
        enums::User::User(user)
    };
    sync.peers(&[named(true)], &[]);
    assert!(told(&mut sync).is_empty());
    sync.peers(&[named(false)], &[]);
    let all = vec![(PERSON, Presence::Offline(7))];
    assert!(told(&mut sync) == [SceneTold::Seen(all)]);
}

#[test]
fn only_the_last_look_is_sent_and_the_refusal_is_told() {
    let mut sync = settled(known());
    let wear = |emoji: &str| SceneWork::Wear {
        chat: PERSON,
        emoji: emoji.into(),
    };
    sync.add(wear("🐥").into());
    let (ask, body) = ask(&mut sync, wear(""));
    let sent = functions::messages::SetChatTheme::from_bytes(&body[4..]).unwrap();
    assert!(sent.theme == enums::InputChatTheme::Empty);
    assert!(sync.next().is_none_or(|(next, _)| next == ask));
    sync.answered(ask, Err(refused(400, "CHAT_ADMIN_REQUIRED", None)));
    let all = sync.told();
    let changed = SceneTold::Changed(PERSON);
    assert!(matches!(&all[0], Told::Scene(told) if **told == changed));
    assert!(matches!(all[1], Told::Refused { chat: PERSON, .. }));
}

#[test]
fn themes_that_do_not_come_are_not_waited_for_forever() {
    let mut sync = settled(known());
    let (one, _) = ask(&mut sync, SceneWork::Themes);
    sync.answered(one, Err(refused(400, "NO", None)));
    assert!(told(&mut sync) == [SceneTold::Themes(None)]);
    let (one, _) = ask(&mut sync, SceneWork::Walls);
    sync.answered(one, Ok(vec![1, 2, 3]));
    assert!(told(&mut sync) == [SceneTold::Walls(None)]);
    let (one, _) = ask(&mut sync, SceneWork::Themes);
    let themes = types::account::Themes {
        hash: 1,
        themes: Vec::new(),
    };
    sync.answered(one, Ok(enums::account::Themes::from(themes).to_bytes()));
    assert!(told(&mut sync) == [SceneTold::Themes(Some(Vec::new()))]);
}

#[test]
fn a_new_wallpaper_makes_the_card_ask_again() {
    let mut sync = settled(known());
    let update = types::UpdatePeerWallpaper {
        wallpaper_overridden: true,
        peer: peer(PERSON),
        wallpaper: None,
    };
    heard(&mut sync, vec![update.into()]);
    assert!(told(&mut sync) == [SceneTold::Changed(PERSON)]);
}
