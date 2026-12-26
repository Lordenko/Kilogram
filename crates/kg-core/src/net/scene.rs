//! Вигляд чату словами сервера → те, що бачить UI: статуси людей, теми й шпалери. Кольори й кути тут
//! чужі, тож чого не буває, те виправляємо, а не відкидаємо разом із рештою.
//!
//! Файла візерунка (`application/x-tgwallpattern`) не забираємо: це стиснутий SVG від будь-кого
//! (інваріант 10), а візерунок у застосунку є свій.

use grammers_tl_types::{Serializable, enums};
use kg_ipc::{
    COLORS_MAX, ChatTheme, OUTFITS_MAX, Paint, Presence, THEME_NAME_MAX, WALL_PHOTO_MAX, Wall,
};

use super::parse;
use super::remote::{photo_size, tiny};

/// Довшого посилання на файл сервер не дає.
const REFERENCE_MAX: usize = 1024;

/// Де лежить фото шпалер. На диск воно не йде: лише в пам'яті, доки профіль відкрито.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct WallFile {
    pub(crate) file: i64,
    pub(crate) hash: i64,
    pub(crate) reference: Vec<u8>,
    pub(crate) dc: i32,
    /// Менший розмір; порожній — сам файл.
    pub(crate) thumb: String,
}

/// Шпалери й усе, щоб забрати їх чи поставити ще раз.
#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct Hung {
    pub(crate) wall: Wall,
    pub(crate) file: Option<WallFile>,
    /// Шпалери теми з цим емодзі: своїх кольорів у них немає.
    pub(crate) emoji: String,
    /// `None` — у переліку сервера їх називають лише номером.
    pub(crate) hash: Option<i64>,
    /// Налаштування, як їх назвав сервер: із ними він їх і приймає. Байтами: порівнювати їх самі
    /// типи протоколу не вміють.
    pub(crate) settings: Vec<u8>,
}

/// Тема чату.
#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) enum Worn {
    #[default]
    None,
    /// Одна з тих, що сервер дає всім.
    Emoji(String),
    /// З подарунка: лише тут і описана.
    Own(Box<ChatTheme>),
}

/// Вигляд чату, як його знає сервер.
#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct Dress {
    pub(crate) theme: Worn,
    pub(crate) wall: Option<Box<Hung>>,
    pub(crate) theirs: bool,
}

pub(super) const fn presence(status: &enums::UserStatus) -> Presence {
    match status {
        enums::UserStatus::Empty => Presence::Unknown,
        enums::UserStatus::Online(s) => Presence::Online(s.expires),
        enums::UserStatus::Offline(s) => Presence::Offline(s.was_online),
        enums::UserStatus::Recently(_) => Presence::Recently,
        enums::UserStatus::LastWeek(_) => Presence::Week,
        enums::UserStatus::LastMonth(_) => Presence::Month,
    }
}

/// Коли бачили цю людину; `None` — сервер не сказав, об'єкт неповний (вірити йому тут не можна) або
/// це не людина.
pub(super) fn seen(user: &enums::User) -> Option<(i64, Presence)> {
    let enums::User::User(u) = user else {
        return None;
    };
    if u.min || u.bot || u.is_self {
        return None;
    }
    Some((parse::user_number(u.id)?, presence(u.status.as_ref()?)))
}

const fn rgb(color: i32) -> u32 {
    color.cast_unsigned() & 0xff_ffff
}

fn emoji(text: &str) -> String {
    parse::one_line(text, THEME_NAME_MAX)
}

pub(super) fn wall(raw: &enums::WallPaper) -> Hung {
    let (id, hash, settings, document, pattern, dark) = match raw {
        enums::WallPaper::Paper(w) => {
            let document = Some(&w.document);
            (
                w.id,
                Some(w.access_hash),
                &w.settings,
                document,
                w.pattern,
                w.dark,
            )
        }
        enums::WallPaper::NoFile(w) => (w.id, None, &w.settings, None, false, w.dark),
    };
    let mut wall = Wall {
        id,
        pattern,
        dark,
        ..Wall::default()
    };
    let mut named = String::new();
    if let Some(enums::WallPaperSettings::Settings(s)) = settings {
        let colors = [
            s.background_color,
            s.second_background_color,
            s.third_background_color,
            s.fourth_background_color,
        ];
        wall.colors = colors.into_iter().flatten().map(rgb).collect();
        // Сервер каже чверті прямого кута, але перевіряти це за нас не обіцяв.
        let turn = s.rotation.unwrap_or(0).rem_euclid(360);
        wall.turn = u16::try_from(turn.wrapping_sub(turn % 45)).unwrap_or(0);
        let depth = s.intensity.unwrap_or(50).clamp(-100, 100);
        wall.depth = i8::try_from(depth).unwrap_or(0);
        wall.blur = s.blur;
        named = s.emoticon.as_deref().map(emoji).unwrap_or_default();
    }
    let mut file = None;
    if let Some(enums::Document::Document(d)) = document.filter(|_| !pattern) {
        let thumbs = d.thumbs.as_deref().unwrap_or_default();
        wall.tiny = tiny(thumbs);
        wall.tiny.truncate(if wall.tiny.len() > kg_ipc::TINY_MAX {
            0
        } else {
            usize::MAX
        });
        let small =
            |size: i64| usize::try_from(size).is_ok_and(|s| (1..=WALL_PHOTO_MAX).contains(&s));
        let thumb = if small(d.size) && matches!(&*d.mime_type, "image/jpeg" | "image/png") {
            Some(String::new())
        } else {
            let sizes = thumbs.iter().filter_map(photo_size);
            let best = sizes
                .filter(|(_, _, _, size)| small((*size).into()))
                .max_by_key(|(_, w, h, _)| *w.max(h));
            best.map(|(name, ..)| parse::one_line(name, 8))
        };
        file = thumb
            .filter(|_| (1..=REFERENCE_MAX).contains(&d.file_reference.len()))
            .map(|thumb| WallFile {
                file: d.id,
                hash: d.access_hash,
                reference: d.file_reference.clone(),
                dc: d.dc_id,
                thumb,
            });
        // Номер потрібен і самому фото: без нього його не попросити.
        wall.photo = file.is_some() && id != 0;
    }
    Hung {
        wall,
        file,
        emoji: named,
        hash,
        settings: settings
            .as_ref()
            .map(Serializable::to_bytes)
            .unwrap_or_default(),
    }
}

/// Світла й темна тема з налаштувань; `None` — хоч однієї бракує.
fn paints(all: &[enums::ThemeSettings]) -> Option<(Paint, Paint)> {
    let find = |dark: bool| {
        let mut all = all.iter();
        all.find_map(|settings| {
            let enums::ThemeSettings::Settings(s) = settings;
            let is_dark = matches!(
                s.base_theme,
                enums::BaseTheme::Night | enums::BaseTheme::Tinted
            );
            if is_dark != dark {
                return None;
            }
            let colors = s.message_colors.iter().flatten().take(COLORS_MAX);
            let mut wall = s.wallpaper.as_ref().map(wall).unwrap_or_default().wall;
            // Фото в темі не буває, а забирати його однаково нема звідки.
            (wall.photo, wall.tiny) = (false, Vec::new());
            Some(Paint {
                accent: rgb(s.accent_color),
                bubble: colors.copied().map(rgb).collect(),
                wall,
            })
        })
    };
    Some((find(false)?, find(true)?))
}

/// Теми, з яких вибирають: без емодзі чи однієї з половин показати їх нема як.
pub(super) fn themes(all: &[enums::Theme]) -> Vec<ChatTheme> {
    let one = |theme: &enums::Theme| {
        let enums::Theme::Theme(t) = theme;
        let emoji = emoji(t.emoticon.as_deref()?);
        let (light, dark) = paints(t.settings.as_deref()?)?;
        (!emoji.is_empty()).then_some(ChatTheme { emoji, light, dark })
    };
    all.iter().filter_map(one).take(OUTFITS_MAX).collect()
}

/// Шпалери, з яких вибирають: сервер мусить їх упізнати, а людина — побачити.
pub(super) fn walls(all: &[enums::WallPaper]) -> Vec<Hung> {
    let shows = |hung: &Hung| {
        let wall = &hung.wall;
        wall.id != 0 && (wall.photo || !wall.colors.is_empty())
    };
    let all = all.iter().map(wall).filter(shows);
    all.take(OUTFITS_MAX).collect()
}

fn named(name: Option<&str>) -> Worn {
    let name = name.map(emoji).filter(|name| !name.is_empty());
    name.map_or(Worn::None, Worn::Emoji)
}

fn hung(raw: Option<&enums::WallPaper>) -> Option<Box<Hung>> {
    raw.map(|raw| Box::new(wall(raw)))
}

/// Вигляд розмови з людиною.
pub(super) fn personal(full: &grammers_tl_types::types::UserFull) -> Dress {
    let theme = match &full.theme {
        None => Worn::None,
        Some(enums::ChatTheme::Theme(t)) => named(Some(&t.emoticon)),
        Some(enums::ChatTheme::UniqueGift(t)) => {
            paints(&t.theme_settings).map_or(Worn::None, |(light, dark)| {
                Worn::Own(Box::new(ChatTheme {
                    emoji: String::new(),
                    light,
                    dark,
                }))
            })
        }
    };
    Dress {
        theme,
        wall: hung(full.wallpaper.as_ref()),
        theirs: full.wallpaper_overridden,
    }
}

/// Вигляд групи чи каналу.
pub(super) fn common(theme: Option<&str>, wall: Option<&enums::WallPaper>) -> Dress {
    Dress {
        theme: named(theme),
        wall: hung(wall),
        theirs: false,
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod tests {
    use grammers_tl_types::types;

    use super::*;

    fn settings(rotation: i32, intensity: i32) -> types::WallPaperSettings {
        types::WallPaperSettings {
            blur: true,
            motion: false,
            background_color: Some(-1),
            second_background_color: Some(0x11_2233),
            third_background_color: None,
            fourth_background_color: None,
            intensity: Some(intensity),
            rotation: Some(rotation),
            emoticon: None,
        }
    }

    fn document(size: i64, mime: &str) -> enums::Document {
        types::Document {
            id: 5,
            access_hash: 6,
            file_reference: vec![7],
            date: 0,
            mime_type: mime.into(),
            size,
            thumbs: Some(vec![
                types::PhotoStrippedSize {
                    r#type: "i".into(),
                    bytes: vec![1, 2, 3],
                }
                .into(),
                types::PhotoSize {
                    r#type: "m".into(),
                    w: 320,
                    h: 200,
                    size: 9000,
                }
                .into(),
            ]),
            video_thumbs: None,
            dc_id: 2,
            attributes: Vec::new(),
        }
        .into()
    }

    fn paper(pattern: bool, document: enums::Document) -> enums::WallPaper {
        types::WallPaper {
            id: 77,
            creator: false,
            default: false,
            pattern,
            dark: false,
            access_hash: 8,
            slug: String::new(),
            document,
            settings: Some(settings(-46, 500).into()),
        }
        .into()
    }

    #[test]
    fn a_wall_is_made_possible_whatever_the_server_says() {
        let photo = wall(&paper(false, document(5000, "image/jpeg")));
        assert_eq!(photo.wall.colors, [0xff_ffff, 0x11_2233]);
        assert_eq!((photo.wall.turn, photo.wall.depth), (270, 100));
        assert!(photo.wall.photo && photo.wall.blur && !photo.wall.pattern);
        assert_eq!(photo.wall.tiny, [1, 2, 3]);
        assert_eq!(photo.file.unwrap().thumb, "");

        let huge = wall(&paper(false, document(50 << 20, "image/jpeg")));
        assert_eq!(huge.file.unwrap().thumb, "m");
        let odd = wall(&paper(false, document(5000, "image/svg+xml")));
        assert_eq!(odd.file.unwrap().thumb, "m");
    }

    #[test]
    fn a_pattern_is_never_fetched() {
        let pattern = wall(&paper(true, document(5000, "application/x-tgwallpattern")));
        assert!(pattern.wall.pattern && !pattern.wall.photo);
        assert!(pattern.file.is_none() && pattern.wall.tiny.is_empty());
    }

    #[test]
    fn a_theme_needs_both_halves_and_a_name() {
        let half = |base: enums::BaseTheme| {
            enums::ThemeSettings::from(types::ThemeSettings {
                message_colors_animated: false,
                base_theme: base,
                accent_color: -1,
                outbox_accent_color: None,
                message_colors: Some(vec![1, 2, 3, 4, 5]),
                wallpaper: Some(paper(true, document(1, "x"))),
            })
        };
        let theme = |emoji: Option<&str>, halves| {
            enums::Theme::from(types::Theme {
                creator: false,
                default: false,
                for_chat: true,
                id: 1,
                access_hash: 2,
                slug: String::new(),
                title: String::new(),
                document: None,
                settings: Some(halves),
                emoticon: emoji.map(Into::into),
                installs_count: None,
            })
        };
        let both = || {
            vec![
                half(enums::BaseTheme::Classic),
                half(enums::BaseTheme::Night),
            ]
        };
        let found = themes(&[
            theme(Some("🐥"), both()),
            theme(None, both()),
            theme(Some("🎄"), vec![half(enums::BaseTheme::Night)]),
        ]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].emoji, "🐥");
        assert_eq!(found[0].light.accent, 0xff_ffff);
        assert_eq!(found[0].dark.bubble.len(), COLORS_MAX);
        assert!(found[0].dark.wall.pattern);
    }
}
