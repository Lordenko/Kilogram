//! Набори стікерів і емодзі, останні, улюблені, збережені GIF і пошук вигаданого акаунта.

use super::*;

/// Скільки GIF бот дає за раз.
const GIFS: usize = 2;

/// Те, що є на сервері й у власника.
#[derive(Default)]
pub struct Stock {
    sets: Vec<Set>,
    /// GIF, які знаходить бот.
    gifs: Vec<Media>,
    recent: Vec<Media>,
    faved: Vec<Media>,
    saved: Vec<Media>,
}

struct Set {
    id: i64,
    emoji: bool,
    added: bool,
    title: String,
    docs: Vec<Media>,
}

impl Set {
    fn show(&self) -> enums::StickerSet {
        let count = i32::try_from(self.docs.len()).unwrap_or(0);
        types::StickerSet {
            archived: false,
            official: false,
            masks: false,
            emojis: self.emoji,
            text_color: false,
            channel_emoji_status: false,
            creator: false,
            installed_date: self.added.then_some(1),
            id: self.id,
            access_hash: hash(self.id),
            title: self.title.clone(),
            short_name: format!("set{}", self.id),
            thumbs: None,
            thumb_dc_id: None,
            thumb_version: None,
            thumb_document_id: None,
            count,
            hash: count.saturating_add(1),
        }
        .into()
    }
}

/// Хеш переліку: міняється, щойно міняється перелік. Нуля не буває — він означає «нічого немає».
fn list_hash(ids: impl Iterator<Item = i64>) -> i64 {
    ids.fold(1, |hash, id| hash.wrapping_mul(31).wrapping_add(id))
}

fn set_number(set: &enums::InputStickerSet) -> Option<i64> {
    match set {
        enums::InputStickerSet::Id(set) => (set.access_hash == hash(set.id)).then_some(set.id),
        _ => None,
    }
}

impl World {
    /// Рядок від того, хто керує.
    pub fn stock_command(&mut self, command: &str, first: &str, rest: &str) -> Option<()> {
        let number = first.parse().unwrap_or(0);
        match command {
            // `set <номер> <stickers|emoji> <added|new> <назва>`.
            "set" => {
                let mut words = rest.splitn(3, ' ');
                let set = Set {
                    id: number,
                    emoji: words.next()? == "emoji",
                    added: words.next()? == "added",
                    title: words.next()?.to_owned(),
                    docs: Vec::new(),
                };
                self.stock.sets.push(set);
            }
            // `doc <набір, 0 — GIF бота> <датацентр> <вид> <сторони чи gif:сторони:секунди> <шлях>`.
            "doc" => {
                let set = self.stock.sets.iter_mut().find(|set| set.id == number);
                let media = match set {
                    Some(set) => {
                        let media = self
                            .files
                            .sticker(rest, (set.id, hash(set.id)), set.emoji)?;
                        set.docs.push(media);
                        media
                    }
                    None => {
                        let media = self.files.special(rest)?;
                        self.stock.gifs.push(media);
                        media
                    }
                };
                say(&format!("doc {number} {}", media.file()));
            }
            // Інший пристрій лишив собі: `kept <recent|faved|saved> <документ>`.
            "kept" => {
                let media = Media::of(rest.parse().ok()?);
                let (list, update) = match first {
                    "recent" => (&mut self.stock.recent, enums::Update::RecentStickers),
                    "faved" => (&mut self.stock.faved, enums::Update::FavedStickers),
                    _ => (&mut self.stock.saved, enums::Update::SavedGifs),
                };
                list.insert(0, media);
                self.push_updates(vec![update]);
            }
            // Повідомлення, перший знак якого — власний емодзі: `smile <чат> <документ> <текст>`.
            "smile" => {
                let (document, text) = rest.split_once(' ')?;
                let id = self.add(number, text.to_owned(), false, None, now());
                let length = i32::try_from(text.chars().next()?.len_utf16()).ok()?;
                let mark = types::MessageEntityCustomEmoji {
                    offset: 0,
                    length,
                    document_id: document.parse().ok()?,
                };
                self.letter(number, id)?.talk.entities = Some(vec![mark.into()]);
                say(&format!("said {number} {id}"));
                self.push_last(number, true);
            }
            _ => return None,
        }
        Some(())
    }

    fn documents(&self, media: &[Media]) -> Vec<enums::Document> {
        let one = |media: &Media| match self.files.show(*media)? {
            enums::MessageMedia::Document(media) => media.document,
            _ => None,
        };
        media.iter().filter_map(one).collect()
    }

    fn set(&mut self, set: &enums::InputStickerSet) -> Option<&mut Set> {
        let id = set_number(set)?;
        self.stock.sets.iter_mut().find(|set| set.id == id)
    }

    /// Набори власника; `emoji` — які саме.
    fn own_sets(&self, emoji: bool, known: i64) -> Vec<u8> {
        let own = || {
            let sets = self.stock.sets.iter();
            sets.filter(|set| set.added && set.emoji == emoji)
        };
        let hash = list_hash(own().map(|set| set.id));
        say(&format!("asked sets {emoji} {}", hash == known));
        if hash == known {
            return enums::messages::AllStickers::NotModified.to_bytes();
        }
        let sets = own().map(Set::show).collect();
        let all = types::messages::AllStickers { hash, sets };
        enums::messages::AllStickers::Stickers(all).to_bytes()
    }

    fn found_sets(&self, emoji: bool, text: &str) -> Vec<u8> {
        say(&format!("asked found-sets {emoji} {text}"));
        let sets = self.stock.sets.iter();
        let sets = sets.filter(|set| set.emoji == emoji && set.title.contains(text));
        let sets = sets.filter_map(|set| {
            let cover = self.documents(set.docs.get(..1)?).pop()?;
            let set = set.show();
            Some(types::StickerSetCovered { set, cover }.into())
        });
        let found = types::messages::FoundStickerSets {
            hash: 1,
            sets: sets.collect(),
        };
        enums::messages::FoundStickerSets::Sets(found).to_bytes()
    }

    /// Бот із GIF; серед знайденого — і адреса чужого сайту, куди клієнт ходити не мусить.
    fn found_gifs(&self, request: &functions::messages::GetInlineBotResults) -> Option<Vec<u8>> {
        let hidden = matches!(request.peer, enums::InputPeer::Empty);
        let (query, offset) = (&request.query, &request.offset);
        say(&format!("asked gifs {hidden} {query} {offset}"));
        let from: usize = offset.parse().unwrap_or(0);
        let rest = self.stock.gifs.get(from..)?;
        let page = rest.get(..GIFS).unwrap_or(rest);
        let send = || -> enums::BotInlineMessage {
            types::BotInlineMessageMediaAuto {
                invert_media: false,
                message: String::new(),
                entities: None,
                reply_markup: None,
            }
            .into()
        };
        let foreign = types::BotInlineResult {
            id: "foreign".to_owned(),
            r#type: "gif".to_owned(),
            title: None,
            description: None,
            url: Some("https://192.0.2.1/cat.gif".to_owned()),
            thumb: None,
            content: None,
            send_message: send(),
        };
        let own = self.documents(page).into_iter().map(|document| {
            types::BotInlineMediaResult {
                id: document.id().to_string(),
                r#type: "gif".to_owned(),
                photo: None,
                document: Some(document),
                title: None,
                description: None,
                send_message: send(),
            }
            .into()
        });
        let next = from.saturating_add(page.len());
        let found = types::messages::BotResults {
            gallery: true,
            query_id: 1,
            next_offset: (next < self.stock.gifs.len()).then(|| next.to_string()),
            switch_pm: None,
            switch_webview: None,
            results: std::iter::once(foreign.into()).chain(own).collect(),
            cache_time: 1,
            users: self.users(),
        };
        Some(enums::messages::BotResults::Results(found).to_bytes())
    }

    /// Лишити собі документ чи забрати; посилання на нього мусить бути свіжим.
    fn keep(&mut self, name: &str, document: &enums::InputDocument, on: bool) -> Answer {
        if let Some(refusal) = self.refused(name) {
            return refusal;
        }
        let media = match self.files.known(document) {
            Ok(media) => media,
            Err(refusal) => return refusal,
        };
        let list = match name {
            "fave" => &mut self.stock.faved,
            _ => &mut self.stock.saved,
        };
        list.retain(|own| own.file() != media.file());
        if on {
            list.insert(0, media);
        }
        say(&format!("{name} {} {on}", media.file()));
        Ok(true.to_bytes())
    }

    /// Надісланий стікер стає серед останніх сам.
    pub(super) fn posted(&mut self, media: Media) {
        let sets = self.stock.sets.iter();
        let mut docs = sets.flat_map(|set| &set.docs);
        if docs.any(|doc| doc.file() == media.file()) {
            let recent = &mut self.stock.recent;
            recent.retain(|own| own.file() != media.file());
            recent.insert(0, Media::of(media.file()));
        }
    }

    pub(super) fn stock(&mut self, body: &[u8]) -> Option<(&'static str, Answer)> {
        use functions::messages as ask;
        if let Some(r) = parse::<ask::FaveSticker>(body) {
            return Some(("fave", self.keep("fave", &r.id, !r.unfave)));
        }
        if let Some(r) = parse::<ask::SaveGif>(body) {
            return Some(("save-gif", self.keep("save-gif", &r.id, !r.unsave)));
        }
        macro_rules! on {
            ($name:literal, $kind:ty, $handle:expr) => {
                if let Some(done) = self.on::<$kind>($name, body, $handle) {
                    return Some(done);
                }
            };
        }
        on!("sets", ask::GetAllStickers, |world, r| Some(
            world.own_sets(false, r.hash)
        ));
        on!("sets", ask::GetEmojiStickers, |world, r| Some(
            world.own_sets(true, r.hash)
        ));
        on!("recent", ask::GetRecentStickers, |world, r| {
            let hash = list_hash(world.stock.recent.iter().map(|media| media.file()));
            say(&format!("asked recent {}", hash == r.hash));
            if hash == r.hash {
                return Some(enums::messages::RecentStickers::NotModified.to_bytes());
            }
            let stickers = world.documents(&world.stock.recent);
            let recent = types::messages::RecentStickers {
                hash,
                packs: Vec::new(),
                dates: vec![1; stickers.len()],
                stickers,
            };
            Some(enums::messages::RecentStickers::Stickers(recent).to_bytes())
        });
        on!("faved", ask::GetFavedStickers, |world, r| {
            let hash = list_hash(world.stock.faved.iter().map(|media| media.file()));
            say(&format!("asked faved {}", hash == r.hash));
            if hash == r.hash {
                return Some(enums::messages::FavedStickers::NotModified.to_bytes());
            }
            let faved = types::messages::FavedStickers {
                hash,
                packs: Vec::new(),
                stickers: world.documents(&world.stock.faved),
            };
            Some(enums::messages::FavedStickers::Stickers(faved).to_bytes())
        });
        on!("saved", ask::GetSavedGifs, |world, r| {
            let hash = list_hash(world.stock.saved.iter().map(|media| media.file()));
            say(&format!("asked saved {}", hash == r.hash));
            if hash == r.hash {
                return Some(enums::messages::SavedGifs::NotModified.to_bytes());
            }
            let gifs = world.documents(&world.stock.saved);
            let saved = types::messages::SavedGifs { hash, gifs };
            Some(enums::messages::SavedGifs::Gifs(saved).to_bytes())
        });
        on!("set", ask::GetStickerSet, |world, r| {
            let set = world.set(&r.stickerset)?;
            let (shown, docs) = (set.show(), set.docs.clone());
            say(&format!("asked set {}", set.id));
            let set = types::messages::StickerSet {
                set: shown,
                packs: Vec::new(),
                keywords: Vec::new(),
                documents: world.documents(&docs),
            };
            Some(enums::messages::StickerSet::Set(set).to_bytes())
        });
        on!("emoji", ask::GetCustomEmojiDocuments, |world, r| {
            say(&format!("asked emoji {:?}", r.document_id));
            let asked: Vec<Media> = r.document_id.into_iter().map(Media::of).collect();
            Some(world.documents(&asked).to_bytes())
        });
        on!("find", ask::SearchStickers, |world, r| {
            say(&format!("asked stickers {} {} {}", r.emojis, r.q, r.offset));
            let sets = world.stock.sets.iter();
            let fits = sets.filter(|set| set.emoji == r.emojis && set.title.contains(&r.q));
            let docs: Vec<Media> = fits.flat_map(|set| set.docs.clone()).collect();
            let found = types::messages::FoundStickers {
                next_offset: None,
                hash: 1,
                stickers: world.documents(&docs),
            };
            Some(enums::messages::FoundStickers::Stickers(found).to_bytes())
        });
        on!("find", ask::SearchStickerSets, |world, r| Some(
            world.found_sets(false, &r.q)
        ));
        on!("find", ask::SearchEmojiStickerSets, |world, r| Some(
            world.found_sets(true, &r.q)
        ));
        // Той самий запит іде й до бота, якого людина кличе в полі.
        on!("find", ask::GetInlineBotResults, |world, r| world
            .inlined(&r)
            .or_else(|| world.found_gifs(&r)));
        on!("add-set", ask::InstallStickerSet, |world, r| {
            let set = world.set(&r.stickerset)?;
            set.added = true;
            say(&format!("set-added {}", set.id));
            Some(enums::messages::StickerSetInstallResult::Success.to_bytes())
        });
        on!("drop-set", ask::UninstallStickerSet, |world, r| {
            let set = world.set(&r.stickerset)?;
            set.added = false;
            say(&format!("set-dropped {}", set.id));
            Some(true.to_bytes())
        });
        None
    }
}
