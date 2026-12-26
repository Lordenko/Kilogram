//! Автозавантаження, обрізання, кружечок і музика: з протоколу — в DTO.

use kg_ipc::{LoadLimit, StudioNews};

use crate::api::studio::{LoadsInfo, LoadsUpTo, StudioInfo};

pub(crate) fn info(news: StudioNews) -> StudioInfo {
    match news {
        StudioNews::Loads(rules) => StudioInfo {
            loads: Some(LoadsInfo {
                people: up_to(rules.people),
                groups: up_to(rules.groups),
                channels: up_to(rules.channels),
            }),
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
