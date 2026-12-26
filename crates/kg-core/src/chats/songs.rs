//! Черга програвача: музика чату довкола повідомлення.

use kg_ipc::{MediaKind, SONG_TITLE_MAX, SONGS_EACH, Song};
use kg_store::StoreError;
use kg_store::chats::{Attached, Chats, File};

use super::Answer;
use crate::net::{Remote, one_line};
use crate::secret::is_secret;

/// Музика довкола повідомлення `id` чату `chat`, від давнішої.
pub(crate) struct Songs {
    pub(crate) chat: i64,
    pub(crate) id: i64,
    pub(crate) list: Vec<Song>,
}

pub(super) fn songs(db: &Chats<'_>, chat: i64, id: i64) -> Result<Answer, StoreError> {
    let song = |id: i32, title: &str, file: &File| {
        let remote = Remote::decode(file.id, &file.place)?;
        (remote.kind == MediaKind::Music).then(|| Song {
            id: id.into(),
            seconds: remote.seconds,
            title: one_line(title, SONG_TITLE_MAX),
        })
    };
    let list = match i32::try_from(id) {
        // Своє, ще не надіслане: музикою воно стане, щойно сервер його візьме.
        Err(_) => Vec::new(),
        // Що саме в секретному повідомленні, відкрита колонка не каже (`AUDIT.md` S145), тож черги
        // тут немає: лише сама пісня.
        Ok(id) if is_secret(chat) => {
            let shown = db.message(chat, id.into())?;
            let song = shown.and_then(|shown| match &shown.file {
                Some(Attached::There { file, .. }) => song(id, &shown.detail, file),
                _ => None,
            });
            song.into_iter().collect()
        }
        Ok(id) => {
            let songs = db.songs(chat, id, SONGS_EACH)?;
            let songs = songs.iter();
            songs
                .filter_map(|found| song(found.id, &found.title, &found.file))
                .collect()
        }
    };
    Ok(Answer {
        songs: Some(Songs { chat, id, list }),
        ..Answer::default()
    })
}
