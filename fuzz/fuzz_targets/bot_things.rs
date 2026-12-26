//! Кнопки ботів, картки посилань, місця, події й запрошення: усе це пишуть чужі люди (інваріант
//! 10). Жодної паніки, кожна межа діє, а записане в базу читається таким самим: за номером кнопки
//! ядро бере дані саме з цього запису.
#![no_main]
#![allow(dead_code, reason = "ядро кличе й те, чого тут не перевірити")]

#[path = "../../crates/kg-core/src/net/basics.rs"]
mod basics;
#[path = "../../crates/kg-core/src/net/reach.rs"]
mod reach;

use grammers_tl_types::{Deserializable, enums, types};
use kg_ipc::{
    CARD_TEXT_MAX, DEED_NAMES_MAX, FACES_MAX, KEYS_MAX, LINE_MAX, URL_MAX, is_on_earth, read_spot,
};
use libfuzzer_sys::fuzz_target;
use reach::{Act, Board, Body, Card, Invite, Rows};

fn read<T: Deserializable>(bytes: &[u8]) -> Option<T> {
    T::from_bytes(bytes).ok()
}

fn keys(rows: &Rows) {
    assert!(rows.iter().map(Vec::len).sum::<usize>() <= KEYS_MAX);
    assert!(rows.iter().all(|row| !row.is_empty()));
    for key in rows.iter().flatten() {
        assert!(key.text.len() <= LINE_MAX);
        if let Act::Url(url) | Act::Login { url, .. } = &key.act {
            assert!(url.len() <= URL_MAX);
        }
    }
}

/// Те саме, що ядро кладе в базу й бере з неї.
fn stored(body: &Body) {
    assert!(Body::decode(&body.encode()) == *body);
}

fn board(markup: &enums::ReplyMarkup) {
    for ours in [true, false] {
        if let Some(record) = reach::board(markup, ours).filter(|record| !record.is_empty()) {
            let board = Board::decode(&record).unwrap();
            assert!(board.hint.len() <= LINE_MAX);
            keys(&board.keys);
        }
    }
    let rows = reach::keys(markup);
    keys(&rows);
    stored(&Body {
        keys: rows,
        ..Body::default()
    });
}

fn card(card: Option<Card>) {
    if let Some(card) = card {
        for text in [&card.site, &card.title, &card.shown] {
            assert!(text.len() <= LINE_MAX);
        }
        assert!(card.text.len() <= CARD_TEXT_MAX && card.url.len() <= URL_MAX);
        assert!(Card::decode(&card.encode()) == Some(card));
    }
}

fn media(media: &enums::MessageMedia) {
    let (spot, person) = (reach::spot(media, 1), reach::person(media));
    if let Some(spot) = &spot {
        assert!(is_on_earth(spot.lat, spot.long));
    }
    stored(&Body {
        spot,
        person,
        ..Body::default()
    });
    card(reach::card(media).0);
}

fn invite(invite: &Invite) {
    assert!(invite.title.len() <= LINE_MAX && invite.about.len() <= CARD_TEXT_MAX);
    assert!(invite.names.len() <= FACES_MAX);
}

fuzz_target!(|bytes: &[u8]| {
    let Some((what, bytes)) = bytes.split_first() else {
        return;
    };
    // Кнопку саму підібрати легше, ніж цілу клавіатуру: множимо її тут.
    let many = usize::from(what >> 4) * 9 + 1;
    match what % 11 {
        0 => {
            if let Some(key) = read::<enums::KeyboardInlineButton>(bytes) {
                let row = types::KeyboardInlineButtonRow {
                    buttons: vec![key; many],
                };
                let rows = vec![row.into(); 2];
                let force_reply = false;
                board(&types::ReplyInlineMarkup { force_reply, rows }.into());
            }
        }
        1 => {
            if let Some(key) = read::<enums::KeyboardButton>(bytes) {
                let row = types::KeyboardButtonRow {
                    buttons: vec![key; many],
                };
                let markup = types::ReplyKeyboardMarkup {
                    resize: true,
                    single_use: false,
                    selective: many % 2 == 0,
                    persistent: false,
                    force_reply: false,
                    rows: vec![row.into(); 2],
                    placeholder: None,
                };
                board(&markup.into());
            }
        }
        2 => {
            if let Some(markup) = read(bytes) {
                board(&markup);
            }
        }
        3 => {
            if let Some(thing) = read(bytes) {
                media(&thing);
            }
        }
        4 => {
            if let Some(page) = read::<enums::WebPage>(bytes) {
                card(reach::page_card(&page, many % 2 == 0, false));
            }
        }
        5 => {
            if let Some(action) = read(bytes) {
                let deed = reach::deed(&action, 1);
                if let Some(deed) = &deed {
                    assert!(deed.who.len() <= DEED_NAMES_MAX);
                }
                stored(&Body {
                    deed,
                    ..Body::default()
                });
            }
        }
        6 => {
            if let Some(chat) = read::<types::ChatInvite>(bytes) {
                invite(&reach::invite(&chat));
            }
        }
        7 => {
            if let Some(found) = read(bytes).and_then(|chat| reach::peek(&chat)) {
                invite(&found);
            }
        }
        8 => {
            if let Some(command) = read::<enums::BotCommand>(bytes) {
                let all = reach::commands(&vec![command; many]);
                assert!(all.len() <= 100);
                assert!(all.iter().all(|one| one.about.len() <= LINE_MAX));
            }
            read(bytes).and_then(|replies| reach::comments(&replies));
        }
        9 => {
            if let Some((lat, long)) = std::str::from_utf8(bytes).ok().and_then(read_spot) {
                assert!(is_on_earth(lat, long));
            }
        }
        // Запис бази: зіпсований диск не мусить валити ядро.
        _ => {
            let _ = (Body::decode(bytes), Card::decode(bytes));
            let _ = Board::decode(bytes);
        }
    }
});
