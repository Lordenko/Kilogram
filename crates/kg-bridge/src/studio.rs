//! Автозавантаження, обрізання, кружечок і музика: з протоколу — в DTO.

use kg_ipc::{LoadLimit, MusicStage, StudioNews};

use crate::api::studio::{
    LensInfo, LoadsInfo, LoadsUpTo, MusicInfo, PartInfo, SongInfo, SongNow, SongStage, SongsInfo,
    StudioInfo, TrimmedInfo,
};
use crate::play;

const EMPTY: StudioInfo = StudioInfo {
    loads: None,
    trimmed: None,
    lens: None,
    music: None,
    songs: None,
};

/// Камера кружечка дає кадри такого розміру.
pub(crate) const fn lens(width: u32, height: u32) -> StudioInfo {
    StudioInfo {
        lens: Some(LensInfo { width, height }),
        ..EMPTY
    }
}

pub(crate) fn info(news: StudioNews) -> StudioInfo {
    match news {
        StudioNews::Loads(rules) => StudioInfo {
            loads: Some(LoadsInfo {
                people: up_to(rules.people),
                groups: up_to(rules.groups),
                channels: up_to(rules.channels),
            }),
            ..EMPTY
        },
        StudioNews::Trimmed { place, part } => StudioInfo {
            trimmed: Some(TrimmedInfo {
                place,
                kept: part.map(|part| PartInfo {
                    from: part.from,
                    to: part.to,
                    size: i64::try_from(part.size).unwrap_or(i64::MAX),
                    whole: part.whole,
                }),
            }),
            ..EMPTY
        },
        StudioNews::Music(now) => StudioInfo {
            music: Some(MusicInfo {
                now: now.map(|now| SongNow {
                    chat: now.chat,
                    id: now.id,
                    at: now.at,
                    stage: match now.stage {
                        MusicStage::Loading => SongStage::Loading,
                        MusicStage::Playing => SongStage::Playing,
                        MusicStage::Paused => SongStage::Paused,
                    },
                    trouble: now.trouble.map(play::trouble),
                }),
            }),
            ..EMPTY
        },
        StudioNews::Songs { chat, songs } => StudioInfo {
            songs: Some(SongsInfo {
                chat,
                songs: songs
                    .into_iter()
                    .map(|song| SongInfo {
                        id: song.id,
                        seconds: song.seconds,
                        title: song.title,
                    })
                    .collect(),
            }),
            ..EMPTY
        },
        // Її забирає `screens`.
        StudioNews::Lens => EMPTY,
    }
}

const fn up_to(limit: LoadLimit) -> LoadsUpTo {
    match limit {
        LoadLimit::Nothing => LoadsUpTo::Nothing,
        LoadLimit::Mib1 => LoadsUpTo::Mib1,
        LoadLimit::Mib5 => LoadsUpTo::Mib5,
        LoadLimit::Mib20 => LoadsUpTo::Mib20,
        LoadLimit::Any => LoadsUpTo::Any,
    }
}
