//! Музика чергою (F389; `ARCHITECTURE.md` §1.19). Звучить вона тим самим місцем, що й голосове
//! ([`Player::voice`]): разом не грає ніщо. Голосове, відео чи запис ставлять її на паузу.
//!
//! Черга — музика того самого чату довкола пісні, яка грає; її щоразу питають у бази
//! ([`Act::Songs`]), тож видалене з неї зникає, а нове з'являється. Далі за чергою пісня починається
//! сама, але з мережі — лише коли це дозволяють правила автозавантаження ([`Need::Seen`]).
//!
//! Автоблокування музика не відкладає ([`Player::plays`]): це новий виняток з інваріанта 4, а такий
//! вирішує власник.

use std::time::Instant;

use kg_ipc::{
    FileTrouble, Music, MusicAsk, MusicStage, Need, PlayTrouble, REPLAY, Song, Speed, StudioNews,
};
use kg_platform_linux::{MediaKey, MediaState};

use super::{Act, Player, Wish};

/// Пісня, яка грає чи чекає, і що довкола неї.
pub(super) struct Concert {
    now: Music,
    songs: Vec<Song>,
    /// Куди перейти, щойно база скаже чергу.
    step: Option<Step>,
}

#[derive(Clone, Copy)]
enum Step {
    /// Пісня дограла сама.
    On,
    Next(Need),
    Previous(Need),
}

impl Concert {
    /// Сусідня пісня.
    fn beside(&self, step: Step) -> Option<i64> {
        // Самої пісні в чаті вже може й не бути, а сусіди лишились.
        let id = self.now.id;
        let mut ids = self.songs.iter().map(|song| song.id);
        match step {
            Step::On | Step::Next(_) => ids.find(|other| *other > id),
            Step::Previous(_) => ids.rfind(|other| *other < id),
        }
    }
}

impl Player {
    /// Чого UI хоче від музики.
    pub(crate) fn music(&mut self, ask: MusicAsk) {
        self.steer(ask, Need::Tapped);
    }

    /// `need` — чи можна заради цього йти в мережу всупереч автозавантаженню.
    fn steer(&mut self, ask: MusicAsk, need: Need) {
        match ask {
            MusicAsk::Play { chat, id, from } => {
                let songs = self.music.take().filter(|music| music.now.chat == chat);
                self.music = Some(Concert {
                    now: Music {
                        chat,
                        id,
                        at: from,
                        stage: MusicStage::Loading,
                        trouble: None,
                    },
                    songs: songs.map(|music| music.songs).unwrap_or_default(),
                    step: None,
                });
                self.todo.push_back(Act::Songs { chat, id });
                self.play_song(need);
            }
            MusicAsk::Pause => self.pause_music(),
            MusicAsk::Resume => {
                if self.is_paused() {
                    self.play_song(need);
                }
            }
            MusicAsk::Next => self.step(Step::Next(need)),
            MusicAsk::Previous => {
                if self.song_at() > REPLAY {
                    self.seek(0, need);
                } else {
                    self.step(Step::Previous(need));
                }
            }
            MusicAsk::Seek(at) => self.seek(at, need),
            MusicAsk::Close => {
                self.hush_song();
                if self.music.take().is_some() {
                    self.tell_music();
                }
            }
        }
    }

    /// Натиснуто медіаклавішу. Натиснути могла й чужа програма, тож тут — лише те, що є на
    /// клавіатурі, а з мережі — лише дозволене автозавантаженням ([`Need::Seen`]).
    pub(crate) fn press(&mut self, key: MediaKey) {
        match key {
            MediaKey::Play => self.steer(MusicAsk::Resume, Need::Seen),
            MediaKey::Pause => self.pause_music(),
            MediaKey::Toggle if self.is_paused() => self.steer(MusicAsk::Resume, Need::Seen),
            MediaKey::Toggle => self.pause_music(),
            MediaKey::Stop => {
                self.pause_music();
                self.seek(0, Need::Seen);
            }
            MediaKey::Next => self.steer(MusicAsk::Next, Need::Seen),
            MediaKey::Previous => self.steer(MusicAsk::Previous, Need::Seen),
        }
    }

    /// Усе, що про музику можна сказати іншим програмам; `None` — нічого.
    pub(crate) fn keys(&self) -> Option<MediaState> {
        self.music.as_ref().map(|music| MediaState {
            playing: music.now.stage != MusicStage::Paused,
            next: music.beside(Step::On).is_some(),
        })
    }

    fn is_paused(&self) -> bool {
        let paused = |music: &Concert| music.now.stage == MusicStage::Paused;
        self.music.as_ref().is_some_and(paused)
    }

    /// На якому місці пісня зараз.
    fn song_at(&self) -> u32 {
        let voice = self.voice.as_ref().filter(|voice| voice.wish.song);
        let kept = self.music.as_ref().map_or(0, |music| music.now.at);
        voice.map_or(kept, super::Voice::at)
    }

    /// Музика довкола `id` чату `chat`, як її знає база.
    pub(crate) fn songs(&mut self, chat: i64, id: i64, songs: Vec<Song>) {
        let ours = |music: &&mut Concert| (music.now.chat, music.now.id) == (chat, id);
        let Some(music) = self.music.as_mut().filter(ours) else {
            return;
        };
        if music.songs != songs {
            music.songs.clone_from(&songs);
            let news = StudioNews::Songs { chat, songs };
            self.todo.push_back(Act::Studio(news));
        }
        let Some(step) = music.step.take() else {
            return;
        };
        if let Some(id) = music.beside(step) {
            (music.now.id, music.now.at) = (id, 0);
            let need = match step {
                Step::On => Need::Seen,
                Step::Next(need) | Step::Previous(need) => need,
            };
            return self.play_song(need);
        }
        match step {
            // Черга скінчилась разом із піснею.
            Step::On => self.song_stopped(0, None),
            Step::Next(_) => {}
            Step::Previous(need) => self.seek(0, need),
        }
    }

    /// Черги не буде: база не встигає. Без відповіді музика «вантажилась» би вічно.
    pub(crate) fn no_songs(&mut self, chat: i64, id: i64) {
        let ours = |music: &&mut Concert| (music.now.chat, music.now.id) == (chat, id);
        let music = self.music.as_mut().filter(ours);
        let step = music.and_then(|music| music.step.take());
        // Доки грає попередня, хай грає.
        if step.is_some() && self.voice.is_none() && self.wish.is_none() {
            let at = self.song_at();
            self.song_stopped(at, Some(PlayTrouble::File(FileTrouble::Busy)));
        }
    }

    /// Звучатиме інше: наступної пісні вже не треба, хай навіть база ще відповість.
    pub(super) fn stay(&mut self) {
        let step = self.music.as_mut().and_then(|music| music.step.take());
        if step.is_some() && !self.is_paused() {
            self.song_stopped(self.song_at(), None);
        }
    }

    fn step(&mut self, step: Step) {
        if let Some(music) = &mut self.music {
            music.step = Some(step);
            let (chat, id) = (music.now.chat, music.now.id);
            self.todo.push_back(Act::Songs { chat, id });
        }
    }

    fn seek(&mut self, at: u32, need: Need) {
        let paused = self.is_paused();
        let Some(music) = &mut self.music else {
            return;
        };
        music.now.at = at;
        if paused {
            self.tell_music();
        } else {
            self.play_song(need);
        }
    }

    /// Спиняє музику на її місці: сама вона далі не піде.
    pub(crate) fn pause_music(&mut self) {
        let at = self.song_at();
        self.hush_song();
        if !self.is_paused() {
            self.song_stopped(at, None);
        }
    }

    /// Грає пісню з її місця. Файл — як завжди: зі сховища чи з мережі.
    fn play_song(&mut self, need: Need) {
        // Того, що грало, UI вже не показує: казати про його паузу — лише збити з пантелику.
        self.hush_song();
        self.stop();
        self.stop_films(|film| film.asked.loud);
        let busy = self.recording.is_some() || !self.pace.allows(Instant::now());
        let Some(music) = &mut self.music else {
            return;
        };
        let Music { chat, id, at, .. } = music.now;
        if busy {
            return self.song_stopped(at, Some(PlayTrouble::File(FileTrouble::Busy)));
        }
        (music.now.stage, music.now.trouble) = (MusicStage::Loading, None);
        self.tell_music();
        self.wish = Some(Wish {
            chat,
            id,
            from: at,
            speed: Speed::Usual,
            song: true,
        });
        self.todo.push_back(Act::Fetch { chat, id, need });
    }

    /// Вбиває звук пісні мовчки й забуває, куди збирались далі.
    fn hush_song(&mut self) {
        if let Some(music) = &mut self.music {
            music.step = None;
        }
        if let Some(wish) = self.wish.take_if(|wish| wish.song) {
            let Wish { chat, id, .. } = wish;
            self.todo.push_back(Act::Leave { chat, id });
        }
        if let Some(voice) = self.voice.take_if(|voice| voice.wish.song) {
            self.kill_voice(voice);
        }
    }

    /// Пісня зазвучала з місця `at`.
    pub(super) fn song_plays(&mut self, at: u32) {
        if let Some(music) = &mut self.music {
            (music.now.stage, music.now.at) = (MusicStage::Playing, at);
            self.tell_music();
        }
    }

    /// Пісня замовкла на місці `at` не за проханням або її не буде.
    pub(super) fn song_stopped(&mut self, at: u32, trouble: Option<PlayTrouble>) {
        if let Some(music) = &mut self.music {
            let Music { chat, id, .. } = music.now;
            music.now = Music {
                chat,
                id,
                at,
                stage: MusicStage::Paused,
                trouble,
            };
            self.tell_music();
        }
    }

    /// Пісня дограла: далі — наступна.
    pub(super) fn song_over(&mut self) {
        if let Some(music) = &mut self.music {
            (music.now.stage, music.now.at) = (MusicStage::Loading, 0);
        }
        self.step(Step::On);
    }

    fn tell_music(&mut self) {
        let now = self.music.as_ref().map(|music| music.now.clone());
        self.todo.push_back(Act::Studio(StudioNews::Music(now)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kg_ipc::PlayAsk;

    use crate::seat::Seats;

    const CHAT: i64 = 5;

    fn queue(ids: &[i64]) -> Vec<Song> {
        let song = |id: &i64| Song {
            id: *id,
            seconds: 60,
            title: format!("song {id}"),
        };
        ids.iter().map(song).collect()
    }

    /// Що сказано про музику востаннє і яку пісню просять принести.
    #[derive(Default)]
    struct Said {
        now: Option<(i64, MusicStage, u32)>,
        fetched: Option<(i64, Need)>,
        asked: Option<i64>,
        songs: usize,
    }

    fn said(player: &mut Player) -> Said {
        let mut said = Said::default();
        while let Some(act) = player.next() {
            match act {
                Act::Studio(StudioNews::Music(now)) => {
                    said.now = now.map(|now| (now.id, now.stage, now.at));
                }
                Act::Studio(StudioNews::Songs { songs, .. }) => said.songs = songs.len(),
                Act::Fetch { id, need, .. } => said.fetched = Some((id, need)),
                Act::Songs { id, .. } => said.asked = Some(id),
                _ => {}
            }
        }
        said
    }

    fn playing(ids: &[i64], id: i64) -> Player {
        let mut player = Player::new();
        let from = 0;
        player.music(MusicAsk::Play {
            chat: CHAT,
            id,
            from,
        });
        let begun = said(&mut player);
        assert_eq!(begun.fetched, Some((id, Need::Tapped)));
        assert_eq!(begun.asked, Some(id));
        player.songs(CHAT, id, queue(ids));
        assert_eq!(said(&mut player).songs, ids.len());
        player.song_plays(0);
        assert_eq!(said(&mut player).now, Some((id, MusicStage::Playing, 0)));
        player
    }

    /// Дограла — наступна йде сама, але з мережі лише за правилами автозавантаження; остання спиняє
    /// музику на своєму початку.
    #[test]
    fn a_queue_goes_by_itself_and_ends() {
        let mut player = playing(&[3, 7, 9], 7);
        player.wish = None;
        player.song_over();
        assert_eq!(said(&mut player).asked, Some(7));
        assert!(player.keys().unwrap().playing);
        // Відповідь про іншу пісню — запізніла.
        player.songs(CHAT, 3, queue(&[3, 7]));
        assert!(said(&mut player).fetched.is_none());
        // Самої пісні тим часом не стало, а за нею — інша.
        player.songs(CHAT, 7, queue(&[3, 11]));
        assert_eq!(said(&mut player).fetched, Some((11, Need::Seen)));
        player.song_plays(0);
        player.wish = None;
        player.song_over();
        said(&mut player);
        player.songs(CHAT, 11, queue(&[3, 11]));
        assert_eq!(said(&mut player).now, Some((11, MusicStage::Paused, 0)));
        assert!(!player.keys().unwrap().playing);
    }

    #[test]
    fn steps_and_keys_stay_in_the_queue() {
        let mut player = playing(&[3, 7, 9], 7);
        assert!(player.keys().unwrap().next);
        player.press(MediaKey::Next);
        player.songs(CHAT, 7, queue(&[3, 7, 9]));
        // Клавішу міг натиснути й не власник: у мережу — лише з дозволу автозавантаження.
        assert_eq!(said(&mut player).fetched, Some((9, Need::Seen)));
        assert!(!player.keys().unwrap().next);
        // Далі нікуди: те, що грає, грає й далі.
        player.press(MediaKey::Next);
        player.songs(CHAT, 9, queue(&[3, 7, 9]));
        let told = said(&mut player);
        assert!(told.fetched.is_none() && told.now.is_none());
        player.press(MediaKey::Toggle);
        assert_eq!(said(&mut player).now, Some((9, MusicStage::Paused, 0)));
        player.music(MusicAsk::Seek(REPLAY + 1));
        let told = said(&mut player);
        assert!(told.fetched.is_none());
        assert_eq!(told.now, Some((9, MusicStage::Paused, REPLAY + 1)));
        // Далеко від початку — та сама спочатку.
        player.press(MediaKey::Previous);
        assert_eq!(said(&mut player).now, Some((9, MusicStage::Paused, 0)));
        player.press(MediaKey::Previous);
        player.songs(CHAT, 9, queue(&[3, 7, 9]));
        assert_eq!(said(&mut player).fetched, Some((7, Need::Seen)));
        player.music(MusicAsk::Next);
        player.songs(CHAT, 7, queue(&[3, 7, 9]));
        assert_eq!(said(&mut player).fetched, Some((9, Need::Tapped)));
        player.music(MusicAsk::Previous);
        player.songs(CHAT, 9, queue(&[3, 7, 9]));
        assert_eq!(said(&mut player).fetched, Some((7, Need::Tapped)));
        player.press(MediaKey::Stop);
        assert_eq!(said(&mut player).now, Some((7, MusicStage::Paused, 0)));
    }

    /// Голосове ставить музику на паузу, а після закриття чи блокування не лишається нічого, про що
    /// казати шині.
    #[test]
    fn something_louder_pauses_it_and_closing_forgets_it() {
        let seat = Seats::default().next();
        let mut player = playing(&[7], 7);
        player.ask(
            seat,
            PlayAsk::Voice {
                chat: CHAT,
                id: 20,
                from: 0,
                speed: Speed::Usual,
            },
            0,
        );
        let told = said(&mut player);
        assert_eq!(told.now, Some((7, MusicStage::Paused, 0)));
        assert_eq!(told.fetched, Some((20, Need::Tapped)));
        player.music(MusicAsk::Close);
        assert!(player.keys().is_none());
        player.songs(CHAT, 7, queue(&[7]));
        assert!(said(&mut player).now.is_none());
        let mut player = playing(&[7], 7);
        player.hush();
        assert!(player.keys().is_none() && player.next().is_none());
    }

    /// Пісня дограла, і поки база каже, що за нею, людина ввімкнула голосове: відповідь запізнилась.
    #[test]
    fn a_late_queue_does_not_silence_a_voice() {
        let seat = Seats::default().next();
        let mut player = playing(&[7, 9], 7);
        (player.wish, player.voice) = (None, None);
        player.song_over();
        let voice = PlayAsk::Voice {
            chat: CHAT,
            id: 20,
            from: 0,
            speed: Speed::Usual,
        };
        player.ask(seat, voice, 0);
        let told = said(&mut player);
        assert_eq!(told.now, Some((7, MusicStage::Paused, 0)));
        assert_eq!(told.fetched, Some((20, Need::Tapped)));
        player.songs(CHAT, 7, queue(&[7, 9]));
        let told = said(&mut player);
        assert!(told.fetched.is_none() && told.now.is_none());
    }

    /// База не взяла прохання про чергу: музика стоїть і каже чому, а не вантажиться без кінця.
    #[test]
    fn a_queue_that_never_comes_stops_the_music() {
        let mut player = playing(&[7, 9], 7);
        player.wish = None;
        player.song_over();
        said(&mut player);
        player.no_songs(CHAT, 3);
        assert!(said(&mut player).now.is_none());
        player.no_songs(CHAT, 7);
        assert_eq!(said(&mut player).now, Some((7, MusicStage::Paused, 0)));
        assert!(!player.keys().unwrap().playing);
    }

    /// Музика грає фоном, і профілю відкритим не тримає.
    #[test]
    fn music_does_not_keep_the_profile_open() {
        assert!(!playing(&[7], 7).plays());
    }
}
