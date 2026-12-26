//! Набори, улюблені, GIF і власні емодзі.

use kg_ipc::{ChatRefusal, Keep, MediaKind, Tab};
use kg_store::chats::{File, List, Stock, doc_flags, set_flags};

use super::*;
use crate::net::remote::{Kit, Remote};
use crate::net::sync::stock::{Origin, Query, StockTold, StockWork, Then};

const SET: i64 = 40;
const BOT: i64 = 9;

fn set(id: i64) -> types::StickerSet {
    types::StickerSet {
        archived: false,
        official: false,
        masks: false,
        emojis: false,
        text_color: false,
        channel_emoji_status: false,
        creator: false,
        installed_date: None,
        id,
        access_hash: id * 10,
        title: "Коти\nй пси".into(),
        short_name: "cats".into(),
        thumbs: None,
        thumb_dc_id: None,
        thumb_version: None,
        thumb_document_id: None,
        count: 2,
        hash: 5,
    }
}

/// Документ із посиланням `reference`.
fn raw(id: i64, mime: &str, reference: u8, what: enums::DocumentAttribute) -> types::Document {
    types::Document {
        id,
        access_hash: id * 10,
        file_reference: vec![reference],
        date: 1,
        mime_type: mime.into(),
        size: 100,
        thumbs: None,
        video_thumbs: None,
        dc_id: 2,
        attributes: vec![
            types::DocumentAttributeImageSize { w: 512, h: 512 }.into(),
            what,
        ],
    }
}

fn sticker(id: i64, reference: u8) -> types::Document {
    let of = types::DocumentAttributeSticker {
        mask: false,
        alt: "🐈".into(),
        stickerset: types::InputStickerSetId {
            id: SET,
            access_hash: SET * 10,
        }
        .into(),
        mask_coords: None,
    };
    raw(id, "image/webp", reference, of.into())
}

fn emoji(id: i64, free: bool, text_color: bool) -> types::Document {
    let of = types::DocumentAttributeCustomEmoji {
        free,
        text_color,
        alt: "🐕".into(),
        stickerset: types::InputStickerSetId {
            id: SET,
            access_hash: SET * 10,
        }
        .into(),
    };
    raw(id, "application/x-tgsticker", 1, of.into())
}

fn gif(id: i64, reference: u8) -> types::Document {
    let mut gif = raw(
        id,
        "video/mp4",
        reference,
        enums::DocumentAttribute::Animated,
    );
    gif.attributes.push(
        types::DocumentAttributeVideo {
            round_message: false,
            supports_streaming: true,
            nosound: true,
            duration: 2.0,
            w: 320,
            h: 240,
            preload_prefix_size: None,
            video_start_ts: None,
            video_codec: None,
        }
        .into(),
    );
    gif
}

fn whole_set(documents: Vec<types::Document>) -> Vec<u8> {
    let set = types::messages::StickerSet {
        set: set(SET).into(),
        packs: Vec::new(),
        keywords: Vec::new(),
        documents: documents.into_iter().map(Into::into).collect(),
    };
    enums::messages::StickerSet::Set(set).to_bytes()
}

fn work(sync: &mut Sync, work: StockWork, body: Vec<u8>) -> Vec<u8> {
    sync.add(Work::Stock(work));
    let (ask, request) = is_work(sync.next());
    sync.answered(ask, Ok(body));
    request
}

fn learnt(sync: &mut Sync) -> Stock {
    let mut all = Stock::default();
    for change in changes(sync) {
        let Change::Stock(stock) = change else {
            continue;
        };
        all.docs.extend(stock.docs);
        all.packs.extend(stock.packs);
        all.lists.extend(stock.lists);
    }
    all
}

fn told(sync: &mut Sync) -> Vec<StockTold> {
    let told = sync.told().into_iter().map(|told| match told {
        Told::Stock(told) => *told,
        _ => panic!("not about the library"),
    });
    told.collect()
}

fn asks<R: Deserializable>(request: &[u8]) -> R {
    R::from_bytes(&request[4..]).unwrap()
}

#[test]
fn icons_of_topics_name_their_set() {
    let mut sync = settled(known());
    let body = whole_set(vec![sticker(1, 1)]);
    let request = work(&mut sync, StockWork::Kit(Kit::TOPICS, 0), body);
    let request: functions::messages::GetStickerSet = asks(&request);
    let icons = enums::InputStickerSet::EmojiDefaultTopicIcons;
    assert!(request.stickerset == icons);
    let met = Kit {
        id: SET,
        hash: SET * 10,
        emoji: true,
    };
    assert!(matches!(told(&mut sync)[..], [StockTold::Met(Some(kit))] if kit == met));
}

#[test]
fn a_set_comes_whole_and_an_unchanged_list_changes_nothing() {
    let mut sync = settled(known());
    let kit = Kit {
        id: SET,
        hash: 1,
        emoji: false,
    };
    // Те, що показати нічим, у набір не йде.
    let strange = raw(3, "image/tiff", 1, enums::DocumentAttribute::Animated);
    let body = whole_set(vec![sticker(1, 1), strange, sticker(2, 1)]);
    let request = work(&mut sync, StockWork::Kit(kit, 0), body);
    let request: functions::messages::GetStickerSet = asks(&request);
    assert!(matches!(request.stickerset, enums::InputStickerSet::Id(set) if set.id == SET));
    let stock = learnt(&mut sync);
    let [pack] = stock.packs.as_slice() else {
        panic!("not a set");
    };
    assert!(pack.title == "Коти й пси" && pack.cover == 1 && pack.version == 5);
    assert!(stock.lists[0].list == List::Set(SET) && stock.lists[0].ids == [1, 2]);
    assert!(stock.docs.iter().all(|doc| doc.emoji == "🐈"));
    let kept = Remote::decode(1, &stock.docs[0].place).unwrap();
    assert!(kept.kind == MediaKind::Sticker && kept.kit.unwrap().hash == SET * 10);

    let same = || enums::messages::RecentStickers::NotModified.to_bytes();
    work(&mut sync, StockWork::List(List::Recent, 8), same());
    assert!(changes(&mut sync).is_empty());
    // Базі ще нема чого показати, а сервер каже «не змінилось»: перелік порожній.
    work(&mut sync, StockWork::List(List::Recent, 0), same());
    let stock = learnt(&mut sync);
    assert!(stock.lists[0].list == List::Recent && stock.lists[0].ids.is_empty());
}

#[test]
fn custom_emoji_say_what_they_need() {
    let mut sync = settled(known());
    let all: Vec<enums::Document> = vec![
        emoji(1, true, false).into(),
        emoji(2, false, true).into(),
        enums::Document::Empty(types::DocumentEmpty { id: 3 }),
    ];
    let request = work(&mut sync, StockWork::Emoji(vec![1, 2, 3]), all.to_bytes());
    let request: functions::messages::GetCustomEmojiDocuments = asks(&request);
    assert_eq!(request.document_id, [1, 2, 3]);
    let flags: Vec<_> = learnt(&mut sync).docs.iter().map(|d| d.flags).collect();
    assert_eq!(flags, [0, doc_flags::TINT | doc_flags::PREMIUM]);
}

fn query(tab: Tab, number: u32, from: &str) -> Query {
    Query {
        number,
        tab,
        text: "кіт".into(),
        from: from.into(),
    }
}

#[test]
fn stickers_are_found_first_and_their_sets_after_them() {
    let mut sync = settled(known());
    let found = types::messages::FoundStickers {
        next_offset: Some(50),
        hash: 0,
        stickers: vec![sticker(1, 1).into()],
    };
    let body = enums::messages::FoundStickers::Stickers(found).to_bytes();
    let find = |number, from| StockWork::Find(Box::new(query(Tab::Stickers, number, from)));
    work(&mut sync, find(1, ""), body.clone());
    assert!(learnt(&mut sync).docs.len() == 1);
    let page = StockTold::Found {
        number: 1,
        docs: vec![1],
        next: "50".into(),
    };
    assert!(told(&mut sync) == [page]);
    let mut emoji = set(41);
    emoji.emojis = true;
    let covered = types::StickerSetCovered {
        set: emoji.into(),
        cover: sticker(7, 1).into(),
    };
    let bare = types::StickerSetNoCovered {
        set: set(42).into(),
    };
    let sets = types::messages::FoundStickerSets {
        hash: 0,
        sets: vec![covered.into(), bare.into()],
    };
    let (ask, _) = is_work(sync.next());
    sync.answered(
        ask,
        Ok(enums::messages::FoundStickerSets::Sets(sets).to_bytes()),
    );
    let stock = learnt(&mut sync);
    assert!(stock.docs.len() == 1 && stock.lists.is_empty());
    assert_eq!((stock.packs[0].cover, stock.packs[1].cover), (7, 0));
    assert_eq!(stock.packs[0].flags, set_flags::EMOJI);
    let sets = StockTold::Sets {
        number: 1,
        sets: vec![41, 42],
    };
    assert!(told(&mut sync) == [sets]);
    // Далі — лише документи, а новий пошук викидає старий із черги.
    work(&mut sync, find(1, "50"), body);
    assert!(sync.next().is_none());
    sync.add(Work::Stock(find(1, "100")));
    sync.add(Work::Stock(find(2, "")));
    let (ask, request) = is_work(sync.next());
    let request: functions::messages::SearchStickers = asks(&request);
    assert!(request.offset == 0 && request.q == "кіт");
    sync.answered(ask, Err(refused(420, "FLOOD_WAIT", Some(9))));
    assert!(sync.next().is_none());
}

/// Хто відповідає на пошук GIF, питаємо раз; адрес чужих сайтів не беремо.
#[test]
fn gifs_are_asked_from_the_bot() {
    let mut sync = settled(known());
    let find = |number| StockWork::Find(Box::new(query(Tab::Gifs, number, "")));
    let peer = types::contacts::ResolvedPeer {
        peer: peer(BOT),
        chats: Vec::new(),
        users: vec![person(BOT)],
    };
    let peer = enums::contacts::ResolvedPeer::Peer(peer).to_bytes();
    let request = work(&mut sync, find(1), peer);
    let request: functions::contacts::ResolveUsername = asks(&request);
    assert_eq!(request.username, "gif");
    let message: enums::BotInlineMessage = types::BotInlineMessageMediaAuto {
        invert_media: false,
        message: String::new(),
        entities: None,
        reply_markup: None,
    }
    .into();
    let media = |document: types::Document| types::BotInlineMediaResult {
        id: "1".into(),
        r#type: "gif".into(),
        photo: None,
        document: Some(document.into()),
        title: None,
        description: None,
        send_message: message.clone(),
    };
    let outside = types::BotInlineResult {
        id: "2".into(),
        r#type: "gif".into(),
        title: None,
        description: None,
        url: Some("https://example.org/".into()),
        thumb: None,
        content: None,
        send_message: message.clone(),
    };
    let results = types::messages::BotResults {
        gallery: true,
        query_id: 1,
        next_offset: Some("далі".into()),
        switch_pm: None,
        switch_webview: None,
        results: vec![media(gif(5, 1)).into(), outside.into()],
        cache_time: 0,
        users: Vec::new(),
    };
    let body = enums::messages::BotResults::Results(results).to_bytes();
    let (ask, request) = is_work(sync.next());
    let request: functions::messages::GetInlineBotResults = asks(&request);
    // У якому чаті шукають, бот не дізнається.
    assert!(matches!(request.peer, enums::InputPeer::Empty) && request.geo_point.is_none());
    sync.answered(ask, Ok(body));
    let page = StockTold::Found {
        number: 1,
        docs: vec![5],
        next: "далі".into(),
    };
    assert!(told(&mut sync) == [page]);
    sync.add(Work::Stock(find(2)));
    let (_, request) = is_work(sync.next());
    asks::<functions::messages::GetInlineBotResults>(&request);
}

fn queued(random: i64, document: types::Document) -> Outgoing {
    let remote = Remote::document(&document.into()).unwrap();
    let mut out = parcel(random, Content::Sticker);
    let load = out.load.as_mut().unwrap();
    load.doc = Some(File {
        id: remote.file,
        place: remote.encode().unwrap(),
    });
    out.quiet = true;
    out
}

fn reference(body: &[u8]) -> Vec<u8> {
    let enums::InputMedia::Document(document) = sent_media(body) else {
        panic!("not a known document");
    };
    let enums::InputDocument::Document(id) = document.id else {
        panic!("empty");
    };
    id.file_reference
}

/// Надісланий стікер іде посиланням, а застаріле оновлюється з набору — раз, і він сам.
#[test]
fn a_stale_sticker_is_renewed_and_still_goes() {
    let mut sync = settled(known());
    sync.add(Work::Send(queued(1, sticker(1, 1))));
    let (send, body) = is_work(sync.next());
    assert_eq!(reference(&body), [1]);
    let request: functions::messages::SendMedia = asks(&body);
    assert!(request.silent && !request.clear_draft);
    sync.answered(
        send.clone(),
        Err(refused(400, "FILE_REFERENCE_EXPIRED", None)),
    );
    let (ask, body) = is_work(sync.next());
    let request: functions::messages::GetStickerSet = asks(&body);
    assert!(matches!(request.stickerset, enums::InputStickerSet::Id(set) if set.id == SET));
    sync.answered(ask, Ok(whole_set(vec![sticker(1, 2), sticker(2, 2)])));
    // Решта набору теж свіжа.
    assert_eq!(learnt(&mut sync).docs.len(), 2);
    let (again, body) = is_work(sync.next());
    assert!(again == send && reference(&body) == [2]);

    // Набору вже немає: повідомлення не чекає вічно.
    sync.answered(send, Err(refused(400, "FILE_REFERENCE_EXPIRED", None)));
    let (ask, _) = is_work(sync.next());
    sync.answered(ask, Err(refused(400, "STICKERSET_INVALID", None)));
    let failed = changes(&mut sync);
    assert!(matches!(
        failed.as_slice(),
        [Change::SendFailed { random: 1 }]
    ));
    assert!(sync.next().is_none());
}

#[test]
fn a_gif_is_kept_from_its_message() {
    let mut sync = settled(known());
    let remote = Remote::document(&gif(5, 1).into()).unwrap();
    let keep = StockWork::Keep {
        doc: Box::new(remote),
        origin: Origin::Message(PERSON, 30),
        what: Keep::Gif,
        on: true,
        last: false,
    };
    sync.add(Work::Stock(keep));
    let (ask, _) = is_work(sync.next());
    sync.answered(ask, Err(refused(400, "FILE_REFERENCE_EXPIRED", None)));
    assert!(told(&mut sync).is_empty());
    let (ask, body) = is_work(sync.next());
    let request: functions::messages::GetMessages = asks(&body);
    assert_eq!(request.id.len(), 1);
    let enums::Message::Message(mut around) = message(PERSON, 30) else {
        panic!("not a message");
    };
    around.media = Some(
        types::MessageMediaDocument {
            nopremium: false,
            spoiler: false,
            video: false,
            round: false,
            voice: false,
            document: Some(gif(5, 2).into()),
            alt_documents: None,
            video_cover: None,
            video_timestamp: None,
            ttl_seconds: None,
        }
        .into(),
    );
    let mut answer = slice(1, &[]);
    let enums::messages::Messages::Slice(slice) = &mut answer else {
        panic!("not a slice");
    };
    slice.messages.push(around.into());
    sync.answered(ask, Ok(answer.to_bytes()));
    let (ask, body) = is_work(sync.next());
    let request: functions::messages::SaveGif = asks(&body);
    let enums::InputDocument::Document(id) = request.id else {
        panic!("empty");
    };
    assert!(id.file_reference == [2] && !request.unsave);
    // Друга відмова — вже кінець.
    sync.answered(
        ask.clone(),
        Err(refused(400, "FILE_REFERENCE_EXPIRED", None)),
    );
    let told = told(&mut sync);
    assert!(
        matches!(
            &told[..],
            [StockTold::Failed {
                why: ChatRefusal::Failed,
                ..
            }]
        ),
        "{}",
        told.len()
    );
}

#[test]
fn another_device_makes_a_list_stale() {
    let mut sync = settled(known());
    for (update, lists) in [
        (enums::Update::SavedGifs, &[List::Gifs][..]),
        (enums::Update::RecentStickers, &[List::Recent]),
        (enums::Update::FavedStickers, &[List::Faved]),
        (
            types::UpdateStickerSets {
                masks: false,
                emojis: true,
            }
            .into(),
            &[List::Emoji],
        ),
    ] {
        assert!(sync.overhear_stock(&update));
        let expected: Vec<_> = lists.iter().map(|list| StockTold::Stale(*list)).collect();
        assert!(told(&mut sync) == expected);
    }
    assert!(Then::Send(1) != Then::Keep(Keep::Gif, true));
}
