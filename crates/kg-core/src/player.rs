//! Те, що триває: голосові, запис із мікрофона й відеостікери (`ARCHITECTURE.md` §1.13; інваріанти 1,
//! 10 і 17).
//!
//! Чужі байти розбирає лише окремий процес у пісочниці ([`kg_platform_linux::decode`]), з PipeWire
//! говорить теж окремий, а ядро тільки з'єднує їх каналами: звуку голосового воно не бачить зовсім, а
//! записане з мікрофона йде через потік [`record`] — він рахує хвилю.
//!
//! Файл сюди приносить [`Files`](crate::files::Files), дії виконує головний потік: що робити, каже
//! [`Player::next`]. Усе, що звучить чи пишеться, живе не довше за відкритий профіль: блокування
//! вбиває процеси й забуває записане ([`Player::hush`]).

mod record;

use std::collections::VecDeque;
use std::os::fd::{BorrowedFd, OwnedFd};
use std::time::{Duration, Instant};

use kg_ipc::{
    CLIP_FRAMES_MAX, CLIP_RATE, CLIP_SIDE_MAX, FileTrouble, MediaKind, PlayAsk, PlayNews,
    PlayTrouble, Speed,
};
use kg_platform_linux::{Child, Decode, SpawnError, decode, memory_file, speaker};
use rustix::pipe::{PipeFlags, pipe_with};

use crate::files::{Envelope, Reel};
use crate::pace::Pace;
use record::Recording;

pub(crate) use record::Recorded;

/// Відеостікерів, які декодуються водночас: кожен — процес із сотнями мегабайтів адрес.
const CLIPS: usize = 2;
/// І тих, що чекають: більше на екрані не буває.
const CLIPS_WAIT: usize = 24;
/// Скільки декодер відеостікера може жити: UI, що не читає кадрів, тримав би його вічно.
const CLIP_LIFE: Duration = Duration::from_secs(10);
/// Стільки голосове мусить прозвучати, щоб відправник побачив «прослухано»: пристрою звуку може й не
/// бути.
const HEARD: Duration = Duration::from_millis(700);
/// Нових процесів звуку на секунду. Людина стільки не натисне (`AUDIT.md` S91).
const STARTS: u32 = 8;

/// Що зробити головному потоку.
pub(crate) enum Act {
    /// Принести файл повідомлення: [`Player::take`] чи [`Player::no_file`].
    Fetch {
        chat: i64,
        id: i64,
    },
    /// Уже не треба.
    Leave {
        chat: i64,
        id: i64,
    },
    Tell(PlayNews),
    /// Разом із дескриптором каналу кадрів.
    Show(PlayNews, OwnedFd),
    /// Голосове справді звучить.
    Heard {
        chat: i64,
        id: i64,
    },
}

/// Голосове, яке замовили.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Wish {
    chat: i64,
    id: i64,
    from: u32,
    speed: Speed,
}

/// Голосове, яке звучить.
struct Voice {
    wish: Wish,
    decoder: Child,
    speaker: Child,
    since: Instant,
    heard: bool,
}

struct Clip {
    decoder: Child,
    until: Option<Instant>,
}

pub(crate) struct Player {
    /// Чекає на файл.
    wish: Option<Wish>,
    voice: Option<Voice>,
    clips: Vec<Clip>,
    waiting: VecDeque<Reel>,
    recording: Option<Recording>,
    /// Записане, яке чекає, доки звільниться дорога в чергу.
    ready: Option<(Envelope, Recorded)>,
    /// Записане вже дорогою в чергу.
    posting: bool,
    pace: Pace,
    /// Убиті, але ще не зібрані: їх забирає викликач.
    killed: Vec<Child>,
    todo: VecDeque<Act>,
}

/// Канал, якого не успадкує жоден чужий процес.
fn channel() -> Result<(OwnedFd, OwnedFd), SpawnError> {
    Ok(pipe_with(PipeFlags::CLOEXEC)?)
}

/// Чому не запустився декодер.
fn no_decoder(error: SpawnError) -> PlayTrouble {
    if error == SpawnError::Os(rustix::io::Errno::NOENT.raw_os_error()) {
        PlayTrouble::NoDecoder
    } else {
        PlayTrouble::File(FileTrouble::Failed)
    }
}

const fn tempo(speed: Speed) -> u16 {
    match speed {
        Speed::Usual => 100,
        Speed::Fast => 150,
        Speed::Double => 200,
    }
}

impl Voice {
    fn start(wish: Wish, bytes: &[u8]) -> Result<Self, PlayTrouble> {
        let failed = PlayTrouble::File(FileTrouble::Failed);
        let input = memory_file(bytes).map_err(|_| failed)?;
        let (sound, to) = channel().map_err(|_| failed)?;
        let what = Decode::Voice {
            from: Duration::from_millis(wish.from.into()),
            tempo: tempo(wish.speed),
        };
        let decoder = decode(what, input, to).map_err(no_decoder)?;
        // Не вийшло — декодер добиває `Drop`: він щойно запущений, і чекати нема на що.
        let speaker = speaker(sound).map_err(|_| PlayTrouble::NoDevice)?;
        Ok(Self {
            wish,
            decoder,
            speaker,
            since: Instant::now(),
            heard: false,
        })
    }

    /// На якому ми місці: декодер прискорює звук сам, тож рахуємо за годинником.
    fn at(&self) -> u32 {
        let passed = self.since.elapsed().as_millis();
        let passed = passed.saturating_mul(tempo(self.wish.speed).into()) / 100;
        let passed = u32::try_from(passed).unwrap_or(u32::MAX);
        self.wish.from.saturating_add(passed)
    }
}

impl Player {
    pub(crate) const fn new() -> Self {
        Self {
            wish: None,
            voice: None,
            clips: Vec::new(),
            waiting: VecDeque::new(),
            recording: None,
            ready: None,
            posting: false,
            pace: Pace::new(STARTS, Duration::from_secs(1)),
            killed: Vec::new(),
            todo: VecDeque::new(),
        }
    }

    /// Профіль закривають чи міняють: тиша, а записане забуто. На смерть процесів не чекає.
    pub(crate) fn hush(&mut self) {
        self.wish = None;
        if let Some(voice) = self.voice.take() {
            self.kill(voice.decoder);
            self.kill(voice.speaker);
        }
        for clip in std::mem::take(&mut self.clips) {
            self.kill(clip.decoder);
        }
        self.waiting.clear();
        self.drop_recording();
        (self.ready, self.posting) = (None, false);
        self.todo.clear();
    }

    pub(crate) fn take_killed(&mut self) -> Vec<Child> {
        std::mem::take(&mut self.killed)
    }

    fn kill(&mut self, child: Child) {
        // Помилка тут — лише «такого pidfd немає», а він наш; `Drop` для `Child` спробує ще раз.
        let _ = child.signal_kill();
        self.killed.push(child);
    }

    pub(crate) fn next(&mut self) -> Option<Act> {
        self.todo.pop_front()
    }

    /// На що чекати.
    pub(crate) fn fds(&self) -> impl Iterator<Item = BorrowedFd<'_>> {
        // Декодера голосового тут немає: він завершується раніше за звук, і цикл крутився б.
        let voice = self.voice.iter().map(|voice| voice.speaker.pidfd());
        let clips = self.clips.iter().map(|clip| clip.decoder.pidfd());
        let recording = self.recording.iter().map(Recording::ready);
        voice.chain(clips).chain(recording)
    }

    /// Коли прокинутись, навіть якщо ніщо не станеться.
    pub(crate) fn deadline(&self) -> Option<Instant> {
        let heard = self.voice.as_ref().filter(|voice| !voice.heard);
        let heard = heard.and_then(|voice| voice.since.checked_add(HEARD));
        let clips = self.clips.iter().filter_map(|clip| clip.until);
        clips.chain(heard).min()
    }

    pub(crate) fn ask(&mut self, ask: PlayAsk) {
        match ask {
            PlayAsk::ShowClip { chat, id } => self.todo.push_back(Act::Fetch { chat, id }),
            PlayAsk::Voice {
                chat,
                id,
                from,
                speed,
            } => {
                let wish = Wish {
                    chat,
                    id,
                    from,
                    speed,
                };
                self.stop();
                if self.recording.is_some() || !self.pace.allows(Instant::now()) {
                    let busy = PlayTrouble::File(FileTrouble::Busy);
                    return self.silent(wish, from, Some(busy));
                }
                self.wish = Some(wish);
                self.todo.push_back(Act::Fetch { chat, id });
            }
            PlayAsk::Stop => self.stop(),
            PlayAsk::Record => self.record(),
            PlayAsk::SendRecord { chat, reply } => {
                let envelope = Envelope {
                    chat,
                    reply,
                    text: String::new(),
                };
                // Немає — мікрофон зник раніше, ніж людина натиснула: про це вже сказано.
                if let Some(recording) = &mut self.recording {
                    recording.send(envelope);
                }
            }
            PlayAsk::DropRecord => {
                if self.drop_recording() {
                    self.not_recording(None);
                }
            }
        }
    }

    fn silent(&mut self, wish: Wish, at: u32, trouble: Option<PlayTrouble>) {
        let Wish { chat, id, .. } = wish;
        self.todo.push_back(Act::Tell(PlayNews::Silent {
            chat,
            id,
            at,
            trouble,
        }));
    }

    fn stop(&mut self) {
        if let Some(wish) = self.wish.take() {
            let Wish { chat, id, from, .. } = wish;
            self.todo.push_back(Act::Leave { chat, id });
            self.silent(wish, from, None);
        }
        if let Some(voice) = self.voice.take() {
            let at = voice.at();
            self.kill(voice.decoder);
            self.kill(voice.speaker);
            self.silent(voice.wish, at, None);
        }
    }

    /// Файл тут.
    pub(crate) fn take(&mut self, reel: Reel) {
        if reel.kind == MediaKind::Clip {
            if self.waiting.len() < CLIPS_WAIT {
                self.waiting.push_back(reel);
                self.start_clips();
            } else {
                self.no_clip(reel.chat, reel.id, PlayTrouble::File(FileTrouble::Busy));
            }
            return;
        }
        let mine = |wish: &mut Wish| (wish.chat, wish.id) == (reel.chat, reel.id);
        let Some(wish) = self.wish.take_if(mine) else {
            return;
        };
        match Voice::start(wish, &reel.bytes) {
            Ok(voice) => {
                self.voice = Some(voice);
                self.todo.push_back(Act::Tell(PlayNews::Playing {
                    chat: wish.chat,
                    id: wish.id,
                    at: wish.from,
                    speed: wish.speed,
                }));
            }
            Err(why) => self.silent(wish, wish.from, Some(why)),
        }
    }

    /// Файла не буде.
    pub(crate) fn no_file(&mut self, chat: i64, id: i64, why: FileTrouble) {
        let why = PlayTrouble::File(why);
        let mine = |wish: &mut Wish| (wish.chat, wish.id) == (chat, id);
        match self.wish.take_if(mine) {
            Some(wish) => self.silent(wish, wish.from, Some(why)),
            None => self.no_clip(chat, id, why),
        }
    }

    fn no_clip(&mut self, chat: i64, id: i64, why: PlayTrouble) {
        let news = PlayNews::NoClip { chat, id, why };
        self.todo.push_back(Act::Tell(news));
    }

    fn start_clips(&mut self) {
        while self.clips.len() < CLIPS
            && let Some(reel) = self.waiting.pop_front()
        {
            let (chat, id) = (reel.chat, reel.id);
            match clip(&reel) {
                Ok((decoder, frames, (width, height))) => {
                    self.clips.push(Clip {
                        decoder,
                        until: Instant::now().checked_add(CLIP_LIFE),
                    });
                    let news = PlayNews::Clip {
                        chat,
                        id,
                        width,
                        height,
                    };
                    self.todo.push_back(Act::Show(news, frames));
                }
                Err(why) => self.no_clip(chat, id, why),
            }
        }
    }

    /// Дивиться, що сталося з процесами.
    pub(crate) fn turn(&mut self) {
        self.turn_voice();
        let now = Instant::now();
        for mut clip in std::mem::take(&mut self.clips) {
            // Чим скінчилось, видно й UI: кадрів у каналі не стільки, скільки мало б бути.
            if !matches!(clip.decoder.try_wait(), Ok(None)) {
                continue;
            }
            if clip.until.is_some_and(|until| until <= now) {
                self.kill(clip.decoder);
            } else {
                self.clips.push(clip);
            }
        }
        self.start_clips();
        self.turn_recording();
    }

    fn turn_voice(&mut self) {
        let Some(voice) = &mut self.voice else {
            return;
        };
        let (chat, id) = (voice.wish.chat, voice.wish.id);
        let ended = match voice.speaker.try_wait() {
            Ok(None) => None,
            Ok(Some(status)) => Some(status.success()),
            Err(_) => Some(false),
        };
        let played = ended.unwrap_or_else(|| voice.since.elapsed() >= HEARD);
        // Звук відіграв порожній файл — це ще не «прослухано».
        let broken = |decoder: &mut Child| match decoder.try_wait() {
            Ok(None) => false,
            Ok(Some(status)) => !status.success(),
            Err(_) => true,
        };
        let spoiled = ended == Some(true) && broken(&mut voice.decoder);
        if played && !spoiled && !voice.heard {
            voice.heard = true;
            self.todo.push_back(Act::Heard { chat, id });
        }
        let (Some(fine), Some(voice)) = (ended, self.voice.take_if(|_| ended.is_some())) else {
            return;
        };
        let at = voice.at();
        self.kill(voice.decoder);
        let (at, trouble) = if spoiled {
            let why = PlayTrouble::File(FileTrouble::Unreadable);
            (voice.wish.from, Some(why))
        } else if fine {
            (0, None)
        } else {
            (at, Some(PlayTrouble::NoDevice))
        };
        self.silent(voice.wish, at, trouble);
    }

    fn not_recording(&mut self, why: Option<PlayTrouble>) {
        self.todo.push_back(Act::Tell(PlayNews::NotRecording(why)));
    }

    /// `false` — нічого й не писалось.
    fn drop_recording(&mut self) -> bool {
        let recording = self.recording.take();
        let was = recording.is_some();
        for child in recording.into_iter().flat_map(Recording::into_children) {
            self.kill(child);
        }
        was
    }

    fn record(&mut self) {
        let busy = self.recording.is_some() || self.ready.is_some() || self.posting;
        if busy || !self.pace.allows(Instant::now()) {
            // Те, що пишеться, пишеться й далі: сказати «ні» — означало б, що воно зникло.
            if self.recording.is_none() {
                self.not_recording(Some(PlayTrouble::File(FileTrouble::Busy)));
            }
            return;
        }
        // Динамік у мікрофоні нікому не потрібен.
        self.stop();
        match Recording::start() {
            Ok(recording) => self.recording = Some(recording),
            Err(why) => self.not_recording(Some(why)),
        }
    }

    fn turn_recording(&mut self) {
        let Some(recording) = &mut self.recording else {
            return;
        };
        let (heard, end) = recording.turn();
        if let Some((at, level)) = heard
            && end.is_none()
        {
            let news = PlayNews::Recording { at, level };
            self.todo.push_back(Act::Tell(news));
        }
        let Some(end) = end else {
            return;
        };
        self.drop_recording();
        match end {
            Ok(ready) => self.ready = Some(ready),
            Err(why) => self.not_recording(Some(why)),
        }
    }

    /// Записане, яке час надсилати. Не вийшло зараз — [`Self::keep`].
    pub(crate) fn ready(&mut self) -> Option<(Envelope, Recorded)> {
        let ready = self.ready.take();
        self.posting |= ready.is_some();
        ready
    }

    pub(crate) fn keep(&mut self, envelope: Envelope, voice: Recorded) {
        (self.ready, self.posting) = (Some((envelope, voice)), false);
    }

    /// Записане в черзі або, з причиною, — ні.
    pub(crate) fn sent(&mut self, trouble: Option<FileTrouble>) {
        self.posting = false;
        self.not_recording(trouble.map(PlayTrouble::File));
    }
}

/// Декодер, канал його кадрів і їхні сторони.
type Frames = (Child, OwnedFd, (u16, u16));

fn clip(reel: &Reel) -> Result<Frames, PlayTrouble> {
    let side = |side: u32| {
        let side = u16::try_from(side).ok();
        side.filter(|side| (1..=CLIP_SIDE_MAX).contains(side))
            .ok_or(PlayTrouble::File(FileTrouble::Unreadable))
    };
    let (width, height) = (side(reel.sides.0)?, side(reel.sides.1)?);
    let failed = PlayTrouble::File(FileTrouble::Failed);
    let input = memory_file(&reel.bytes).map_err(|_| failed)?;
    let (frames, to) = channel().map_err(|_| failed)?;
    let what = Decode::Clip {
        width,
        height,
        rate: CLIP_RATE,
        frames: CLIP_FRAMES_MAX,
    };
    let decoder = decode(what, input, to).map_err(no_decoder)?;
    Ok((decoder, frames, (width, height)))
}
