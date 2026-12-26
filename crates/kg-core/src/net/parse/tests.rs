use kg_ipc::LINE_MAX;

use super::*;

const ME: i64 = 7;

/// Об'єкт, у якому немає нічого, крім обов'язкового: решту тест дописує сам.
fn blank<T: grammers_tl_types::Deserializable>(parts: &[&[u8]]) -> T {
    T::from_bytes(&parts.concat()).unwrap()
}

fn blank_user(id: i64) -> types::User {
    blank(&[&[0; 8], &id.to_le_bytes()])
}

fn person(id: i64) -> enums::Peer {
    types::PeerUser { user_id: id }.into()
}

fn channel_peer(channel_id: i64) -> enums::Peer {
    types::PeerChannel { channel_id }.into()
}

fn blank_message(id: i32, peer: &enums::Peer) -> types::Message {
    blank(&[
        &[0; 8],
        &id.to_le_bytes(),
        &peer.to_bytes(),
        &100_i32.to_le_bytes(),
        &String::new().to_bytes(),
    ])
}

fn blank_channel(id: i64) -> types::Channel {
    blank(&[
        &[0; 8],
        &id.to_le_bytes(),
        &String::from("Канал").to_bytes(),
        &enums::ChatPhoto::Empty.to_bytes(),
        &0_i32.to_le_bytes(),
    ])
}

fn admin() -> types::ChatAdminRights {
    blank(&[&[0; 4]])
}

fn banned() -> types::ChatBannedRights {
    blank(&[&[0; 8]])
}

fn flags_of(raw: types::Channel) -> u32 {
    rights(chat(&raw.into()).unwrap().flags)
}

/// Прапорці без виду чату: за ним лише розкладають по папках.
fn rights(flags: u32) -> u32 {
    use peer_flags::{BOT, BROADCAST, CONTACT, GROUP, STRANGER};
    flags & !(BOT | BROADCAST | CONTACT | GROUP | STRANGER)
}

fn parsed(raw: types::Message) -> Message {
    message(&raw.into(), ME).unwrap()
}

#[test]
fn a_line_has_no_breaks_and_no_direction_tricks() {
    assert_eq!(
        line("  звіт\u{202e}fdp.exe\nдалі\u{0}  "),
        "звітfdp.exe далі "
    );
    assert_eq!(line("\u{2067}a\u{2069}\u{200f}b\u{2028}c"), "ab c");
    let long = line(&"я".repeat(1000));
    assert_eq!(long.len(), LINE_MAX);
    assert!(line(&format!("a{}", "я".repeat(1000))).len() < LINE_MAX);
}

#[test]
fn long_text_is_cut_between_letters() {
    let mut raw = blank_message(1, &person(5));
    raw.message = format!("a{}", "я".repeat(SHOWN_MESSAGE_MAX));
    let text = parsed(raw).text;
    assert_eq!(text.len(), SHOWN_MESSAGE_MAX - 1);
    assert!(text.ends_with('я'));
}

#[test]
fn only_what_we_cannot_show_forbids_editing() {
    let marked = |entities: Vec<enums::MessageEntity>| {
        let mut raw = blank_message(1, &person(5));
        raw.message = "https://example.org @name".into();
        raw.entities = Some(entities);
        let message = parsed(raw);
        let marks = kg_ipc::unpack(&message.text, &message.marks).unwrap();
        let lost = message.flags & message_flags::FORMATTED != 0;
        (marks.len(), lost)
    };
    let (offset, length) = (0, 5);
    let url: enums::MessageEntity = types::MessageEntityUrl { offset, length }.into();
    let bold = types::MessageEntityBold { offset, length }.into();
    let strange = types::MessageEntityUnknown { offset, length }.into();
    assert_eq!(marked(Vec::new()), (0, false));
    assert_eq!(marked(vec![url.clone()]), (1, false));
    assert_eq!(marked(vec![url.clone(), bold]), (2, false));
    assert_eq!(marked(vec![url, strange]), (1, true));
}

#[test]
fn people() {
    let mut raw = blank_user(5);
    raw.first_name = Some("Олена".into());
    raw.last_name = Some("Коваль".into());
    raw.access_hash = Some(9);
    let peer = user(&raw.clone().into()).unwrap();
    assert_eq!((peer.id, peer.hash), (5, Some(9)));
    assert_eq!(peer.title, "Олена Коваль");
    assert_eq!(peer.kind, ChatKind::Person.code());
    let writes = peer_flags::WRITE | peer_flags::PIN;
    assert_eq!(peer.flags, writes | peer_flags::STRANGER);

    // Право з неповного об'єкта діє лише разом із повідомленням, де його побачили.
    let min = types::User {
        min: true,
        ..raw.clone()
    };
    assert_eq!(user(&min.into()).unwrap().hash, None);
    let deleted = types::User {
        deleted: true,
        ..raw.clone()
    };
    let deleted = user(&deleted.into()).unwrap();
    assert_eq!((deleted.title.as_str(), rights(deleted.flags)), ("", 0));
    let paid = types::User {
        send_paid_messages_stars: Some(5),
        ..raw.clone()
    };
    assert_eq!(rights(user(&paid.into()).unwrap().flags), 0);
    let bot = types::User {
        bot: true,
        ..raw.clone()
    };
    let bot = user(&bot.into()).unwrap();
    assert_eq!(bot.kind, ChatKind::Bot.code());
    assert_eq!(bot.flags, writes | peer_flags::BOT);
    let friend = types::User {
        contact: true,
        ..raw.clone()
    };
    let friend = user(&friend.into()).unwrap();
    assert_eq!(friend.flags, writes | peer_flags::CONTACT);
    let me = types::User {
        is_self: true,
        ..raw
    };
    assert_eq!(user(&me.into()).unwrap().kind, ChatKind::Saved.code());

    let telegram = user(&blank_user(TELEGRAM).into()).unwrap();
    assert_eq!(rights(telegram.flags), 0);
    assert!(user(&types::UserEmpty { id: 5 }.into()).is_none());
    for id in [0, -1, i64::MIN, i64::MAX] {
        assert!(user(&blank_user(id).into()).is_none());
    }
}

#[test]
fn who_may_write_to_a_channel() {
    use peer_flags::{DELETE, EDIT, HIDDEN, INFO, INVITE, OWNER, PIN, PROTECTED, WRITE};
    let broadcast = types::Channel {
        broadcast: true,
        ..blank_channel(3)
    };
    assert_eq!(flags_of(broadcast.clone()), 0);
    let mut own = broadcast.clone();
    own.creator = true;
    let runs = WRITE | DELETE | EDIT | PIN | OWNER;
    assert_eq!(flags_of(own), runs | INFO | INVITE);
    let mut poster = broadcast.clone();
    poster.admin_rights = Some(
        types::ChatAdminRights {
            post_messages: true,
            ..admin()
        }
        .into(),
    );
    assert_eq!(flags_of(poster), WRITE);
    let mut left = broadcast;
    left.left = true;
    assert_eq!(flags_of(left), HIDDEN);

    let group = types::Channel {
        megagroup: true,
        noforwards: true,
        ..blank_channel(3)
    };
    assert_eq!(flags_of(group.clone()), WRITE | PROTECTED | PIN | INFO);
    let quiet = types::ChatBannedRights {
        send_plain: true,
        change_info: true,
        pin_messages: true,
        ..banned()
    };
    let mut silent = group;
    silent.default_banned_rights = Some(quiet.into());
    assert_eq!(flags_of(silent.clone()), PROTECTED);
    silent.admin_rights = Some(admin().into());
    assert_eq!(flags_of(silent), WRITE | PROTECTED);
}

#[test]
fn channels_keep_their_place_among_chats() {
    let raw = types::Channel {
        access_hash: Some(1),
        ..blank_channel(3)
    };
    let peer = chat(&raw.clone().into()).unwrap();
    assert_eq!((peer.id, peer.hash), (-1_000_000_000_003, Some(1)));
    assert_eq!(number(&channel_peer(3)), Some(peer.id));
    let min = types::Channel { min: true, ..raw };
    assert_eq!(chat(&min.into()).unwrap().hash, None);
    assert!(chat(&types::ChatEmpty { id: 4 }.into()).is_none());
    assert!(chat(&blank_channel(-3).into()).is_none());
}

/// Фото з неповного об'єкта — лише коли сервер каже, що воно й для нас; право на нього своє.
#[test]
fn faces_come_with_people_and_chats() {
    let seen = |photo: Option<Photo>| {
        let photo = photo.unwrap();
        (photo.id, photo.dc, photo.hash, photo.sure)
    };
    let photo = types::UserProfilePhoto {
        photo_id: 41,
        dc_id: 4,
        ..blank(&[&[0; 16]])
    };
    let mut raw = types::User {
        access_hash: Some(9),
        photo: Some(photo.into()),
        ..blank_user(5)
    };
    let of = |raw: &types::User| seen(user(&raw.clone().into()).unwrap().face);
    assert_eq!(of(&raw), (41, 4, Some(9), true));
    raw.min = true;
    assert_eq!(of(&raw), (41, 4, Some(9), false));
    raw.apply_min_photo = true;
    assert_eq!(of(&raw), (41, 4, Some(9), true));
    for none in [None, Some(enums::UserProfilePhoto::Empty)] {
        raw.photo = none;
        assert_eq!(of(&raw), (0, 0, None, true));
    }
    let photo = types::ChatPhoto {
        photo_id: 42,
        dc_id: 1,
        ..blank(&[&[0; 16]])
    };
    let mut raw = types::Channel {
        access_hash: Some(8),
        min: true,
        photo: photo.into(),
        ..blank_channel(3)
    };
    let of = |raw: &types::Channel| seen(chat(&raw.clone().into()).unwrap().face);
    assert_eq!(of(&raw), (42, 1, Some(8), true));
    raw.photo = enums::ChatPhoto::Empty;
    assert_eq!(of(&raw), (0, 0, None, true));
}

#[test]
fn nothing_of_a_one_time_photo_is_kept() {
    let mut raw = blank_message(1, &person(5));
    raw.message = "підпис".into();
    let mut photo: types::MessageMediaPhoto = blank(&[&[0; 4]]);
    raw.media = Some(photo.clone().into());
    let kept = parsed(raw.clone());
    assert_eq!(kept.content, Content::Photo.code());
    assert!(!kept.tl.is_empty() && kept.text == "підпис");
    (raw.mentioned, raw.media_unread) = (true, true);
    assert!(parsed(raw.clone()).flags & message_flags::MENTION != 0);
    photo.ttl_seconds = Some(0x7fff_ffff);
    raw.media = Some(photo.into());
    let gone = parsed(raw);
    // Побачити рядок — ще не відкрити саме фото.
    assert!(gone.flags & message_flags::MENTION == 0);
    assert_eq!(gone.content, Content::OneTime.code());
    assert!(gone.tl.is_empty() && gone.text.is_empty() && gone.detail.is_empty());
    assert!(gone.flags & message_flags::ONE_TIME != 0);
}

/// Забрати можна звичайне фото, відкрити — лише чуже одноразове, якого ще не бачили.
#[test]
fn photos_are_fetched_and_one_time_ones_are_opened() {
    use super::super::remote::tests::{media, photo, sizes};
    let with = |media: types::MessageMediaPhoto, out| {
        let mut raw = blank_message(1, &person(5));
        raw.media = Some(media.into());
        raw.out = out;
        parsed(raw)
    };
    let openable = |m: &Message| m.flags & message_flags::OPENABLE != 0;
    let plain = with(media(photo(sizes())), false);
    let file = plain.file.as_ref().unwrap();
    assert_eq!(Remote::decode(file.id, &file.place).unwrap().dc, 4);
    assert!(!openable(&plain));
    let once = |photo: Option<enums::Photo>, out| {
        let mut media = media(super::super::remote::tests::photo(sizes()));
        (media.photo, media.ttl_seconds) = (photo, Some(10));
        with(media, out)
    };
    let whole = || Some(photo(sizes()).into());
    let theirs = once(whole(), false);
    assert!(theirs.file.is_none() && openable(&theirs));
    assert!(!openable(&once(whole(), true)) && !openable(&once(None, false)));
}

/// Стікер — і емодзі для списку, і файл для екрана; голосове, якого не слухали, — нове.
#[test]
fn stickers_and_voices_are_files_too() {
    let with = |mime: &str, attributes, unread| {
        let mut media: types::MessageMediaDocument = blank(&[&[0; 4]]);
        let mut document = whole_document(attributes);
        (document.mime_type, document.file_reference) = (mime.into(), vec![1]);
        media.document = Some(document.into());
        let mut raw = blank_message(1, &person(5));
        (raw.media, raw.media_unread) = (Some(media.into()), unread);
        parsed(raw)
    };
    let kind = |m: &Message| {
        let file = m.file.as_ref().unwrap();
        Remote::decode(file.id, &file.place).unwrap().kind
    };
    let alt = types::DocumentAttributeSticker {
        mask: false,
        alt: "🙂".into(),
        stickerset: enums::InputStickerSet::Empty,
        mask_coords: None,
    };
    let sticker = with("image/webp", vec![alt.into()], true);
    assert_eq!((sticker.detail.as_str(), sticker.flags), ("🙂", 0));
    assert_eq!(kind(&sticker), kg_ipc::MediaKind::Sticker);
    let sound = |voice| types::DocumentAttributeAudio {
        voice,
        duration: 3,
        title: None,
        performer: None,
        waveform: None,
    };
    let voice = |unread| with("audio/ogg", vec![sound(true).into()], unread);
    assert_eq!(kind(&voice(true)), kg_ipc::MediaKind::Voice);
    assert_eq!(voice(true).flags, message_flags::UNHEARD);
    assert_eq!(voice(false).flags, 0);
    // Музиці позначка ні до чого.
    assert_eq!(with("audio/ogg", vec![sound(false).into()], true).flags, 0);
}

/// `AUDIT.md` U28: своє «відкрито» — лише коли сервер віддав його порожнім.
#[test]
fn one_time_media_tells_whether_it_was_opened() {
    use super::super::remote::tests::{media, photo, sizes};
    let state = |media: enums::MessageMedia, out| {
        let mut raw = blank_message(1, &person(5));
        (raw.media, raw.out) = (Some(media), out);
        let parsed = parsed(raw);
        assert!(parsed.flags & message_flags::ONE_TIME != 0 && parsed.detail.is_empty());
        parsed.flags & !message_flags::ONE_TIME
    };
    let picture = |photo: Option<enums::Photo>, out| {
        let mut media = media(super::super::remote::tests::photo(sizes()));
        (media.photo, media.ttl_seconds) = (photo, Some(10));
        state(media.into(), out)
    };
    let video = |there: bool, out| {
        let mut media: types::MessageMediaDocument = blank(&[&[0; 4]]);
        media.ttl_seconds = Some(10);
        media.document = Some(if there {
            whole_document(Vec::new()).into()
        } else {
            types::DocumentEmpty { id: 1 }.into()
        });
        state(media.into(), out)
    };
    let whole = || Some(photo(sizes()).into());
    let empty = || Some(types::PhotoEmpty { id: 1 }.into());
    assert_eq!(picture(whole(), true), message_flags::WHOLE);
    assert_eq!(picture(None, true), message_flags::SPENT);
    assert_eq!(picture(empty(), true), message_flags::SPENT);
    assert_eq!(picture(whole(), false), message_flags::OPENABLE);
    assert_eq!(picture(None, false), message_flags::SPENT);
    assert_eq!(picture(empty(), false), message_flags::SPENT);
    for out in [false, true] {
        assert_eq!(video(true, out), message_flags::WHOLE);
        assert_eq!(video(false, out), message_flags::SPENT);
    }
}

const fn whole_document(attributes: Vec<enums::DocumentAttribute>) -> types::Document {
    types::Document {
        id: 1,
        access_hash: 2,
        file_reference: Vec::new(),
        date: 0,
        mime_type: String::new(),
        size: 10,
        thumbs: None,
        video_thumbs: None,
        dc_id: 2,
        attributes,
    }
}

fn file(attributes: Vec<enums::DocumentAttribute>) -> (Content, String) {
    let mut media: types::MessageMediaDocument = blank(&[&[0; 4]]);
    media.document = Some(whole_document(attributes).into());
    document(&media)
}

#[test]
fn files_are_named_by_what_they_are() {
    let named = |name: &str| {
        types::DocumentAttributeFilename {
            file_name: name.into(),
        }
        .into()
    };
    let video = |round| -> enums::DocumentAttribute {
        let mut video: types::DocumentAttributeVideo = blank(&[&[0; 20]]);
        video.round_message = round;
        video.into()
    };
    assert_eq!(
        file(vec![named("звіт.pdf")]),
        (Content::File, "звіт.pdf".into())
    );
    assert_eq!(
        file(vec![video(false), named("v.mp4")]),
        (Content::Video, String::new())
    );
    assert_eq!(file(vec![video(true)]), (Content::VideoNote, String::new()));
    // Порядок властивостей сервер не обіцяє.
    for order in [[0, 1], [1, 0]] {
        let both = [enums::DocumentAttribute::Animated, video(false)];
        let both = order.map(|i| both[i].clone());
        assert_eq!(file(both.to_vec()).0, Content::Animation);
    }
}

#[test]
fn senders() {
    let private = blank_message(1, &person(5));
    assert_eq!(parsed(private.clone()).sender, 5);
    assert_eq!(
        parsed(types::Message {
            out: true,
            ..private.clone()
        })
        .sender,
        ME
    );
    let post = types::Message {
        post: true,
        ..blank_message(1, &channel_peer(3))
    };
    assert_eq!(parsed(post).sender, 0);
    let from = types::Message {
        from_id: Some(person(8)),
        ..blank_message(1, &channel_peer(3))
    };
    assert_eq!(parsed(from).sender, 8);
    for id in [0, -1, i32::MIN] {
        assert!(
            message(
                &types::Message {
                    id,
                    ..private.clone()
                }
                .into(),
                ME
            )
            .is_none()
        );
    }
}

#[test]
fn a_timer_never_overflows() {
    let raw = types::Message {
        ttl_period: Some(i32::MAX),
        ..blank_message(1, &person(5))
    };
    assert_eq!(parsed(raw).expires, Some(i32::MAX));
}

/// Сервер кладе у відповідь копію того, на що відповідають, — і з одноразового теж.
#[test]
fn a_reply_keeps_no_copy_of_its_origin() {
    let mut raw = blank_message(9, &person(5));
    raw.message = "відповідь".into();
    let plain = parsed(raw.clone()).tl;
    let mut header: types::MessageReplyHeader = blank(&[&[0; 4]]);
    header.reply_to_msg_id = Some(4);
    raw.reply_to = Some(header.clone().into());
    let bare = parsed(raw.clone()).tl;
    assert_ne!(plain, bare);
    let mut photo: types::MessageMediaPhoto = blank(&[&[0; 4]]);
    photo.ttl_seconds = Some(0x7fff_ffff);
    header.reply_media = Some(photo.into());
    header.quote_text = Some("підпис".into());
    header.quote_entities = Some(Vec::new());
    raw.reply_to = Some(header.into());
    let kept = parsed(raw);
    assert_eq!(kept.tl, bare);
    // Чи одноразове те, на що відповідають, знає лише база.
    assert_eq!((kept.reply, kept.quote.as_str()), (Some(4), "підпис"));
}

#[test]
fn replies() {
    let header = |set: fn(&mut types::MessageReplyHeader)| {
        let mut header = blank(&[&[0; 4]]);
        set(&mut header);
        let mut raw = blank_message(9, &channel_peer(3));
        raw.reply_to = Some(header.into());
        let got = parsed(raw);
        (got.reply, got.quote)
    };
    assert_eq!(
        header(|h| h.reply_to_msg_id = Some(4)),
        (Some(4), String::new())
    );
    let quoted = header(|h| {
        h.reply_to_msg_id = Some(4);
        h.quote_text = Some("слова\nдалі".into());
    });
    assert_eq!(quoted, (Some(4), "слова далі".into()));
    // Відповідь на повідомлення з іншого чату: перейти нема куди, а що там було — не наша справа.
    let elsewhere = header(|h| {
        h.reply_to_msg_id = Some(4);
        h.reply_to_peer_id = Some(person(5));
        h.quote_text = Some("слова\nдалі".into());
    });
    assert_eq!(elsewhere, (Some(0), String::new()));
    // Відповідь на перше повідомлення теми — це просто повідомлення в ній.
    let topic = header(|h| {
        h.forum_topic = true;
        h.reply_to_msg_id = Some(1);
    });
    assert_eq!(topic, (None, String::new()));
    assert_eq!(
        header(|h| h.reply_to_msg_id = Some(-4)),
        (Some(0), String::new())
    );
}

#[test]
fn a_message_knows_its_topic() {
    let topic = |set: fn(&mut types::MessageReplyHeader)| {
        let mut header = blank(&[&[0; 4]]);
        set(&mut header);
        let mut raw = blank_message(9, &channel_peer(3));
        raw.reply_to = Some(header.into());
        let got = parsed(raw);
        (got.topic, got.extra.reach.thread, got.reply)
    };
    let said = topic(|h| {
        h.forum_topic = true;
        h.reply_to_msg_id = Some(4);
    });
    assert_eq!(said, (4, 0, None));
    let answered = topic(|h| {
        h.forum_topic = true;
        h.reply_to_msg_id = Some(6);
        h.reply_to_top_id = Some(4);
    });
    assert_eq!(answered, (4, 0, Some(6)));
    // Коментар до допису каналу — гілка, а не тема; чи вона в нас відкрита, знає сховище. Так само
    // виглядає й відповідь у «General», і темою її початок не буває.
    let comment = topic(|h| {
        h.reply_to_msg_id = Some(6);
        h.reply_to_top_id = Some(4);
    });
    assert_eq!(comment, (0, 4, Some(6)));
    let first = topic(|h| h.reply_to_msg_id = Some(6));
    assert_eq!(first, (0, 6, Some(6)));
}

fn service(id: i32, action: enums::MessageAction) -> enums::Message {
    let mut raw: types::MessageService = blank(&[
        &[0; 4],
        &id.to_le_bytes(),
        &channel_peer(3).to_bytes(),
        &100_i32.to_le_bytes(),
        &enums::MessageAction::Empty.to_bytes(),
    ]);
    raw.action = action;
    raw.into()
}

/// Мітка, з якою очищений чат стоїть у списку далі.
#[test]
fn a_cleared_history_leaves_a_mark() {
    let mark = message(&service(8, enums::MessageAction::HistoryClear), ME).unwrap();
    assert_eq!(mark.content, Content::Cleared.code());
    assert!(mark.flags & message_flags::SERVICE != 0);
}

#[test]
fn a_topic_begins_with_its_own_message() {
    let created = types::MessageActionTopicCreate {
        title_missing: false,
        title: "Збори".into(),
        icon_color: 1,
        icon_emoji_id: None,
    };
    let first = message(&service(8, created.into()), ME).unwrap();
    assert_eq!((first.id, first.topic), (8, 8));

    let edited = types::MessageActionTopicEdit {
        title: Some("Інша назва".into()),
        icon_emoji_id: None,
        closed: None,
        hidden: None,
    };
    let mut raw = service(9, edited.into());
    if let enums::Message::Service(m) = &mut raw {
        let mut header: types::MessageReplyHeader = blank(&[&[0; 4]]);
        header.forum_topic = true;
        header.reply_to_msg_id = Some(8);
        m.reply_to = Some(header.into());
    }
    let update = |message| {
        let (pts, pts_count) = (1, 1);
        types::UpdateNewChannelMessage {
            message,
            pts,
            pts_count,
        }
        .into()
    };
    let chat = -1_000_000_000_003;
    assert_eq!(edited_topic(&update(raw)), Some(Room { chat, topic: 8 }));
    // «General» себе не називає.
    let hidden = types::MessageActionTopicEdit {
        title: None,
        icon_emoji_id: None,
        closed: None,
        hidden: Some(true),
    };
    let general = Some(Room { chat, topic: 1 });
    assert_eq!(edited_topic(&update(service(9, hidden.into()))), general);
    assert_eq!(
        edited_topic(&update(service(9, enums::MessageAction::Empty))),
        None
    );
}

#[test]
fn a_forwarded_message_names_its_origin() {
    let from = |id: Option<i64>, name: Option<&str>| {
        let mut header: types::MessageFwdHeader = blank(&[&[0; 4], &1_i32.to_le_bytes()]);
        header.from_id = id.map(person);
        header.from_name = name.map(Into::into);
        let mut raw = blank_message(1, &person(5));
        raw.fwd_from = Some(header.into());
        let message = parsed(raw);
        assert!(message.flags & message_flags::FORWARDED != 0);
        message.origin.map(|origin| (origin.peer, origin.name))
    };
    assert_eq!(from(Some(6), None), Some((6, String::new())));
    // Людина сховала себе: лишається тільки ім'я, та й воно без хитрощів.
    let hidden = from(None, Some("Хтось\u{202e}\nще"));
    assert_eq!(hidden, Some((0, "Хтось ще".into())));
    assert_eq!(from(None, None), Some((0, String::new())));
}

#[test]
fn who_runs_the_topics() {
    use peer_flags::{ALL_TOPICS, DELETE, EDIT, FORUM, INFO, INVITE, OWNER, PIN, TOPICS, WRITE};
    let forum = types::Channel {
        megagroup: true,
        forum: true,
        ..blank_channel(3)
    };
    assert_eq!(flags_of(forum.clone()), WRITE | FORUM | TOPICS | PIN | INFO);
    let mut strict = forum.clone();
    let bans = types::ChatBannedRights {
        manage_topics: true,
        change_info: true,
        pin_messages: true,
        ..banned()
    };
    strict.default_banned_rights = Some(bans.into());
    assert_eq!(flags_of(strict.clone()), WRITE | FORUM);
    let rights = types::ChatAdminRights {
        manage_topics: true,
        ..admin()
    };
    strict.admin_rights = Some(rights.into());
    assert_eq!(flags_of(strict), WRITE | FORUM | TOPICS | ALL_TOPICS);
    let mut own = forum.clone();
    own.creator = true;
    let all = WRITE | FORUM | TOPICS | ALL_TOPICS | PIN | OWNER | INFO | INVITE;
    assert_eq!(flags_of(own) & !(DELETE | EDIT), all);
    // Листування з каналом виглядає як група з темами, але теми там — люди.
    let direct = types::Channel {
        monoforum: true,
        ..forum
    };
    assert_eq!(flags_of(direct) & FORUM, 0);
}

#[test]
fn a_folder_is_read_whole() {
    let user = |user_id| -> enums::InputPeer {
        let access_hash = 1;
        types::InputPeerUser {
            user_id,
            access_hash,
        }
        .into()
    };
    let title = types::TextWithEntities {
        text: "Робота".into(),
        entities: Vec::new(),
    };
    let filter = types::DialogFilter {
        contacts: true,
        non_contacts: false,
        groups: false,
        broadcasts: true,
        bots: false,
        exclude_muted: true,
        exclude_read: false,
        exclude_archived: true,
        title_noanimate: false,
        id: 4,
        title: title.into(),
        emoticon: Some("💼".into()),
        color: None,
        pinned_peers: vec![enums::InputPeer::PeerSelf, user(5)],
        include_peers: vec![user(6), enums::InputPeer::Empty],
        exclude_peers: vec![user(8)],
    };
    let raw: enums::DialogFilter = filter.into();
    let got = folder(&raw, ME);
    assert_eq!(
        (got.id, got.title.as_str(), got.emoticon.as_str()),
        (4, "Робота", "💼")
    );
    let flags = folder_flags::CONTACTS
        | folder_flags::BROADCASTS
        | folder_flags::NO_MUTED
        | folder_flags::NO_ARCHIVED;
    assert_eq!(got.flags, flags);
    // Закріплений першим має найбільше число.
    assert_eq!(got.chats, [(8, -1), (6, 0), (ME, 2), (5, 1)]);
    assert_eq!(got.tl, raw.to_bytes());
    assert_eq!(folder(&enums::DialogFilter::Default, ME).id, 0);
}

/// Від'ємні номери — папки цього пристрою: чужим словом їх не змінити й не стерти.
#[test]
fn the_server_cannot_touch_a_folder_of_this_device() {
    let folder = |id| {
        let title = types::TextWithEntities {
            text: "Робота".into(),
            entities: Vec::new(),
        };
        let filter = types::DialogFilterChatlist {
            has_my_invites: false,
            title_noanimate: false,
            id,
            title: title.into(),
            emoticon: None,
            color: None,
            pinned_peers: Vec::new(),
            include_peers: Vec::new(),
        };
        Some(enums::DialogFilter::Chatlist(filter))
    };
    let told = |id, filter| super::update(&types::UpdateDialogFilter { id, filter }.into(), ME);
    assert!(matches!(told(3, folder(3)), Some(Change::Folder(f)) if f.id == 3));
    assert!(told(3, folder(-1)).is_none() && told(-1, folder(-1)).is_none());
    assert!(told(3, None) == Some(Change::FolderGone(3)) && told(-1, None).is_none());
    let order = vec![2, -1, 0];
    let order = super::update(&types::UpdateDialogFilterOrder { order }.into(), ME);
    assert!(order == Some(Change::FolderOrder(vec![2, 0])));
}

#[test]
fn a_draft_knows_its_place() {
    let update = |draft: enums::DraftMessage, top_msg_id| {
        let update = types::UpdateDraftMessage {
            peer: channel_peer(3),
            top_msg_id,
            saved_peer_id: None,
            draft,
        };
        match super::update(&update.into(), ME) {
            Some(Change::Draft(draft)) => (draft.room.topic, draft.text, draft.reply, draft.date),
            _ => panic!(),
        }
    };
    let said = |id| {
        let mut draft: types::DraftMessage = blank(&[
            &[0; 4],
            &String::from("не дописав").to_bytes(),
            &50_i32.to_le_bytes(),
        ]);
        let mut to: types::InputReplyToMessage = blank(&[&[0; 4], &i32::to_le_bytes(id)]);
        to.top_msg_id = Some(4);
        draft.reply_to = Some(to.into());
        draft.into()
    };
    let text = String::from("не дописав");
    assert_eq!(update(said(6), Some(4)), (4, text.clone(), 6, 50));
    // Відповідь на саму тему — лише її адреса.
    assert_eq!(update(said(4), Some(4)), (4, text, 0, 50));
    let empty = types::DraftMessageEmpty {
        date: Some(60),
        ai_style: None,
    };
    let gone = update(empty.into(), None);
    assert_eq!(gone, (0, String::new(), 0, 60));
}

#[test]
fn only_what_a_person_does_is_shown() {
    let update = |action: enums::SendMessageAction| {
        let update = types::UpdateChannelUserTyping {
            channel_id: 3,
            top_msg_id: Some(4),
            from_id: person(5),
            action,
        };
        typing(&update.into())
    };
    let room = Room {
        chat: -1_000_000_000_003,
        topic: 4,
    };
    use enums::SendMessageAction as A;
    let progress = 5;
    let photo = types::SendMessageUploadPhotoAction { progress };
    for (action, act) in [
        (A::SendMessageTypingAction, TypingAct::Text),
        (A::SendMessageCancelAction, TypingAct::Nothing),
        (A::SendMessageRecordAudioAction, TypingAct::Voice),
        (photo.into(), TypingAct::Photo),
    ] {
        assert_eq!(update(action), Some((room, 5, act)));
    }
    let ether = types::SendMessageHistoryImportAction { progress };
    assert_eq!(update(ether.into()), None);
}

#[test]
fn silence_is_set_for_a_chat_a_topic_or_a_kind() {
    let update = |peer: enums::NotifyPeer, until| {
        let notify_settings = mute(until);
        let update = types::UpdateNotifySettings {
            peer,
            notify_settings,
        };
        super::update(&update.into(), ME).unwrap()
    };
    let peer = types::NotifyPeer { peer: person(5) }.into();
    let (whom, until) = (Hush::Chat(5), None);
    assert!(update(peer, until) == Change::Hush { whom, until });
    let topic = types::NotifyForumTopic {
        peer: channel_peer(3),
        top_msg_id: 4,
    };
    let room = Room {
        chat: -1_000_000_000_003,
        topic: 4,
    };
    let until = Some(9);
    assert!(update(topic.into(), until) == Change::TopicHush { room, until });
    let (whom, until) = (Hush::Channels, Some(0));
    let all = update(enums::NotifyPeer::NotifyBroadcasts, None);
    assert!(all == Change::Hush { whom, until });
}

#[test]
fn a_quote_does_not_open_a_spoiler() {
    let mut header: types::MessageReplyHeader = blank(&[&[0; 4]]);
    header.reply_to_msg_id = Some(6);
    header.quote = true;
    header.quote_text = Some("це таємниця".into());
    let (offset, length) = (3, 8);
    let spoiler = types::MessageEntitySpoiler { offset, length };
    header.quote_entities = Some(vec![spoiler.into()]);
    let mut raw = blank_message(9, &person(5));
    raw.reply_to = Some(header.into());
    assert_eq!(parsed(raw).quote, "це ▒▒▒▒▒▒▒▒");
}

fn mute(until: Option<i32>) -> enums::PeerNotifySettings {
    let mut settings: types::PeerNotifySettings = blank(&[&[0; 4]]);
    settings.mute_until = until;
    settings.into()
}

fn rung(update: &enums::Update) -> Option<(i64, i32, Rings)> {
    match ring(update)? {
        Change::Ring { chat, id, how } => Some((chat, id, how)),
        _ => unreachable!(),
    }
}

#[test]
fn only_a_message_of_another_person_rings() {
    let new = |edit: &dyn Fn(&mut types::Message)| {
        let mut message = blank_message(9, &person(5));
        edit(&mut message);
        let (message, pts, pts_count) = (message.into(), 1, 1);
        let new = types::UpdateNewMessage {
            message,
            pts,
            pts_count,
        };
        rung(&new.into())
    };
    let rings = |loud, mentioned| Some((5, 9, Rings { loud, mentioned }));
    assert_eq!(new(&|_| {}), rings(true, false));
    assert_eq!(new(&|m| m.silent = true), rings(false, false));
    assert_eq!(new(&|m| m.mentioned = true), rings(true, true));
    assert_eq!(new(&|m| m.out = true), None);
    // Виправлене вже показане повідомлення — не нове.
    let (message, pts, pts_count) = (blank_message(9, &person(5)).into(), 1, 1);
    let edited = types::UpdateEditMessage {
        message,
        pts,
        pts_count,
    };
    assert_eq!(rung(&edited.into()), None);
}

#[test]
fn a_chat_without_its_own_mute_follows_the_common_one() {
    assert_eq!(until(&mute(None)), None);
    assert_eq!(until(&mute(Some(0))), Some(0));
    let common = |settings| match common_hush(Hush::Groups, &settings) {
        Change::Hush { whom, until } => (whom, until),
        _ => unreachable!(),
    };
    // Спільному вже нема за ким іти.
    assert_eq!(common(mute(None)), (Hush::Groups, Some(0)));
    assert_eq!(common(mute(Some(i32::MAX))), (Hush::Groups, Some(i32::MAX)));
}
