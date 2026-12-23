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
    chat(&raw.into()).unwrap().flags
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
fn only_what_the_server_restores_itself_is_not_formatting() {
    let formatted = |entities: Vec<enums::MessageEntity>| {
        let mut raw = blank_message(1, &person(5));
        raw.message = "https://example.org @name".into();
        raw.entities = Some(entities);
        parsed(raw).flags & message_flags::FORMATTED != 0
    };
    let (offset, length) = (0, 5);
    let url: enums::MessageEntity = types::MessageEntityUrl { offset, length }.into();
    let bold = types::MessageEntityBold { offset, length }.into();
    assert!(!formatted(Vec::new()));
    assert!(!formatted(vec![url.clone()]));
    assert!(formatted(vec![url, bold]));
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
    assert_eq!(peer.flags, peer_flags::WRITE);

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
    assert_eq!((deleted.title.as_str(), deleted.flags), ("", 0));
    let paid = types::User {
        send_paid_messages_stars: Some(5),
        ..raw.clone()
    };
    assert_eq!(user(&paid.into()).unwrap().flags, 0);
    let bot = types::User {
        bot: true,
        ..raw.clone()
    };
    assert_eq!(user(&bot.into()).unwrap().kind, ChatKind::Bot.code());
    let me = types::User {
        is_self: true,
        ..raw
    };
    assert_eq!(user(&me.into()).unwrap().kind, ChatKind::Saved.code());

    assert_eq!(user(&blank_user(TELEGRAM).into()).unwrap().flags, 0);
    assert!(user(&types::UserEmpty { id: 5 }.into()).is_none());
    for id in [0, -1, i64::MIN, i64::MAX] {
        assert!(user(&blank_user(id).into()).is_none());
    }
}

#[test]
fn who_may_write_to_a_channel() {
    use peer_flags::{DELETE, EDIT, HIDDEN, PROTECTED, WRITE};
    let broadcast = types::Channel {
        broadcast: true,
        ..blank_channel(3)
    };
    assert_eq!(flags_of(broadcast.clone()), 0);
    let mut own = broadcast.clone();
    own.creator = true;
    assert_eq!(flags_of(own), WRITE | DELETE | EDIT);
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
    assert_eq!(flags_of(group.clone()), WRITE | PROTECTED);
    let quiet = types::ChatBannedRights {
        send_plain: true,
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

#[test]
fn nothing_of_a_one_time_photo_is_kept() {
    let mut raw = blank_message(1, &person(5));
    raw.message = "підпис".into();
    let mut photo: types::MessageMediaPhoto = blank(&[&[0; 4]]);
    raw.media = Some(photo.clone().into());
    let kept = parsed(raw.clone());
    assert_eq!(kept.content, Content::Photo.code());
    assert!(!kept.tl.is_empty() && kept.text == "підпис");
    photo.ttl_seconds = Some(0x7fff_ffff);
    raw.media = Some(photo.into());
    let gone = parsed(raw);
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
