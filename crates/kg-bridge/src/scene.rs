//! Вигляд чату, люди в мережі й рух: з протоколу — в DTO.

use kg_ipc::{ChatTheme, Paint, Presence, SceneNews, Wall, Wearing};

use crate::api::scene as to;
use crate::pictures;

/// `None` — новину забирає потік картинок.
pub(crate) fn info(news: SceneNews) -> Option<to::SceneInfo> {
    let mut info = EMPTY;
    match news {
        SceneNews::Motion(motion) => info.motion_off = Some(motion.off()),
        SceneNews::Calm(calm) => info.calm = Some(calm),
        SceneNews::Presence(all) => {
            info.presence = Some(all.into_iter().map(presence).collect());
        }
        SceneNews::Crowd { chat, online } => info.crowd = Some(to::CrowdInfo { chat, online }),
        SceneNews::Scene { chat, scene } => {
            info.dress = Some(to::DressInfo {
                chat,
                theme: scene.theme.map(theme),
                wall: scene.wall.map(wall),
                theirs: scene.theirs,
            });
        }
        SceneNews::Outfits {
            state,
            themes,
            walls,
        } => {
            info.outfits = Some(to::OutfitsInfo {
                loading: state == Wearing::Loading,
                failed: state == Wearing::Failed,
                themes: themes.into_iter().map(theme).collect(),
                walls: walls.into_iter().map(wall).collect(),
            });
        }
        SceneNews::Me { chat, photo } => info.me = Some(to::MeInfo { chat, photo }),
        SceneNews::Photo { wall, data } => {
            pictures::hear_wall(wall, data);
            return None;
        }
    }
    Some(info)
}

pub(crate) const EMPTY: to::SceneInfo = to::SceneInfo {
    motion_off: None,
    calm: None,
    presence: None,
    crowd: None,
    dress: None,
    outfits: None,
    me: None,
    photo: None,
};

const fn presence((user, presence): (i64, Presence)) -> to::PresenceInfo {
    let (kind, at) = match presence {
        Presence::Unknown => (to::PresenceKind::Unknown, 0),
        Presence::Online(until) => (to::PresenceKind::Online, until),
        Presence::Offline(at) => (to::PresenceKind::Offline, at),
        Presence::Recently => (to::PresenceKind::Recently, 0),
        Presence::Week => (to::PresenceKind::Week, 0),
        Presence::Month => (to::PresenceKind::Month, 0),
    };
    to::PresenceInfo { user, kind, at }
}

fn theme(theme: ChatTheme) -> to::ChatThemeInfo {
    to::ChatThemeInfo {
        emoji: theme.emoji,
        light: paint(theme.light),
        dark: paint(theme.dark),
    }
}

fn paint(paint: Paint) -> to::PaintInfo {
    to::PaintInfo {
        accent: paint.accent,
        bubble: paint.bubble,
        wall: wall(paint.wall),
    }
}

fn wall(wall: Wall) -> to::WallInfo {
    let (tiny_width, tiny_height, tiny) = if wall.tiny.is_empty() {
        (0, 0, Vec::new())
    } else {
        pictures::tiny(&wall.tiny)
    };
    to::WallInfo {
        id: wall.id,
        colors: wall.colors,
        turn: wall.turn,
        depth: wall.depth.into(),
        pattern: wall.pattern,
        photo: wall.photo,
        dark: wall.dark,
        blur: wall.blur,
        tiny_width,
        tiny_height,
        tiny,
    }
}
