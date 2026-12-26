//! Стікери, GIF і власні емодзі: переліки, прибирання зайвого й черга.

use super::*;

fn doc(id: i64) -> Doc {
    Doc {
        id,
        content: 3,
        place: vec![4, 2],
        emoji: "🐈".into(),
        flags: doc_flags::TINT,
    }
}

fn pack(id: i64) -> Pack {
    Pack {
        id,
        hash: 5,
        version: 6,
        title: format!("набір {id}"),
        count: 7,
        flags: 0,
        cover: 8,
    }
}

fn listed(list: List, ids: &[i64]) -> Listed {
    Listed {
        list,
        hash: 9,
        ids: ids.to_vec(),
    }
}

fn stock(chats: &mut Chats<'_>, stock: Stock) -> Touched {
    apply(chats, &[Change::Stock(Box::new(stock))])
}

#[test]
fn a_list_keeps_its_order_and_tells_what_is_new() {
    with("stock", |chats| {
        assert!(chats.listed(List::Recent).unwrap().is_none());
        let touched = stock(
            chats,
            Stock {
                docs: vec![doc(1), doc(2), doc(-3)],
                packs: vec![pack(10), pack(11)],
                lists: vec![
                    listed(List::Recent, &[2, -3, 1]),
                    listed(List::Stickers, &[11, 10]),
                    listed(List::Set(10), &[1]),
                ],
            },
        );
        assert_eq!(touched.docs, [-3, 1, 2].into());
        assert_eq!(touched.packs, [10, 11].into());
        assert_eq!(touched.lists.len(), 3);
        let recent = chats.listed(List::Recent).unwrap().unwrap();
        assert_eq!((recent.hash, &recent.ids[..]), (9, &[2, -3, 1][..]));
        // Невідомого немає, решта — в тому порядку, у якому питали.
        let ids: Vec<i64> = chats
            .docs(&[-3, 99, 2])
            .unwrap()
            .iter()
            .map(|doc| doc.id)
            .collect();
        assert_eq!(ids, [-3, 2]);
        assert!(chats.packs(&[11]).unwrap()[0] == pack(11));
        // Відповідь без обкладинки відомої не стирає.
        let bare = Pack {
            cover: 0,
            count: 9,
            ..pack(11)
        };
        let packs = vec![bare];
        stock(
            chats,
            Stock {
                packs,
                ..Stock::default()
            },
        );
        let known = &chats.packs(&[11]).unwrap()[0];
        assert_eq!((known.cover, known.count), (8, 9));
    });
}

/// Та сама відповідь сервера — жодного запису: інакше за двома знімками диска видно було б, що
/// панель відкривали (інваріант 18).
#[test]
fn the_same_answer_writes_nothing() {
    with("same", |chats| {
        let answer = || Stock {
            docs: vec![doc(1), doc(2)],
            packs: vec![pack(10)],
            lists: vec![listed(List::Recent, &[2, 1]), listed(List::Faved, &[])],
        };
        stock(chats, answer());
        let changes = chats.conn.total_changes();
        let touched = stock(chats, answer());
        assert_eq!(chats.conn.total_changes(), changes);
        // А хто питав, відповідь отримає.
        assert_eq!(touched.docs, [1, 2].into());
        // Без обкладинки — теж нічого нового, а решта змін — на місці.
        let bare = Pack {
            cover: 0,
            ..pack(10)
        };
        stock(
            chats,
            Stock {
                packs: vec![bare],
                ..Stock::default()
            },
        );
        assert_eq!(chats.conn.total_changes(), changes);
        let renamed = Pack {
            title: "інша".into(),
            ..pack(10)
        };
        stock(
            chats,
            Stock {
                packs: vec![renamed],
                ..Stock::default()
            },
        );
        assert_eq!(chats.packs(&[10]).unwrap()[0].title, "інша");
    });
}

#[test]
fn what_no_list_names_goes_first() {
    with("stock-trim", |chats| {
        let many = 2300;
        let sets: Vec<i64> = (1..=300).collect();
        stock(
            chats,
            Stock {
                docs: (1..=many).map(doc).collect(),
                packs: sets.iter().map(|id| pack(*id)).collect(),
                lists: vec![
                    listed(List::Faved, &[1]),
                    listed(List::Stickers, &[2]),
                    listed(List::Set(2), &[3]),
                    // Чужий набір, на який лише дивились: зникне разом зі своїм переліком.
                    listed(List::Set(5), &[4]),
                ],
            },
        );
        let left = chats.docs(&[1, 2, 3, 4, many]).unwrap();
        let left: Vec<i64> = left.iter().map(|doc| doc.id).collect();
        assert_eq!(left, [1, 3, many]);
        assert!(chats.listed(List::Set(5)).unwrap().is_none());
        assert_eq!(chats.packs(&sets).unwrap().len(), 51);
    });
}

#[test]
fn used_emoji_are_replaced_whole() {
    with("stock-used", |chats| {
        assert!(chats.used().unwrap().is_empty());
        chats.set_used(&[1, 2, 3]).unwrap();
        chats.set_used(&[4]).unwrap();
        assert_eq!(chats.used().unwrap(), [4]);
    });
}

/// Стікер із черги знає, де він лежить.
#[test]
fn a_queued_document_finds_its_place() {
    with("stock-queue", queued);
}

fn queued(chats: &mut Chats<'_>) {
    fresh(chats, PERSON, 10, 10, 0);
    let docs = vec![doc(1)];
    stock(
        chats,
        Stock {
            docs,
            ..Stock::default()
        },
    );
    let there = File {
        id: 1,
        place: Vec::new(),
    };
    let out = Outgoing {
        num: 0,
        random: 77,
        chat: PERSON,
        topic: 0,
        text: String::new(),
        marks: Vec::new(),
        reply: 0,
        quote: None,
        excerpt: String::new(),
        edit: 0,
        load: Some(Load {
            content: 3,
            name: String::new(),
            media: None,
            size: 100,
            sides: (512, 512),
            seconds: 0,
            length: 0,
            wave: Vec::new(),
            cover: Vec::new(),
            doc: Some(there),
            spoiler: true,
        }),
        album: None,
        forward: None,
        quiet: true,
        later: 0,
    };
    // Стікер іде повз поле вводу: набраного він не стирає.
    assert!(!out.is_typed());
    chats.enqueue(vec![out], 1000).unwrap().unwrap();
    let queued = chats.snapshot().unwrap().outbox.remove(0);
    assert!(queued.quiet);
    let load = queued.load.unwrap();
    assert!(load.spoiler);
    assert_eq!(load.doc.unwrap().place, [4, 2]);
    let shown = chats.outbox(PERSON.into()).unwrap().remove(0);
    let Some(Attached::Queued(load)) = shown.file else {
        panic!("стікера немає");
    };
    assert_eq!(load.doc.unwrap().id, 1);
}
