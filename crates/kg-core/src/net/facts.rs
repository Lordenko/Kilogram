//! Що ще сказав сервер про людину, чат чи повідомлення: база тримає його слова цілими, а в рядки
//! розкладено лише те, що потрібно щодня.
//!
//! Записане іншою версією схеми не читаємо: такого об'єкта ніби ще немає, доки сервер не пришле
//! його знову.

use grammers_tl_types::{Deserializable, Serializable, enums};
use kg_ipc::{FactsInfo, LINE_MAX};

use super::LAYER;
use super::parse::{bars, number, one_line};

/// Хто це.
#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct Acquainted {
    /// @ім'я без @.
    pub(crate) name: String,
    /// Дата-центр фото; 0 — фото немає.
    pub(crate) dc: i32,
    pub(crate) members: u32,
    /// Людина чи бот, а не група й не канал.
    pub(crate) user: bool,
    pub(crate) premium: bool,
    /// Бот, якого можна підключити до свого акаунта.
    pub(crate) business: bool,
    /// Сам Telegram.
    pub(crate) support: bool,
}

/// Головне ім'я: з кількох діє те, яке ввімкнено.
pub(super) fn name(main: Option<&String>, all: Option<&Vec<enums::Username>>) -> String {
    let active = all.into_iter().flatten().find_map(|one| {
        let enums::Username::Username(one) = one;
        one.active.then_some(&one.username)
    });
    main.or(active)
        .map(|name| one_line(name, LINE_MAX))
        .unwrap_or_default()
}

fn count(raw: Option<i32>) -> u32 {
    raw.and_then(|count| u32::try_from(count).ok()).unwrap_or(0)
}

fn chat_dc(photo: &enums::ChatPhoto) -> i32 {
    match photo {
        enums::ChatPhoto::Photo(photo) => photo.dc_id,
        enums::ChatPhoto::Empty => 0,
    }
}

pub(crate) fn acquaint(layer: i32, tl: &[u8]) -> Option<Acquainted> {
    if layer != LAYER {
        return None;
    }
    if let Ok(enums::User::User(user)) = enums::User::from_bytes(tl) {
        return Some(Acquainted {
            name: name(user.username.as_ref(), user.usernames.as_ref()),
            dc: match &user.photo {
                Some(enums::UserProfilePhoto::Photo(photo)) => photo.dc_id,
                _ => 0,
            },
            members: 0,
            user: true,
            premium: user.premium,
            business: user.bot && user.bot_business,
            support: user.support,
        });
    }
    match enums::Chat::from_bytes(tl).ok()? {
        enums::Chat::Chat(chat) => Some(Acquainted {
            dc: chat_dc(&chat.photo),
            members: count(Some(chat.participants_count)),
            ..Acquainted::default()
        }),
        enums::Chat::Channel(chat) => Some(Acquainted {
            name: name(chat.username.as_ref(), chat.usernames.as_ref()),
            dc: chat_dc(&chat.photo),
            members: count(chat.participants_count),
            ..Acquainted::default()
        }),
        _ => None,
    }
}

/// Як записати людину контактом: телефон, ім'я й прізвище. `None` — телефону нам не сказано.
pub(crate) fn phone_card(layer: i32, tl: &[u8]) -> Option<(String, String, String)> {
    if layer != LAYER {
        return None;
    }
    let enums::User::User(user) = enums::User::from_bytes(tl).ok()? else {
        return None;
    };
    let part = |part: Option<String>| part.map(|part| one_line(&part, LINE_MAX));
    let phone = part(user.phone).filter(|phone| !phone.is_empty())?;
    let (first, last) = (part(user.first_name), part(user.last_name));
    Some((phone, first.unwrap_or_default(), last.unwrap_or_default()))
}

/// Чи можна коментувати, не вступивши до групи: так дозволяє більшість груп при каналах.
pub(crate) fn takes_comments(layer: i32, tl: &[u8]) -> bool {
    if layer != LAYER {
        return false;
    }
    let Ok(enums::Chat::Channel(chat)) = enums::Chat::from_bytes(tl) else {
        return false;
    };
    let paid = chat.send_paid_messages_stars.is_some_and(|stars| stars > 0);
    let barred = [&chat.banned_rights, &chat.default_banned_rights];
    let barred = barred.into_iter().any(|rights| bars(rights.as_ref()));
    chat.megagroup && !chat.join_to_send && !paid && !barred
}

/// Дата-центр, номер, довжина й тип файла.
fn file(media: Option<&enums::MessageMedia>) -> (i32, i64, i64, String) {
    use enums::MessageMedia as M;
    match media {
        Some(M::Photo(media)) => match &media.photo {
            Some(enums::Photo::Photo(photo)) => (photo.dc_id, photo.id, 0, String::new()),
            _ => Default::default(),
        },
        Some(M::Document(media)) => match &media.document {
            Some(enums::Document::Document(document)) => (
                document.dc_id,
                document.id,
                document.size,
                one_line(&document.mime_type, LINE_MAX),
            ),
            _ => Default::default(),
        },
        _ => Default::default(),
    }
}

/// Подробиці повідомлення (F56). Номер чату, свій і дату дописує той, хто питав.
pub(crate) fn facts(layer: i32, tl: &[u8]) -> Option<FactsInfo> {
    if layer != LAYER {
        return None;
    }
    let enums::Message::Message(m) = enums::Message::from_bytes(tl).ok()? else {
        return None;
    };
    let forwarded = m.fwd_from.as_ref();
    let forwarded = forwarded.map(|enums::MessageFwdHeader::Header(header)| header);
    let origin = forwarded.and_then(|header| number(header.from_id.as_ref()?));
    let (dc, file, size, mime) = file(m.media.as_ref());
    Some(FactsInfo {
        edited: m.edit_date.unwrap_or(0),
        via: m.via_bot_id.or(m.via_business_bot_id).unwrap_or(0),
        views: count(m.views),
        forwards: count(m.forwards),
        origin: origin.unwrap_or(0),
        origin_date: forwarded.map_or(0, |header| header.date),
        album: m.grouped_id.unwrap_or(0),
        dc: u8::try_from(dc).unwrap_or(0),
        file,
        size: u64::try_from(size).unwrap_or(0),
        mime,
        ..FactsInfo::default()
    })
}

/// Опитування, як його прислав сервер: щоб закрити своє, його треба надіслати цілим.
pub(crate) fn poll_of(layer: i32, tl: &[u8]) -> Option<Vec<u8>> {
    if layer != LAYER {
        return None;
    }
    match enums::Message::from_bytes(tl).ok()? {
        enums::Message::Message(m) => match m.media? {
            enums::MessageMedia::Poll(media) => Some(media.poll.to_bytes()),
            _ => None,
        },
        _ => None,
    }
}
