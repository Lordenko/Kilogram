//! Хто в мережі, вигляд чату, згадки й рух — рядками.

use std::io::{self, Write};

use kg_ipc::{Motion, SceneAsk, SceneNews, ToCore, Wall};

use super::talk::Words;

/// Кадр команди; `None` — вона не звідси.
pub fn command(command: &str, rest: &str) -> io::Result<Option<Vec<u8>>> {
    let mut w = Words(rest);
    let ask = match command {
        "motion" => {
            let motion = Motion::new(w.number()).ok_or(io::ErrorKind::InvalidInput)?;
            SceneAsk::Motion(motion)
        }
        "saw" => SceneAsk::Seen {
            chat: w.number(),
            id: w.number(),
        },
        "outfits" => SceneAsk::Outfits,
        "wear" => SceneAsk::Wear {
            chat: w.number(),
            emoji: w.0,
        },
        // Останнє число — чи й співрозмовнику.
        "hang" => SceneAsk::Hang {
            chat: w.number(),
            wall: w.number(),
            both: w.number::<u8>() == 1,
        },
        "wall-photo" => SceneAsk::Photo { wall: w.number() },
        _ => return Ok(None),
    };
    let frame = ToCore::Scene(ask).frame().map_err(io::Error::other)?;
    Ok(Some(frame))
}

fn about(wall: &Wall) -> String {
    let (id, colors) = (wall.id, wall.colors.len());
    let marks = [(wall.photo, "photo"), (wall.pattern, "pattern")];
    let marks: String = marks
        .into_iter()
        .filter(|(is, _)| *is)
        .map(|(_, name)| format!("+{name}"))
        .collect();
    format!("{id}:{colors}{marks}")
}

pub fn tell(told: &mut impl Write, news: SceneNews) -> io::Result<()> {
    match news {
        SceneNews::Motion(motion) => writeln!(told, "motion {}", motion.off())?,
        // Залежить від комп'ютера, на якому йде перевірка.
        SceneNews::Calm(_) => {}
        SceneNews::Presence(all) => {
            for (user, presence) in all {
                writeln!(told, "presence {user} {presence:?}")?;
            }
        }
        SceneNews::Crowd { chat, online } => writeln!(told, "crowd {chat} {online}")?,
        SceneNews::Scene { chat, scene } => {
            let theme = scene.theme.map_or_else(|| "-".to_owned(), |t| t.emoji);
            let wall = scene.wall.as_ref().map_or_else(|| "-".to_owned(), about);
            let theirs = scene.theirs;
            writeln!(told, "scene {chat} {theme} {wall} {theirs}")?;
        }
        SceneNews::Outfits {
            state,
            themes,
            walls,
        } => {
            let themes: Vec<_> = themes.into_iter().map(|theme| theme.emoji).collect();
            let walls: Vec<_> = walls.iter().map(about).collect();
            let (themes, walls) = (themes.join(","), walls.join(","));
            writeln!(told, "outfits {state:?} {themes} {walls}")?;
        }
        SceneNews::Me { chat, photo } => writeln!(told, "me {chat} {photo}")?,
        SceneNews::Photo { wall, data } => {
            writeln!(told, "wall-photo {wall} {}", data.len())?;
        }
    }
    told.flush()
}
