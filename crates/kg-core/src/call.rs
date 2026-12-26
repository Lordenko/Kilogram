//! Дзвінок очима головного потоку: що показати, що грати і які процеси тримати
//! (`ARCHITECTURE.md` §1.10).
//!
//! Рішення — в автоматі потоку мережі ([`Line`], [`Do`]); тут — людина й пристрої. Мікрофон слухає
//! лише під час розмови, камера працює лише за відкритого профілю.
//!
//! Блокування онлайн розмови не обриває, але все, з чого видно, з ким вона, звідси зникає
//! ([`Talk::cover`]): екран блокування знає тільки, що дзвінок є.

use std::os::fd::{BorrowedFd, OwnedFd};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use kg_calls::machine::{Do, End, Shown, Stage};
use kg_ipc::{CallAsk, CallEnd, CallInfo, CallNews, CallStage, Covered, Gear};
use kg_platform_linux::Child;

use crate::net::Line;
use crate::pace::Pace;
use crate::phone::sound::{Device, Tune};
use crate::phone::{Heard, Phone};

/// Скільки разів за [`SPAN`] можна подзвонити й увімкнути мікрофон чи камеру: кожен раз — нові
/// процеси або запити до сервера. Вимкнути й покласти слухавку можна завжди.
const DIALS: u32 = 10;
const SWITCHES: u32 = 30;
const SPAN: Duration = Duration::from_mins(1);

/// Пристрій: чого хоче людина й чи він узагалі є. Процес звуку каже лише про зміни, тож `broken`
/// мікрофона живе стільки, скільки сам процес, а не до наступного натискання (`AUDIT.md` U25).
#[derive(Clone, Copy, Default)]
struct Wish {
    on: bool,
    broken: bool,
}

impl Wish {
    const fn gear(self) -> Gear {
        match (self.on, self.broken) {
            (false, _) => Gear::Off,
            (true, false) => Gear::On,
            (true, true) => Gear::Broken,
        }
    }
}

pub(crate) struct Talk {
    /// Рушій.
    program: PathBuf,
    /// Мітка дзвінків, які нас іще цікавлять: новини вбитого мають стару.
    tag: u32,
    shown: Option<Shown>,
    name: String,
    /// Людина щойно подзвонила, а автомат про це ще не сказав.
    dialing: bool,
    phone: Option<Phone>,
    /// Рушій зупинено, а «скінчено» ще в дорозі: нових процесів цьому дзвінку не треба.
    stopped: bool,
    dials: Pace,
    switches: Pace,
    microphone: Wish,
    camera: Wish,
    speaker: bool,
    their_microphone: bool,
    their_camera: bool,
    /// Що вже сказано рушієві: мікрофон і камера.
    told: Option<(bool, bool)>,
    /// Своя камера вже дала кадр: доти її процес лише відкриває пристрій, і той може мовчати.
    frames: bool,
    /// Профіль заблоковано.
    covered: bool,
    /// UI ще не бачив останньої зміни.
    changed: bool,
    /// UI вже має кільця цього дзвінка.
    pictured: bool,
    lines: Vec<Line>,
    killed: Vec<Child>,
}

impl Talk {
    pub(crate) const fn new(program: PathBuf) -> Self {
        Self {
            program,
            tag: 0,
            shown: None,
            name: String::new(),
            dialing: false,
            phone: None,
            stopped: false,
            dials: Pace::new(DIALS, SPAN),
            switches: Pace::new(SWITCHES, SPAN),
            microphone: Wish {
                on: false,
                broken: false,
            },
            camera: Wish {
                on: false,
                broken: false,
            },
            speaker: true,
            their_microphone: true,
            their_camera: false,
            told: None,
            frames: false,
            covered: true,
            changed: false,
            pictured: false,
            lines: Vec::new(),
            killed: Vec::new(),
        }
    }

    /// Чого хоче людина. Запізніле — просто пізно.
    pub(crate) fn ask(&mut self, ask: CallAsk) {
        let stage = self.shown.as_ref().map(|shown| shown.stage);
        match ask {
            CallAsk::HangUp => self.hang_up(),
            // Решта — лише за відкритого профілю.
            _ if self.covered => {}
            CallAsk::Dial { chat, video } if stage.is_none() && !self.dialing => {
                if self.dials.allows(Instant::now()) {
                    self.begin(video);
                    self.dialing = true;
                    self.lines.push(Line::Dial { user: chat, video });
                }
            }
            CallAsk::Answer { video } if stage == Some(Stage::Incoming) => {
                self.begin(video);
                self.lines.push(Line::Answer);
            }
            CallAsk::Microphone(on) if stage.is_some() => {
                self.microphone.on = on && self.may_switch();
                self.changed = true;
            }
            CallAsk::Camera(on) if stage.is_some() => {
                let on = on && self.may_switch();
                self.camera = Wish { on, broken: false };
                self.changed = true;
            }
            _ => {}
        }
        self.settle();
    }

    fn may_switch(&mut self) -> bool {
        self.switches.allows(Instant::now())
    }

    /// Дзвінок почала чи прийняла людина.
    const fn begin(&mut self, video: bool) {
        self.microphone.on = true;
        self.camera = Wish {
            on: video,
            broken: false,
        };
        self.their_microphone = true;
        self.their_camera = false;
    }

    pub(crate) fn hang_up(&mut self) {
        if self.shown.is_some() || self.dialing {
            self.lines.push(Line::HangUp);
        }
    }

    /// Що каже автомат. `true` — дзвонять нам, і це новина.
    pub(crate) fn news(&mut self, tag: u32, what: Do) -> bool {
        if tag != self.tag {
            return false;
        }
        let mut rings = false;
        match what {
            // Запити — справа потоку мережі.
            Do::Ask(..) => {}
            Do::Engine(start) => {
                let phone = self.phone.as_mut().ok_or(crate::ui::Lost);
                if phone
                    .and_then(|phone| phone.start(&self.program, start))
                    .is_err()
                {
                    self.lines.push(Line::EngineLost);
                }
                self.told = None;
            }
            Do::Signal(data) => {
                let phone = self.phone.as_mut();
                if phone.is_some_and(|phone| phone.signal(&data).is_err()) {
                    self.lines.push(Line::EngineLost);
                }
            }
            Do::Stop => {
                self.drop_phone();
                self.stopped = true;
            }
            Do::Show(mut shown) => {
                if self.covered {
                    hide(&mut shown);
                }
                let before = self.shown.as_ref().map(|shown| shown.stage);
                rings = shown.stage == Stage::Incoming && before != Some(Stage::Incoming);
                if rings {
                    self.begin(false);
                }
                self.dialing = false;
                self.stopped = false;
                self.shown = Some(shown);
                self.changed = true;
            }
        }
        self.settle();
        rings
    }

    /// Хто співрозмовник.
    pub(crate) fn caller(&mut self, tag: u32, user: i64, name: String) {
        let ours = self.shown.as_ref().is_some_and(|s| s.peer.user == user);
        if tag == self.tag && ours && !self.covered {
            self.name = name;
            self.changed = true;
        }
    }

    /// Профіль блокують: з ким розмова, тут більше не знають, а камера гасне.
    pub(crate) fn cover(&mut self) {
        self.covered = true;
        self.name = String::new();
        self.dialing = false;
        self.camera = Wish::default();
        if let Some(shown) = &mut self.shown {
            hide(shown);
            self.changed = true;
        }
        self.settle();
        let phone = self.phone.as_mut();
        if phone.is_some_and(|phone| phone.forget_mirror().is_err()) {
            self.lines.push(Line::EngineLost);
        }
    }

    /// Профіль відкрито. Хто співрозмовник, автомат скаже сам.
    pub(crate) const fn uncover(&mut self) {
        self.covered = false;
        self.changed = self.shown.is_some();
    }

    /// Дзвінка більше немає, навіть якщо прощатись ніколи. Повертає мітку, з якою прийдуть новини
    /// наступних.
    pub(crate) fn hush(&mut self) -> u32 {
        self.drop_phone();
        self.tag = self.tag.wrapping_add(1);
        self.changed = self.shown.take().is_some();
        self.name = String::new();
        self.dialing = false;
        self.stopped = false;
        self.lines = Vec::new();
        self.tag
    }

    /// Те саме, але екран лишається: людина мусить побачити, що розмови вже немає.
    pub(crate) fn lose(&mut self) -> u32 {
        let (shown, name) = (self.shown.take(), std::mem::take(&mut self.name));
        let tag = self.hush();
        if let Some(mut shown) = shown {
            shown.stage = Stage::Ended(End::Lost);
            self.shown = Some(shown);
            self.name = name;
            self.changed = true;
        }
        tag
    }

    /// Свіжий процес UI ще нічого не знає.
    pub(crate) const fn greet(&mut self) {
        self.changed = self.shown.is_some();
        self.pictured = false;
    }

    /// Кільця з кадрами, якщо UI їх ще не має. Екрану блокування — ніколи.
    pub(crate) fn pictures(&mut self) -> Option<[OwnedFd; 2]> {
        if self.covered || self.pictured {
            return None;
        }
        let pictures = self.phone.as_ref()?.pictures()?;
        self.pictured = true;
        Some(pictures)
    }

    /// Що сказати UI; `None` — нового немає. Закінчений дзвінок тут і забувається.
    pub(crate) fn tell(&mut self) -> Option<CallNews> {
        if !std::mem::take(&mut self.changed) {
            return None;
        }
        let stage = self.shown.as_ref().map(|shown| shown.stage);
        let news = if self.covered {
            CallNews::Covered(match stage {
                None | Some(Stage::Ended(_)) => Covered::Nothing,
                Some(Stage::Incoming) => Covered::Incoming,
                Some(_) => Covered::Going,
            })
        } else {
            CallNews::Shown(self.info()?)
        };
        self.forget_ended();
        Some(news)
    }

    /// Екрана немає: закінчений дзвінок показувати нікому.
    pub(crate) fn forget_ended(&mut self) {
        if matches!(&self.shown, Some(shown) if matches!(shown.stage, Stage::Ended(_))) {
            self.shown = None;
            self.name = String::new();
        }
    }

    fn info(&self) -> Option<CallInfo> {
        let shown = self.shown.as_ref()?;
        let since = shown.since.map_or(0, |since| since.elapsed().as_secs());
        let emoji = shown.emoji.iter().flatten();
        Some(CallInfo {
            chat: shown.peer.user,
            name: self.name.clone(),
            outgoing: shown.outgoing,
            video: shown.video,
            stage: stage(shown.stage),
            seconds: u32::try_from(since).unwrap_or(u32::MAX),
            emoji: emoji.map(|emoji| (*emoji).to_owned()).collect(),
            direct: shown.direct,
            microphone: self.microphone.gear(),
            camera: self.camera.gear(),
            speaker: self.speaker,
            their_microphone: self.their_microphone,
            their_camera: self.their_camera,
        })
    }

    /// Чи хтось дзвонить: пристрої потрібні або от-от будуть потрібні дзвінкові.
    pub(crate) fn is_on(&self) -> bool {
        let ended = |shown: &Shown| matches!(shown.stage, Stage::Ended(_));
        self.dialing || self.shown.as_ref().is_some_and(|shown| !ended(shown))
    }

    /// Чи знімає зараз своя камера. Співрозмовникова не рахується: чужий не вирішує, коли
    /// блокувати профіль.
    pub(crate) const fn films(&self) -> bool {
        self.frames && matches!(self.told, Some((_, true)))
    }

    /// Дескриптори процесів дзвінка і чи чекає хтось із них на запис.
    pub(crate) fn sockets(&self) -> impl Iterator<Item = (BorrowedFd<'_>, bool)> {
        self.phone.iter().flat_map(Phone::sockets)
    }

    /// Усе нове від процесів. Не блокує.
    pub(crate) fn turn(&mut self) {
        let Some(phone) = &mut self.phone else {
            return;
        };
        for heard in phone.turn() {
            match heard {
                Heard::Signal(data) => self.lines.push(Line::Signal(data)),
                Heard::Link(link) => self.lines.push(Line::Link(link)),
                Heard::EngineLost => {
                    self.lines.push(Line::EngineLost);
                    // Не чекаючи на автомат: знімати вже нікому.
                    self.camera = Wish::default();
                    self.changed = true;
                }
                Heard::Remote { microphone, camera } => {
                    self.their_microphone = microphone;
                    self.their_camera = camera;
                    self.changed = true;
                }
                Heard::Device(Device::Speaker(works)) => {
                    self.changed |= self.speaker != works;
                    self.speaker = works;
                }
                Heard::Device(Device::Microphone(works)) => {
                    self.changed |= self.microphone.broken == works;
                    self.microphone.broken = !works;
                }
                Heard::Camera(works) => {
                    self.changed |= self.camera.broken == works;
                    self.camera.broken = !works;
                    self.frames = works;
                }
            }
        }
        self.settle();
    }

    /// Слова для автомата, у порядку сказаного.
    pub(crate) fn take_lines(&mut self) -> Vec<Line> {
        std::mem::take(&mut self.lines)
    }

    /// Вбиті процеси, які ще треба зібрати.
    pub(crate) fn take_killed(&mut self) -> Vec<Child> {
        let phone = self.phone.iter_mut();
        let killed: Vec<_> = phone.flat_map(Phone::take_killed).collect();
        self.killed.extend(killed);
        std::mem::take(&mut self.killed)
    }

    fn drop_phone(&mut self) {
        let phone = self.phone.take();
        self.killed
            .extend(phone.into_iter().flat_map(Phone::hang_up));
        self.told = None;
        self.frames = false;
    }

    /// Приводить процеси до того, що має бути зараз.
    fn settle(&mut self) {
        let Some(stage) = self.shown.as_ref().map(|shown| shown.stage) else {
            return;
        };
        if matches!(stage, Stage::Ended(_)) {
            return self.drop_phone();
        }
        if self.stopped {
            return;
        }
        let talks = matches!(stage, Stage::Talking | Stage::Reconnecting);
        let tune = match stage {
            Stage::Ringing => Tune::Dial,
            Stage::Incoming => Tune::Ring,
            Stage::Talking | Stage::Reconnecting => Tune::Talk {
                microphone: self.microphone.on,
            },
            _ => Tune::Quiet,
        };
        if self.phone.is_none() {
            match Phone::new(tune) {
                Ok(phone) => {
                    self.phone = Some(phone);
                    self.pictured = false;
                    self.speaker = true;
                    self.microphone.broken = false;
                }
                // Без процесів дзвінка не буде: автомат попрощається.
                Err(_) => return self.lines.push(Line::EngineLost),
            }
        }
        let Some(phone) = &mut self.phone else {
            return;
        };
        // Завжди, а не лише коли змінився мікрофон: вимкнений ще до розмови, він лишив би людину без
        // звуку співрозмовника (`AUDIT.md` U26).
        phone.play(tune);
        let microphone = talks && self.microphone.on;
        // Доки не домовились, кадрів показувати нікому.
        let asked = !matches!(stage, Stage::Incoming | Stage::Dialing | Stage::Ringing);
        let camera = asked && !self.covered && self.camera.on && !self.camera.broken;
        self.frames &= camera;
        let before = self.told.replace((microphone, camera));
        if talks && before.is_none_or(|(on, _)| on != microphone) {
            // Не дійшло — рушій завис чи впав, і про це скаже `turn`.
            let _ = phone.microphone(microphone);
        }
        if before.is_none_or(|(_, on)| on != camera) && phone.camera(camera).is_err() && camera {
            self.camera.broken = true;
            self.changed = true;
            self.told = Some((microphone, false));
        }
    }
}

/// Заблокованому ядру — лише те, що дзвінок є.
const fn hide(shown: &mut Shown) {
    shown.peer.user = 0;
    shown.emoji = None;
}

const fn stage(stage: Stage) -> CallStage {
    match stage {
        Stage::Dialing => CallStage::Dialing,
        Stage::Ringing => CallStage::Ringing,
        Stage::Incoming => CallStage::Incoming,
        Stage::Connecting => CallStage::Connecting,
        Stage::Talking => CallStage::Talking,
        Stage::Reconnecting => CallStage::Reconnecting,
        Stage::Ended(end) => CallStage::Ended(match end {
            End::HungUp => CallEnd::HungUp,
            End::Busy => CallEnd::Busy,
            End::Missed => CallEnd::Missed,
            End::Elsewhere => CallEnd::Elsewhere,
            End::Forbidden => CallEnd::Forbidden,
            End::Version => CallEnd::Version,
            End::Unsafe => CallEnd::Unsafe,
            End::Lost => CallEnd::Lost,
            End::Failed => CallEnd::Failed,
        }),
    }
}

#[cfg(test)]
mod tests {
    use kg_calls::machine::Peer;

    use super::*;

    /// Розмова зі співрозмовником 5, у якої всі процеси — лише на папері.
    fn talk() -> Talk {
        let mut talk = Talk::new(PathBuf::new());
        talk.uncover();
        talk.phone = Some(Phone::mock());
        show(&mut talk, Stage::Connecting);
        talk
    }

    fn show(talk: &mut Talk, stage: Stage) {
        let shown = Shown {
            peer: Peer {
                user: 5,
                contact: true,
            },
            outgoing: true,
            video: false,
            stage,
            emoji: None,
            direct: false,
            since: None,
        };
        talk.news(talk.tag, Do::Show(shown));
    }

    fn said(talk: &mut Talk) -> CallInfo {
        match talk.tell() {
            Some(CallNews::Shown(info)) => info,
            _ => panic!("nothing was said about the call"),
        }
    }

    /// Мікрофон вимкнули, поки з'єднувались: співрозмовника однаково чути (`AUDIT.md` U26).
    #[test]
    fn a_muted_call_still_plays_the_other_side() {
        let mut talk = talk();
        let tune = |talk: &Talk| talk.phone.as_ref().unwrap().tune();
        talk.ask(CallAsk::Microphone(false));
        assert_eq!(tune(&talk), Tune::Quiet);
        show(&mut talk, Stage::Talking);
        assert_eq!(tune(&talk), Tune::Talk { microphone: false });
        talk.ask(CallAsk::Microphone(true));
        assert_eq!(tune(&talk), Tune::Talk { microphone: true });
    }

    /// Профіль відкритим тримає лише своя камера, поки вона знімає.
    #[test]
    fn only_our_own_working_camera_counts() {
        let mut talk = talk();
        show(&mut talk, Stage::Talking);
        talk.their_camera = true;
        assert!(!talk.films());
        for stops in [
            Talk::cover as fn(&mut Talk),
            |talk| talk.ask(CallAsk::Camera(false)),
            |talk| show(talk, Stage::Ended(End::HungUp)),
            |talk| {
                talk.hush();
            },
        ] {
            let mut talk = self::talk();
            show(&mut talk, Stage::Talking);
            talk.camera.on = true;
            talk.told = Some((true, true));
            assert!(!talk.films(), "no frame yet");
            talk.frames = true;
            assert!(talk.films());
            stops(&mut talk);
            assert!(!talk.films());
        }
    }

    /// Між «зупини рушій» і «скінчено» жоден процес не з'являється знову (`AUDIT.md` U26).
    #[test]
    fn a_stopped_call_starts_nothing() {
        let mut talk = talk();
        show(&mut talk, Stage::Talking);
        talk.news(talk.tag, Do::Stop);
        assert!(talk.phone.is_none());
        talk.ask(CallAsk::Camera(true));
        talk.turn();
        assert!(talk.phone.is_none());
        show(&mut talk, Stage::Ended(End::HungUp));
        assert!(talk.phone.is_none());
        assert_eq!(said(&mut talk).stage, CallStage::Ended(CallEnd::HungUp));
    }

    /// Мережа не встигає за дзвінком: розмови немає, і людина це бачить (`AUDIT.md` U26).
    #[test]
    fn a_lost_call_does_not_look_alive() {
        let mut talk = talk();
        show(&mut talk, Stage::Talking);
        talk.caller(talk.tag, 5, "Оля".to_owned());
        let old = talk.tag;
        assert_ne!(talk.lose(), old);
        assert!(talk.phone.is_none());
        let info = said(&mut talk);
        assert_eq!((info.name.as_str(), info.chat), ("Оля", 5));
        assert_eq!(info.stage, CallStage::Ended(CallEnd::Lost));
        assert!(talk.shown.is_none());
    }

    /// Зламане вікно дзвонить і клацає без упину, а процеси й сервер цього не помічають. Вимкнути
    /// й покласти слухавку можна завжди (`AUDIT.md` S91).
    #[test]
    fn a_broken_window_has_a_pace() {
        let mut talk = Talk::new(PathBuf::new());
        talk.uncover();
        for _ in 0..DIALS * 2 {
            talk.ask(CallAsk::Dial {
                chat: 5,
                video: false,
            });
            talk.dialing = false;
        }
        assert_eq!(talk.take_lines().len(), DIALS as usize);

        let mut talk = self::talk();
        for _ in 0..SWITCHES {
            talk.ask(CallAsk::Microphone(true));
        }
        assert!(talk.microphone.on);
        talk.ask(CallAsk::Microphone(true));
        assert!(!talk.microphone.on);
        talk.ask(CallAsk::HangUp);
        assert!(matches!(talk.take_lines()[..], [Line::HangUp]));
    }
}
