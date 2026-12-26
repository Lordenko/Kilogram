//! Панель стікерів, GIF і емодзі, вставлене й перетягнуте — рядками.

use std::io::{self, Write};

use kg_ipc::{
    DocInfo, Glyph, Glyphs, Keep, LIBRARY, Message, Numbers, PanelAsk, PanelNews, SetInfo, Tab,
    ToCore,
};

use crate::talk::{Words, bold};

fn tab(word: &str) -> Tab {
    match word {
        "emoji" => Tab::Emoji,
        "gifs" => Tab::Gifs,
        _ => Tab::Stickers,
    }
}

/// Кадр команди; `None` — вона не звідси.
pub fn command(command: &str, rest: &str) -> io::Result<Option<Vec<u8>>> {
    let mut w = Words(rest);
    let (ids, glyphs, marks);
    let ask = match command {
        "panel" => PanelAsk::Show(tab(w.next())),
        // `set` і `keep` уже зайняли блокування й дизайн.
        "kit" => PanelAsk::Set(w.number()),
        "set-of" => PanelAsk::SetOf {
            chat: w.number(),
            id: w.number(),
        },
        "find-more" | "find" => PanelAsk::Find {
            tab: tab(w.next()),
            more: command == "find-more",
            text: w.0,
        },
        "have" => {
            let what = match w.next() {
                "gif" => Keep::Gif,
                "set" => Keep::Set,
                _ => Keep::Sticker,
            };
            let chat = match w.next() {
                "library" => LIBRARY,
                chat => chat.parse().unwrap_or(0),
            };
            PanelAsk::Keep {
                what,
                chat,
                id: w.number(),
                on: w.on(),
            }
        }
        "post-doc" => PanelAsk::Post {
            chat: w.number(),
            topic: 0,
            reply: w.number(),
            doc: w.number(),
            quiet: w.on(),
        },
        "name-emoji" => {
            ids = Numbers::pack(&w.numbers());
            PanelAsk::Emoji(Numbers::new(&ids).map_err(io::Error::other)?)
        }
        // Панель закрито; числа — власні, решта — звичайні.
        "used" => {
            let words = rest.split(' ').filter(|word| !word.is_empty());
            let all = words.map(|word| match word.parse() {
                Ok(id) => Glyph::Custom(id),
                Err(_) => Glyph::Text(word.into()),
            });
            glyphs = Glyphs::pack(&all.collect::<Vec<_>>()).map_err(io::Error::other)?;
            PanelAsk::Used(Glyphs::new(&glyphs).map_err(io::Error::other)?)
        }
        "paste" => PanelAsk::Paste,
        "label" => {
            let (place, spoiler) = (w.number(), w.on());
            marks = bold(w.0);
            PanelAsk::Label {
                place,
                spoiler,
                marks: &marks,
                text: w.0,
            }
        }
        _ => return Ok(None),
    };
    let frame = ToCore::Panel(ask).frame().map_err(io::Error::other)?;
    Ok(Some(frame.to_vec()))
}

fn set(told: &mut impl Write, set: &SetInfo) -> io::Result<()> {
    let SetInfo {
        id, title, count, ..
    } = set;
    let (added, emoji, cover) = (set.added, set.emoji, set.cover);
    writeln!(told, "set {id} {count} {added} {emoji} {cover} {title}")
}

pub fn tell(told: &mut impl Write, news: &PanelNews) -> io::Result<()> {
    match news {
        PanelNews::Sets { tab, found, sets } => {
            for one in sets {
                set(told, one)?;
            }
            writeln!(told, "sets {tab:?} {found} {}", sets.len())
        }
        PanelNews::Docs {
            place,
            start,
            end,
            docs,
        } => {
            for doc in docs {
                let DocInfo {
                    id, kind, emoji, ..
                } = doc;
                let (tint, premium, kept) = (doc.tint, doc.premium, doc.kept);
                writeln!(told, "doc {id} {kind:?} {tint} {premium} {kept} {emoji}")?;
            }
            writeln!(told, "docs {place:?} {start} {end} {}", docs.len())
        }
        PanelNews::Failed { place, why, wait } => {
            writeln!(told, "panel-failed {place:?} {why:?} {wait}")
        }
        PanelNews::Drag(step) => writeln!(told, "drag {step:?}"),
        PanelNews::Used { premium, glyphs } => {
            let glyphs = glyphs.iter().map(|glyph| match glyph {
                Glyph::Text(text) => text.clone(),
                Glyph::Custom(id) => id.to_string(),
            });
            let glyphs: Vec<_> = glyphs.collect();
            writeln!(told, "used {premium} {}", glyphs.join(" "))
        }
        PanelNews::SetIs(one) => {
            write!(told, "met ")?;
            set(told, one)
        }
    }
}

pub fn tell_more(told: &mut impl Write, m: &Message) -> io::Result<()> {
    if m.media.as_ref().is_some_and(|media| media.spoiler) {
        writeln!(told, "hidden {}", m.id)?;
    }
    Ok(())
}
