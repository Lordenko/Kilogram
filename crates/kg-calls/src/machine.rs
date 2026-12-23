//! Стан-машина дзвінка.
//!
//! Слова сервера — недовірені: кожен крок дозволено лише раз і лише в своєму стані. Запізніле чи
//! повторене оновлення — не помилка, його просто нема куди застосувати; а от число чи відбиток,
//! які не збіглись, закінчують дзвінок.
//!
//! Автомат живе в ядрі й переживає блокування, якщо воно не суворе: розмова тоді триває, а в
//! пам'яті — лише те, що тут, без жодного імені (`SECURITY.md`, «Режими блокування»).

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use grammers_tl_types as tl;
use kg_crypto::Entropy;
use kg_e2e::call::{CallKey, Callee, Caller, EMOJI};
use kg_e2e::{E2eError, Group};
use kg_secmem::Arena;
use tl::Serializable;
use tl::enums::{PhoneCall, PhoneCallDiscardReason as Reason};
use tl::functions::{messages, phone};

use crate::engine::{Link, Ours, SIGNAL_MAX, Start};

/// Скільки чекати на відповідь сервера чи співрозмовника на кожному кроці — як у TDLib.
const ANSWER: Duration = Duration::from_secs(20);
/// Скільки дзвонить.
const RING: Duration = Duration::from_secs(90);
/// Скільки з'єднуватись чи відновлювати зв'язок.
const CONNECT: Duration = Duration::from_secs(30);

/// Сигнальні повідомлення, що випередили рушій: разом не більше.
const EARLY_MAX: usize = 4 * SIGNAL_MAX;
/// Відповіді, що випередили номер дзвінка.
const HASTY_MAX: usize = 4;

/// Що зробити.
pub enum Do {
    /// Послати серверу запит; відповідь — у [`Calls::answered`] чи [`Calls::refused`].
    Ask(Ask, Vec<u8>),
    /// Запустити рушій.
    Engine(Box<Start>),
    /// Передати рушію повідомлення співрозмовника.
    Signal(Vec<u8>),
    /// Рушія більше не треба.
    Stop,
    /// Змінилось те, що бачить людина.
    Show(Shown),
}

/// Котрий запит. Число — котрий дзвінок: відповідь на запит із попереднього вже нікому не потрібна.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// `messages.getDhConfig`.
    Group(u32),
    /// Крок дзвінка; у відповіді — `phone.phoneCall`.
    Step(u32),
    /// Повідомлення рушія співрозмовнику. Загублене рушій повторить сам.
    Signal(u32),
    /// Відповідь нічого не міняє.
    Tell(u32),
}

/// З ким дзвінок.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Peer {
    pub user: i64,
    /// Чи він у контактах: лише з ними з'єднуємось напряму.
    pub contact: bool,
}

impl Peer {
    const fn stranger(user: i64) -> Self {
        Self {
            user,
            contact: false,
        }
    }
}

/// Чому дзвінка вже немає.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// Хтось поклав слухавку.
    HungUp,
    /// Співрозмовник відхилив чи говорить з іншим.
    Busy,
    /// Ніхто не відповів.
    Missed,
    /// Відповіли з іншого пристрою.
    Elsewhere,
    /// Співрозмовник не дозволяє собі дзвонити.
    Forbidden,
    /// Спільної версії протоколу немає: застарів хтось із двох.
    Version,
    /// Ключі не збіглись: між співрозмовниками хтось став.
    Unsafe,
    /// Зв'язок утрачено чи не встановлено.
    Lost,
    /// Сервер відмовив.
    Failed,
}

/// Де дзвінок зараз.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Шукаємо співрозмовника.
    Dialing,
    /// У нього дзвонить.
    Ringing,
    /// Дзвонять нам.
    Incoming,
    /// Домовляємось про ключ і з'єднуємось.
    Connecting,
    Talking,
    /// Зв'язок зник, відновлюємо.
    Reconnecting,
    Ended(End),
}

/// Що показати.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub peer: Peer,
    pub outgoing: bool,
    pub video: bool,
    pub stage: Stage,
    /// Чотири емодзі — щойно є ключ: співрозмовники звіряють їх голосом.
    pub emoji: Option<[&'static str; EMOJI]>,
    /// З'єднання напряму: співрозмовник бачить нашу IP-адресу.
    pub direct: bool,
    /// Коли почалась розмова.
    pub since: Option<Instant>,
}

/// Наскільки далеко зайшов дзвінок. Секрет кожного кроку зникає разом із кроком.
enum Step {
    /// Людина дзвонить, а як звертатись до співрозмовника, ще не знаємо: може не бути й зв'язку.
    Seeks,
    /// Чекаємо на групу, щоб подзвонити.
    Wants(tl::enums::InputUser),
    /// Обіцянку надіслано.
    Offered(Caller),
    /// Дзвонять нам; відповіді людини ще немає.
    Asked { promise: Vec<u8> },
    /// Людина відповіла, чекаємо на групу.
    Agreed { promise: Vec<u8> },
    /// Своє число надіслано, чекаємо на обіцяне.
    Answered(Callee),
    /// Ключ є, чекаємо на сервери.
    Keyed(CallKey),
    /// Рушій працює.
    Runs,
}

struct Call {
    peer: Peer,
    outgoing: bool,
    video: bool,
    /// Номер дзвінка й `access_hash`; у вихідного — з відповіді сервера.
    id: Option<(i64, i64)>,
    step: Step,
    stage: Stage,
    /// Доки чекати на наступний крок.
    until: Option<Instant>,
    emoji: Option<[&'static str; EMOJI]>,
    direct: bool,
    since: Option<Instant>,
    /// Повідомлення співрозмовника, які випередили рушій.
    early: Vec<Vec<u8>>,
    /// Оновлення, які випередили номер дзвінка.
    hasty: Vec<PhoneCall>,
}

/// Дзвінок, якщо він є, і все, що пам'ятаємо між дзвінками.
pub struct Calls {
    group: Option<Group>,
    /// Людина дозволяє з'єднуватись напряму з контактами.
    direct: bool,
    number: u32,
    call: Option<Call>,
    /// Останній дзвінок, якого вже немає: запізніле «дзвонять» не мусить почати його знову.
    over: Option<i64>,
    todo: VecDeque<Do>,
}

impl Calls {
    /// `direct` — чи можна напряму з контактами.
    pub const fn new(direct: bool) -> Self {
        Self {
            group: None,
            direct,
            number: 0,
            call: None,
            over: None,
            todo: VecDeque::new(),
        }
    }

    pub const fn set_direct(&mut self, direct: bool) {
        self.direct = direct;
    }

    /// Наступне, що треба зробити.
    pub fn pop(&mut self) -> Option<Do> {
        self.todo.pop_front()
    }

    pub const fn is_active(&self) -> bool {
        self.call.is_some()
    }

    /// Котрий дзвінок зараз. Запит [`Ask::Group`], [`Ask::Step`] чи [`Ask::Signal`] з іншим числом
    /// надсилати вже не можна: людина той дзвінок скінчила.
    pub const fn number(&self) -> u32 {
        self.number
    }

    /// Коли прокинутись, навіть якщо нічого не станеться.
    pub fn deadline(&self) -> Option<Instant> {
        self.call.as_ref()?.until
    }

    /// Чи є співрозмовник у контактах. Доки цього не сказано, він чужий: з'єднання — лише через
    /// реле.
    pub fn known(&mut self, user: i64, contact: bool) {
        if let Some(call) = self.call.as_mut().filter(|call| call.peer.user == user) {
            call.peer.contact = contact;
        }
    }

    /// Людина дзвонить. `false` — вже є дзвінок. Далі — [`Self::reach`]; доти серверу нічого не
    /// сказано, а дзвінок уже видно, його можна скасувати, і вічно він не чекає (`AUDIT.md` S90).
    pub fn dial(&mut self, user: i64, video: bool, now: Instant) -> bool {
        if self.call.is_some() {
            return false;
        }
        self.begin(Call {
            peer: Peer::stranger(user),
            outgoing: true,
            video,
            id: None,
            step: Step::Seeks,
            stage: Stage::Dialing,
            until: later(now, ANSWER),
            emoji: None,
            direct: false,
            since: None,
            early: Vec::new(),
            hasty: Vec::new(),
        });
        true
    }

    /// Як звертатись до того, кому дзвонить дзвінок `number`; `None` — ми його не знаємо.
    pub fn reach(&mut self, number: u32, to: Option<tl::enums::InputUser>, now: Instant) {
        let call = self.call.as_mut().filter(|_| number == self.number);
        let Some(call) = call.filter(|call| matches!(call.step, Step::Seeks)) else {
            return;
        };
        let Some(to) = to else {
            return self.finish(End::Failed, None, now);
        };
        call.step = Step::Wants(to);
        call.until = later(now, ANSWER);
        self.ask_group();
    }

    /// Людина відповіла на вхідний.
    pub fn answer(&mut self, now: Instant) {
        let Some(mut call) = self.call.take() else {
            return;
        };
        let asks = matches!(call.step, Step::Asked { .. });
        if let Step::Asked { promise } = call.step {
            call.step = Step::Agreed { promise };
            call.stage = Stage::Connecting;
            call.until = later(now, ANSWER);
        }
        self.call = Some(call);
        if asks {
            self.show();
            self.ask_group();
        }
    }

    /// Людина поклала слухавку, відхилила чи передумала.
    pub fn hang_up(&mut self, now: Instant) {
        let Some(call) = &self.call else {
            return;
        };
        let reason = match call.step {
            Step::Asked { .. } => Reason::Busy,
            Step::Seeks | Step::Wants(_) | Step::Offered(_) => Reason::Missed,
            _ => Reason::Hangup,
        };
        self.finish(End::HungUp, Some(reason), now);
    }

    /// Дзвінка більше не буде, і сказати про це нема коли: суворе блокування.
    pub fn forget(&mut self) {
        self.call = None;
        self.over = None;
        self.todo.clear();
        self.number = self.number.wrapping_add(1);
    }

    /// Дзвінок не відбувся через те, що сталося не тут: рушій не запустився чи впав.
    pub fn engine_lost(&mut self, now: Instant) {
        if self.call.is_some() {
            self.finish(End::Lost, Some(Reason::Disconnect), now);
        }
    }

    /// Час минув?
    pub fn tick(&mut self, now: Instant) {
        let Some(call) = &self.call else {
            return;
        };
        if call.until.is_none_or(|until| until > now) {
            return;
        }
        match call.stage {
            // Той, хто дзвонить, сам скаже серверу, що ніхто не відповів.
            Stage::Incoming => self.finish(End::Missed, None, now),
            // Серверу ще нічого не сказано: це не «ніхто не відповів», а немає зв'язку.
            Stage::Dialing if matches!(call.step, Step::Seeks) => {
                self.finish(End::Lost, None, now);
            }
            Stage::Dialing | Stage::Ringing => self.finish(End::Missed, Some(Reason::Missed), now),
            _ => self.finish(End::Lost, Some(Reason::Disconnect), now),
        }
    }

    /// Оновлення `updatePhoneCall`.
    pub fn update(&mut self, update: PhoneCall, arena: &Arena, now: Instant) {
        if let PhoneCall::Requested(asked) = update {
            return self.incoming(asked, now);
        }
        match self.call.as_mut().map(|call| call.id) {
            Some(Some((id, _))) if id == update.id() => self.step(update, arena, now),
            // Відповідь на `phone.requestCall` ще летить: чий це дзвінок, скаже вона.
            Some(None) => {
                if let Some(call) = &mut self.call
                    && call.hasty.len() < HASTY_MAX
                {
                    call.hasty.push(update);
                }
            }
            _ => {}
        }
    }

    /// `updatePhoneCallSignalingData`.
    pub fn signal(&mut self, id: i64, data: Vec<u8>) {
        let Some(call) = &mut self.call else {
            return;
        };
        if call.id.is_none_or(|(ours, _)| ours != id) || data.len() > SIGNAL_MAX {
            return;
        }
        if matches!(call.step, Step::Runs) {
            self.todo.push_back(Do::Signal(data));
            return;
        }
        let kept: usize = call.early.iter().map(Vec::len).sum();
        if kept.saturating_add(data.len()) <= EARLY_MAX {
            call.early.push(data);
        }
    }

    /// Рушій просить передати співрозмовнику.
    pub fn engine_signal(&mut self, data: Vec<u8>) {
        if let Some(peer) = self.running() {
            self.ask(
                Ask::Signal(self.number),
                &phone::SendSignalingData { peer, data },
            );
        }
    }

    /// Рушій каже, що зі зв'язком.
    pub fn engine_link(&mut self, link: Link, now: Instant) {
        if self.running().is_none() {
            return;
        }
        let Some(call) = &mut self.call else {
            return;
        };
        let (stage, until) = match link {
            // До першого з'єднання це ще не «зник».
            Link::Waiting | Link::Reconnecting if call.since.is_none() => return,
            Link::Waiting | Link::Reconnecting => (Stage::Reconnecting, later(now, CONNECT)),
            Link::Established => (Stage::Talking, None),
            Link::Failed => return self.finish(End::Lost, Some(Reason::Disconnect), now),
        };
        if call.stage == stage {
            return;
        }
        if link == Link::Established {
            call.since.get_or_insert(now);
        }
        (call.stage, call.until) = (stage, until);
        self.show();
    }

    /// Відповідь сервера.
    pub fn answered(
        &mut self,
        ask: Ask,
        body: &[u8],
        arena: &Arena,
        entropy: &mut impl Entropy,
        now: Instant,
    ) {
        use tl::Deserializable;
        match ask {
            Ask::Group(number) if number == self.number => {
                let Ok(config) = tl::enums::messages::DhConfig::from_bytes(body) else {
                    return self.finish(End::Failed, Some(Reason::Disconnect), now);
                };
                self.exchange(config, arena, entropy, now);
            }
            Ask::Step(number) if number == self.number => {
                let Ok(tl::enums::phone::PhoneCall::Call(answer)) =
                    tl::enums::phone::PhoneCall::from_bytes(body)
                else {
                    return self.finish(End::Failed, Some(Reason::Disconnect), now);
                };
                self.step(answer.phone_call, arena, now);
                let hasty = self.call.as_mut().filter(|call| call.id.is_some());
                for update in hasty
                    .map(|call| std::mem::take(&mut call.hasty))
                    .into_iter()
                    .flatten()
                {
                    let ours = self.call.as_ref().and_then(|call| call.id);
                    if ours.is_some_and(|(id, _)| id == update.id()) {
                        self.step(update, arena, now);
                    }
                }
            }
            // Дзвінок, від якого відмовились, поки летіла відповідь: сервер про це ще не знає.
            Ask::Step(_) => {
                if let Ok(tl::enums::phone::PhoneCall::Call(answer)) =
                    tl::enums::phone::PhoneCall::from_bytes(body)
                    && let PhoneCall::Waiting(late) = answer.phone_call
                    && self.call.as_ref().and_then(|call| call.id)
                        != Some((late.id, late.access_hash))
                {
                    self.discard((late.id, late.access_hash), Reason::Missed, 0, late.video);
                }
            }
            Ask::Group(_) | Ask::Signal(_) | Ask::Tell(_) => {}
        }
    }

    /// Сервер відмовив: назва помилки.
    pub fn refused(&mut self, ask: Ask, error: &str, now: Instant) {
        let (Ask::Group(number) | Ask::Step(number)) = ask else {
            return;
        };
        if number != self.number || self.call.is_none() {
            return;
        }
        let end = match error {
            "USER_PRIVACY_RESTRICTED" | "USER_IS_BLOCKED" => End::Forbidden,
            "PARTICIPANT_VERSION_OUTDATED"
            | "CALL_PROTOCOL_LAYER_INVALID"
            | "CALL_PROTOCOL_COMPAT_LAYER_INVALID" => End::Version,
            "CALL_ALREADY_ACCEPTED" => End::Elsewhere,
            "CALL_ALREADY_DECLINED" => End::HungUp,
            _ => End::Failed,
        };
        // Дзвінка сервер уже не знає чи не починав: прощатись нема з чим.
        let known = !matches!(end, End::Elsewhere | End::HungUp);
        self.finish(end, known.then_some(Reason::Disconnect), now);
    }

    fn incoming(&mut self, asked: tl::types::PhoneCallRequested, now: Instant) {
        if self.over == Some(asked.id) {
            return;
        }
        let id = (asked.id, asked.access_hash);
        if let Some(call) = &self.call {
            if call.id.is_none_or(|(ours, _)| ours != asked.id) {
                self.discard(id, Reason::Busy, 0, asked.video);
            }
            return;
        }
        self.begin(Call {
            peer: Peer::stranger(asked.admin_id),
            outgoing: false,
            video: asked.video,
            id: Some(id),
            step: Step::Asked {
                promise: asked.g_a_hash,
            },
            stage: Stage::Incoming,
            until: later(now, RING),
            emoji: None,
            direct: false,
            since: None,
            early: Vec::new(),
            hasty: Vec::new(),
        });
        let peer = input(id);
        self.ask(Ask::Tell(self.number), &phone::ReceivedCall { peer });
    }

    fn begin(&mut self, call: Call) {
        self.number = self.number.wrapping_add(1);
        self.call = Some(call);
        self.show();
    }

    /// Група є: своя половина обміну.
    fn exchange(
        &mut self,
        config: tl::enums::messages::DhConfig,
        arena: &Arena,
        entropy: &mut impl Entropy,
        now: Instant,
    ) {
        use tl::enums::messages::DhConfig;
        let random = match config {
            DhConfig::Config(config) => {
                self.group = Group::new(config.version, &config.p, config.g).ok();
                config.random
            }
            DhConfig::NotModified(same) => same.random,
        };
        let Some(group) = &self.group else {
            return self.finish(End::Unsafe, Some(Reason::Disconnect), now);
        };
        let Some(call) = self.call.take() else {
            return;
        };
        let made = match &call.step {
            Step::Wants(to) => Caller::new(group, arena, entropy, &random).map(|caller| {
                let request = phone::RequestCall {
                    video: call.video,
                    user_id: to.clone(),
                    random_id: random_id(entropy),
                    g_a_hash: caller.promise().to_vec(),
                    protocol: protocol(),
                };
                (Step::Offered(caller), request.to_bytes())
            }),
            Step::Agreed { promise } => {
                Callee::new(group, arena, entropy, &random, promise).map(|callee| {
                    let request = phone::AcceptCall {
                        peer: input(call.id.unwrap_or_default()),
                        g_b: callee.answer().to_vec(),
                        protocol: protocol(),
                    };
                    (Step::Answered(callee), request.to_bytes())
                })
            }
            _ => {
                self.call = Some(call);
                return;
            }
        };
        match made {
            Ok((step, body)) => {
                let until = later(now, ANSWER);
                self.call = Some(Call {
                    step,
                    until,
                    ..call
                });
                self.todo.push_back(Do::Ask(Ask::Step(self.number), body));
            }
            Err(why) => {
                self.call = Some(call);
                self.unsafe_end(why, now);
            }
        }
    }

    /// Наступний крок нашого дзвінка. Те, що не до часу, минає без сліду.
    fn step(&mut self, update: PhoneCall, arena: &Arena, now: Instant) {
        let Some(mut call) = self.call.take() else {
            return;
        };
        if call.id.is_some_and(|(id, _)| id != update.id()) {
            self.call = Some(call);
            return;
        }
        match (update, call.step) {
            (PhoneCall::Waiting(waiting), Step::Offered(caller)) => {
                let fresh = call.id.is_none();
                call.id = Some((waiting.id, waiting.access_hash));
                call.step = Step::Offered(caller);
                let rings = waiting.receive_date.is_some();
                if rings && call.stage == Stage::Dialing {
                    (call.stage, call.until) = (Stage::Ringing, later(now, RING));
                    self.call = Some(call);
                    self.show();
                } else {
                    if fresh {
                        call.until = later(now, ANSWER);
                    }
                    self.call = Some(call);
                }
            }
            (PhoneCall::Accepted(accepted), Step::Offered(caller)) => {
                let id = (accepted.id, accepted.access_hash);
                call.id = Some(id);
                let agreed = self
                    .group
                    .as_ref()
                    .ok_or(E2eError::Group)
                    .and_then(|group| caller.accepted(group, arena, &accepted.g_b));
                match agreed {
                    Ok((key, g_a)) => {
                        let confirm = phone::ConfirmCall {
                            peer: input(id),
                            g_a: g_a.to_vec(),
                            key_fingerprint: key.fingerprint,
                            protocol: protocol(),
                        };
                        call.step = Step::Keyed(key);
                        (call.stage, call.until) = (Stage::Connecting, later(now, ANSWER));
                        self.call = Some(call);
                        self.ask(Ask::Step(self.number), &confirm);
                        self.show();
                    }
                    Err(why) => {
                        call.step = Step::Runs;
                        self.call = Some(call);
                        self.unsafe_end(why, now);
                    }
                }
            }
            (PhoneCall::Call(ready), Step::Keyed(key)) => {
                call.step = Step::Runs;
                let same = key.fingerprint == ready.key_fingerprint;
                self.run(
                    call,
                    same.then_some(key).ok_or(E2eError::Mismatch),
                    &ready,
                    now,
                );
            }
            (PhoneCall::Call(ready), Step::Answered(callee)) => {
                call.step = Step::Runs;
                let key = self
                    .group
                    .as_ref()
                    .ok_or(E2eError::Group)
                    .and_then(|group| {
                        callee.confirmed(group, arena, &ready.g_a_or_b, ready.key_fingerprint)
                    });
                self.run(call, key, &ready, now);
            }
            (PhoneCall::Discarded(over), step) => {
                call.step = step;
                let end = match (over.reason, call.stage) {
                    (Some(Reason::Busy), _) if call.outgoing => End::Busy,
                    // Поки дзвонить у нас, так сервер каже й іншим пристроям, коли відповів один.
                    (Some(Reason::Busy | Reason::Hangup), Stage::Incoming) => End::Elsewhere,
                    (Some(Reason::Missed), _) => End::Missed,
                    (Some(Reason::Disconnect), _) => End::Lost,
                    _ => End::HungUp,
                };
                self.call = Some(call);
                self.finish(end, None, now);
            }
            (PhoneCall::Empty(_), step) => {
                call.step = step;
                self.call = Some(call);
                self.finish(End::Failed, None, now);
            }
            (_, step) => {
                call.step = step;
                self.call = Some(call);
            }
        }
    }

    /// Ключ і сервери є: рушій.
    fn run(
        &mut self,
        mut call: Call,
        key: Result<CallKey, E2eError>,
        ready: &tl::types::PhoneCall,
        now: Instant,
    ) {
        let key = match key {
            Ok(key) => key,
            Err(why) => {
                self.call = Some(call);
                return self.unsafe_end(why, now);
            }
        };
        let ours = Ours {
            outgoing: call.outgoing,
            direct: self.direct && call.peer.contact,
            camera: call.video,
        };
        let emoji = key.emoji;
        let Some(start) = Start::new(key.key, ready, ours) else {
            self.call = Some(call);
            return self.finish(End::Version, Some(Reason::Disconnect), now);
        };
        call.emoji = Some(emoji);
        call.direct = start.is_direct();
        (call.stage, call.until) = (Stage::Connecting, later(now, CONNECT));
        let early = std::mem::take(&mut call.early);
        self.call = Some(call);
        self.todo.push_back(Do::Engine(Box::new(start)));
        self.todo.extend(early.into_iter().map(Do::Signal));
        self.show();
    }

    fn unsafe_end(&mut self, why: E2eError, now: Instant) {
        let end = match why {
            E2eError::Memory => End::Failed,
            E2eError::Group | E2eError::Range | E2eError::Mismatch => End::Unsafe,
        };
        self.finish(end, Some(Reason::Disconnect), now);
    }

    /// Кінець. `tell` — з чим попрощатись із сервером.
    fn finish(&mut self, end: End, tell: Option<Reason>, now: Instant) {
        let Some(mut call) = self.call.take() else {
            return;
        };
        if matches!(call.step, Step::Runs) {
            self.todo.push_back(Do::Stop);
        }
        if let (Some(id), Some(reason)) = (call.id, tell) {
            let talked = call.since.map(|since| now.saturating_duration_since(since));
            let seconds = talked.map_or(0, |talked| i32::try_from(talked.as_secs()).unwrap_or(0));
            self.discard(id, reason, seconds, call.video);
        }
        self.over = call.id.map(|(id, _)| id);
        call.stage = Stage::Ended(end);
        self.todo.push_back(Do::Show(call.shown()));
        // Відповіді на його запити вже чужі.
        self.number = self.number.wrapping_add(1);
    }

    fn discard(&mut self, id: (i64, i64), reason: Reason, duration: i32, video: bool) {
        let request = phone::DiscardCall {
            video,
            peer: input(id),
            duration,
            reason,
            connection_id: 0,
        };
        self.ask(Ask::Tell(self.number), &request);
    }

    fn running(&self) -> Option<tl::enums::InputPhoneCall> {
        let call = self.call.as_ref()?;
        matches!(call.step, Step::Runs).then_some(input(call.id?))
    }

    fn ask_group(&mut self) {
        let version = self.group.as_ref().map_or(0, Group::version);
        let random_length = 256;
        let request = messages::GetDhConfig {
            version,
            random_length,
        };
        self.ask(Ask::Group(self.number), &request);
    }

    fn ask(&mut self, ask: Ask, request: &impl Serializable) {
        self.todo.push_back(Do::Ask(ask, request.to_bytes()));
    }

    /// Сказати про дзвінок ще раз: тому, хто щойно відкрив профіль.
    pub fn show_again(&mut self) {
        self.show();
    }

    fn show(&mut self) {
        if let Some(call) = &self.call {
            self.todo.push_back(Do::Show(call.shown()));
        }
    }
}

impl Call {
    const fn shown(&self) -> Shown {
        Shown {
            peer: self.peer,
            outgoing: self.outgoing,
            video: self.video,
            stage: self.stage,
            emoji: self.emoji,
            direct: self.direct,
            since: self.since,
        }
    }
}

fn later(now: Instant, after: Duration) -> Option<Instant> {
    now.checked_add(after)
}

fn input((id, access_hash): (i64, i64)) -> tl::enums::InputPhoneCall {
    tl::types::InputPhoneCall { id, access_hash }.into()
}

fn random_id(entropy: &mut impl Entropy) -> i32 {
    let mut bytes = [0; 4];
    // Нуль теж годиться: число лише відрізняє повтор запиту.
    let _ = entropy.fill(&mut bytes);
    i32::from_le_bytes(bytes)
}

/// Що вміємо. Шари — від старого рушія: їх чекає сервер, `tgcalls` на них не дивиться.
fn protocol() -> tl::enums::PhoneCallProtocol {
    tl::types::PhoneCallProtocol {
        udp_p2p: true,
        udp_reflector: true,
        min_layer: 65,
        max_layer: 92,
        library_versions: crate::VERSIONS.map(str::to_owned).to_vec(),
    }
    .into()
}

#[cfg(test)]
// Заблокованої пам'яті на Windows іще немає (`kg-secmem`).
#[cfg(unix)]
#[path = "tests.rs"]
mod tests;
