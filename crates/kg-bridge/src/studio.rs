//! Автозавантаження, обрізання, кружечок і музика: з протоколу — в DTO.

use kg_ipc::{LoadLimit, StudioNews};

use crate::api::studio::{LoadsInfo, LoadsUpTo, PartInfo, StudioInfo, TrimmedInfo};

const EMPTY: StudioInfo = StudioInfo {
    loads: None,
    trimmed: None,
};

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
