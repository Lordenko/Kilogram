//! Об'єкти Telegram → те, що пише база. Усе тут — недовірені дані (інваріант 10): текст
//! обрізається, номери перевіряються, а чого не розуміємо, те [`Content::Unsupported`], а не
//! помилка.

use grammers_session::types::{PeerId, PeerKind};
use grammers_tl_types::{Serializable, enums, types};
use kg_ipc::{ChatKind, Content, MESSAGE_MAX, SHOWN_MESSAGE_MAX, TAG_COLORS, TypingAct, cover};
use kg_store::chats::{
    Change, Dialog, Draft, Extra, File, Folder, Hush, Message, Origin, Peer, Photo, Quote, Reach,
    Rings, Room, Stirs, Talk, Topic, folder_flags, message_flags, peer_flags, topic_flags,
};

pub(crate) use super::basics::{channel_number, cut, line, one_line};
pub(super) use super::basics::{number, user_number};
use super::remote::{ONCE_MAX, Remote, played_max};
use super::{extra, marks, reach};
use crate::files::shown_once;

/// Службові повідомлення Telegram: писати туди нема кому.
const TELEGRAM: i64 = 777_000;

/// Навпаки: номер каналу без префікса; `None` — це не канал.
pub(crate) fn bare(chat: i64) -> Option<i64> {
    let id = PeerId::from_bot_api_dialog_id(chat)?;
    matches!(id.kind(), PeerKind::Channel).then(|| id.bare_id())?
}

pub(super) fn flag(on: bool, flag: u32) -> u32 {
    if on { flag } else { 0 }
}

/// Людина чи бот; `None` — порожній об'єкт.
pub(super) fn user(user: &enums::User) -> Option<Peer> {
    let enums::User::User(u) = user else {
        return None;
    };
    let id = PeerId::user(u.id)?.bot_api_dialog_id()?;
    let kind = if u.is_self {
        ChatKind::Saved
    } else if u.bot {
        ChatKind::Bot
    } else {
        ChatKind::Person
    };
    let name = [&u.first_name, &u.last_name];
    let name: Vec<&str> = name.into_iter().flatten().map(String::as_str).collect();
    let paid = u.send_paid_messages_stars.is_some_and(|stars| stars > 0);
    let class = match kind {
        ChatKind::Bot => peer_flags::BOT,
        ChatKind::Saved => peer_flags::CONTACT,
        _ if u.contact => peer_flags::CONTACT,
        _ => peer_flags::STRANGER,
    };
    let writes = !u.deleted && !paid && u.id != TELEGRAM;
    Some(Peer {
        id,
        hash: u.access_hash.filter(|_| !u.min),
        kind: kind.code(),
        title: if u.deleted {
            String::new()
        } else {
            line(&name.join(" "))
        },
        flags: flag(writes, peer_flags::WRITE | peer_flags::PIN)
            | warned(u.scam, u.fake, u.verified)
            | class,
        tl: user.to_bytes(),
        face: Some(Photo {
            // Без прапорця фото в неповному об'єкті — не конче те, яке видно нам.
            sure: !u.min || u.apply_min_photo,
            ..match &u.photo {
                Some(enums::UserProfilePhoto::Photo(p)) => face(p.photo_id, p.dc_id, u.access_hash),
                Some(enums::UserProfilePhoto::Empty) | None => Photo::default(),
            }
        }),
    })
}

fn face(id: i64, dc: i32, hash: Option<i64>) -> Photo {
    Photo {
        id,
        dc,
        hash,
        sure: true,
    }
}

fn chat_face(photo: &enums::ChatPhoto, hash: Option<i64>) -> Photo {
    match photo {
        enums::ChatPhoto::Photo(p) => face(p.photo_id, p.dc_id, hash),
        enums::ChatPhoto::Empty => face(0, 0, None),
    }
}

/// Що про чат каже сам Telegram (F304).
fn warned(scam: bool, fake: bool, verified: bool) -> u32 {
    flag(scam, peer_flags::SCAM)
        | flag(fake, peer_flags::FAKE)
        | flag(verified, peer_flags::VERIFIED)
}

/// Чи забороняє це писати текст.
pub(super) fn bars(rights: Option<&enums::ChatBannedRights>) -> bool {
    rights.is_some_and(|enums::ChatBannedRights::Rights(r)| {
        r.view_messages || r.send_messages || r.send_plain
    })
}

/// Група чи канал; `None` — порожній об'єкт або те, чого ми не показуємо.
pub(super) fn chat(chat: &enums::Chat) -> Option<Peer> {
    let tl = chat.to_bytes();
    let group = |id, title: &str, flags, photo| {
        Some(Peer {
            id: PeerId::chat(id)?.bot_api_dialog_id()?,
            // Звичайна група права звертатись не потребує.
            hash: Some(0),
            kind: ChatKind::Group.code(),
            title: line(title),
            flags,
            tl: tl.clone(),
            face: photo,
        })
    };
    let channel = |id, hash, broadcast, title: &str, flags, photo| {
        let kind = if broadcast {
            ChatKind::Channel
        } else {
            ChatKind::Group
        };
        Some(Peer {
            id: channel_number(id)?,
            hash,
            kind: kind.code(),
            title: line(title),
            flags,
            tl: tl.clone(),
            face: photo,
        })
    };
    match chat {
        enums::Chat::Chat(c) => {
            let admin = c.creator || c.admin_rights.is_some();
            let writes =
                !c.left && !c.deactivated && (admin || !bars(c.default_banned_rights.as_ref()));
            let pins = match (&c.admin_rights, &c.default_banned_rights) {
                _ if c.creator => true,
                (Some(enums::ChatAdminRights::Rights(r)), _) => r.pin_messages,
                (None, Some(enums::ChatBannedRights::Rights(r))) => !r.pin_messages,
                (None, None) => true,
            };
            // Рядове право групи: заборонити його можна всім разом.
            let informs = match (&c.admin_rights, &c.default_banned_rights) {
                _ if c.creator => true,
                (Some(enums::ChatAdminRights::Rights(r)), _) => r.change_info,
                (None, Some(enums::ChatBannedRights::Rights(r))) => !r.change_info,
                (None, None) => true,
            };
            let flags = flag(writes, peer_flags::WRITE)
                | flag(pins && !c.left && !c.deactivated, peer_flags::PIN)
                | flag(c.noforwards, peer_flags::PROTECTED)
                | flag(admin, peer_flags::DELETE)
                | flag(c.migrated_to.is_some(), peer_flags::HIDDEN)
                | flag(c.creator, peer_flags::OWNER)
                | flag(informs && !c.left && !c.deactivated, peer_flags::INFO)
                | peer_flags::GROUP;
            group(c.id, &c.title, flags, Some(chat_face(&c.photo, None)))
        }
        enums::Chat::Forbidden(c) => group(c.id, &c.title, 0, None),
        enums::Chat::Channel(c) => {
            let rights = c.admin_rights.as_ref();
            let can = |right: fn(&types::ChatAdminRights) -> bool| {
                c.creator || rights.is_some_and(|enums::ChatAdminRights::Rights(r)| right(r))
            };
            let paid = c.send_paid_messages_stars.is_some_and(|stars| stars > 0);
            let writes = if c.broadcast {
                can(|r| r.post_messages)
            } else {
                let barred =
                    bars(c.banned_rights.as_ref()) || bars(c.default_banned_rights.as_ref());
                can(|_| true) || (!barred && !paid)
            };
            // Чого не заборонено нікому, те можна й без прав адміністратора.
            let free = |bar: fn(&types::ChatBannedRights) -> bool| {
                let bars = [&c.banned_rights, &c.default_banned_rights];
                !bars
                    .into_iter()
                    .flatten()
                    .any(|enums::ChatBannedRights::Rights(r)| bar(r))
            };
            let pins = if c.broadcast {
                can(|r| r.edit_messages)
            } else {
                can(|r| r.pin_messages) || free(|r| r.pin_messages)
            };
            let informs = can(|r| r.change_info) || (!c.broadcast && free(|r| r.change_info));
            let forum = c.forum && !c.broadcast && !c.monoforum;
            let manages = can(|r| r.manage_topics);
            let topics = manages || free(|r| r.manage_topics);
            let class = if c.broadcast {
                peer_flags::BROADCAST
            } else {
                peer_flags::GROUP
            };
            let flags = flag(writes && !c.left, peer_flags::WRITE)
                | flag(pins && !c.left, peer_flags::PIN)
                | flag(forum, peer_flags::FORUM)
                | flag(forum && topics && !c.left, peer_flags::TOPICS)
                | flag(forum && manages, peer_flags::ALL_TOPICS)
                | class
                | flag(c.noforwards, peer_flags::PROTECTED)
                | flag(can(|r| r.delete_messages), peer_flags::DELETE)
                | flag(c.broadcast && can(|r| r.edit_messages), peer_flags::EDIT)
                | flag(c.left || c.monoforum, peer_flags::HIDDEN)
                | flag(c.creator, peer_flags::OWNER)
                | flag(
                    c.username.is_some() || c.usernames.is_some(),
                    peer_flags::PUBLIC,
                )
                | flag(informs && !c.left, peer_flags::INFO)
                | flag(can(|r| r.invite_users) && !c.left, peer_flags::INVITE)
                | warned(c.scam, c.fake, c.verified);
            let hash = c.access_hash.filter(|_| !c.min);
            let face = Some(chat_face(&c.photo, c.access_hash));
            channel(c.id, hash, c.broadcast, &c.title, flags, face)
        }
        enums::Chat::ChannelForbidden(c) => {
            let hash = Some(c.access_hash);
            channel(c.id, hash, c.broadcast, &c.title, peer_flags::HIDDEN, None)
        }
        enums::Chat::Empty(_) | enums::Chat::Community(_) | enums::Chat::CommunityForbidden(_) => {
            None
        }
    }
}

/// Чернетка від сервера; порожня — її там немає.
fn draft(room: Room, draft: Option<&enums::DraftMessage>) -> Draft {
    let nothing = Draft {
        room,
        text: String::new(),
        marks: Vec::new(),
        reply: 0,
        quote: None,
        date: 0,
    };
    match draft {
        None => nothing,
        Some(enums::DraftMessage::Empty(d)) => Draft {
            date: d.date.unwrap_or(0),
            ..nothing
        },
        Some(enums::DraftMessage::Message(d)) => {
            let text = cut(d.message.clone(), SHOWN_MESSAGE_MAX);
            let (reply, quote) = match &d.reply_to {
                Some(enums::InputReplyTo::Message(r)) if r.reply_to_peer_id.is_none() => {
                    (r.reply_to_msg_id.max(0), quoted(r))
                }
                _ => (0, None),
            };
            // Перше повідомлення теми — лише її адреса, якщо не цитують саме його.
            let reply = if reply == room.topic && quote.is_none() {
                0
            } else {
                reply
            };
            Draft {
                marks: marks::heard(&text, d.entities.as_deref()).0,
                text,
                quote: quote.filter(|_| reply != 0),
                reply,
                date: d.date,
                room,
            }
        }
    }
}

/// Фрагмент, на який відповідає чернетка.
fn quoted(reply: &types::InputReplyToMessage) -> Option<Quote> {
    let text = cut(reply.quote_text.clone()?, MESSAGE_MAX);
    (!text.is_empty()).then(|| Quote {
        marks: marks::heard(&text, reply.quote_entities.as_deref()).0,
        text,
        at: reply.quote_offset.unwrap_or(0).max(0),
    })
}

/// Тема й чернетка в ній. Скорочений об'єкт не знає ні лічильників, ні меж: його пропускаємо.
pub(super) fn topic(chat: i64, raw: &enums::ForumTopic) -> Option<(Topic, Draft)> {
    let enums::ForumTopic::Topic(t) = raw else {
        return None;
    };
    if t.short || t.id <= 0 {
        return None;
    }
    let room = Room { chat, topic: t.id };
    let parsed = Topic {
        room,
        title: line(&t.title),
        color: t.icon_color,
        icon: t.icon_emoji_id.unwrap_or(0),
        flags: flag(t.my, topic_flags::MINE)
            | flag(t.closed, topic_flags::CLOSED)
            | flag(t.hidden, topic_flags::HIDDEN),
        top: t.top_message.max(0),
        read_in: t.read_inbox_max_id.max(0),
        read_out: t.read_outbox_max_id.max(0),
        unread: t.unread_count.max(0).unsigned_abs(),
        stirs: stirs(t.unread_mentions_count, t.unread_reactions_count),
        pinned: t.pinned,
        muted: until(&t.notify_settings),
    };
    Some((parsed, draft(room, t.draft.as_ref())))
}

/// Номер чату, якого названо для звертання. `me` — власник акаунта.
pub(super) fn input_number(peer: &enums::InputPeer, me: i64) -> Option<i64> {
    let id = match peer {
        enums::InputPeer::PeerSelf => return Some(me),
        enums::InputPeer::User(u) => PeerId::user(u.user_id),
        enums::InputPeer::Chat(c) => PeerId::chat(c.chat_id),
        enums::InputPeer::Channel(c) => PeerId::channel(c.channel_id),
        enums::InputPeer::UserFromMessage(u) => PeerId::user(u.user_id),
        enums::InputPeer::ChannelFromMessage(c) => PeerId::channel(c.channel_id),
        enums::InputPeer::Empty => None,
    };
    id?.bot_api_dialog_id()
}

/// Чатів у папці: більше не буває навіть у Premium.
const FOLDER_CHATS_MAX: usize = 1000;

/// Папка. «Усі чати» — теж: у неї є лише місце серед решти.
pub(super) fn folder(filter: &enums::DialogFilter, me: i64) -> Folder {
    use enums::DialogFilter as F;
    let named = |peers: &[enums::InputPeer]| -> Vec<i64> {
        peers.iter().filter_map(|p| input_number(p, me)).collect()
    };
    let title =
        |enums::TextWithEntities::Entities(title): &enums::TextWithEntities| line(&title.text);
    let color = match filter {
        F::Default => None,
        F::Filter(f) => f.color,
        F::Chatlist(f) => f.color,
    };
    let (id, title, emoticon, flags, pinned, others, out) = match filter {
        F::Default => (
            0,
            String::new(),
            None,
            0,
            Vec::new(),
            Vec::new(),
            Vec::new(),
        ),
        F::Filter(f) => {
            let flags = flag(f.contacts, folder_flags::CONTACTS)
                | flag(f.non_contacts, folder_flags::STRANGERS)
                | flag(f.groups, folder_flags::GROUPS)
                | flag(f.broadcasts, folder_flags::BROADCASTS)
                | flag(f.bots, folder_flags::BOTS)
                | flag(f.exclude_muted, folder_flags::NO_MUTED)
                | flag(f.exclude_read, folder_flags::NO_READ)
                | flag(f.exclude_archived, folder_flags::NO_ARCHIVED);
            (
                f.id,
                title(&f.title),
                f.emoticon.as_ref(),
                flags,
                named(&f.pinned_peers),
                named(&f.include_peers),
                named(&f.exclude_peers),
            )
        }
        F::Chatlist(f) => (
            f.id,
            title(&f.title),
            f.emoticon.as_ref(),
            folder_flags::SHARED,
            named(&f.pinned_peers),
            named(&f.include_peers),
            Vec::new(),
        ),
    };
    let ranks = (1..=i32::try_from(pinned.len()).unwrap_or(i32::MAX)).rev();
    let out = out.into_iter().map(|chat| (chat, -1));
    let others = others.into_iter().map(|chat| (chat, 0));
    let mut chats: Vec<_> = out
        .chain(others)
        .chain(pinned.into_iter().zip(ranks))
        .collect();
    chats.truncate(FOLDER_CHATS_MAX);
    Folder {
        id,
        title,
        emoticon: emoticon.map(|text| line(text)).unwrap_or_default(),
        flags,
        color: color.filter(|color| (0..TAG_COLORS.into()).contains(color)),
        tl: filter.to_bytes(),
        chats,
    }
}

/// Папка зі слів сервера; `None` — номер папки цього пристрою.
pub(super) fn server_folder(filter: &enums::DialogFilter, me: i64) -> Option<Folder> {
    Some(folder(filter, me)).filter(|folder| folder.id >= 0)
}

/// Згадки й реакції, яких людина не бачила.
fn stirs(mentions: i32, reactions: i32) -> Stirs {
    Stirs {
        mentions: mentions.max(0).unsigned_abs(),
        reactions: reactions.max(0).unsigned_abs(),
    }
}

/// Рядок списку, `pts` каналу й чернетка; `None` — тека чи спільнота.
pub(super) fn dialog(dialog: &enums::Dialog) -> Option<(Dialog, Option<i32>, Draft)> {
    let enums::Dialog::Dialog(d) = dialog else {
        return None;
    };
    let parsed = Dialog {
        chat: number(&d.peer)?,
        top: d.top_message.max(0),
        read_in: d.read_inbox_max_id.max(0),
        read_out: d.read_outbox_max_id.max(0),
        unread: d.unread_count.max(0).unsigned_abs(),
        stirs: stirs(d.unread_mentions_count, d.unread_reactions_count),
        marked: d.unread_mark,
        pinned: d.pinned,
        archived: d.folder_id == Some(1),
        lives: d.ttl_period.unwrap_or(0).max(0),
    };
    let draft = draft(parsed.chat.into(), d.draft.as_ref());
    Some((parsed, d.pts, draft))
}

/// Чи показує людина цю групу з темами одним чатом; `None` — тем там не буває.
pub(super) fn dialog_flat(dialog: &enums::Dialog) -> Option<Change> {
    let enums::Dialog::Dialog(d) = dialog else {
        return None;
    };
    d.pts?;
    Some(Change::Flat {
        chat: number(&d.peer)?,
        on: d.view_forum_as_messages,
    })
}

/// До якого часу чат зі списку мовчить.
pub(super) fn dialog_hush(dialog: &enums::Dialog) -> Option<Change> {
    let enums::Dialog::Dialog(d) = dialog else {
        return None;
    };
    Some(Change::Hush {
        whom: Hush::Chat(number(&d.peer)?),
        until: until(&d.notify_settings),
    })
}

/// До якого часу мовчать; `None` — свого налаштування немає.
pub(super) fn until(settings: &enums::PeerNotifySettings) -> Option<i32> {
    let enums::PeerNotifySettings::Settings(settings) = settings;
    settings.mute_until
}

/// Спільне діє завжди: не сказано, до якого часу, — не мовчать.
pub(super) fn common_hush(whom: Hush, settings: &enums::PeerNotifySettings) -> Change {
    Change::Hush {
        whom,
        until: Some(until(settings).unwrap_or(0)),
    }
}

/// Чи варто сказати людині про нове повідомлення; `None` — своє або взагалі не воно.
pub(super) fn ring(update: &enums::Update) -> Option<Change> {
    let message = match update {
        enums::Update::NewMessage(u) => &u.message,
        enums::Update::NewChannelMessage(u) => &u.message,
        _ => return None,
    };
    let (out, silent, mentioned, peer, id) = match message {
        enums::Message::Empty(_) => return None,
        enums::Message::Message(m) => (m.out, m.silent, m.mentioned, &m.peer_id, m.id),
        enums::Message::Service(m) => (m.out, m.silent, m.mentioned, &m.peer_id, m.id),
    };
    let how = Rings {
        loud: !silent,
        mentioned,
    };
    let chat = number(peer).filter(|_| !out)?;
    Some(Change::Ring { chat, id, how })
}

fn document(media: &types::MessageMediaDocument) -> (Content, String) {
    let (mut kind, mut detail) = (Content::File, String::new());
    if let Some(enums::Document::Document(document)) = &media.document {
        for attribute in &document.attributes {
            match attribute {
                enums::DocumentAttribute::Sticker(s) => {
                    return (Content::Sticker, line(&s.alt));
                }
                enums::DocumentAttribute::Animated => kind = Content::Animation,
                // Анімація — теж відео, але без звуку.
                enums::DocumentAttribute::Video(v) if kind != Content::Animation => {
                    kind = if v.round_message {
                        Content::VideoNote
                    } else {
                        Content::Video
                    };
                }
                enums::DocumentAttribute::Audio(a) if a.voice => kind = Content::Voice,
                enums::DocumentAttribute::Audio(a) => {
                    kind = Content::Audio;
                    let title = [&a.performer, &a.title];
                    let title: Vec<&str> =
                        title.into_iter().flatten().map(String::as_str).collect();
                    detail = line(&title.join(" — "));
                }
                enums::DocumentAttribute::Filename(f) if detail.is_empty() => {
                    detail = line(&f.file_name);
                }
                _ => {}
            }
        }
    }
    kind = match kind {
        Content::File if media.round => Content::VideoNote,
        Content::File if media.voice => Content::Voice,
        Content::File if media.video => Content::Video,
        kind => kind,
    };
    // Ім'я файла каже щось лише про файл: у решти це «video_2026.mp4».
    if !matches!(kind, Content::File | Content::Audio) {
        detail.clear();
    }
    (kind, detail)
}

fn media(media: &enums::MessageMedia) -> (Content, String) {
    let plain = |kind| (kind, String::new());
    match media {
        enums::MessageMedia::Photo(p) if p.ttl_seconds.is_some() => plain(Content::OneTime),
        enums::MessageMedia::Document(d) if d.ttl_seconds.is_some() => plain(Content::OneTime),
        enums::MessageMedia::Photo(_) => plain(Content::Photo),
        enums::MessageMedia::Document(d) => document(d),
        enums::MessageMedia::Empty | enums::MessageMedia::WebPage(_) => plain(Content::Text),
        enums::MessageMedia::Geo(_) | enums::MessageMedia::GeoLive(_) => plain(Content::Location),
        enums::MessageMedia::Venue(v) => (Content::Location, line(&v.title)),
        enums::MessageMedia::Contact(c) => {
            let name = format!("{} {}", c.first_name, c.last_name);
            (Content::Contact, line(&name))
        }
        enums::MessageMedia::Poll(p) => {
            let enums::Poll::Poll(poll) = &p.poll;
            let enums::TextWithEntities::Entities(question) = &poll.question;
            (Content::Poll, line(&question.text))
        }
        enums::MessageMedia::Dice(d) => (Content::Sticker, line(&d.emoticon)),
        enums::MessageMedia::Story(_) => plain(Content::Story),
        _ => plain(Content::Unsupported),
    }
}

/// Чи просить відправник сховати під спойлером. Одноразове й так сховане.
const fn is_hidden(attached: &enums::MessageMedia) -> bool {
    match attached {
        enums::MessageMedia::Photo(m) => m.spoiler && m.ttl_seconds.is_none(),
        enums::MessageMedia::Document(m) => m.spoiler && m.ttl_seconds.is_none(),
        _ => false,
    }
}

/// Файл, який можна забрати.
fn file(attached: &enums::MessageMedia) -> Option<File> {
    stored(Remote::of(attached)?)
}

fn stored(remote: Remote) -> Option<File> {
    Some(File {
        id: remote.file,
        place: remote.encode()?,
    })
}

fn action(action: &enums::MessageAction) -> (Content, String) {
    use enums::MessageAction as A;
    let kind = match action {
        A::ChatCreate(a) => return (Content::Created, line(&a.title)),
        A::ChannelCreate(a) => return (Content::Created, line(&a.title)),
        A::ChatEditTitle(a) => return (Content::Renamed, line(&a.title)),
        A::NoForwardsToggle(a) => return (Content::Guarded, u8::from(a.new_value).to_string()),
        A::NoForwardsRequest(a) => return (Content::GuardAsked, u8::from(a.expired).to_string()),
        A::ChatAddUser(_) | A::ChatJoinedByLink(_) | A::ChatJoinedByRequest => Content::Joined,
        A::ChatDeleteUser(_) => Content::Left,
        A::ChatEditPhoto(_) | A::ChatDeletePhoto => Content::PhotoChanged,
        A::PinMessage => Content::Pinned,
        A::PhoneCall(_) | A::GroupCall(_) | A::ConferenceCall(_) => Content::Call,
        A::HistoryClear => Content::Cleared,
        A::SetMessagesTtl(a) => return (Content::TimerChanged, a.period.max(0).to_string()),
        _ => Content::Service,
    };
    (kind, String::new())
}

fn reply(header: Option<&enums::MessageReplyHeader>, chat: i64) -> (Option<i32>, String) {
    let Some(enums::MessageReplyHeader::Header(h)) = header else {
        return (None, String::new());
    };
    // У темі форуму «відповідь» на її початок — лише адреса теми.
    if h.forum_topic && h.reply_to_top_id.is_none() && !h.quote {
        return (None, String::new());
    }
    let elsewhere = h.reply_to_peer_id.as_ref();
    let elsewhere = elsewhere.is_some_and(|peer| number(peer) != Some(chat));
    let id = h.reply_to_msg_id.filter(|id| *id > 0 && !elsewhere);
    // Цитату з іншого чату не показуємо, тож і тримати її нема чого.
    let quote = h.quote_text.as_deref().filter(|_| id.is_some());
    // Схованого цитата не показує: UI бачить її без міток.
    let quote = quote.map(|text| {
        let (marks, _) = marks::heard(text, h.quote_entities.as_deref());
        line(&cover(text, &marks))
    });
    (Some(id.unwrap_or(0)), quote.unwrap_or_default())
}

/// Тема повідомлення; 0 — не сказано: у групі з темами це «General».
fn said_in(header: Option<&enums::MessageReplyHeader>) -> i32 {
    match header {
        Some(enums::MessageReplyHeader::Header(h)) if h.forum_topic => start(h),
        _ => 0,
    }
}

/// Початок гілки відповідей у супергрупі; 0 — не сказано. Коментарі до допису — така сама гілка. Чи
/// це справді вони, знає база: гілки, якої не відкривали, для неї немає. Темою це не буває: так
/// виглядає й проста відповідь у «General».
fn thread(header: Option<&enums::MessageReplyHeader>, chat: i64) -> i32 {
    match header {
        Some(enums::MessageReplyHeader::Header(h))
            if !h.forum_topic && bare(chat).is_some() && h.reply_to_peer_id.is_none() =>
        {
            start(h)
        }
        _ => 0,
    }
}

fn start(header: &types::MessageReplyHeader) -> i32 {
    let start = header.reply_to_top_id.or(header.reply_to_msg_id);
    start.unwrap_or(0).max(0)
}

/// Те, що є лише в декотрих повідомлень.
fn attached(m: &types::Message, chat: i64, me: i64) -> Reach {
    let (card, page) = m.media.as_ref().map(reach::card).unwrap_or_default();
    let body = reach::Body {
        keys: m.reply_markup.as_ref().map(reach::keys).unwrap_or_default(),
        spot: m
            .media
            .as_ref()
            .and_then(|media| reach::spot(media, m.date)),
        person: m.media.as_ref().and_then(reach::person),
        deed: None,
        via: m.via_bot_id.and_then(user_number).unwrap_or(0),
    };
    let talk = m.replies.as_ref().filter(|_| m.post);
    let talk = talk.and_then(reach::comments);
    // Свого бот клавіатурою не супроводжує, а бажане назвали б «до нас» і чужі.
    let markup = m.reply_markup.as_ref().filter(|_| !m.out);
    Reach {
        body: body.encode(),
        who: body.who().into_iter().map(Into::into).collect(),
        card: card.map(|card| card.encode()).unwrap_or_default(),
        page,
        talk: talk.map(|(chat, count, top, seen)| Talk {
            chat,
            count,
            top,
            seen,
        }),
        board: markup.and_then(|markup| reach::board(markup, m.mentioned)),
        saved: (chat == me)
            .then(|| m.saved_peer_id.as_ref().and_then(number))
            .flatten()
            .unwrap_or(0),
        thread: thread(m.reply_to.as_ref(), chat),
    }
}

/// Від кого переслано. Хто сховав себе, від того є лише ім'я.
fn origin(header: &enums::MessageFwdHeader) -> Origin {
    let enums::MessageFwdHeader::Header(h) = header;
    Origin {
        peer: h.from_id.as_ref().and_then(number).unwrap_or(0),
        name: h.from_name.as_deref().map(line).unwrap_or_default(),
    }
}

/// Повідомлення; `None` — порожнє чи з номером, якого не буває. `me` — власник акаунта.
pub(super) fn message(raw: &enums::Message, me: i64) -> Option<Message> {
    let mut parsed = match raw {
        enums::Message::Empty(_) => return None,
        enums::Message::Message(m) => {
            let chat = number(&m.peer_id)?;
            let (content, detail) = match &m.media {
                Some(m) => media(m),
                None if m.rich_message.is_some() && m.message.is_empty() => {
                    (Content::Unsupported, String::new())
                }
                None => (Content::Text, String::new()),
            };
            let (reply, quote) = reply(m.reply_to.as_ref(), chat);
            let text = cut(m.message.clone(), SHOWN_MESSAGE_MAX);
            let (marks, whole) = marks::heard(&text, m.entities.as_deref());
            let whole = whole && m.rich_message.is_none();
            Message {
                chat,
                id: m.id,
                topic: said_in(m.reply_to.as_ref()),
                date: m.date,
                sender: sender(m.from_id.as_ref(), chat, m.out, m.post, me),
                out: m.out,
                content: content.code(),
                text,
                marks,
                detail,
                origin: m.fwd_from.as_ref().map(origin),
                reply,
                quote,
                // Позначку ховає сам сервер: змінились лише кнопки чи реакції.
                edited: m.edit_date.is_some() && !m.edit_hide,
                expires: m.ttl_period.map(|period| m.date.saturating_add(period)),
                flags: flag(m.noforwards, message_flags::PROTECTED)
                    | flag(m.fwd_from.is_some(), message_flags::FORWARDED)
                    | flag(m.pinned, message_flags::PINNED)
                    | flag(!whole, message_flags::FORMATTED)
                    | flag(
                        m.media.as_ref().is_some_and(is_hidden),
                        message_flags::SPOILER,
                    ),
                file: m.media.as_ref().and_then(file),
                extra: Extra {
                    rank: m.from_rank.as_deref().map(line).unwrap_or_default(),
                    poll: match &m.media {
                        Some(enums::MessageMedia::Poll(p)) => {
                            Some(extra::poll(&p.poll, &p.results))
                        }
                        _ => None,
                    },
                    reach: attached(m, chat, me),
                    ..reacted(m.reactions.as_ref())
                },
                album: m.grouped_id,
                tl: Vec::new(),
            }
        }
        enums::Message::Service(m) => {
            let chat = number(&m.peer_id)?;
            let (content, detail) = action(&m.action);
            let topic = match m.action {
                enums::MessageAction::TopicCreate(_) => m.id,
                _ => said_in(m.reply_to.as_ref()),
            };
            let from = sender(m.from_id.as_ref(), chat, m.out, m.post, me);
            let body = reach::Body {
                deed: reach::deed(&m.action, from),
                ..reach::Body::default()
            };
            Message {
                chat,
                id: m.id,
                topic,
                date: m.date,
                sender: from,
                out: m.out,
                content: content.code(),
                text: String::new(),
                marks: Vec::new(),
                detail,
                origin: None,
                reply: None,
                quote: String::new(),
                edited: false,
                expires: m.ttl_period.map(|period| m.date.saturating_add(period)),
                flags: message_flags::SERVICE,
                file: None,
                extra: Extra {
                    reach: Reach {
                        body: body.encode(),
                        who: body.who().into_iter().map(Into::into).collect(),
                        thread: thread(m.reply_to.as_ref(), chat),
                        ..Reach::default()
                    },
                    ..reacted(m.reactions.as_ref())
                },
                album: None,
                tl: Vec::new(),
            }
        }
    };
    if parsed.id <= 0 {
        return None;
    }
    parsed.flags |= stirring(raw);
    if parsed.content == Content::OneTime.code() {
        // У сирому об'єкті — мініатюра, а підпис — теж вміст (інваріант 15).
        parsed.text.clear();
        parsed.marks.clear();
        parsed.file = None;
        parsed.flags |= message_flags::ONE_TIME | once(raw, parsed.out);
        // «Бачив згадку» й «відкрив» — той самий запит: сказане з рядка збрехало б відправникові, а
        // сервер прибрав би файл. Згадку зніме саме відкриття (`AUDIT.md` S181).
        parsed.flags &= !message_flags::MENTION;
    } else {
        let unread = matches!(raw, enums::Message::Message(m) if m.media_unread);
        // Кружечок теж «не прослухано», доки його не ввімкнули.
        let voice = [Content::Voice, Content::VideoNote].map(Content::code);
        let voice = voice.contains(&parsed.content);
        parsed.flags |= flag(unread && voice, message_flags::UNHEARD);
        parsed.tl = raw_bytes(raw);
    }
    Some(parsed)
}

/// Чи є в повідомленні те, про що варто сказати окремо: чужа згадка нас чи реакція на своє, якої
/// людина не бачила.
fn stirring(raw: &enums::Message) -> u32 {
    let (out, mentioned, unread, reactions) = match raw {
        enums::Message::Empty(_) => return 0,
        enums::Message::Message(m) => (m.out, m.mentioned, m.media_unread, &m.reactions),
        enums::Message::Service(m) => (m.out, m.mentioned, m.media_unread, &m.reactions),
    };
    let stirred = out && reactions.as_ref().is_some_and(extra::stirred);
    flag(!out && mentioned && unread, message_flags::MENTION)
        | flag(stirred, message_flags::STIRRED)
}

fn reacted(raw: Option<&enums::MessageReactions>) -> Extra {
    let (min, reactions) = raw.map(extra::reactions).unwrap_or_default();
    Extra {
        reactions,
        min,
        ..Extra::default()
    }
}

const fn raw_media(raw: &enums::Message) -> Option<&enums::MessageMedia> {
    match raw {
        enums::Message::Message(m) => m.media.as_ref(),
        _ => None,
    }
}

/// Чи відкривали одноразове: відкрите сервер віддає порожнім. Показуємо лише одержане — своє вже
/// бачили — і лише те, що вміємо й що вміститься в пам'ять.
fn once(raw: &enums::Message, out: bool) -> u32 {
    match raw_media(raw) {
        Some(enums::MessageMedia::Photo(p)) => match p.photo {
            Some(enums::Photo::Photo(_)) if !out => message_flags::OPENABLE,
            Some(enums::Photo::Photo(_)) => message_flags::WHOLE,
            _ => message_flags::SPENT,
        },
        Some(enums::MessageMedia::Document(d)) => match d.document {
            Some(enums::Document::Document(_)) => {
                let remote = raw_media(raw).and_then(Remote::of);
                let fits =
                    |r: &Remote| shown_once(r.kind) && r.size <= ONCE_MAX.min(played_max(r.kind));
                if !out && remote.as_ref().is_some_and(fits) {
                    message_flags::OPENABLE
                } else {
                    message_flags::WHOLE
                }
            }
            _ => message_flags::SPENT,
        },
        _ => 0,
    }
}

/// Сирий об'єкт для бази — без копії того, на що він відповідає: вона могла б бути з одноразового
/// (інваріант 15), а чи це так, із самої відповіді не видно.
fn raw_bytes(raw: &enums::Message) -> Vec<u8> {
    if let enums::Message::Message(m) = raw
        && let Some(enums::MessageReplyHeader::Header(h)) = &m.reply_to
        && (h.reply_media.is_some() || h.quote_text.is_some() || h.quote_rich.is_some())
    {
        let mut header = h.clone();
        header.reply_media = None;
        header.quote_text = None;
        header.quote_entities = None;
        header.quote_rich = None;
        let mut bare = m.clone();
        bare.reply_to = Some(header.into());
        return enums::Message::from(bare).to_bytes();
    }
    raw.to_bytes()
}

/// Хто написав; 0 — сам канал.
fn sender(from: Option<&enums::Peer>, chat: i64, out: bool, post: bool, me: i64) -> i64 {
    match from.and_then(number) {
        Some(from) => from,
        None if post => 0,
        None if out => me,
        None => chat,
    }
}

/// Що змінює одне оновлення; `None` — нічого з того, що показуємо.
pub(super) fn update(update: &enums::Update, me: i64) -> Option<Change> {
    use enums::Update as U;
    Some(match update {
        U::NewMessage(u) => Change::New(message(&u.message, me)?),
        U::NewChannelMessage(u) => Change::New(message(&u.message, me)?),
        U::EditMessage(u) => Change::Edited(message(&u.message, me)?),
        U::EditChannelMessage(u) => Change::Edited(message(&u.message, me)?),
        U::DeleteMessages(u) if !u.messages.is_empty() => Change::Deleted {
            channel: None,
            ids: u.messages.clone(),
        },
        U::ReadMessagesContents(u) => Change::Opened {
            ids: u.messages.clone(),
            date: u.date,
        },
        U::ChannelReadMessagesContents(u) => Change::Heard {
            chat: channel_number(u.channel_id)?,
            ids: u.messages.clone(),
        },
        U::DeleteChannelMessages(u) => Change::Deleted {
            channel: Some(channel_number(u.channel_id)?),
            ids: u.messages.clone(),
        },
        // Тема форуму — не весь чат.
        U::ReadHistoryInbox(u) if u.top_msg_id.is_none() => Change::ReadIn {
            chat: number(&u.peer)?,
            upto: u.max_id,
            unread: u.still_unread_count.max(0).unsigned_abs(),
        },
        U::ReadChannelInbox(u) => Change::ReadIn {
            chat: channel_number(u.channel_id)?,
            upto: u.max_id,
            unread: u.still_unread_count.max(0).unsigned_abs(),
        },
        U::ReadHistoryOutbox(u) => Change::ReadOut {
            chat: number(&u.peer)?,
            upto: u.max_id,
        },
        U::ReadChannelOutbox(u) => Change::ReadOut {
            chat: channel_number(u.channel_id)?,
            upto: u.max_id,
        },
        // Коментарі прочитано на іншому пристрої: допис каналу про це теж знає.
        U::ReadChannelDiscussionInbox(u)
            if let (Some(channel), Some(post)) = (u.broadcast_id, u.broadcast_post) =>
        {
            Change::Talked {
                chat: channel_number(channel)?,
                id: post,
                count: None,
                top: 0,
                seen: u.read_max_id,
            }
        }
        U::WebPage(u) => paged(&u.webpage)?,
        U::ChannelWebPage(u) => paged(&u.webpage)?,
        U::ChannelViewForumAsMessages(u) => Change::Flat {
            chat: channel_number(u.channel_id)?,
            on: u.enabled,
        },
        U::ReadChannelDiscussionInbox(u) if u.broadcast_id.is_none() => Change::TopicRead {
            room: Room {
                chat: channel_number(u.channel_id)?,
                topic: u.top_msg_id,
            },
            upto: u.read_max_id,
        },
        U::ReadChannelDiscussionOutbox(u) => Change::TopicReadOut {
            room: Room {
                chat: channel_number(u.channel_id)?,
                topic: u.top_msg_id,
            },
            upto: u.read_max_id,
        },
        U::PinnedForumTopic(u) => Change::TopicPinned {
            room: Room {
                chat: number(&u.peer)?,
                topic: u.topic_id,
            },
            on: u.pinned,
        },
        U::PinnedForumTopics(u) => Change::TopicPins {
            chat: number(&u.peer)?,
            order: u.order.clone()?,
        },
        U::PinnedMessages(u) => Change::PinnedMessages {
            chat: number(&u.peer)?,
            ids: u.messages.clone(),
            on: u.pinned,
        },
        U::PinnedChannelMessages(u) => Change::PinnedMessages {
            chat: channel_number(u.channel_id)?,
            ids: u.messages.clone(),
            on: u.pinned,
        },
        U::MessageReactions(u) => {
            let (min, all) = extra::reactions(&u.reactions);
            Change::Reactions {
                chat: number(&u.peer)?,
                id: u.msg_id,
                min,
                all,
                fresh: (!min).then(|| extra::stirred(&u.reactions)),
            }
        }
        U::MessagePoll(u) => Change::Poll {
            id: u.poll_id,
            poll: u.poll.as_ref().map(|poll| extra::poll(poll, &u.results)),
            votes: extra::votes(&u.results),
        },
        U::DraftMessage(u) if u.saved_peer_id.is_none() => {
            let room = Room {
                chat: number(&u.peer)?,
                topic: u.top_msg_id.unwrap_or(0).max(0),
            };
            Change::Draft(draft(room, Some(&u.draft)))
        }
        U::UserName(u) => Change::Renamed {
            id: PeerId::user(u.user_id)?.bot_api_dialog_id()?,
            title: line(&format!("{} {}", u.first_name, u.last_name)),
        },
        // Від'ємні номери — папки цього пристрою: сервер про них не знає і чіпати їх не може.
        U::DialogFilter(u) => match &u.filter {
            Some(filter) => Change::Folder(server_folder(filter, me)?),
            None if u.id < 0 => return None,
            None => Change::FolderGone(u.id),
        },
        U::DialogFilterOrder(u) => {
            Change::FolderOrder(u.order.iter().copied().filter(|id| *id >= 0).collect())
        }
        U::MessageId(u) => Change::Sent {
            random: u.random_id,
            id: u.id,
        },
        U::DialogUnreadMark(u) if u.saved_peer_id.is_none() => Change::Marked {
            chat: dialog_number(&u.peer)?,
            on: u.unread,
        },
        U::DialogPinned(u) => Change::Pinned {
            chat: dialog_number(&u.peer)?,
            on: u.pinned,
        },
        U::NotifySettings(u) => match &u.peer {
            enums::NotifyPeer::Peer(p) => Change::Hush {
                whom: Hush::Chat(number(&p.peer)?),
                until: until(&u.notify_settings),
            },
            enums::NotifyPeer::NotifyUsers => common_hush(Hush::People, &u.notify_settings),
            enums::NotifyPeer::NotifyChats => common_hush(Hush::Groups, &u.notify_settings),
            enums::NotifyPeer::NotifyBroadcasts => common_hush(Hush::Channels, &u.notify_settings),
            enums::NotifyPeer::NotifyForumTopic(t) => Change::TopicHush {
                room: Room {
                    chat: number(&t.peer)?,
                    topic: t.top_msg_id.max(1),
                },
                until: until(&u.notify_settings),
            },
            enums::NotifyPeer::NotifyCommunity(_) => return None,
        },
        U::PeerHistoryTtl(u) => Change::Lives {
            chat: number(&u.peer)?,
            seconds: u.ttl_period.unwrap_or(0).max(0),
        },
        // Історію каналу чи групи стерто в нас: що лишилось, скаже сервер.
        U::ChannelAvailableMessages(u) => Change::Cleared(channel_number(u.channel_id)?),
        U::PinnedDialogs(u) => Change::Pins {
            archived: u.folder_id == Some(1),
            order: u.order.as_ref()?.iter().filter_map(dialog_number).collect(),
        },
        _ => return None,
    })
}

/// Сервер дочитав сторінку. Не вийшло — картки не буде, але й чекати на неї вже нема чого.
fn paged(page: &enums::WebPage) -> Option<Change> {
    let id = match page {
        enums::WebPage::Page(page) => page.id,
        enums::WebPage::Empty(page) => page.id,
        enums::WebPage::Pending(_) | enums::WebPage::NotModified(_) => return None,
    };
    let card = reach::page_card(page, false, false);
    let picture = Remote::page(page).filter(|_| card.is_some());
    Some(Change::Paged {
        page: id,
        card: card.map(|card| card.encode()).unwrap_or_default(),
        file: picture.and_then(stored),
    })
}

/// Тема, яку змінило це службове повідомлення: нову назву в ньому сказано не всю.
pub(super) fn edited_topic(update: &enums::Update) -> Option<Room> {
    let raw = match update {
        enums::Update::NewMessage(u) => &u.message,
        enums::Update::NewChannelMessage(u) => &u.message,
        _ => return None,
    };
    let enums::Message::Service(m) = raw else {
        return None;
    };
    let edits = matches!(m.action, enums::MessageAction::TopicEdit(_));
    Some(Room {
        chat: number(&m.peer_id).filter(|_| edits)?,
        topic: said_in(m.reply_to.as_ref()).max(1),
    })
}

/// Хто, де й що зараз робить; `None` — оновлення про інше.
pub(super) fn typing(update: &enums::Update) -> Option<(Room, i64, TypingAct)> {
    let (chat, topic, who, action) = match update {
        enums::Update::UserTyping(u) => {
            let user = PeerId::user(u.user_id)?.bot_api_dialog_id()?;
            (user, u.top_msg_id, user, &u.action)
        }
        enums::Update::ChatUserTyping(u) => {
            let chat = PeerId::chat(u.chat_id)?.bot_api_dialog_id()?;
            (chat, None, number(&u.from_id)?, &u.action)
        }
        enums::Update::ChannelUserTyping(u) => {
            let chat = channel_number(u.channel_id)?;
            (chat, u.top_msg_id, number(&u.from_id)?, &u.action)
        }
        _ => return None,
    };
    let topic = topic.unwrap_or(0).max(0);
    Some((Room { chat, topic }, who, act(action)?))
}

fn act(action: &enums::SendMessageAction) -> Option<TypingAct> {
    use enums::SendMessageAction as A;
    Some(match action {
        A::SendMessageCancelAction => TypingAct::Nothing,
        A::SendMessageTypingAction => TypingAct::Text,
        A::SendMessageRecordAudioAction | A::SendMessageUploadAudioAction(_) => TypingAct::Voice,
        A::SendMessageRecordVideoAction | A::SendMessageUploadVideoAction(_) => TypingAct::Video,
        A::SendMessageRecordRoundAction | A::SendMessageUploadRoundAction(_) => TypingAct::Round,
        A::SendMessageUploadPhotoAction(_) => TypingAct::Photo,
        A::SendMessageUploadDocumentAction(_) => TypingAct::File,
        A::SendMessageChooseStickerAction => TypingAct::Sticker,
        A::SendMessageGamePlayAction => TypingAct::Game,
        // Реакції-ефекти, ефір і решта — не про те, що людина пише.
        _ => return None,
    })
}

fn dialog_number(peer: &enums::DialogPeer) -> Option<i64> {
    match peer {
        enums::DialogPeer::Peer(p) => number(&p.peer),
        enums::DialogPeer::Folder(_) | enums::DialogPeer::Community(_) => None,
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, clippy::arithmetic_side_effects)]
mod tests;
