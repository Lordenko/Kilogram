//! Секретний чат: хто, яким ключем і під яким номером пише
//! (<https://core.telegram.org/api/end-to-end>, зразок поведінки — TDLib `SecretChatActor`).
//!
//! [`Chat`] — стан без вводу-виводу. Кожна дія повертає [`Effect`]: що надіслати, що показати, що
//! забути. Записати новий стан і наслідки треба **однією транзакцією**: номер, використаний двічі,
//! співрозмовник сприйме як підробку й обірве чат. [`ChatError::Packet`] і [`ChatError::Old`] стану
//! не чіпають, після [`ChatError::Broken`] чат закривають, а після решти беруть записаний стан.
//!
//! - Номери йдуть підряд з обох боків. Прийшло зарано — [`Effect::Early`]: вміст чекає, а
//!   пропущене просимо ще раз. Співрозмовник робить так само, тож надіслане тримають зашифрованим,
//!   доки він не підтвердить ([`Effect::Seen`]).
//! - Ключ міняється після 100 повідомлень або за тиждень (PFS): старі пакети новим не відкрити.

mod cipher;
mod file;
mod state;
#[cfg(test)]
// Заблокованої пам'яті на Windows іще немає (`kg-secmem`).
#[cfg(unix)]
mod tests;
mod wire;

use std::fmt;

use grammers_crypto::{Side, sha1, sha256};
use kg_crypto::Entropy;
use kg_secmem::Arena;

pub use self::file::{FILE_BLOCK, FileKey};
pub use self::wire::{Action, FileNote, Kind, LAYER, Media, Message, ONCE_MAX, Span, Style};
use self::wire::{Body, Layer};
use crate::dh::{E2eError, Group, Secret, SharedKey};

/// Шар, яким пишемо, доки співрозмовник не сказав свого: з нього починається MTProto 2.0.
///
/// Меншого в чужому пакеті не відкидаємо: Android починає кожен чат із шаром 46 у полі, хоч і
/// шифрує вже MTProto 2.0.
pub const LAYER_MIN: i32 = 73;
/// Стільки повідомлень одним ключем, і час міняти.
const KEY_MESSAGES: u32 = 100;
const KEY_SECONDS: i64 = 7 * 24 * 60 * 60;
/// Більшого пропуску не доганяємо, і більшого не дошлемо: так робить і TDLib.
pub const GAP_MAX: u32 = 1000;

/// Чому повідомлення не прийнято.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatError {
    /// Пакет не відкрився або це не повідомлення. Підкинути такий може й сервер, тож чат живе
    /// далі, а пакет — у смітник.
    Packet,
    /// Уже було.
    Old,
    /// Співрозмовник чи хтось посередині порушив протокол: чат треба закрити.
    Broken,
    /// Тіло завелике.
    TooLong,
    /// Застосунок співрозмовника не вміє ховати слів: показав би їх одразу.
    Unhidden,
    /// Немає випадкових байтів або місця для ключа.
    Memory,
}

impl fmt::Display for ChatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Packet => "пакет не відкрився",
            Self::Old => "повідомлення вже було",
            Self::Broken => "протокол порушено",
            Self::TooLong => "повідомлення завелике",
            Self::Unhidden => "сховане показалось би",
            Self::Memory => "немає пам'яті для ключа",
        })
    }
}

impl std::error::Error for ChatError {}

impl From<E2eError> for ChatError {
    fn from(error: E2eError) -> Self {
        match error {
            E2eError::Memory => Self::Memory,
            E2eError::Group | E2eError::Range | E2eError::Mismatch => Self::Broken,
        }
    }
}

/// Готовий пакет. Тримати, доки співрозмовник не підтвердить його номер.
#[derive(Clone, PartialEq, Eq)]
pub struct Packet {
    /// Номер у чаті, без біта сторони.
    pub number: u32,
    /// Скільки чужих повідомлень було прийнято, коли його писали. У повторі — те саме число:
    /// співрозмовник обриває чат, якщо воно між сусідніми номерами спадає.
    pub seen: u32,
    /// Номер для сервера: повтор із тим самим він відкине.
    pub random_id: i64,
    /// Службове: сервер не буде про нього сповіщати.
    pub service: bool,
    /// Шифротекст.
    pub bytes: Vec<u8>,
}

impl Packet {
    /// Відбиток ключа, яким зашифровано: за ним [`Chat::blank`] знайде той самий.
    pub fn key(&self) -> i64 {
        cipher::key_of(&self.bytes).unwrap_or_default()
    }
}

/// Що сталось і що з цим робити.
#[derive(Clone, PartialEq, Eq)]
pub enum Effect {
    /// Записати й надіслати.
    Send(Packet),
    /// Надіслати ще раз записане з номера по номер, обидва включно. Якогось немає — чат закрити.
    Again(u32, u32),
    /// Усе до цього номера співрозмовник бачив: пакети можна стерти.
    Seen(u32),
    /// Прийшло раніше за попередні: записати вміст і віддати [`Chat::resume`], коли
    /// [`Chat::expects`] дійде до номера.
    Early(u32, Vec<u8>),
    /// Нове повідомлення.
    Message(Message),
    /// Службове, яке видно людині. Службового для самого чату тут немає.
    Action(i64, Action),
}

/// Що потрібно ззовні для кожної дії.
pub struct Context<'a, E> {
    /// Група, на якій домовлялись про перший ключ: нові — на ній же.
    pub group: &'a Group,
    /// Де живуть ключі.
    pub arena: &'a Arena,
    /// Випадкові байти.
    pub entropy: &'a mut E,
    /// Час сервера, секунди.
    pub now: i64,
}

impl<E: Entropy> Context<'_, E> {
    fn number(&mut self) -> Result<i64, ChatError> {
        let mut bytes = [0; 8];
        self.entropy
            .fill(&mut bytes)
            .map_err(|_| ChatError::Memory)?;
        Ok(i64::from_le_bytes(bytes))
    }
}

/// Другий ключ: наступний або попередній.
struct Other {
    key: SharedKey,
    /// `Some(n)` — попередній: забути, щойно співрозмовник побачить наше `n`-не повідомлення. Доти
    /// він міг писати ще старим. `None` — наступний: чекаємо на [`Action::CommitKey`].
    until: Option<u32>,
}

/// Обмін новим ключем, який почали ми.
struct Asked {
    exchange: i64,
    secret: Secret,
}

/// Чат, у якому ключ уже є.
pub struct Chat {
    side: Side,
    /// Найвищий шар, який показав співрозмовник.
    layer: i32,
    /// Скільки його повідомлень прийнято підряд — це й номер, на який чекаємо.
    received: u32,
    /// Скільки надіслано своїх.
    sent: u32,
    /// Скільки своїх він бачив.
    seen: u32,
    /// Усе до цього номера або вже є, або про нього вже просили.
    asked_to: u32,
    key: SharedKey,
    other: Option<Other>,
    asked: Option<Asked>,
    /// Обмін, на який ми згодились.
    accepted: Option<i64>,
    /// Коли ключ змінено востаннє: сума обох лічильників і час.
    key_count: u32,
    key_time: i64,
}

impl Chat {
    /// Новий чат зі щойно узгодженим ключем. `created` — чи створили його ми. Першим іде
    /// [`Chat::hello`].
    pub fn new(key: SharedKey, created: bool, now: i64) -> Self {
        Self {
            side: if created { Side::Client } else { Side::Server },
            layer: LAYER_MIN,
            received: 0,
            sent: 0,
            seen: 0,
            asked_to: 0,
            key,
            other: None,
            asked: None,
            accepted: None,
            key_count: 0,
            key_time: now,
        }
    }

    /// Номер, на який чекаємо.
    pub const fn expects(&self) -> u32 {
        self.received
    }

    /// Відбиток робочого ключа.
    pub fn fingerprint(&self) -> i64 {
        self.key.fingerprint()
    }

    /// Усі таємниці стану, за відбитками й номерами обмінів. Якоїсь не стало — старий запис стану
    /// треба стерти так, щоб його вже не відкрили.
    pub fn holds(&self) -> [Option<i64>; 3] {
        [
            Some(self.key.fingerprint()),
            self.other.as_ref().map(|other| other.key.fingerprint()),
            self.asked.as_ref().map(|asked| asked.exchange),
        ]
    }

    /// Шар, яким пишемо: спільний для обох.
    pub fn layer(&self) -> i32 {
        self.layer.min(LAYER)
    }

    /// Каже співрозмовнику, що ми вміємо.
    ///
    /// # Errors
    /// [`ChatError::Memory`].
    pub fn hello<E: Entropy>(
        &mut self,
        context: &mut Context<'_, E>,
    ) -> Result<Vec<Effect>, ChatError> {
        self.act(context, Action::Layer(LAYER))
    }

    /// Чи прочитає повідомлення застосунок співрозмовника: спитати, доки його ніде не записано.
    ///
    /// # Errors
    /// [`ChatError::TooLong`] — файл завеликий для його шару, [`ChatError::Unhidden`].
    pub fn takes(&self, message: &Message) -> Result<(), ChatError> {
        let layer = self.layer();
        if !message.media.fits(layer) {
            return Err(ChatError::TooLong);
        }
        message
            .hides(layer)
            .then_some(())
            .ok_or(ChatError::Unhidden)
    }

    /// Пише повідомлення. Номер (`random_id`) вигадує викликач: за ним він його й шукатиме.
    ///
    /// # Errors
    /// [`ChatError::Memory`], [`ChatError::TooLong`] — і тоді, коли файл завеликий для шару
    /// співрозмовника, [`ChatError::Unhidden`].
    pub fn send<E: Entropy>(
        &mut self,
        context: &mut Context<'_, E>,
        message: Message,
    ) -> Result<Vec<Effect>, ChatError> {
        self.takes(&message)?;
        let id = message.random_id;
        let mut effects = Vec::new();
        self.write(context, id, Body::Message(message), &mut effects)?;
        self.turn_key(context, &mut effects)?;
        Ok(effects)
    }

    /// Пише службове.
    ///
    /// # Errors
    /// [`ChatError::Memory`], [`ChatError::TooLong`].
    pub fn act<E: Entropy>(
        &mut self,
        context: &mut Context<'_, E>,
        action: Action,
    ) -> Result<Vec<Effect>, ChatError> {
        let mut effects = Vec::new();
        self.say(context, action, &mut effects)?;
        self.turn_key(context, &mut effects)?;
        Ok(effects)
    }

    /// Замість записаного пакета — «видали це повідомлення» під тим самим номером: видалене в нас
    /// не повинне піти, коли співрозмовник попросить повторити. `packet` — без вмісту, `key` —
    /// відбиток ключа, яким він був зашифрований. `None` — такого ключа вже немає.
    ///
    /// # Errors
    /// [`ChatError::Memory`].
    pub fn blank<E: Entropy>(
        &self,
        context: &mut Context<'_, E>,
        key: i64,
        packet: Packet,
    ) -> Result<Option<Packet>, ChatError> {
        // Тим самим ключем: співрозмовник, який уже перейшов на новий, старого може не мати, але
        // і навпаки — після нового старим уже не пишуть.
        let old = self.other.as_ref().map(|other| &other.key);
        let mut keys = [Some(&self.key), old].into_iter().flatten();
        let Some(key) = keys.find(|own| own.fingerprint() == key) else {
            return Ok(None);
        };
        let body = Body::Action(packet.random_id, Action::Delete(vec![packet.random_id]));
        let bytes = self.pack(context, key, (packet.number, packet.seen), body)?;
        Ok(Some(Packet {
            service: true,
            bytes,
            ..packet
        }))
    }

    /// Прийшов пакет.
    ///
    /// # Errors
    /// Усі [`ChatError`], крім [`ChatError::TooLong`].
    pub fn receive<E: Entropy>(
        &mut self,
        context: &mut Context<'_, E>,
        packet: &[u8],
    ) -> Result<Vec<Effect>, ChatError> {
        let id = cipher::key_of(packet).ok_or(ChatError::Packet)?;
        let old = self.other.as_ref().map(|other| &other.key);
        let (key, newest) = if self.key.fingerprint() == id {
            (&self.key, true)
        } else {
            let old = old.filter(|key| key.fingerprint() == id);
            (old.ok_or(ChatError::Packet)?, false)
        };
        let theirs = match self.side {
            Side::Client => Side::Server,
            Side::Server => Side::Client,
        };
        let bytes = cipher::open(key, theirs, packet)?;
        self.take(context, &bytes, newest)
    }

    /// Дійшла черга до того, що прийшло зарано.
    ///
    /// # Errors
    /// Як у [`Chat::receive`].
    pub fn resume<E: Entropy>(
        &mut self,
        context: &mut Context<'_, E>,
        early: &[u8],
    ) -> Result<Vec<Effect>, ChatError> {
        // Яким ключем зашифровано, тут уже не видно, а забути старий ключ може й наступне.
        self.take(context, early, false)
    }

    fn take<E: Entropy>(
        &mut self,
        context: &mut Context<'_, E>,
        bytes: &[u8],
        newest: bool,
    ) -> Result<Vec<Effect>, ChatError> {
        // Ключ підійшов, тож писав співрозмовник: незрозуміле — це вже його помилка.
        let mut layer = Layer::read(bytes).ok_or(ChatError::Broken)?;
        let seen = self.their_count(layer.seen, false)?;
        let number = self.their_count(layer.number, true)?;
        if number < self.received {
            return Err(ChatError::Old);
        }
        if seen < self.seen && number == self.received || seen > self.sent {
            return Err(ChatError::Broken);
        }
        let mut effects = Vec::new();
        let mut early = None;
        // Повторити просять і з-за пропуску: інакше двоє, що загубили по повідомленню, чекали б
        // одне на одного вічно.
        if let Body::Action(id, Action::Resend(from, to)) = layer.body {
            let (from, to) = (self.our_count(from)?, self.our_count(to)?);
            let known = self.seen <= from && from <= to && to < self.sent;
            let fits = known && to.saturating_sub(from) < GAP_MAX;
            if !fits {
                return Err(ChatError::Broken);
            }
            effects.push(Effect::Again(from, to));
            layer.body = Body::Action(id, Action::Nothing);
            // Коли до нього дійде черга, прохання вже виконано.
            let done = Layer {
                body: Body::Action(id, Action::Nothing),
                ..layer
            };
            early = Some(done.write(&Layer::random()));
        }
        if number > self.received {
            if number.saturating_sub(self.received) > GAP_MAX {
                return Err(ChatError::Broken);
            }
            let early = early.unwrap_or_else(|| {
                let once = layer.bare_once();
                once.map_or_else(|| bytes.to_vec(), |once| once.write(&Layer::random()))
            });
            effects.push(Effect::Early(number, early));
            self.ask_again(context, number, &mut effects)?;
            return Ok(effects);
        }

        self.layer = self.layer.max(layer.layer);
        self.received = number.checked_add(1).ok_or(ChatError::Broken)?;
        if seen > self.seen {
            self.seen = seen;
            effects.push(Effect::Seen(seen));
        }
        let forget = |other: &Other| other.until.is_some_and(|until| seen >= until);
        if newest && self.other.as_ref().is_some_and(forget) {
            self.other = None;
        }
        match layer.body {
            Body::Message(message) => effects.push(Effect::Message(message)),
            Body::Action(id, action) => self.hear(context, id, action, &mut effects)?,
        }
        self.turn_key(context, &mut effects)?;
        Ok(effects)
    }

    fn hear<E: Entropy>(
        &mut self,
        context: &mut Context<'_, E>,
        id: i64,
        action: Action,
        effects: &mut Vec<Effect>,
    ) -> Result<(), ChatError> {
        match action {
            Action::Layer(layer) => self.layer = self.layer.max(layer),
            // Уже оброблено, ще до черги.
            Action::Nothing | Action::Resend(..) => {}
            Action::AskKey(exchange, g_a) => {
                self.their_exchange(context, exchange, &g_a, effects)?;
            }
            Action::AcceptKey(exchange, g_b, fingerprint) => {
                let asked = self.asked.take_if(|asked| asked.exchange == exchange);
                let asked = asked.ok_or(ChatError::Broken)?;
                let key = asked.secret.agree(context.group, context.arena, &g_b)?;
                if key.fingerprint() != fingerprint {
                    return Err(ChatError::Broken);
                }
                // Ще старим ключем: новий співрозмовник візьме, лише коли це прочитає.
                self.say(context, Action::CommitKey(exchange, fingerprint), effects)?;
                self.other = Some(Other { key, until: None });
                self.swap_keys(context.now);
            }
            Action::CommitKey(exchange, fingerprint) => {
                let agreed = self.accepted.take() == Some(exchange);
                let next = self.other.as_ref().filter(|other| other.until.is_none());
                let same = next.is_some_and(|other| other.key.fingerprint() == fingerprint);
                if !(agreed && same) {
                    return Err(ChatError::Broken);
                }
                self.swap_keys(context.now);
                // Перше повідомлення новим ключем — знак, що старий більше не потрібен.
                self.say(context, Action::Nothing, effects)?;
            }
            Action::AbortKey(exchange) => {
                let ours = self.asked.take_if(|asked| asked.exchange == exchange);
                let theirs = self.accepted.take_if(|accepted| *accepted == exchange);
                if theirs.is_some() {
                    self.other = None;
                }
                if ours.is_some() || theirs.is_some() {
                    self.mark_key(context.now);
                }
            }
            action => effects.push(Effect::Action(id, action)),
        }
        Ok(())
    }

    /// Співрозмовник хоче новий ключ.
    fn their_exchange<E: Entropy>(
        &mut self,
        context: &mut Context<'_, E>,
        exchange: i64,
        g_a: &[u8],
        effects: &mut Vec<Effect>,
    ) -> Result<(), ChatError> {
        // Попросили водночас: лишається обмін із більшим номером, однакові скасовують обидва.
        if let Some(asked) = &self.asked {
            if asked.exchange > exchange {
                return Ok(());
            }
            let same = asked.exchange == exchange;
            self.asked = None;
            if same {
                return Ok(());
            }
        }
        if self.accepted.is_some() || self.other.is_some() {
            // Попередня зміна ще не скінчилась. Відмова чесніша за обрив чату.
            return self.say(context, Action::AbortKey(exchange), effects);
        }
        let secret = context
            .group
            .secret(context.arena, &mut *context.entropy, &[])?;
        let g_b = secret.public().to_vec();
        let key = secret.agree(context.group, context.arena, g_a)?;
        let fingerprint = key.fingerprint();
        self.say(
            context,
            Action::AcceptKey(exchange, g_b, fingerprint),
            effects,
        )?;
        self.other = Some(Other { key, until: None });
        self.accepted = Some(exchange);
        Ok(())
    }

    /// Просить новий ключ, якщо старий послужив.
    fn turn_key<E: Entropy>(
        &mut self,
        context: &mut Context<'_, E>,
        effects: &mut Vec<Effect>,
    ) -> Result<(), ChatError> {
        let used = self.count().saturating_sub(self.key_count);
        let age = context.now.saturating_sub(self.key_time);
        let busy = self.asked.is_some() || self.accepted.is_some() || self.other.is_some();
        if busy || (used <= KEY_MESSAGES && age <= KEY_SECONDS) {
            return Ok(());
        }
        let secret = context
            .group
            .secret(context.arena, &mut *context.entropy, &[])?;
        let exchange = context.number()?;
        let g_a = secret.public().to_vec();
        self.say(context, Action::AskKey(exchange, g_a), effects)?;
        self.asked = Some(Asked { exchange, secret });
        Ok(())
    }

    /// Новий ключ — робочий, старий — доки співрозмовник не побачить усе, що вже надіслано.
    fn swap_keys(&mut self, now: i64) {
        if let Some(other) = &mut self.other {
            std::mem::swap(&mut self.key, &mut other.key);
            other.until = Some(self.sent);
        }
        self.mark_key(now);
    }

    const fn mark_key(&mut self, now: i64) {
        self.key_count = self.count();
        self.key_time = now;
    }

    const fn count(&self) -> u32 {
        self.sent.saturating_add(self.received)
    }

    fn ask_again<E: Entropy>(
        &mut self,
        context: &mut Context<'_, E>,
        number: u32,
        effects: &mut Vec<Effect>,
    ) -> Result<(), ChatError> {
        // Те, про що вже просили, не просимо вдруге: на кожен пропуск — одне прохання.
        let first = self.received.max(self.asked_to);
        self.asked_to = self.asked_to.max(number.saturating_add(1));
        if first >= number {
            return Ok(());
        }
        let last = number.saturating_sub(1);
        let action = Action::Resend(
            self.wire_count(first, false)?,
            self.wire_count(last, false)?,
        );
        self.say(context, action, effects)
    }

    fn say<E: Entropy>(
        &mut self,
        context: &mut Context<'_, E>,
        action: Action,
        effects: &mut Vec<Effect>,
    ) -> Result<(), ChatError> {
        let id = context.number()?;
        self.write(context, id, Body::Action(id, action), effects)
    }

    fn write<E: Entropy>(
        &mut self,
        context: &mut Context<'_, E>,
        random_id: i64,
        body: Body,
        effects: &mut Vec<Effect>,
    ) -> Result<(), ChatError> {
        let (number, seen) = (self.sent, self.received);
        let service = matches!(body, Body::Action(..));
        let bytes = self.pack(context, &self.key, (number, seen), body)?;
        self.sent = number.checked_add(1).ok_or(ChatError::Broken)?;
        effects.push(Effect::Send(Packet {
            number,
            seen,
            random_id,
            service,
            bytes,
        }));
        Ok(())
    }

    fn pack<E: Entropy>(
        &self,
        context: &mut Context<'_, E>,
        key: &SharedKey,
        (number, seen): (u32, u32),
        body: Body,
    ) -> Result<Vec<u8>, ChatError> {
        let mut random = Layer::random();
        context
            .entropy
            .fill(&mut random)
            .map_err(|_| ChatError::Memory)?;
        let layer = Layer {
            layer: self.layer(),
            seen: self.wire_count(seen, false)?,
            number: self.wire_count(number, true)?,
            body,
        };
        let mut bytes = layer.write(&random);
        let packet = cipher::seal(key, self.side, &bytes, &mut *context.entropy);
        kg_secmem::wipe(&mut bytes);
        packet
    }

    /// Номер із бітом сторони: творець чату пише свої непарними, а чужі рахує парними.
    fn wire_count(&self, count: u32, own: bool) -> Result<i32, ChatError> {
        let odd = (self.side == Side::Client) == own;
        let count = i32::try_from(count).ok().and_then(|n| n.checked_mul(2));
        let count = count.and_then(|n| n.checked_add(i32::from(odd)));
        count.ok_or(ChatError::Broken)
    }

    /// Номер від співрозмовника. `own` — рахунок його повідомлень, інакше — наших.
    fn their_count(&self, wire: i32, own: bool) -> Result<u32, ChatError> {
        let odd = (self.side == Side::Server) == own;
        let wire = u32::try_from(wire).map_err(|_| ChatError::Broken)?;
        (wire % 2 == u32::from(odd))
            .then_some(wire / 2)
            .ok_or(ChatError::Broken)
    }

    /// Наш номер, як його назвав співрозмовник у проханні повторити. Біта сторони TDLib тут не
    /// звіряє, тож і ми.
    fn our_count(&self, wire: i32) -> Result<u32, ChatError> {
        let wire = u32::try_from(wire).map_err(|_| ChatError::Broken)?;
        Ok(wire / 2)
    }
}

/// Відбиток першого ключа, з якого малюють картинку для звірки: 36 байтів. Далі ключі міняються, а
/// картинка — ні.
pub fn key_print(key: &SharedKey) -> [u8; 36] {
    let (short, long) = (sha1!(key.expose()), sha256!(key.expose()));
    let mut print = [0; 36];
    let parts = short.iter().take(16).chain(long.iter().take(20));
    for (to, from) in print.iter_mut().zip(parts) {
        *to = *from;
    }
    print
}
