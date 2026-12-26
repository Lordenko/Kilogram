//! Правила автозавантаження, обрізання, кружечок і музика: команди й новини.

use kg_ipc::{LoadLimit, LoadRules, MusicAsk, StudioAsk, StudioNews};

pub(super) fn command(command: &str, rest: &str) -> StudioAsk {
    let mut words = rest.split(' ');
    if command == "round" {
        return StudioAsk::Round;
    }
    if command == "music" {
        let what = words.next().unwrap_or_default();
        let mut number = || words.next().and_then(|word| word.parse::<i64>().ok());
        let mut number = || number().unwrap_or(0);
        return StudioAsk::Music(match what {
            "play" => MusicAsk::Play {
                chat: number(),
                id: number(),
                from: u32::try_from(number()).unwrap_or(0),
            },
            "pause" => MusicAsk::Pause,
            "resume" => MusicAsk::Resume,
            "next" => MusicAsk::Next,
            "previous" => MusicAsk::Previous,
            "seek" => MusicAsk::Seek(u32::try_from(number()).unwrap_or(0)),
            _ => MusicAsk::Close,
        });
    }
    if command == "loads" {
        // Люди, групи, канали: «nothing», «1», «any».
        let mut limits = words.map(|word| match word {
            "nothing" => LoadLimit::Nothing,
            "1" => LoadLimit::Mib1,
            _ => LoadLimit::Any,
        });
        let mut limit = || limits.next().unwrap_or_default();
        return StudioAsk::Loads(LoadRules {
            people: limit(),
            groups: limit(),
            channels: limit(),
        });
    }
    let mut number = || words.next().and_then(|word| word.parse::<u32>().ok());
    let mut number = || number().unwrap_or(0);
    // Котрий із вибраних, від і до, мілісекунд.
    StudioAsk::Trim {
        place: u8::try_from(number()).unwrap_or(u8::MAX),
        from: number(),
        to: number(),
    }
}

pub(super) fn said(news: &StudioNews) -> String {
    match news {
        StudioNews::Loads(rules) => {
            let (people, groups, channels) = (rules.people, rules.groups, rules.channels);
            format!("loads {people:?} {groups:?} {channels:?}")
        }
        StudioNews::Music(None) => "music none".into(),
        StudioNews::Music(Some(now)) => {
            let (id, stage, at, why) = (now.id, now.stage, now.at, now.trouble);
            format!("music {id} {stage:?} {at} {why:?}")
        }
        StudioNews::Songs { chat, songs } => {
            let songs = songs.iter().map(|song| {
                let (id, seconds, title) = (song.id, song.seconds, &song.title);
                format!("{id}:{seconds}:{title}")
            });
            let songs: Vec<_> = songs.collect();
            format!("songs {chat} {}", songs.join("|"))
        }
        // Її забирає `watch`.
        StudioNews::Lens => "lens".into(),
        StudioNews::Trimmed { place, part } => match part {
            Some(part) => {
                let what = if part.whole { "whole" } else { "part" };
                let (from, to, size) = (part.from, part.to, part.size);
                format!("trimmed {place} {what} {from} {to} {size}")
            }
            None => format!("not-trimmed {place}"),
        },
    }
}
