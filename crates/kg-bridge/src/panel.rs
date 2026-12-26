//! Панель стікерів, GIF і емодзі: з типів `kg_ipc` у типи Dart.

use kg_ipc::PanelNews;

use crate::api::panel as to;
use crate::chats::refused;
use crate::{pictures, play};

const EMPTY: to::PanelInfo = to::PanelInfo {
    sets: None,
    docs: None,
    failed: None,
    drag: None,
    used: None,
    met: None,
};

pub(crate) fn info(news: PanelNews) -> to::PanelInfo {
    let mut info = EMPTY;
    match news {
        PanelNews::Sets { tab, found, sets } => {
            info.sets = Some(to::SetListInfo {
                tab: self::tab(tab),
                found,
                sets: sets.into_iter().map(set).collect(),
            });
        }
        PanelNews::Docs {
            place,
            start,
            end,
            docs,
        } => {
            info.docs = Some(to::DocListInfo {
                place: self::place(place),
                start,
                end,
                docs: docs.into_iter().map(doc).collect(),
            });
        }
        PanelNews::Failed { place, why, wait } => {
            info.failed = Some(to::PanelFailedInfo {
                place: self::place(place),
                why: refused(why),
                wait,
            });
        }
        PanelNews::Drag(step) => {
            info.drag = Some(match step {
                kg_ipc::DragStep::Over => to::DragStep::Over,
                kg_ipc::DragStep::Away => to::DragStep::Away,
                kg_ipc::DragStep::Dropped => to::DragStep::Dropped,
            });
        }
        PanelNews::Used { premium, glyphs } => {
            let glyphs = glyphs.into_iter().map(|glyph| match glyph {
                kg_ipc::Glyph::Text(text) => to::GlyphInfo { text, custom: 0 },
                kg_ipc::Glyph::Custom(custom) => to::GlyphInfo {
                    text: String::new(),
                    custom,
                },
            });
            info.used = Some(to::UsedEmojiInfo {
                premium,
                glyphs: glyphs.collect(),
            });
        }
        PanelNews::SetIs(met) => info.met = Some(set(met)),
    }
    info
}

const fn tab(tab: kg_ipc::Tab) -> to::PanelTab {
    match tab {
        kg_ipc::Tab::Emoji => to::PanelTab::Emoji,
        kg_ipc::Tab::Stickers => to::PanelTab::Stickers,
        kg_ipc::Tab::Gifs => to::PanelTab::Gifs,
    }
}

const fn place(place: kg_ipc::Place) -> to::PanelPlace {
    use to::PanelPlaceKind as Kind;
    let (kind, tab, set) = match place {
        kg_ipc::Place::Recent => (Kind::Recent, to::PanelTab::Stickers, 0),
        kg_ipc::Place::Faved => (Kind::Faved, to::PanelTab::Stickers, 0),
        kg_ipc::Place::Gifs => (Kind::Gifs, to::PanelTab::Gifs, 0),
        kg_ipc::Place::Found(tab) => (Kind::Found, self::tab(tab), 0),
        // Чий набір, каже він сам.
        kg_ipc::Place::Set(id) => (Kind::Set, to::PanelTab::Stickers, id),
        kg_ipc::Place::Emoji => (Kind::Emoji, to::PanelTab::Emoji, 0),
    };
    to::PanelPlace { kind, tab, set }
}

fn set(set: kg_ipc::SetInfo) -> to::SetInfo {
    to::SetInfo {
        id: set.id,
        title: set.title,
        count: set.count,
        added: set.added,
        emoji: set.emoji,
        cover: set.cover,
    }
}

fn doc(doc: kg_ipc::DocInfo) -> to::DocInfo {
    let (tiny_width, tiny_height, tiny) = pictures::tiny(&doc.tiny);
    to::DocInfo {
        id: doc.id,
        width: doc.width,
        height: doc.height,
        size: pictures::size(doc.size),
        kind: play::kind(doc.kind),
        emoji: doc.emoji,
        tint: doc.tint,
        premium: doc.premium,
        kept: doc.kept,
        tiny_width,
        tiny_height,
        tiny,
    }
}
