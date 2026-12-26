//! Голосові, відео й запис: з типів `kg_ipc` у типи Dart. Самого звуку UI не бачить.

use kg_ipc::{FileTrouble, PlayNews, PlayTrouble, Speed, WAVE_MAX, unpack_wave};

use crate::api::{
    FilmInfo, FilmStage, FromCore, MediaKind, PlayTroubleWhy, RecordInfo, StickerInfo, VoiceInfo,
    VoicePlay, VoiceSpeed,
};
use crate::films::{self, Side, Word};
use crate::moving::{News, leave};

pub(crate) const fn kind(from: kg_ipc::MediaKind) -> MediaKind {
    match from {
        kg_ipc::MediaKind::File => MediaKind::File,
        kg_ipc::MediaKind::Picture => MediaKind::Picture,
        kg_ipc::MediaKind::Sticker => MediaKind::Sticker,
        kg_ipc::MediaKind::Vector => MediaKind::Vector,
        kg_ipc::MediaKind::Clip => MediaKind::Clip,
        kg_ipc::MediaKind::Voice => MediaKind::Voice,
        kg_ipc::MediaKind::Video => MediaKind::Video,
        kg_ipc::MediaKind::Round => MediaKind::Round,
        kg_ipc::MediaKind::Gif => MediaKind::Gif,
        kg_ipc::MediaKind::Music => MediaKind::Music,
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

pub(crate) const fn trouble(from: PlayTrouble) -> PlayTroubleWhy {
    match from {
        PlayTrouble::NoDecoder => PlayTroubleWhy::NoDecoder,
        PlayTrouble::NoDevice => PlayTroubleWhy::NoDevice,
        PlayTrouble::NoCamera => PlayTroubleWhy::NoCamera,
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
            FileTrouble::Off => PlayTroubleWhy::Off,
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

const fn film(take: u32, stage: FilmStage) -> FilmInfo {
    FilmInfo {
        take,
        stage,
        width: 0,
        height: 0,
        length: 0,
        at: 0,
        loud: false,
        trouble: None,
    }
}

/// Те, що каже сам показ, а не ядро.
pub(crate) const fn said(take: u32, word: Word, event: &mut FromCore) {
    event.film = Some(match word {
        // Починати треба з цього місця.
        Word::Stalled(at) => FilmInfo {
            at,
            ..film(take, FilmStage::Stalled)
        },
        Word::Over => film(take, FilmStage::Over),
    });
}

pub(crate) fn show(news: PlayNews, event: &mut FromCore) {
    match news {
        PlayNews::Film {
            take,
            width,
            height,
            length,
            loud,
            again: _,
        } => {
            event.film = Some(FilmInfo {
                width: width.into(),
                height: height.into(),
                length,
                loud,
                ..film(take, FilmStage::Shown)
            });
        }
        PlayNews::FilmMute { take } => event.film = Some(film(take, FilmStage::Muted)),
        // Спинене тут — не новина: про це вже знають.
        PlayNews::FilmOver {
            take,
            trouble: Some(why),
        } if films::ended(take) => {
            event.film = Some(match why {
                PlayTrouble::File(FileTrouble::Cancelled) => film(take, FilmStage::Stopped),
                why => FilmInfo {
                    trouble: Some(trouble(why)),
                    ..film(take, FilmStage::Over)
                },
            });
        }
        // Дограло: на екрані ще кілька кадрів, і тоді про це скаже сам показ.
        PlayNews::FilmOver {
            take,
            trouble: None,
        } if films::finished(take, Side::Core) => {
            event.film = Some(film(take, FilmStage::Over));
        }
        PlayNews::FilmOver { .. } => {}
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
