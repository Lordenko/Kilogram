//! Панель стікерів, GIF і емодзі.

use kg_ipc::{DocInfo, Glyph, Glyphs, Keep, LIBRARY, PanelNews, Place, SetInfo, Tab};
use kg_store::chats::{Doc, File, List, Listed, Pack, Stock, set_flags};

use super::*;
use crate::net::{Kit, Origin, Query, StockTold, StockWork, Then};

fn remote(id: i64, kind: MediaKind) -> Remote {
    let mut remote = Remote::sample(id, 100);
    remote.kind = kind;
    remote.kit = Some(Kit {
        id: 7,
        hash: 70,
        emoji: false,
    });
    remote
}

fn doc(id: i64) -> Doc {
    Doc {
        id,
        content: Content::Sticker.code(),
        place: remote(id, MediaKind::Sticker).encode().unwrap(),
        emoji: "👍".into(),
        flags: 0,
    }
}

fn pack(id: i64, version: i32) -> Pack {
    Pack {
        id,
        hash: id * 10,
        version,
        title: format!("набір {id}"),
        count: 2,
        flags: 0,
        cover: 1,
    }
}

fn listed(list: List, hash: i64, ids: &[i64]) -> Listed {
    let ids = ids.to_vec();
    Listed { list, hash, ids }
}

fn stock(docs: &[i64], packs: Vec<Pack>, lists: Vec<Listed>) -> Vec<Change> {
    let docs = docs.iter().map(|id| doc(*id)).collect();
    vec![Change::Stock(Box::new(Stock { docs, packs, lists }))]
}

fn panel(ask: StockAsk) -> Ask {
    Ask::Stock(Box::new(ask))
}

fn heard(base: &mut Base, told: StockTold) -> Answer {
    base.told(vec![Told::Stock(Box::new(told))])
}

/// Що сказано панелі, рядками.
fn said(answer: &Answer) -> Vec<String> {
    let news = answer.tell.iter().filter_map(|told| match told {
        ToUi::Panel(news) => Some(news),
        _ => None,
    });
    let docs = |docs: &[DocInfo]| -> Vec<String> {
        let one = |doc: &DocInfo| format!("{}{}", doc.id, if doc.kept { "+" } else { "" });
        docs.iter().map(one).collect()
    };
    let sets = |sets: &[SetInfo]| -> Vec<String> {
        let one = |set: &SetInfo| format!("{}{}", set.id, if set.added { "+" } else { "" });
        sets.iter().map(one).collect()
    };
    let line = |news: &PanelNews| match news {
        PanelNews::Sets {
            tab,
            found,
            sets: all,
        } => format!("sets {tab:?} {found} {:?}", sets(all)),
        PanelNews::Docs {
            place,
            start,
            end,
            docs: all,
        } => format!("docs {place:?} {start} {end} {:?}", docs(all)),
        PanelNews::Failed { place, why, .. } => format!("failed {place:?} {why:?}"),
        PanelNews::Drag(_) => panic!("not from here"),
        PanelNews::Used { premium, glyphs } => format!("used {premium} {}", glyphs.len()),
        PanelNews::SetIs(set) => format!("met {:?}", sets(std::slice::from_ref(set))),
    };
    news.map(line).collect()
}

fn asked(answer: &Answer) -> Vec<StockWork> {
    let works = answer.works.iter().map(|work| match work {
        Work::Stock(work) => work.clone(),
        _ => panic!("not a library work"),
    });
    works.collect()
}

fn kit(id: i64) -> Kit {
    Kit {
        id,
        hash: id * 10,
        emoji: false,
    }
}

/// Спершу — те, що є, а сервер питаємо раз: далі зміни каже він сам.
#[test]
fn a_page_opens_from_the_base_and_asks_once() {
    let mut base = base();
    let show = || panel(StockAsk::Show(Tab::Stickers, false));
    let answer = base.ask(show());
    assert!(said(&answer).is_empty());
    let all = [List::Stickers, List::Recent, List::Faved];
    let wanted = |hash| all.map(|list| StockWork::List(list, hash)).to_vec();
    assert!(asked(&answer) == wanted(0));

    let lists = vec![
        listed(List::Stickers, 5, &[7]),
        listed(List::Recent, 5, &[1, 2]),
        listed(List::Faved, 5, &[2]),
    ];
    let answer = base.apply(stock(&[1, 2], vec![pack(7, 3)], lists));
    let shown = [
        "sets Stickers false [\"7+\"]",
        "docs Recent true true [\"1\", \"2+\"]",
        "docs Faved true true [\"2+\"]",
    ];
    assert_eq!(said(&answer), shown);
    let answer = base.ask(show());
    assert_eq!(said(&answer), shown);
    assert!(asked(&answer).is_empty());

    // Змінили на іншому пристрої — питаємо знову, і вже з хешем.
    let answer = heard(&mut base, StockTold::Stale(List::Faved));
    assert!(asked(&answer) == [StockWork::List(List::Faved, 5)]);
    // Старе вже на екрані: про невдачу казати нема чого.
    let failed = StockTold::Failed {
        work: Box::new(StockWork::List(List::Faved, 5)),
        why: ChatRefusal::Offline,
        wait: 0,
    };
    assert!(said(&heard(&mut base, failed)).is_empty());
    // Нова синхронізація: про зміни без зв'язку сервер сам не скаже.
    let again = base.unanswered();
    let again: Vec<_> = again.into_iter().collect();
    assert!(again.len() == all.len());
}

#[test]
fn a_set_is_taken_again_only_when_it_changed() {
    let mut base = base();
    let own = vec![listed(List::Stickers, 1, &[7])];
    base.apply(stock(&[], vec![pack(7, 3)], own));
    let answer = base.ask(panel(StockAsk::Kit(7)));
    assert!(said(&answer).is_empty() && asked(&answer) == [StockWork::Kit(kit(7), 0)]);
    let whole = |version| vec![listed(List::Set(7), version, &[1, 2])];
    let answer = base.apply(stock(&[1, 2], vec![pack(7, 3)], whole(3)));
    let shown = ["docs Set(7) true true [\"1\", \"2\"]"];
    assert_eq!(said(&answer)[1..], shown);
    let answer = base.ask(panel(StockAsk::Kit(7)));
    assert!(said(&answer) == shown && asked(&answer).is_empty());
    base.apply(stock(&[], vec![pack(7, 4)], Vec::new()));
    let answer = base.ask(panel(StockAsk::Kit(7)));
    assert!(asked(&answer) == [StockWork::Kit(kit(7), 3)]);
    assert_eq!(
        said(&base.ask(panel(StockAsk::Kit(8)))),
        ["failed Set(8) Gone"]
    );
}

/// Новина про знайдене й самі документи приходять у будь-якому порядку.
#[test]
fn found_stickers_are_shown_when_they_are_in_the_base() {
    let find = |more| {
        panel(StockAsk::Find {
            tab: Tab::Stickers,
            more,
            text: "кіт".into(),
        })
    };
    let query = |number, from: &str| Query {
        number,
        tab: Tab::Stickers,
        text: "кіт".into(),
        from: from.into(),
    };
    let found = |number, docs: &[i64], next: &str| StockTold::Found {
        number,
        docs: docs.to_vec(),
        next: next.into(),
    };
    let mut base = base();
    let answer = base.ask(find(false));
    assert!(asked(&answer) == [StockWork::Find(Box::new(query(1, "")))]);
    // Гортнути ще нічого.
    assert!(base.ask(find(true)).works.is_empty());
    assert!(said(&heard(&mut base, found(1, &[1, 2], "50"))).is_empty());
    let answer = base.apply(stock(&[1, 2], Vec::new(), Vec::new()));
    let first = ["docs Found(Stickers) true false [\"1\", \"2\"]"];
    assert_eq!(said(&answer), first);

    let answer = base.ask(find(true));
    assert!(asked(&answer) == [StockWork::Find(Box::new(query(1, "50")))]);
    base.apply(stock(&[3], Vec::new(), Vec::new()));
    let answer = heard(&mut base, found(1, &[3], ""));
    assert_eq!(said(&answer), ["docs Found(Stickers) false true [\"3\"]"]);
    assert!(base.ask(find(true)).works.is_empty());

    base.apply(stock(&[], vec![pack(9, 1)], Vec::new()));
    let sets = StockTold::Sets {
        number: 1,
        sets: vec![9],
    };
    let answer = heard(&mut base, sets);
    assert_eq!(said(&answer), ["sets Stickers true [\"9\"]"]);

    // Шукають уже інше: відповідь на старе ні до чого.
    base.ask(find(false));
    assert!(said(&heard(&mut base, found(1, &[1], ""))).is_empty());
    // «Не вийшло» — не «нічого не знайдено», хоч би що тим часом лягло в базу.
    let failed = StockTold::Failed {
        work: Box::new(StockWork::Find(Box::new(query(2, "")))),
        why: ChatRefusal::Offline,
        wait: 0,
    };
    let answer = heard(&mut base, failed);
    assert_eq!(said(&answer), ["failed Found(Stickers) Offline"]);
    assert!(said(&base.apply(stock(&[4], Vec::new(), Vec::new()))).is_empty());
    base.ask(find(false));
    let answer = heard(&mut base, found(3, &[], ""));
    assert_eq!(said(&answer), ["docs Found(Stickers) true true []"]);
}

#[test]
fn unknown_emoji_are_asked_about_and_told_when_they_come() {
    let mut base = base();
    base.apply(stock(&[1], Vec::new(), Vec::new()));
    let answer = base.ask(panel(StockAsk::Emoji(vec![1, 2])));
    assert_eq!(said(&answer), ["docs Emoji true true [\"1\"]"]);
    assert!(asked(&answer) == [StockWork::Emoji(vec![2])]);
    assert!(base.unanswered() == [Work::Stock(StockWork::Emoji(vec![2]))]);
    let answer = base.apply(stock(&[2, 3], Vec::new(), Vec::new()));
    assert_eq!(said(&answer), ["docs Emoji true true [\"2\"]"]);
    assert!(base.unanswered().is_empty());
}

#[test]
fn used_emoji_are_kept_when_the_panel_closes() {
    let mut base = base();
    let glyphs = [Glyph::Text("👍".into()), Glyph::Custom(5)];
    let bytes = Glyphs::pack(&glyphs).unwrap();
    base.ask(panel(StockAsk::Used(bytes)));
    let answer = base.ask(panel(StockAsk::Show(Tab::Emoji, true)));
    assert_eq!(said(&answer)[0], "used true 2");
    assert!(asked(&answer).contains(&StockWork::Emoji(vec![5])));

    // UI каже лише взяте цього разу: попередніх він міг ще й не знати.
    let more = [Glyph::Custom(5), Glyph::Text("🐝".into())];
    for taken in [&more[..], &[]] {
        let ask = StockAsk::Used(Glyphs::pack(taken).unwrap());
        // Не записане ще не можна замінити тим, що взяли згодом.
        assert!(ask.replaces(&StockAsk::Used(Glyphs::pack(&[]).unwrap())));
        assert!(!ask.replaces(&StockAsk::Used(Glyphs::pack(&more).unwrap())));
        base.ask(panel(ask));
    }
    let answer = base.ask(panel(StockAsk::Show(Tab::Emoji, true)));
    let used = answer.tell.iter().find_map(|told| match told {
        ToUi::Panel(PanelNews::Used { glyphs, .. }) => Some(glyphs.clone()),
        _ => None,
    });
    let [five, bee] = more;
    assert!(used == Some(vec![five, bee, Glyph::Text("👍".into())]));
}

/// Стікер надсилають посиланням: вивантажувати нема чого, а в чаті його видно одразу.
#[test]
fn a_sticker_is_sent_without_an_upload() {
    let mut base = base();
    base.filled(PERSON, 1..11, 10);
    base.filled(CHANNEL, 1..5, 4);
    base.ask(open(PERSON, 0));
    base.apply(stock(&[1], Vec::new(), Vec::new()));
    let post = |chat: i64, doc| {
        panel(StockAsk::Post {
            room: chat.into(),
            reply: ReplyTo {
                id: 4,
                start: 0,
                len: 5,
            },
            doc,
            quiet: true,
        })
    };
    let answer = base.ask(post(PERSON, 1));
    let [Work::Send(out)] = answer.works.as_slice() else {
        panic!("not sent");
    };
    let load = out.load.as_ref().unwrap();
    let place = File {
        id: 1,
        place: doc(1).place,
    };
    assert!(load.doc == Some(place) && load.media.is_none());
    assert!(out.quiet && out.reply == 4);
    // Відповідають і стікером — на той самий виділений фрагмент.
    assert!(
        out.quote
            .as_ref()
            .is_some_and(|quote| quote.text == "текст")
    );
    let shown = messages(&answer)[0];
    let media = shown.media.as_ref().unwrap();
    assert!(shown.content == Content::Sticker && media.kind == MediaKind::Sticker);
    assert_eq!(refusal(&base.ask(post(PERSON, 9))), Some(ChatRefusal::Gone));
    let closed = base.ask(post(CHANNEL, 1));
    assert_eq!(refusal(&closed), Some(ChatRefusal::Forbidden));
    let secret = kg_store::chats::secret_number(5);
    let closed = base.ask(post(secret, 1));
    assert_eq!(refusal(&closed), Some(ChatRefusal::Forbidden));
}

fn sent_by(id: i32, kind: MediaKind, flags: u32) -> Change {
    let remote = remote(500 + i64::from(id), kind);
    let file = File {
        id: remote.file,
        place: remote.encode().unwrap(),
    };
    Change::New(Row {
        content: match kind {
            MediaKind::Gif => Content::Animation.code(),
            _ => Content::Sticker.code(),
        },
        file: Some(file),
        flags,
        ..row(PERSON, id)
    })
}

/// З повідомлення лишають і стікер, і GIF — але не те, що зберігати заборонено.
#[test]
fn a_message_gives_its_sticker_and_not_what_is_protected() {
    let mut base = base();
    base.filled(PERSON, 1..11, 10);
    base.apply(vec![
        sent_by(11, MediaKind::Vector, 0),
        sent_by(12, MediaKind::Gif, 0),
        sent_by(13, MediaKind::Gif, message_flags::PROTECTED),
        sent_by(14, MediaKind::Sticker, message_flags::PROTECTED),
    ]);
    let keep = |what, chat, id| {
        panel(StockAsk::Keep {
            what,
            chat,
            id,
            on: true,
        })
    };
    for (what, id) in [(Keep::Sticker, 11), (Keep::Gif, 12)] {
        let answer = base.ask(keep(what, PERSON, i64::from(id)));
        let [StockWork::Keep { doc, origin, .. }] = &asked(&answer)[..] else {
            panic!("not kept");
        };
        assert!(doc.file == 500 + i64::from(id) && *origin == Origin::Message(PERSON, id));
    }
    for (what, id) in [(Keep::Gif, 13), (Keep::Sticker, 14)] {
        let forbidden = base.ask(keep(what, PERSON, id));
        assert_eq!(refusal(&forbidden), Some(ChatRefusal::Forbidden));
    }
    // Не той вид і не той номер.
    for id in [11, 1, 99] {
        let answer = base.ask(keep(Keep::Gif, PERSON, id));
        assert!(refusal(&answer).is_some() && answer.works.is_empty());
    }
    let answer = base.ask(keep(Keep::Sticker, LIBRARY, 99));
    assert_eq!(said(&answer), ["failed Faved Gone"]);

    let answer = base.ask(panel(StockAsk::KitOf {
        chat: PERSON,
        id: 11,
    }));
    let met = Kit {
        id: 7,
        hash: 70,
        emoji: false,
    };
    // Чи він уже в людини, каже перелік своїх, а його ще не питали.
    let own = StockWork::List(List::Stickers, 0);
    assert!(said(&answer).is_empty() && asked(&answer) == [StockWork::Kit(met, 0), own]);
    let answer = base.apply(stock(&[1], vec![pack(7, 1)], Vec::new()));
    assert_eq!(said(&answer), ["met [\"7\"]"]);
    let strange = base.ask(panel(StockAsk::KitOf {
        chat: PERSON,
        id: 1,
    }));
    // Екран чекає на набір: відмова без нього лишила б його чекати вічно.
    assert_eq!(said(&strange), ["failed Set(0) Gone"]);
}

/// Який це набір, сервер каже лише у відповіді.
#[test]
fn icons_of_topics_come_without_a_message() {
    let mut base = base();
    let ask = || panel(StockAsk::KitOf { chat: 0, id: 0 });
    let answer = base.ask(ask());
    assert!(asked(&answer) == [StockWork::Kit(Kit::TOPICS, 0)]);
    let answer = heard(&mut base, StockTold::Met(Some(kit(7))));
    assert!(asked(&answer).contains(&StockWork::Kit(kit(7), 0)));
    let answer = base.apply(stock(&[1], vec![pack(7, 1)], Vec::new()));
    assert_eq!(said(&answer), ["met [\"7\"]"]);
    base.ask(ask());
    let refused = StockTold::Failed {
        work: Box::new(StockWork::Kit(Kit::TOPICS, 0)),
        why: ChatRefusal::Failed,
        wait: 0,
    };
    assert_eq!(said(&heard(&mut base, refused)), ["failed Set(0) Failed"]);
}

/// Записаний до цієї версії стікер набору не називає: про нього питають саме повідомлення.
#[test]
fn a_sticker_without_a_known_set_is_asked_about() {
    let mut base = base();
    base.filled(PERSON, 1..11, 10);
    let mut sent = sent_by(11, MediaKind::Vector, 0);
    let Change::New(row) = &mut sent else {
        panic!("not a message");
    };
    let file = row.file.as_mut().unwrap();
    let mut old = Remote::decode(file.id, &file.place).unwrap();
    old.kit = None;
    file.place = old.encode().unwrap();
    base.apply(vec![sent]);
    let ask = || {
        panel(StockAsk::KitOf {
            chat: PERSON,
            id: 11,
        })
    };
    let answer = base.ask(ask());
    let [StockWork::Fresh { origin, then, .. }] = &asked(&answer)[..] else {
        panic!("not asked");
    };
    assert!(*origin == Origin::Message(PERSON, 11) && *then == Then::Meet);
    // Зв'язок обірвався: екран досі чекає, тож питаємо ще раз.
    assert!(matches!(
        &base.unanswered()[..],
        [Work::Stock(StockWork::Fresh { .. })]
    ));
    let answer = heard(&mut base, StockTold::Met(Some(kit(7))));
    assert!(asked(&answer).contains(&StockWork::Kit(kit(7), 0)));
    let answer = base.apply(stock(&[1], vec![pack(7, 1)], Vec::new()));
    assert_eq!(said(&answer), ["met [\"7\"]"]);
    assert!(base.unanswered().is_empty());

    base.ask(ask());
    let answer = heard(&mut base, StockTold::Met(None));
    assert_eq!(said(&answer), ["failed Set(0) Gone"]);
    base.ask(ask());
    let work = asked(&base.ask(ask())).remove(0);
    let failed = StockTold::Failed {
        work: Box::new(work),
        why: ChatRefusal::Offline,
        wait: 0,
    };
    assert_eq!(said(&heard(&mut base, failed)), ["failed Set(0) Offline"]);
}

/// Набір додають і без панелі, з аркуша над повідомленням: кнопка мусить змінитись.
#[test]
fn a_set_added_without_the_panel_is_told_about() {
    let mut base = base();
    base.apply(stock(&[1], vec![pack(7, 1)], Vec::new()));
    base.ask(panel(StockAsk::Kit(7)));
    let answer = heard(&mut base, StockTold::Stale(List::Stickers));
    assert!(asked(&answer) == [StockWork::List(List::Stickers, 0)]);
    let own = vec![listed(List::Stickers, 1, &[7])];
    let answer = base.apply(stock(&[], Vec::new(), own));
    assert_eq!(said(&answer), ["sets Stickers false [\"7+\"]"]);
    // Уже нічого не показано: далі не питаємо.
    base.ask(panel(StockAsk::Used(Glyphs::pack(&[]).unwrap())));
    let answer = heard(&mut base, StockTold::Stale(List::Stickers));
    assert!(answer.works.is_empty());
}

/// Чим позначити набір, перелік не каже: беруть по одному й лише для відкритої сторінки.
#[test]
fn own_sets_get_their_pictures_one_by_one() {
    let bare = |id| Pack {
        cover: 0,
        ..pack(id, 3)
    };
    let show = || panel(StockAsk::Show(Tab::Stickers, false));
    let kits = |answer: &Answer| -> Vec<StockWork> {
        let all = asked(answer).into_iter();
        all.filter(|work| matches!(work, StockWork::Kit(..)))
            .collect()
    };
    let own = vec![listed(List::Stickers, 1, &[4, 5, 6])];
    let mut base = base();
    // Сторінку закрито: нікому.
    let sets = vec![bare(4), pack(5, 3), bare(6)];
    assert!(asked(&base.apply(stock(&[1], sets, own))).is_empty());
    assert!(kits(&base.ask(show())) == [StockWork::Kit(kit(4), 0)]);
    assert!(asked(&heard(&mut base, StockTold::Stale(List::Gifs))).is_empty());
    let whole = vec![listed(List::Set(4), 3, &[1])];
    let answer = base.apply(stock(&[1], vec![pack(4, 3)], whole));
    assert!(kits(&answer) == [StockWork::Kit(kit(6), 0)]);
    // Про таку невдачу людині казати нема чого: вона цього не просила.
    let failed = StockTold::Failed {
        work: Box::new(StockWork::Kit(kit(6), 0)),
        why: ChatRefusal::Failed,
        wait: 0,
    };
    let answer = heard(&mut base, failed);
    assert!(said(&answer).is_empty() && asked(&answer).is_empty());
    // Відкрили знову — ще одна спроба.
    assert!(kits(&base.ask(show())) == [StockWork::Kit(kit(6), 0)]);
}

#[test]
fn an_emoji_set_belongs_to_the_other_page() {
    let mut base = base();
    let emoji = Pack {
        flags: set_flags::EMOJI,
        ..pack(4, 1)
    };
    let own = vec![listed(List::Emoji, 1, &[4]), listed(List::Stickers, 1, &[])];
    base.apply(stock(&[], vec![emoji], own));
    let answer = base.ask(panel(StockAsk::Show(Tab::Emoji, false)));
    assert_eq!(said(&answer), ["used false 0", "sets Emoji false [\"4+\"]"]);
    let answer = base.ask(panel(StockAsk::Kit(4)));
    let kit = Kit {
        emoji: true,
        ..kit(4)
    };
    assert!(asked(&answer) == [StockWork::Kit(kit, 0)]);
    assert_eq!(StockTold::Stale(List::Emoji), StockTold::Stale(List::Emoji));
    assert_eq!(Place::Set(4), Place::Set(4));
}
