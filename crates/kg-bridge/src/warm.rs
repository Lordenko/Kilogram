//! Повернення в чат: з протоколу — в DTO.

use kg_ipc::WarmNews;

use crate::api::warm::{RoomInfo, SpotInfo, WarmInfo};

pub(crate) fn info(news: WarmNews) -> WarmInfo {
    let mut info = WarmInfo {
        resume: None,
        stood: None,
        forget: None,
    };
    match news {
        WarmNews::Resume { chat, topic } => info.resume = Some(RoomInfo { chat, topic }),
        WarmNews::Forget { chat, topic } => info.forget = Some(RoomInfo { chat, topic }),
        WarmNews::Stood(at) => {
            info.stood = Some(SpotInfo {
                chat: at.chat,
                topic: at.topic,
                id: at.id,
                shift: at.shift,
            });
        }
    }
    info
}
