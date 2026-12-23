//! Голосові й запис: з типів `kg_ipc` у типи Dart. Самого звуку UI не бачить.

use kg_ipc::{FileTrouble, PlayNews, PlayTrouble, Speed, WAVE_MAX, unpack_wave};

use crate::api::{
    FromCore, MediaKind, PlayTroubleWhy, RecordInfo, StickerInfo, VoiceInfo, VoicePlay, VoiceSpeed,
};
use crate::moving::{News, leave};

pub(crate) const fn kind(from: kg_ipc::MediaKind) -> MediaKind {
    match from {
        kg_ipc::MediaKind::File => MediaKind::File,
        kg_ipc::MediaKind::Picture => MediaKind::Picture,
        kg_ipc::MediaKind::Sticker => MediaKind::Sticker,
        kg_ipc::MediaKind::Vector => MediaKind::Vector,
        kg_ipc::MediaKind::Clip => MediaKind::Clip,
        kg_ipc::MediaKind::Voice => MediaKind::Voice,
    }
}

/// Подробиці голосового; `None` — це не воно.
pub(crate) fn voice(media: &kg_ipc::Media) -> Option<VoiceInfo> {
    (media.kind == kg_ipc::MediaKind::Voice).then(|| VoiceInfo {
        seconds: media.seconds,
        wave: if media.wave.is_empty() || media.wave.len() > WAVE_MAX {
            Vec::new()
        } else {
            unpack_wave(&media.wave)
        },
        unheard: media.unheard,
    })
}

const fn speed(from: Speed) -> VoiceSpeed {
    match from {
        Speed::Usual => VoiceSpeed::Usual,
        Speed::Fast => VoiceSpeed::Fast,
        Speed::Double => VoiceSpeed::Double,
    }
}

const fn trouble(from: PlayTrouble) -> PlayTroubleWhy {
    match from {
        PlayTrouble::NoDecoder => PlayTroubleWhy::NoDecoder,
        PlayTrouble::NoDevice => PlayTroubleWhy::NoDevice,
        PlayTrouble::TooShort => PlayTroubleWhy::TooShort,
        PlayTrouble::File(why) => match why {
            FileTrouble::Gone => PlayTroubleWhy::Gone,
            FileTrouble::Unreadable | FileTrouble::Empty => PlayTroubleWhy::Unreadable,
            FileTrouble::NoSpace => PlayTroubleWhy::NoSpace,
            FileTrouble::TooLarge => PlayTroubleWhy::TooLarge,
            FileTrouble::Cancelled
            | FileTrouble::Forbidden
            | FileTrouble::Changed
            | FileTrouble::Busy
            | FileTrouble::TooMany
            | FileTrouble::NoDialog
            | FileTrouble::Failed => PlayTroubleWhy::Failed,
        },
    }
}

pub(crate) fn sticker(((chat, id), news): News, event: &mut FromCore) {
    let ((width, height), trouble) = match news {
        Ok(size) => (size, None),
        Err(why) => ((0, 0), Some(self::trouble(why))),
    };
    event.sticker = Some(StickerInfo {
        chat,
        id,
        width,
        height,
        trouble,
    });
}

pub(crate) fn show(news: PlayNews, event: &mut FromCore) {
    match news {
        // Канал із кадрами забирає `client`.
        PlayNews::Clip { .. } => {}
        PlayNews::NoClip { chat, id, why } => {
            // Передумали раніше — вже не новина.
            if leave((chat, id)).is_some() {
                sticker(((chat, id), Err(why)), event);
            }
        }
        PlayNews::Playing {
            chat,
            id,
            at,
            speed,
        } => {
            event.voice = Some(VoicePlay {
                chat,
                id,
                at,
                speed: Some(self::speed(speed)),
                trouble: None,
            });
        }
        PlayNews::Silent {
            chat,
            id,
            at,
            trouble,
        } => {
            event.voice = Some(VoicePlay {
                chat,
                id,
                at,
                speed: None,
                trouble: trouble.map(self::trouble),
            });
        }
        PlayNews::Recording { at, level } => {
            event.record = Some(RecordInfo {
                on: true,
                listening: true,
                at,
                level,
                trouble: None,
            });
        }
        PlayNews::Recorded { at } => {
            event.record = Some(RecordInfo {
                on: true,
                listening: false,
                at,
                level: 0,
                trouble: None,
            });
        }
        PlayNews::NotRecording(why) => {
            event.record = Some(RecordInfo {
                on: false,
                listening: false,
                at: 0,
                level: 0,
                trouble: why.map(trouble),
            });
        }
    }
}
