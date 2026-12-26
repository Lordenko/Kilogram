//! Кнопки ботів, inline-боти, коментарі, запрошення й «Збережене» ([`super::super::reach`]).

use kg_ipc::{
    BoardInfo, DeedKind, Gift, HintKind, HintList, InlineAct, InlineList, InlineStep, JoinStep,
    KeyKind, KeyLook, LinkStep, Mark, MarkKind, MenuKind, PeerWanted, PressStep, ReachAsk,
    ReachNews, Said, SavedList, Thing, consent, pack,
};

use super::*;
use crate::net::reach::{Act, Board, Body, Card, Command, Deed, Key, Person, Rows, Spot};
use crate::net::{
    Asker, Button, Caller, DutyWork, Goods, Helper, Invited, Outcome, ReachTold, ReachWork,
    Results, Thread, Within,
};

const BOT: i64 = 900;
const SITE: &str = "https://shop.example/buy";

fn key(text: &str, act: Act) -> Key {
    Key {
        text: text.into(),
        look: KeyLook::Plain,
        act,
    }
}

fn data(data: &[u8]) -> Act {
    Act::Data {
        data: data.to_vec(),
        password: false,
    }
}

/// Запис із кнопками, кожна у своєму рядку.
fn with_keys(acts: Vec<Act>) -> Vec<u8> {
    let keys = acts.into_iter().map(|act| vec![key("Кнопка", act)]);
    Body {
        keys: keys.collect(),
        ..Body::default()
    }
    .encode()
}

fn said(chat: i64, id: i32, body: Vec<u8>) -> Row {
    let mut row = row(chat, id);
    row.sender = chat;
    row.extra.reach.body = body;
    row
}

/// Бот, із яким уже говорять, і повідомлення 5 з кнопками.
fn with_bot(acts: Vec<Act>) -> Base {
    let mut base = base();
    base.apply(vec![
        peer(BOT, ChatKind::Bot, peer_flags::WRITE),
        dialog(BOT, 5, 5, 0),
        Change::New(said(BOT, 5, with_keys(acts))),
    ]);
    base.ask(open(BOT, 0));
    base
}

fn reach(base: &mut Base, ask: ReachAsk<'_>) -> Answer {
    base.ask(ask.into())
}

fn hear(base: &mut Base, told: ReachTold) -> Answer {
    base.told(vec![Told::Reach(Box::new(told))])
}

fn press(base: &mut Base, key: u16, how: u8) -> Answer {
    let (chat, id) = (BOT, 5);
    reach(base, ReachAsk::Press { chat, id, key, how })
}

fn give(base: &mut Base, key: u16, what: Gift) -> Answer {
    let (chat, id) = (BOT, 5);
    let ask = ReachAsk::Give {
        chat,
        id,
        key,
        what,
    };
    reach(base, ask)
}

const fn at(key: u16) -> Button {
    Button {
        chat: BOT,
        id: 5,
        key,
    }
}

fn step(answer: &Answer) -> Option<&PressStep> {
    answer.tell.iter().find_map(|told| match told {
        ToUi::Reach(ReachNews::Pressed(news)) => Some(&news.step),
        _ => None,
    })
}

fn works(answer: &Answer) -> Vec<&ReachWork> {
    let works = answer.works.iter().filter_map(|work| match work {
        Work::Reach(work) => Some(work),
        _ => None,
    });
    works.collect()
}

fn link(answer: &Answer) -> Option<(LinkStep, &str, i64, i32)> {
    answer.tell.iter().find_map(|told| match told {
        ToUi::Duty(kg_ipc::DutyNews::Link(link)) => {
            Some((link.step, &*link.url, link.chat, link.topic))
        }
        _ => None,
    })
}

fn opened(answer: &Answer) -> Option<&str> {
    answer.open.as_ref().map(|link| &*link.url)
}

#[test]
fn a_button_sends_what_the_record_says_and_not_what_the_ui_names() {
    let mut base = with_bot(vec![data(b"buy:1"), data(b"buy:2")]);
    let answer = press(&mut base, 1, 0);
    let [ReachWork::Press { at: place, data }] = works(&answer)[..] else {
        panic!();
    };
    assert!(*place == at(1) && data == b"buy:2");
    // Кнопки, якої немає, і повідомлення, якого немає, не натиснути.
    for (id, key) in [(5, 2), (6, 0), (-1, 0), (i64::MAX, 0)] {
        let (chat, how) = (BOT, 0);
        let answer = reach(&mut base, ReachAsk::Press { chat, id, key, how });
        assert!(works(&answer).is_empty());
        assert!(step(&answer) == Some(&PressStep::Failed), "{id} {key}");
    }
    let says = Outcome::Says("Готово".into(), true);
    let answer = hear(&mut base, ReachTold::Pressed(at(1), says));
    assert!(step(&answer) == Some(&PressStep::Alert("Готово".into())));
}

#[test]
fn what_costs_money_or_needs_a_password_says_so() {
    let password = Act::Data {
        data: vec![1],
        password: true,
    };
    let mut base = with_bot(vec![Act::Pay, Act::App, Act::Game, password, Act::Off]);
    for (key, kind) in [KeyKind::Pay, KeyKind::App, KeyKind::Game, KeyKind::Data]
        .into_iter()
        .enumerate()
    {
        let answer = press(&mut base, key.try_into().unwrap(), consent::SURE);
        assert!(answer.works.is_empty(), "{kind:?}");
        assert!(step(&answer) == Some(&PressStep::Later(kind)), "{kind:?}");
    }
    assert!(step(&press(&mut base, 4, 0)) == Some(&PressStep::Failed));
}

#[test]
fn an_address_behind_a_button_is_shown_before_it_opens() {
    let mut base = with_bot(vec![Act::Url(SITE.into()), Act::Url("ftp://x.y".into())]);
    let asked = press(&mut base, 0, 0);
    assert!(opened(&asked).is_none());
    assert!(matches!(
        link(&asked),
        Some((LinkStep::Confirm, SITE, 0, 0))
    ));
    assert_eq!(opened(&press(&mut base, 0, consent::SURE)), Some(SITE));
    // Згода була на ту адресу, а не на будь-яку.
    let answer = press(&mut base, 0, consent::SURE);
    assert!(opened(&answer).is_none());
    let answer = press(&mut base, 1, consent::SURE);
    assert!(opened(&answer).is_none());
}

#[test]
fn an_address_named_by_the_bot_is_asked_about_too() {
    let mut base = with_bot(vec![data(b"go")]);
    press(&mut base, 0, 0);
    let url = || Outcome::Url(SITE.into(), false);
    let asked = hear(&mut base, ReachTold::Pressed(at(0), url()));
    assert!(opened(&asked).is_none());
    assert!(matches!(
        link(&asked),
        Some((LinkStep::Confirm, SITE, 0, 0))
    ));
    let answer = press(&mut base, 0, consent::SURE);
    assert_eq!(opened(&answer), Some(SITE));
    assert!(works(&answer).is_empty(), "the bot must not hear it twice");
    // Поки людина читає адресу однієї кнопки, озвалась інша: згода — не про її адресу.
    let two = with_keys(vec![data(b"go"), data(b"on")]);
    base.apply(vec![Change::Edited(said(BOT, 5, two))]);
    press(&mut base, 0, 0);
    press(&mut base, 1, 0);
    hear(&mut base, ReachTold::Pressed(at(0), url()));
    let other = Outcome::Url("https://evil.example/".into(), false);
    hear(&mut base, ReachTold::Pressed(at(1), other));
    let answer = press(&mut base, 0, consent::SURE);
    assert!(opened(&answer).is_none() && works(&answer).is_empty());
    // Людина вже пішла з чату: нічого не відкривається й не питається.
    press(&mut base, 0, 0);
    base.ask(open(PERSON, 0));
    let late = hear(&mut base, ReachTold::Pressed(at(0), url()));
    assert!(link(&late).is_none() && opened(&late).is_none());
}

#[test]
fn the_phone_goes_only_after_the_person_agreed() {
    let mut base = with_bot(vec![Act::Phone, Act::Place]);
    // Згода без питання — не згода.
    let answer = give(&mut base, 0, Gift::Phone);
    assert!(answer.works.is_empty() && step(&answer) == Some(&PressStep::Failed));
    let answer = press(&mut base, 0, consent::SURE);
    assert!(answer.works.is_empty());
    let bot = format!("Чат {BOT}");
    assert!(step(&answer) == Some(&PressStep::AskPhone { bot: bot.clone() }));
    // Питали про телефон цієї кнопки, а не про місце тієї.
    let answer = give(&mut base, 1, Gift::Place(1, 1));
    assert!(answer.works.is_empty());
    let answer = give(&mut base, 0, Gift::Place(1, 1));
    assert!(answer.works.is_empty() && step(&answer) == Some(&PressStep::Failed));

    let answer = press(&mut base, 1, 0);
    assert!(step(&answer) == Some(&PressStep::AskPlace { bot }));
    let answer = give(&mut base, 1, Gift::Place(50_450_000, 30_523_000));
    let [ReachWork::Say(say)] = works(&answer)[..] else {
        panic!();
    };
    assert!(say.asker == Asker::Button(at(1)) && say.room == BOT.into());
    assert!(say.what == Goods::Place(50_450_000, 30_523_000));
    // Удруге та сама згода не діє.
    let answer = give(&mut base, 1, Gift::Place(50_450_000, 30_523_000));
    assert!(answer.works.is_empty());
}

/// У групі номер прочитали б усі, а картка обіцяє, що його отримає бот.
#[test]
fn a_phone_is_never_asked_for_in_a_group() {
    let mut base = base();
    base.filled(GROUP, 1..2, 1);
    let keys = with_keys(vec![Act::Phone, Act::Place]);
    base.apply(vec![Change::New(said(GROUP, 5, keys))]);
    for key in [0, 1] {
        let (chat, id, how) = (GROUP, 5, 0);
        let answer = reach(&mut base, ReachAsk::Press { chat, id, key, how });
        assert!(step(&answer) == Some(&PressStep::Failed));
    }
}

/// Питання закрите разом із чатом: згода з іншого разу до нього не пристане.
#[test]
fn a_question_does_not_outlive_the_chat() {
    let mut base = with_bot(vec![Act::Phone]);
    press(&mut base, 0, 0);
    base.ask(Ask::Close);
    base.ask(open(BOT, 0));
    let answer = give(&mut base, 0, Gift::Phone);
    assert!(answer.works.is_empty() && step(&answer) == Some(&PressStep::Failed));
}

#[test]
fn a_bot_gets_only_the_kind_of_chat_it_asked_for() {
    let peer = Act::Peer {
        button: 7,
        whom: PeerWanted::Group,
    };
    let mut base = with_bot(vec![peer]);
    for chat in [PERSON, GROUP, CHANNEL] {
        base.filled(chat, 1..2, 1);
    }
    let ask = press(&mut base, 0, 0);
    assert!(matches!(
        step(&ask),
        Some(PressStep::AskPeer {
            whom: PeerWanted::Group,
            ..
        })
    ));
    for other in [PERSON, CHANNEL] {
        let answer = give(&mut base, 0, Gift::Peer(other));
        assert!(answer.works.is_empty() && step(&answer) == Some(&PressStep::Failed));
        press(&mut base, 0, 0);
    }
    let answer = give(&mut base, 0, Gift::Peer(GROUP));
    assert!(matches!(
        works(&answer)[..],
        [ReachWork::Peer {
            button: 7,
            peer: GROUP,
            ..
        }]
    ));
}

#[test]
fn a_site_learns_who_the_person_is_only_when_told_to() {
    let login = Act::Login {
        url: SITE.into(),
        button: 3,
    };
    let mut base = with_bot(vec![login]);
    let answer = press(&mut base, 0, 0);
    assert!(matches!(
        works(&answer)[..],
        [ReachWork::Login { button: 3, .. }]
    ));
    let asks = || Outcome::Login {
        bot: "Крамниця".into(),
        domain: "shop.example".into(),
        write: true,
        phone: true,
    };
    let asked = hear(&mut base, ReachTold::Pressed(at(0), asks()));
    assert!(matches!(
        step(&asked),
        Some(PressStep::AskLogin {
            write: true,
            phone: true,
            ..
        })
    ));
    let answer = press(&mut base, 0, consent::SURE | consent::WRITE);
    assert!(matches!(
        works(&answer)[..],
        [ReachWork::Enter {
            button: 3,
            write: true,
            phone: false,
            ..
        }]
    ));
    let url = "https://shop.example/in?hash=1";
    let answer = hear(
        &mut base,
        ReachTold::Pressed(at(0), Outcome::Url(url.into(), true)),
    );
    assert_eq!(opened(&answer), Some(url));

    // Сервер готовий пустити одразу, але людину про це ще не питали.
    press(&mut base, 0, 0);
    let answer = hear(
        &mut base,
        ReachTold::Pressed(at(0), Outcome::Url(url.into(), true)),
    );
    assert!(opened(&answer).is_none());
    assert!(matches!(
        step(&answer),
        Some(PressStep::AskLogin { domain, .. }) if domain == "shop.example"
    ));
    let answer = press(&mut base, 0, consent::SURE);
    assert_eq!(opened(&answer), Some(url));

    // «Відкрити без входу» веде за адресою з кнопки, а не за тією, що впізнає людину.
    press(&mut base, 0, 0);
    hear(&mut base, ReachTold::Pressed(at(0), asks()));
    let answer = press(&mut base, 0, consent::PLAIN);
    assert!(works(&answer).is_empty() && opened(&answer).is_none());
    assert!(matches!(
        link(&answer),
        Some((LinkStep::Confirm, SITE, 0, 0))
    ));
    let answer = press(&mut base, 0, consent::PLAIN | consent::SURE);
    assert_eq!(opened(&answer), Some(SITE));
}

/// Доки людина читає картку, бот підміняє кнопку, а сайт — адресу (`AUDIT.md` S220).
#[test]
fn a_login_agreed_to_is_for_the_site_that_was_shown() {
    let login = |url: &str, button| {
        let url = url.to_owned();
        with_keys(vec![Act::Login { url, button }])
    };
    let mut base = with_bot(Vec::new());
    base.apply(vec![Change::New(said(BOT, 6, Vec::new()))]);
    base.apply(vec![Change::Edited(said(BOT, 5, login(SITE, 3)))]);
    let asks = |site: &str| Outcome::Login {
        bot: "Крамниця".into(),
        domain: site.into(),
        write: true,
        phone: true,
    };
    press(&mut base, 0, 0);
    // Ще не питали — то й погоджуватись нема з чим.
    let answer = press(&mut base, 0, consent::SURE);
    assert!(matches!(works(&answer)[..], [ReachWork::Login { .. }]));
    hear(&mut base, ReachTold::Pressed(at(0), asks("shop.example")));
    let evil = said(BOT, 5, login("https://evil.example/in", 4));
    base.apply(vec![Change::Edited(evil)]);
    let answer = press(&mut base, 0, consent::SURE | consent::PHONE);
    assert!(
        matches!(works(&answer)[..], [ReachWork::Login { button: 4, .. }]),
        "the consent moved to another site"
    );
    let asked = hear(&mut base, ReachTold::Pressed(at(0), asks("evil.example")));
    assert!(matches!(
        step(&asked),
        Some(PressStep::AskLogin { domain, .. }) if domain == "evil.example"
    ));

    // Сервер привів не туди, куди погоджувались.
    press(&mut base, 0, consent::SURE);
    let url = "https://other.example/in?hash=1";
    let led = Outcome::Url(url.into(), true);
    let answer = hear(&mut base, ReachTold::Pressed(at(0), led));
    assert!(opened(&answer).is_none());
    assert!(matches!(
        link(&answer),
        Some((LinkStep::Confirm, shown, 0, 0)) if shown == url
    ));
    assert_eq!(opened(&press(&mut base, 0, consent::SURE)), Some(url));
}

#[test]
fn a_site_is_the_one_shown_or_a_part_of_it() {
    for (site, url, same) in [
        ("shop.example", "https://shop.example/in", true),
        ("Shop.example", "https://www.shop.example/in", true),
        ("shop.example", "https://notshop.example/in", false),
        ("shop.example", "https://shop.example.evil/in", false),
        ("", "https://shop.example/in", false),
    ] {
        assert_eq!(super::super::reach::is_on(site, url), same, "{site} {url}");
    }
}

fn board(id: i32, text: &str, flags: u8) -> Change {
    let keys: Rows = vec![vec![key(text, Act::Text)]];
    let mut row = said(BOT, id, Vec::new());
    row.extra.reach.board = Board {
        flags,
        hint: "Оберіть".into(),
        keys,
    }
    .encode();
    Change::New(row)
}

fn boards(answer: &Answer) -> Vec<&BoardInfo> {
    let boards = answer.tell.iter().filter_map(|told| match told {
        ToUi::Reach(ReachNews::Board(board)) => Some(board),
        _ => None,
    });
    boards.collect()
}

#[test]
fn a_keyboard_types_for_the_person_and_hides_when_used() {
    let mut base = with_bot(Vec::new());
    let answer = base.apply(vec![board(6, "Так", kg_ipc::board_bits::ONCE)]);
    let [shown] = boards(&answer)[..] else {
        panic!();
    };
    assert!(shown.id == 6 && shown.hint == "Оберіть");
    assert!(shown.keys[0][0].text == "Так");
    // Того самого вдруге не кажемо.
    let answer = base.apply(vec![Change::New(said(BOT, 7, Vec::new()))]);
    assert!(boards(&answer).is_empty());
    let (chat, id, key, how) = (BOT, 6, 0, 0);
    let answer = reach(&mut base, ReachAsk::Press { chat, id, key, how });
    let sent = answer.works.iter().find_map(|work| match work {
        Work::Send(out) => Some(out),
        _ => None,
    });
    assert!(sent.is_some_and(|out| out.text == "Так" && out.chat == BOT && out.reply == 0));
    assert!(step(&answer) == Some(&PressStep::Done));
    assert!(boards(&answer)[0].flags & kg_ipc::board_bits::USED != 0);
    // Повідомлення стерли — клавіатури теж немає.
    let answer = base.apply(vec![Change::Deleted {
        channel: None,
        ids: vec![6],
    }]);
    assert!(boards(&answer)[0].id == 0);
    // Інша розмова своєї не має й каже про це: UI міг пам'ятати давню. Повернувшись, бачимо знову.
    base.apply(vec![board(8, "Ні", 0)]);
    let other = base.ask(open(PERSON, 0));
    assert!(boards(&other)[0].id == 0 && boards(&other)[0].chat == PERSON);
    let back = base.ask(open(BOT, 0));
    assert!(boards(&back)[0].id == 8);
}

#[test]
fn the_menu_follows_the_commands() {
    let mut base = with_bot(Vec::new());
    let command = |name: &str| Command {
        name: name.into(),
        about: "Опис".into(),
    };
    let helper = Helper {
        bot: BOT,
        name: "shop_bot".into(),
        menu: MenuKind::Commands,
        commands: vec![command("start")],
    };
    let full = super::duty::full();
    let full = Some(Box::new(crate::net::Full {
        helpers: vec![helper],
        ..full
    }));
    let told = crate::net::DutyTold::Full { chat: BOT, full };
    let answer = base.told(vec![Told::Duty(Box::new(told))]);
    let commands = |answer: &Answer| {
        answer.tell.iter().find_map(|told| match told {
            ToUi::Reach(ReachNews::Commands(list)) => {
                let names = list.commands.iter().map(|c| c.command.clone());
                Some((list.menu, names.collect::<Vec<_>>()))
            }
            _ => None,
        })
    };
    assert!(commands(&answer) == Some((MenuKind::Commands, vec!["start".into()])));
    let change = |commands, menu| ReachTold::Helper {
        chat: 0,
        bot: BOT,
        menu,
        commands,
    };
    let answer = hear(&mut base, change(Some(vec![command("help")]), None));
    assert!(commands(&answer) == Some((MenuKind::Commands, vec!["help".into()])));
    let answer = hear(&mut base, change(Some(Vec::new()), None));
    assert!(commands(&answer) == Some((MenuKind::None, Vec::new())));
    let answer = hear(&mut base, change(None, Some(MenuKind::App)));
    assert!(commands(&answer) == Some((MenuKind::App, Vec::new())));
}

fn inline(answer: &Answer) -> Option<&InlineList> {
    answer.tell.iter().find_map(|told| match told {
        ToUi::Reach(ReachNews::Inline(list)) => Some(list),
        _ => None,
    })
}

fn typed(base: &mut Base, number: u32, text: &str) -> Answer {
    let chat = PERSON;
    reach(base, ReachAsk::Inline { number, chat, text })
}

fn gif_bot(number: u32) -> ReachTold {
    let bot = Caller {
        id: BOT,
        title: "Гіфки".into(),
        name: "gif".into(),
        hint: "Шукати".into(),
    };
    ReachTold::Bot {
        number,
        bot: Some(bot),
        peers: Vec::new(),
        sure: true,
    }
}

#[test]
fn a_new_bot_hears_nothing_until_the_person_knows_it_listens() {
    let mut base = base();
    base.filled(PERSON, 1..2, 1);
    let answer = typed(&mut base, 1, "@gif кіт");
    assert!(matches!(works(&answer)[..], [ReachWork::Bot(1, name)] if name == "gif"));
    let answer = hear(&mut base, gif_bot(1));
    assert!(works(&answer).is_empty(), "the bot heard it already");
    let list = inline(&answer).unwrap();
    assert!(list.step == InlineStep::Ask && list.bot == "gif");
    // Далі набране теж нікуди не йде.
    let answer = typed(&mut base, 2, "@gif кіт у");
    assert!(works(&answer).is_empty() && inline(&answer).unwrap().step == InlineStep::Ask);
    let act = InlineAct::Trust;
    let old = reach(&mut base, ReachAsk::InlineAct { number: 1, act });
    assert!(works(&old).is_empty(), "consent to another query");
    let answer = reach(&mut base, ReachAsk::InlineAct { number: 2, act });
    let [ReachWork::Query(ask)] = works(&answer)[..] else {
        panic!();
    };
    assert!((ask.bot, ask.chat, &*ask.text) == (BOT, PERSON, "кіт у"));
    // Далі вже не питаємо.
    let answer = typed(&mut base, 3, "@gif пес");
    assert!(matches!(works(&answer)[..], [ReachWork::Query(ask)] if ask.text == "пес"));

    let item = |id: &str| crate::net::Item {
        id: id.into(),
        title: "Пес".into(),
        about: String::new(),
        doc: None,
        tiny: Vec::new(),
    };
    let results = |next: &str| {
        Some(Box::new(Results {
            query: 77,
            gallery: true,
            next: next.into(),
            items: vec![item("a"), item("b")],
            button: None,
        }))
    };
    let late = hear(&mut base, ReachTold::Results(2, results("")));
    assert!(inline(&late).is_none(), "an answer to an older query");
    let answer = hear(&mut base, ReachTold::Results(3, results("далі")));
    let list = inline(&answer).unwrap();
    assert!(list.start && list.more && list.gallery && list.items.len() == 2);
    let act = InlineAct::More;
    let answer = reach(&mut base, ReachAsk::InlineAct { number: 3, act });
    assert!(matches!(works(&answer)[..], [ReachWork::Query(ask)] if ask.from == "далі"));
    let answer = hear(&mut base, ReachTold::Results(3, results("")));
    let list = inline(&answer).unwrap();
    assert!(!list.start && !list.more);
    let pick = |number, item| ReachAsk::Pick {
        number,
        item,
        chat: PERSON,
        topic: 0,
        reply: 0.into(),
        quiet: false,
    };
    let answer = reach(&mut base, pick(3, 4));
    assert!(works(&answer).is_empty());
    // Набране — теж чернетка, і разом із надісланим її не стає.
    let draft = kg_ipc::TalkAsk::Draft {
        chat: PERSON,
        topic: 0,
        reply: 0.into(),
        marks: &[],
        text: "@gif пес",
    };
    base.ask(Ask::from(draft));
    let answer = reach(&mut base, pick(3, 3));
    let [ReachWork::Pick(choice)] = works(&answer)[..] else {
        panic!();
    };
    let emptied = answer
        .works
        .iter()
        .any(|work| matches!(work, Work::Talk(TalkWork::Draft(draft)) if draft.text.is_empty()));
    assert!(emptied && answer.list, "the draft outlives the message");
    assert!((choice.query, &*choice.id, choice.room) == (77, "b", PERSON.into()));
}

#[test]
fn a_plain_mention_is_not_a_question_to_a_bot() {
    let mut base = base();
    for text in ["@gif", "@g кіт", "кіт @gif кіт", "@кіт гав", "@gif-x кіт"] {
        let answer = typed(&mut base, 1, text);
        assert!(answer.works.is_empty() && answer.tell.is_empty(), "{text}");
    }
    typed(&mut base, 2, "@ivan привіт");
    let answer = hear(
        &mut base,
        ReachTold::Bot {
            number: 2,
            bot: None,
            peers: Vec::new(),
            sure: true,
        },
    );
    assert!(inline(&answer).unwrap().step == InlineStep::None);
    let answer = typed(&mut base, 3, "@ivan привіт!");
    assert!(answer.works.is_empty(), "asked about the same name twice");
}

#[test]
fn an_invitation_is_shown_before_it_is_taken() {
    let mut base = with_bot(vec![Act::Url("https://t.me/+AbCd_1".into())]);
    let answer = press(&mut base, 0, 0);
    let [ReachWork::Check(number, hash)] = works(&answer)[..] else {
        panic!();
    };
    assert_eq!(hash, "AbCd_1");
    let number = *number;
    let chat = crate::net::reach::Invite {
        title: "Клуб".into(),
        about: String::new(),
        members: 12,
        channel: false,
        request: false,
        scam: false,
        fake: true,
        verified: false,
        paid: false,
        names: vec!["Оля".into()],
    };
    let tell = |what| ReachTold::Invite {
        number,
        what,
        peers: Vec::new(),
    };
    let invite = |answer: &Answer| {
        answer.tell.iter().find_map(|told| match told {
            ToUi::Reach(ReachNews::Invite(info)) => Some(info.clone()),
            _ => None,
        })
    };
    let answer = hear(&mut base, tell(Invited::Ask(Box::new(chat))));
    let info = invite(&answer).unwrap();
    assert!(info.step == JoinStep::Ask && info.title == "Клуб" && info.members == 12);
    assert!(info.trust == kg_ipc::Trust::Fake);
    // Згода на інше запрошення не діє.
    let yes = true;
    let number = number + 1;
    let answer = reach(&mut base, ReachAsk::Join { number, yes });
    assert!(works(&answer).is_empty());
    let number = number - 1;
    let answer = reach(&mut base, ReachAsk::Join { number, yes });
    assert!(matches!(works(&answer)[..], [ReachWork::Join(_, hash)] if hash == "AbCd_1"));
    let answer = hear(&mut base, tell(Invited::Chat(GROUP)));
    assert!(matches!(link(&answer), Some((LinkStep::Chat, _, GROUP, 0))));
    let answer = reach(&mut base, ReachAsk::Join { number, yes });
    assert!(works(&answer).is_empty(), "joined twice");
}

#[test]
fn a_contact_without_a_known_phone_is_not_sent() {
    let mut base = base();
    base.filled(PERSON, 1..2, 1);
    let answer = reach(
        &mut base,
        ReachAsk::Say {
            number: 4,
            chat: PERSON,
            topic: 0,
            reply: 0.into(),
            what: Said::Contact(GROUP),
        },
    );
    assert!(answer.works.is_empty());
    assert!(answer.tell.iter().any(|told| matches!(
        told,
        ToUi::Duty(kg_ipc::DutyNews::Posted(posted))
            if posted.number == 4 && posted.why == Some(ChatRefusal::Forbidden)
    )));
}

#[test]
fn a_place_a_card_and_a_contact_open_from_the_record() {
    let mut base = base();
    let body = Body {
        spot: Some(Spot {
            lat: -50_000_001,
            long: 7,
            title: String::new(),
            address: String::new(),
            until: 0,
        }),
        person: Some(Person {
            name: "Іван Петренко".into(),
            phone: "380501234567".into(),
            user: 55,
        }),
        ..Body::default()
    };
    let mut row = said(PERSON, 5, body.encode());
    row.extra.reach.card = Card {
        site: "Shop".into(),
        title: "Товар".into(),
        shown: "telegram.org".into(),
        url: SITE.into(),
        text: String::new(),
        large: false,
        seconds: 0,
    }
    .encode();
    base.apply(vec![Change::New(row)]);
    let mut open = |what, sure| {
        let (chat, id) = (PERSON, 5);
        let ask = ReachAsk::Open {
            chat,
            id,
            what,
            sure,
        };
        reach(&mut base, ask)
    };
    // Картка підписана не тим сайтом, куди веде.
    let answer = open(Thing::Card, false);
    assert!(matches!(
        link(&answer),
        Some((LinkStep::Confirm, SITE, 0, 0))
    ));
    assert_eq!(opened(&open(Thing::Card, true)), Some(SITE));
    let answer = open(Thing::Place, false);
    let (step, url, ..) = link(&answer).unwrap();
    assert_eq!(step, LinkStep::Confirm);
    assert_eq!(
        url,
        "https://www.openstreetmap.org/?mlat=-50.000001&mlon=0.000007#map=16/-50.000001/0.000007"
    );
    let answer = open(Thing::Contact, false);
    let [
        ReachWork::Befriend {
            user, first, last, ..
        },
    ] = works(&answer)[..]
    else {
        panic!();
    };
    assert!((*user, &**first, &**last) == (55, "Іван", "Петренко"));
    // Коментарів тут немає.
    let answer = open(Thing::Comments, false);
    assert!(matches!(link(&answer), Some((LinkStep::Failed, ..))));
}

/// Картка каже лише те, що сайт пише про себе сам: посилання, сховане за словами, вона не
/// видає (`AUDIT.md` S221).
#[test]
fn a_card_opens_at_once_only_when_its_address_is_in_the_text() {
    let mut base = base();
    let mut row = said(PERSON, 5, Vec::new());
    row.extra.reach.card = Card {
        site: "Telegram".into(),
        title: "Увійдіть".into(),
        shown: "shop.example/buy".into(),
        url: SITE.into(),
        text: String::new(),
        large: false,
        seconds: 0,
    }
    .encode();
    base.apply(vec![Change::New(row.clone())]);
    let hidden = Mark {
        detail: SITE.into(),
        ..Mark::plain(MarkKind::Link, 0, 4)
    };
    let whole = |text: &str| Mark::plain(MarkKind::Url, 0, u16::try_from(text.len()).unwrap());
    let other = "https://shop.example/";
    for (text, mark, seen) in [
        ("сюди", hidden, false),
        (SITE, whole(SITE), true),
        (other, whole(other), false),
    ] {
        row.text = text.into();
        row.marks = pack(text, vec![mark]).0;
        base.apply(vec![Change::Edited(row.clone())]);
        let (chat, id) = (PERSON, 5);
        let ask = ReachAsk::Open {
            chat,
            id,
            what: Thing::Card,
            sure: false,
        };
        let answer = reach(&mut base, ask);
        assert_eq!(opened(&answer).is_some(), seen, "{text}");
    }
}

const TALKS: i64 = -1_000_000_000_050;

#[test]
fn comments_open_in_a_conversation_of_their_own() {
    let mut base = base();
    let mut post = row(CHANNEL, 5);
    post.extra.reach.talk = Some(kg_store::chats::Talk {
        chat: TALKS,
        count: 3,
        top: 12,
        seen: 0,
    });
    base.apply(vec![Change::New(post)]);
    let (chat, id) = (CHANNEL, 5);
    let ask = || ReachAsk::Open {
        chat,
        id,
        what: Thing::Comments,
        sure: false,
    };
    let answer = reach(&mut base, ask());
    assert!(matches!(
        works(&answer)[..],
        [ReachWork::Thread {
            chat: CHANNEL,
            id: 5
        }]
    ));
    let room = Room {
        chat: TALKS,
        topic: 9,
    };
    let thread = |room: Room| {
        let group = peer(room.chat, ChatKind::Group, peer_flags::WRITE);
        let Change::Peer(group) = group else {
            panic!();
        };
        ReachTold::Thread {
            thread: Box::new(Thread {
                post: (CHANNEL, 5),
                room,
                top: 12,
                seen: 0,
                unread: 3,
                messages: vec![row(room.chat, 9)],
            }),
            peers: vec![group],
        }
    };
    let answer = hear(&mut base, thread(room));
    assert!(matches!(link(&answer), Some((LinkStep::Chat, _, TALKS, 9))));
    // Відповідь, якої вже не чекають, нікуди не веде.
    assert!(link(&hear(&mut base, thread(room))).is_none());

    let answer = base.ask(Ask::Open {
        room,
        at: 0,
        peek: false,
    });
    let info = answer.tell.iter().find_map(|told| match told {
        ToUi::Chat(info) => Some(info),
        _ => None,
    });
    let info = info.unwrap();
    assert!(!info.forum && info.topic.as_ref().is_some_and(|topic| topic.topic == 9));
    let page = asked_page(&answer);
    assert!(page.room == room && page.within == Within::Comments);
    // Сказане в групі не до цього допису — не тут.
    let comment = |id| {
        let mut comment = row(TALKS, id);
        comment.extra.reach.thread = 9;
        comment
    };
    base.apply(vec![Change::Page {
        room,
        lo: 0,
        next: 13,
        messages: vec![row(TALKS, 9), comment(12)],
    }]);
    // Кожен коментар відповідає на допис, і під кожним його не показуємо; уривок, вибраний
    // автором, і відповідь на чужий коментар — показуємо.
    let answers = |id, to, quote: &str| {
        let mut comment = comment(id);
        (comment.reply, comment.quote) = (Some(to), quote.into());
        comment
    };
    let answer = base.apply(vec![
        Change::New(answers(13, 9, "")),
        Change::New(row(TALKS, 14)),
        Change::New(answers(15, 9, "уривок")),
        Change::New(answers(16, 13, "")),
    ]);
    let told = messages(&answer).into_iter();
    let told: Vec<_> = told
        .map(|m| (m.id, m.reply.as_ref().map(|to| to.id)))
        .collect();
    assert_eq!(told, [(13, None), (15, Some(9)), (16, Some(13))]);
    // Прочитане тут прочитане й під дописом: про своє сервер цього не каже.
    let seen = |base: &mut Base| {
        let post = base.db.chats(1, None).message(CHANNEL, 5).unwrap().unwrap();
        post.extra.reach.talk.unwrap().seen
    };
    assert_eq!(seen(&mut base), 0);
    base.ask(Ask::Read {
        chat: TALKS,
        id: 13,
    });
    assert_eq!(seen(&mut base), 13);

    // У групі ми вже є: писати в коментарях можна так само, як і в ній.
    base.apply(vec![peer(TALKS, ChatKind::Group, peer_flags::WRITE)]);
    let says = |text: &str| Ask::Send {
        room,
        reply: 0.into(),
        quiet: false,
        text: text.into(),
        marks: Vec::new(),
    };
    let answer = base.ask(says("А я проти"));
    let sent = answer.works.iter().find_map(|work| match work {
        Work::Send(out) => Some((out.chat, out.topic)),
        _ => None,
    });
    assert_eq!(sent, Some((TALKS, 9)));
    // А де писати заборонено, там мовчить і гілка.
    base.apply(vec![peer(TALKS, ChatKind::Group, 0)]);
    let answer = base.ask(says("ще раз"));
    assert!(refusal(&answer) == Some(ChatRefusal::Forbidden));
}

#[test]
fn saved_messages_are_listed_by_where_they_came_from() {
    let mut base = base();
    const SELF: i64 = 7;
    let mut from_group = row(SELF, 6);
    from_group.extra.reach.saved = GROUP;
    base.apply(vec![
        peer(SELF, ChatKind::Saved, peer_flags::WRITE),
        dialog(SELF, 6, 6, 0),
        Change::New(from_group),
    ]);
    let list = |answer: &Answer| -> Option<SavedList> {
        answer.tell.iter().find_map(|told| match told {
            ToUi::Reach(ReachNews::Saved(list)) => Some(list.clone()),
            _ => None,
        })
    };
    let answer = reach(&mut base, ReachAsk::Saved(true));
    assert!(matches!(
        works(&answer)[..],
        [ReachWork::Saved, ReachWork::Tags]
    ));
    let shown = list(&answer).unwrap();
    assert!(shown.loading && shown.chat == SELF && shown.chats.len() == 1);
    let first = &shown.chats[0];
    assert!((first.from, &*first.title) == (GROUP, &*format!("Чат {GROUP}")));
    let topic = first.topic;
    let tags = vec![(
        kg_store::chats::Mark::Emoji("🔥".into()),
        "Робота".to_owned(),
        2,
    )];
    let answer = hear(&mut base, ReachTold::Tags(Some(tags)));
    assert!(list(&answer).unwrap().tags[0].title == "Робота");
    let answer = hear(&mut base, ReachTold::Saved(true));
    assert!(!list(&answer).unwrap().loading);

    let room = Room { chat: SELF, topic };
    let answer = base.ask(Ask::Open {
        room,
        at: 0,
        peek: false,
    });
    let info = answer.tell.iter().find_map(|told| match told {
        ToUi::Chat(info) => Some(info),
        _ => None,
    });
    let info = info.unwrap();
    assert!(!info.can_write, "a note cannot be written as someone else");
    assert!(
        info.topic
            .as_ref()
            .is_some_and(|topic| topic.title == format!("Чат {GROUP}"))
    );
    let (chat, from, newer) = (SELF, 6, false);
    let answer = base.ask(Ask::Page { chat, from, newer });
    assert!(asked_page(&answer).within == Within::Saved(GROUP));
    // Номер розмови — наш: сервер узяв би його за своє повідомлення.
    assert!(base.ask(Ask::Read { chat, id: 6 }).works.is_empty());
    let date = kg_ipc::ActAsk::Seek {
        chat,
        topic,
        to: kg_ipc::Seek::Date(1_000),
    };
    let answer = base.ask(date.into());
    assert!(matches!(
        answer.works[..],
        [Work::Act(crate::net::ActWork::Date {
            within: Within::Saved(GROUP),
            ..
        })]
    ));
    let typed = kg_ipc::TalkAsk::Draft {
        chat,
        topic,
        reply: 0.into(),
        marks: &[],
        text: "нікуди",
    };
    assert!(base.ask(typed.into()).works.is_empty());
    // Списку не видно — і змін у ньому не кажемо.
    reach(&mut base, ReachAsk::Saved(false));
    let mut more = row(SELF, 7);
    more.extra.reach.saved = PERSON;
    assert!(list(&base.apply(vec![Change::New(more)])).is_none());
}

/// Бот чекає на слова, а не на кнопку: сказане нею теж скористалось.
#[test]
fn a_typed_answer_is_an_answer_too() {
    let mut base = with_bot(Vec::new());
    base.apply(vec![board(6, "Так", kg_ipc::board_bits::REPLY)]);
    let used = |answer: &Answer| {
        let [board] = boards(answer)[..] else {
            return false;
        };
        board.flags & kg_ipc::board_bits::USED != 0
    };
    assert!(used(&base.ask(send(BOT, 0, "двадцять"))));
    // Звичайну клавіатуру слова не ховають, доки вони не відповідь саме на неї.
    base.apply(vec![board(7, "Так", kg_ipc::board_bits::ONCE)]);
    assert!(!used(&base.ask(send(BOT, 0, "щось інше"))));
    assert!(used(&base.ask(send(BOT, 7, "так"))));
}

/// Бота кличуть @іменем, а не назвою.
#[test]
fn a_message_names_the_bot_as_it_is_called() {
    let mut base = with_bot(Vec::new());
    let known = super::duty::user(BOT, |user| {
        (user.bot, user.username) = (true, Some("clinic_bot".into()));
    });
    let known = Peer {
        flags: known.flags | peer_flags::BOT,
        ..known
    };
    let body = Body {
        via: BOT,
        ..Body::default()
    };
    let mut sent = row(PERSON, 40);
    sent.extra.reach.body = body.encode();
    sent.extra.reach.who = vec![BOT.into()];
    base.apply(vec![Change::Peer(known), Change::New(sent)]);
    let answer = base.ask(open(PERSON, 40));
    let shown = &history(&answer).messages;
    let shown = shown.iter().find(|message| message.id == 40).unwrap();
    let via = shown.extra.reach.as_ref();
    assert_eq!(via.map(|reach| &*reach.via), Some("clinic_bot"));
}

fn hints(answer: &Answer) -> Option<&HintList> {
    answer.tell.iter().find_map(|told| match told {
        ToUi::Reach(ReachNews::Hints(list)) => Some(list),
        _ => None,
    })
}

#[test]
fn hashtags_are_hinted_from_what_was_said_here() {
    let mut base = base();
    let said = |id, out, text: &str| {
        let mut row = row(PERSON, id);
        (row.out, row.text) = (out, text.into());
        Change::New(row)
    };
    base.apply(vec![
        said(1, false, "#Чай і #чайник, #12"),
        said(2, true, "мій #чайок"),
        said(3, false, "#кава #ЧАЙ"),
    ]);
    let answer = reach(
        &mut base,
        ReachAsk::Hint {
            number: 1,
            chat: PERSON,
            topic: 0,
            what: HintKind::Tags,
            text: "ча",
        },
    );
    let titles = hints(&answer).unwrap().hints.iter();
    let titles: Vec<_> = titles.map(|hint| &*hint.title).collect();
    assert_eq!(titles, ["чайок", "ЧАЙ", "чайник"]);
    let answer = reach(
        &mut base,
        ReachAsk::Hint {
            number: 2,
            chat: PERSON,
            topic: 0,
            what: HintKind::People,
            text: "",
        },
    );
    assert!(answer.works.is_empty() && hints(&answer).unwrap().hints.is_empty());
}

#[test]
fn a_secret_chat_tells_bots_nothing() {
    let mut base = base();
    let secret = kg_store::chats::secret_number(1);
    for ask in [
        ReachAsk::Inline {
            number: 1,
            chat: secret,
            text: "@gif кіт",
        },
        ReachAsk::Hint {
            number: 1,
            chat: secret,
            topic: 0,
            what: HintKind::Bots,
            text: "",
        },
    ] {
        assert!(crate::secret::is_secret(secret));
        assert!(reach(&mut base, ask).works.is_empty());
    }
}

#[test]
fn a_command_in_the_text_and_a_phone_lead_somewhere() {
    let mut base = base();
    let mut said = row(PERSON, 5);
    said.text = "+380 (50) 123-45-67".into();
    let phone = kg_ipc::Mark::plain(kg_ipc::MarkKind::Phone, 0, 19);
    said.marks = kg_ipc::pack(&said.text, vec![phone]).0;
    base.apply(vec![Change::New(said)]);
    let answer = base.ask(Ask::Duty(Box::new(
        kg_ipc::DutyAsk::Link(kg_ipc::LinkAsk::Mark {
            chat: PERSON,
            id: 5,
            at: 0,
            sure: false,
        })
        .into(),
    )));
    assert!(matches!(works(&answer)[..], [ReachWork::Phone(_, phone)] if phone == "380501234567"));
    assert!(
        !answer
            .works
            .iter()
            .any(|work| matches!(work, Work::Duty(DutyWork::Resolve { .. })))
    );
}

/// Двісті рядків мусять улізти в один кадр, тож імен у рядку — лише стільки, скільки там видно.
#[test]
fn a_list_row_names_only_a_few_people() {
    let mut base = base();
    let people: Vec<i64> = (0..10).map(|n| 100 + n).collect();
    let named = |id: &i64| peer(*id, ChatKind::Person, 0);
    base.apply(people.iter().map(named).collect());
    let deed = Deed {
        kind: DeedKind::Added,
        number: 0,
        text: String::new(),
        who: people.clone(),
    };
    let body = Body {
        deed: Some(deed),
        ..Body::default()
    };
    let mut event = said(GROUP, 50, body.encode());
    event.flags |= message_flags::SERVICE;
    event.extra.reach.who = people.iter().map(|id| (*id).into()).collect();
    base.apply(vec![dialog(GROUP, 50, 50, 0), Change::New(event)]);
    let answer = base.ask(Ask::List {
        view: ChatView::Main,
        first: 0,
        count: 200,
    });
    let row = answer.tell.iter().find_map(|told| match told {
        ToUi::Chats(list) => list.rows.iter().find(|row| row.chat == GROUP),
        _ => None,
    });
    assert_eq!(row.unwrap().deed.as_ref().unwrap().names.len(), 3);
}
