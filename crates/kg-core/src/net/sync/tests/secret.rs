//! Секретні чати очима синхронізації: порядок новин, порядок пакетів і що означає відмова.

use kg_store::chats::{SecretNews, secret_number};

use super::*;
use crate::net::Parcel;

const ID: i32 = 77;

fn chat() -> i64 {
    secret_number(ID)
}

fn ready() -> enums::EncryptedChat {
    types::EncryptedChat {
        id: ID,
        access_hash: 700,
        date: 900,
        admin_id: PERSON,
        participant_id: ME,
        g_a_or_b: vec![1; 256],
        key_fingerprint: 5,
    }
    .into()
}

fn gone() -> enums::EncryptedChat {
    types::EncryptedChatDiscarded {
        history_deleted: false,
        id: ID,
    }
    .into()
}

fn letter(random_id: i64) -> enums::EncryptedMessage {
    types::EncryptedMessage {
        random_id,
        chat_id: ID,
        date: 901,
        bytes: vec![2; 64],
        file: enums::EncryptedFile::Empty,
    }
    .into()
}

fn encryption(chat: enums::EncryptedChat) -> enums::Update {
    types::UpdateEncryption { chat, date: 900 }.into()
}

fn parcel(number: u32) -> Work {
    Work::Secret(SecretWork::Send(Parcel {
        chat: chat(),
        number,
        random: number.into(),
        service: false,
        bytes: vec![u8::try_from(number).unwrap(); 8],
        file: None,
    }))
}

/// Синхронізація, яка знає право звертатись до чату.
fn open() -> Sync {
    let mut snapshot = known();
    snapshot.hashes.push((chat(), 700));
    settled(snapshot)
}

fn news(changes: Vec<Change>) -> Vec<SecretNews> {
    let news = changes.into_iter().filter_map(|change| match change {
        Change::Secret(news) => Some(news),
        _ => None,
    });
    news.collect()
}

/// Чат відкривається раніше за перше повідомлення в ньому, а закривається після останнього, хоч би
/// в якому порядку їх назвала різниця. І лічильник скриньки йде тим самим записом.
#[test]
fn letters_stand_between_opening_and_closing() {
    let mut sync = open();
    sync.reconnected();
    let difference = enums::updates::Difference::Difference(types::updates::Difference {
        topics: None,
        new_messages: Vec::new(),
        new_encrypted_messages: vec![letter(1), letter(2)],
        other_updates: vec![encryption(gone()), encryption(ready())],
        chats: Vec::new(),
        users: Vec::new(),
        state: types::updates::State { qts: 3, ..state(1) }.into(),
    });
    answer(&mut sync, Ask::Difference, difference.to_bytes());
    let changes = changes(&mut sync);
    let at = changes.iter().find_map(|change| match change {
        Change::State(state) => Some(state.qts),
        _ => None,
    });
    assert_eq!(at, Some(3));
    let told = |chat: enums::EncryptedChat| SecretNews::Chat {
        tl: chat.to_bytes(),
        date: 900,
    };
    assert!(
        news(changes)
            == [
                told(ready()),
                SecretNews::Letter(letter(1).to_bytes()),
                SecretNews::Letter(letter(2).to_bytes()),
                told(gone()),
            ]
    );
}

/// Право звертатись приходить разом із чатом: без нього не надіслати нічого.
#[test]
fn a_new_chat_can_be_written_to_at_once() {
    let mut sync = settled(known());
    let request = SecretWork::Request {
        chat: chat(),
        user: PERSON,
        g_a: vec![3; 256],
    };
    sync.add(Work::Secret(request));
    let (ask, _) = is_work(sync.next());
    sync.answered(ask, Ok(ready().to_bytes()));
    assert_eq!(news(changes(&mut sync)).len(), 1);
    sync.add(parcel(0));
    let (_, body) = is_work(sync.next());
    let sent = functions::messages::SendEncrypted::from_bytes(&body[4..]).unwrap();
    let enums::InputEncryptedChat::Chat(peer) = sent.peer;
    assert_eq!((peer.chat_id, peer.access_hash), (ID, 700));
}

#[test]
fn parcels_keep_their_order_and_a_new_one_takes_the_place_of_its_old() {
    let mut sync = open();
    for number in 0..3 {
        sync.add(parcel(number));
    }
    let Work::Secret(SecretWork::Send(mut blank)) = parcel(1) else {
        unreachable!();
    };
    blank.bytes = vec![9; 8];
    sync.add(Work::Secret(SecretWork::Send(blank)));
    // Перший чекає — чекають усі: номери мусять іти підряд.
    let (ask, _) = is_work(sync.next());
    sync.answered(ask, Err(refused(420, "FLOOD_WAIT", Some(30))));
    assert!(sync.next().is_none());
    sync.paused.clear();
    let mut bodies = Vec::new();
    while let Some((ask, body)) = sync.next() {
        let sent = functions::messages::SendEncrypted::from_bytes(&body[4..]).unwrap();
        bodies.push(sent.data[0]);
        let date = types::messages::SentEncryptedMessage { date: 950 };
        let date = enums::messages::SentEncryptedMessage::from(date);
        sync.answered(ask, Ok(date.to_bytes()));
    }
    assert_eq!(bodies, [0, 9, 2]);
    let sent = news(changes(&mut sync));
    assert_eq!(sent.len(), 3);
    assert!(matches!(
        sent[1],
        SecretNews::Sent {
            number: 1,
            date: 950,
            ..
        }
    ));
}

/// Файл їде окремим запитом, а відповідь каже, де він тепер лежить.
#[test]
fn a_parcel_with_a_file_brings_its_place_back() {
    let mut sync = open();
    let Work::Secret(SecretWork::Send(mut with)) = parcel(0) else {
        unreachable!();
    };
    let input: enums::InputEncryptedFile = types::InputEncryptedFile {
        id: 5,
        access_hash: 6,
    }
    .into();
    with.file = Some(input.to_bytes());
    sync.add(Work::Secret(SecretWork::Send(with)));
    let (ask, body) = is_work(sync.next());
    let sent = functions::messages::SendEncryptedFile::from_bytes(&body[4..]).unwrap();
    assert!(sent.file == input && sent.data == [0; 8] && sent.random_id == 0);
    let file: enums::EncryptedFile = types::EncryptedFile {
        id: 5,
        access_hash: 6,
        size: 32,
        dc_id: 2,
        key_fingerprint: 7,
    }
    .into();
    let answer = types::messages::SentEncryptedFile {
        date: 950,
        file: file.clone(),
    };
    let answer = enums::messages::SentEncryptedMessage::from(answer);
    sync.answered(ask, Ok(answer.to_bytes()));
    let sent = news(changes(&mut sync));
    let [
        SecretNews::Sent {
            file: told,
            date: 950,
            ..
        },
    ] = sent.as_slice()
    else {
        panic!("не надіслано");
    };
    assert_eq!(*told, Some(file.to_bytes()));
}

#[test]
fn a_closed_chat_takes_its_parcels_away() {
    let mut sync = open();
    sync.add(parcel(0));
    let discard = SecretWork::Discard {
        chat: chat(),
        for_all: false,
    };
    sync.add(Work::Secret(discard.clone()));
    // Прощання чекає на зв'язок, скільки б його не було.
    sync.offline();
    assert_eq!(sync.works.len(), 1);
    assert!(sync.works[0].work == Work::Secret(discard));
    let (ask, _) = is_work(sync.next());
    sync.answered(ask, Err(refused(400, "ENCRYPTION_ALREADY_DECLINED", None)));
    let left = [SecretNews::Left(chat())];
    assert!(news(changes(&mut sync)) == left && sync.works.is_empty());
    // І без відмови — теж: удруге прощатись не треба.
    let discard = SecretWork::Discard {
        chat: chat(),
        for_all: true,
    };
    sync.add(Work::Secret(discard));
    let (ask, _) = is_work(sync.next());
    sync.answered(ask, Ok(true.to_bytes()));
    assert!(news(changes(&mut sync)) == left);
}

/// Сервер просить не поспішати з новими чатами: у наявних пишеться, а людина знає, скільки чекати.
#[test]
fn a_pause_for_new_chats_does_not_stop_the_old_ones() {
    let mut sync = open();
    sync.add(Work::Secret(SecretWork::Request {
        chat: secret_number(78),
        user: PERSON,
        g_a: vec![3; 256],
    }));
    let (ask, _) = is_work(sync.next());
    sync.answered(ask, Err(refused(420, "FLOOD_WAIT", Some(600))));
    let told = Told::Refused {
        chat: secret_number(78),
        why: ChatRefusal::TooMany,
        wait: 600,
        edit: 0,
    };
    assert_eq!(sync.told(), [told]);
    sync.add(parcel(0));
    let (_, body) = is_work(sync.next());
    assert!(functions::messages::SendEncrypted::from_bytes(&body[4..]).is_ok());
}

#[test]
fn a_refusal_says_what_became_of_the_chat() {
    let accept = || {
        Work::Secret(SecretWork::Accept {
            chat: chat(),
            g_b: vec![4; 256],
            key: 5,
        })
    };
    let request = || {
        Work::Secret(SecretWork::Request {
            chat: chat(),
            user: PERSON,
            g_a: vec![3; 256],
        })
    };
    let sent = SecretNews::Sent {
        chat: chat(),
        number: 0,
        date: 0,
        file: None,
    };
    let failed = SecretNews::Refused {
        chat: chat(),
        number: 0,
    };
    let cases = [
        (
            parcel(0),
            400,
            "ENCRYPTION_DECLINED",
            Some(SecretNews::Gone(chat())),
        ),
        (
            parcel(0),
            403,
            "USER_IS_BLOCKED",
            Some(SecretNews::Gone(chat())),
        ),
        (parcel(0), 400, "DATA_INVALID", Some(failed)),
        (parcel(0), 400, "RANDOM_ID_DUPLICATE", Some(sent)),
        (
            accept(),
            400,
            "ENCRYPTION_ALREADY_ACCEPTED",
            Some(SecretNews::Accepted(chat())),
        ),
        (
            accept(),
            400,
            "ENCRYPTION_ALREADY_DECLINED",
            Some(SecretNews::Gone(chat())),
        ),
        (request(), 400, "RANDOM_ID_DUPLICATE", None),
        (
            request(),
            403,
            "USER_PRIVACY_RESTRICTED",
            Some(SecretNews::Gone(chat())),
        ),
    ];
    for (work, code, name, expected) in cases {
        let mut sync = open();
        let tells = matches!(expected, Some(SecretNews::Gone(_))) && work == request();
        sync.add(work);
        let (ask, _) = is_work(sync.next());
        sync.answered(ask, Err(refused(code, name, None)));
        assert!(
            news(changes(&mut sync)) == Vec::from_iter(expected),
            "{name}"
        );
        // Чому чат не почався, людина мусить знати; про решту скаже сам чат.
        assert_eq!(sync.told().len(), usize::from(tells), "{name}");
    }
    // Файл, якого сервер уже не має: удруге той самий пакет не допоможе.
    let mut sync = open();
    let Work::Secret(SecretWork::Send(mut lost)) = parcel(3) else {
        unreachable!();
    };
    let input = types::InputEncryptedFileUploaded {
        id: 1,
        parts: 1,
        md5_checksum: String::new(),
        key_fingerprint: 2,
    };
    lost.file = Some(enums::InputEncryptedFile::from(input).to_bytes());
    sync.add(Work::Secret(SecretWork::Send(lost)));
    let (ask, _) = is_work(sync.next());
    sync.answered(ask, Err(refused(400, "FILE_PART_MISSING", Some(0))));
    let (chat, number) = (chat(), 3);
    assert!(news(changes(&mut sync)) == [SecretNews::Lost { chat, number }]);
    assert!(sync.works.is_empty() && sync.told().is_empty());
    // Збій сервера — не відмова.
    let mut sync = open();
    sync.add(parcel(0));
    let (ask, _) = is_work(sync.next());
    sync.answered(ask, Err(refused(-503, "Timeout", None)));
    assert!(news(changes(&mut sync)).is_empty() && sync.works.len() == 1);
}

#[test]
fn a_group_is_not_waited_for_without_a_network() {
    let mut sync = open();
    sync.add(Work::Secret(SecretWork::Group(0)));
    sync.offline();
    let why = ChatRefusal::Offline;
    assert_eq!(sync.told(), [Told::NoGroup { why, wait: 0 }]);
}
