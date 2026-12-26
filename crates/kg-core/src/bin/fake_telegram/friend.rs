//! Співрозмовник у секретному чаті: протокол справжній, той самий `kg-e2e`, що й у ядра. Сервер
//! цього вмісту не бачив би — а тут він розповідає його тому, хто керує.

use grammers_crypto::dh::TELEGRAM_PRIME;
use grammers_tl_types::{Serializable, enums, functions, types};
use kg_crypto::{Entropy, OsEntropy};
use kg_e2e::chat::{
    Action, Chat, ChatError, Context, Effect, FILE_BLOCK, FileKey, FileNote, Kind, Media, Message,
    Span, Style,
};
use kg_e2e::{Group, Secret};
use kg_secmem::Arena;

use crate::files::sum;
use crate::say;
use crate::world::now;

/// Людина, з якою секретний чат: «Оля».
pub const FRIEND: i64 = 5;
const HASH: i64 = 8;
const VERSION: i32 = 3;

pub struct Friend {
    /// Чий акаунт по той бік.
    me: i64,
    arena: Arena,
    group: Group,
    /// Номер чату на сервері й сам чат.
    talk: Option<(i32, Chat)>,
    /// Наше запрошення, на яке ще не відповіли.
    offered: Option<(i32, Secret)>,
    /// Листи до ядра, яких воно ще не підтвердило.
    mail: Vec<(i32, enums::EncryptedMessage)>,
    /// Останній номер листа.
    pub qts: i32,
    /// Новини про самі чати: їх сервер називає за часом.
    news: Vec<(i32, enums::Update)>,
}

impl Friend {
    pub fn new(me: i64) -> Option<Self> {
        Some(Self {
            me,
            arena: Arena::new(64 * 1024).ok()?,
            group: Group::new(VERSION, &TELEGRAM_PRIME, 3).ok()?,
            talk: None,
            offered: None,
            mail: Vec::new(),
            qts: 1,
            news: Vec::new(),
        })
    }

    pub fn config(request: &functions::messages::GetDhConfig) -> Vec<u8> {
        let random = vec![5; usize::try_from(request.random_length).unwrap_or(0)];
        let config: enums::messages::DhConfig = if request.version == VERSION {
            types::messages::DhConfigNotModified { random }.into()
        } else {
            types::messages::DhConfig {
                g: 3,
                p: TELEGRAM_PRIME.to_vec(),
                version: VERSION,
                random,
            }
            .into()
        };
        config.to_bytes()
    }

    /// Ядро запросило нас: погоджуємось одразу. Відповідь йому і новина для всіх.
    pub fn asked(&mut self, id: i32, g_a: &[u8]) -> Option<(Vec<u8>, enums::Update)> {
        let ours = self.group.secret(&self.arena, &mut OsEntropy, &[]).ok()?;
        let g_b = ours.public().to_vec();
        let key = ours.agree(&self.group, &self.arena, g_a).ok()?;
        let key_fingerprint = key.fingerprint();
        self.talk = Some((id, Chat::new(key, false, now().into())));
        say(&format!("secret {id}"));
        let waiting = types::EncryptedChatWaiting {
            id,
            access_hash: HASH,
            date: now(),
            admin_id: self.me,
            participant_id: FRIEND,
        };
        let ready = types::EncryptedChat {
            id,
            access_hash: HASH,
            date: now(),
            admin_id: self.me,
            participant_id: FRIEND,
            g_a_or_b: g_b,
            key_fingerprint,
        };
        let waiting = enums::EncryptedChat::from(waiting).to_bytes();
        Some((waiting, self.tell(ready.into())))
    }

    /// Запрошуємо самі.
    pub fn invite(&mut self, id: i32) -> Option<enums::Update> {
        let ours = self.group.secret(&self.arena, &mut OsEntropy, &[]).ok()?;
        let chat = types::EncryptedChatRequested {
            folder_id: None,
            id,
            access_hash: HASH,
            date: now(),
            admin_id: FRIEND,
            participant_id: self.me,
            g_a: ours.public().to_vec(),
        };
        self.offered = Some((id, ours));
        Some(self.tell(chat.into()))
    }

    /// Ядро прийняло запрошення.
    pub fn accepted(&mut self, id: i32, g_b: &[u8], key_fingerprint: i64) -> Option<Vec<u8>> {
        let (_, ours) = self.offered.take_if(|(own, _)| *own == id)?;
        let g_a_or_b = ours.public().to_vec();
        let key = ours.agree(&self.group, &self.arena, g_b).ok()?;
        if key.fingerprint() != key_fingerprint {
            return None;
        }
        self.talk = Some((id, Chat::new(key, true, now().into())));
        say(&format!("secret {id}"));
        let ready = types::EncryptedChat {
            id,
            access_hash: HASH,
            date: now(),
            admin_id: FRIEND,
            participant_id: self.me,
            g_a_or_b,
            key_fingerprint,
        };
        Some(enums::EncryptedChat::from(ready).to_bytes())
    }

    fn tell(&mut self, chat: enums::EncryptedChat) -> enums::Update {
        let date = now();
        let update: enums::Update = types::UpdateEncryption { chat, date }.into();
        self.news.push((date, update.clone()));
        update
    }

    /// Що сервер ще пам'ятає після цього номера й часу.
    pub fn since(&self, qts: i32, date: i32) -> (Vec<enums::EncryptedMessage>, Vec<enums::Update>) {
        let mail = self.mail.iter().filter(|(own, _)| *own > qts);
        let news = self.news.iter().filter(|(when, _)| *when >= date);
        (
            mail.map(|(_, message)| message.clone()).collect(),
            news.map(|(_, update)| update.clone()).collect(),
        )
    }

    /// Підтверджене сервер видаляє назавжди.
    pub fn received(&mut self, qts: i32) {
        self.mail.retain(|(own, _)| *own > qts);
        say(&format!("forgot {qts} {}", self.mail.len()));
    }

    /// Пишемо ядру. Оновлення з листами, по одному на лист.
    /// `ttl` — скільки секунд жити після прочитання; 0 — без таймера.
    pub fn whisper(&mut self, text: &str, ttl: i32) -> Option<Vec<enums::Update>> {
        self.tell_with(text, ttl, Media::None, enums::EncryptedFile::Empty)
    }

    /// Те саме з файлом, який уже на сервері.
    pub fn hand(
        &mut self,
        note: FileNote,
        ttl: i32,
        file: enums::EncryptedFile,
    ) -> Option<Vec<enums::Update>> {
        self.tell_with("", ttl, Media::File(Box::new(note)), file)
    }

    fn tell_with(
        &mut self,
        text: &str,
        ttl: i32,
        media: Media,
        file: enums::EncryptedFile,
    ) -> Option<Vec<enums::Update>> {
        let message = Message {
            random_id: random()?,
            ttl,
            text: text.to_owned(),
            spans: spoken(text),
            media,
            reply_to: None,
        };
        let done = self.with(|chat, context| chat.send(context, message))?;
        Some(self.carry_out(done, file, None))
    }

    /// Ядро написало нам; `file` — шифротекст файла, який приїхав разом.
    pub fn heard(&mut self, packet: &[u8], file: Option<Vec<u8>>) -> Option<Vec<enums::Update>> {
        let done = self.with(|chat, context| chat.receive(context, packet))?;
        Some(self.carry_out(done, enums::EncryptedFile::Empty, file))
    }

    fn with(
        &mut self,
        act: impl FnOnce(&mut Chat, &mut Context<'_, OsEntropy>) -> Result<Vec<Effect>, ChatError>,
    ) -> Option<Vec<Effect>> {
        let (_, chat) = self.talk.as_mut()?;
        let mut context = Context {
            group: &self.group,
            arena: &self.arena,
            entropy: &mut OsEntropy,
            now: now().into(),
        };
        act(chat, &mut context).ok()
    }

    fn carry_out(
        &mut self,
        effects: Vec<Effect>,
        file: enums::EncryptedFile,
        mut came: Option<Vec<u8>>,
    ) -> Vec<enums::Update> {
        let Some(chat_id) = self.talk.as_ref().map(|(id, _)| *id) else {
            return Vec::new();
        };
        let mut updates = Vec::new();
        for effect in effects {
            match effect {
                Effect::Send(packet) => {
                    let (random_id, date, bytes) = (packet.random_id, now(), packet.bytes);
                    let message: enums::EncryptedMessage = if packet.service {
                        types::EncryptedMessageService {
                            random_id,
                            chat_id,
                            date,
                            bytes,
                        }
                        .into()
                    } else {
                        types::EncryptedMessage {
                            random_id,
                            chat_id,
                            date,
                            bytes,
                            file: file.clone(),
                        }
                        .into()
                    };
                    self.qts = self.qts.saturating_add(1);
                    let qts = self.qts;
                    self.mail.push((qts, message.clone()));
                    updates.push(types::UpdateNewEncryptedMessage { message, qts }.into());
                }
                Effect::Message(message) => {
                    say(&format!("heard {}", message.text));
                    if !message.spans.is_empty() {
                        say(&format!("heard-marks {}", message.spans.len()));
                    }
                    if let (Media::File(note), Some(sealed)) = (message.media, came.take()) {
                        opened(*note, sealed);
                    }
                }
                Effect::Action(_, Action::Read(randoms)) => {
                    say(&format!("heard-opened {}", randoms.len()));
                }
                // Повторювати й чекати на чергу тут нема чого: ядро й сервер — на одній петлі.
                _ => {}
            }
        }
        updates
    }
}

/// Файл від ядра, відкритий ключем із повідомлення.
fn opened(note: FileNote, mut bytes: Vec<u8>) {
    let mut key = note.key;
    let done = key.open(&mut bytes);
    bytes.truncate(usize::try_from(note.size).unwrap_or(0));
    let kind = match note.kind {
        Kind::Photo => "photo",
        Kind::Voice => "voice",
        Kind::File => "file",
        _ => "other",
    };
    let (len, sum) = (bytes.len(), sum(&bytes));
    let (seconds, wave, name) = (note.seconds, note.wave.len(), note.name);
    if done {
        say(&format!(
            "heard-file {kind} {len} {sum:016x} {seconds} {wave} {name}"
        ));
    } else {
        say("heard-file broken");
    }
}

/// Файл для ядра: `<voice:секунди|photo:сторони|film|round:сторони:секунди|file> <шлях>`. Що в ньому, шифротекст
/// і відбиток ключа.
pub fn sealed(line: &str) -> Option<(FileNote, Vec<u8>, i32)> {
    let (what, path) = line.split_once(' ')?;
    let mut parts = what.split(':');
    let (kind, mime) = match parts.next()? {
        "voice" => (Kind::Voice, "audio/ogg"),
        "photo" => (Kind::Photo, "image/jpeg"),
        "film" => (Kind::Video, "video/mp4"),
        "round" => (Kind::Round, "video/mp4"),
        "file" => (Kind::File, "application/octet-stream"),
        _ => return None,
    };
    let sides = if matches!(kind, Kind::Photo | Kind::Video | Kind::Round) {
        let (w, h) = parts.next()?.split_once('x')?;
        (w.parse().ok()?, h.parse().ok()?)
    } else {
        (0, 0)
    };
    let seconds = parts.next().map_or(Some(0), |s| s.parse().ok())?;
    let mut bytes = std::fs::read(path).ok()?;
    let key = FileKey::new(&mut OsEntropy).ok()?;
    let note = FileNote {
        kind,
        size: i64::try_from(bytes.len()).ok()?,
        key: key.clone(),
        name: path.rsplit('/').next()?.to_owned(),
        mime: mime.to_owned(),
        sides,
        seconds,
        wave: if kind == Kind::Voice {
            vec![0x55; 63]
        } else {
            Vec::new()
        },
        thumb: Vec::new(),
    };
    bytes.resize(bytes.len().next_multiple_of(FILE_BLOCK), 0x5a);
    let fingerprint = key.fingerprint();
    let mut key = key;
    key.seal(&mut bytes).then_some((note, bytes, fingerprint))
}

fn random() -> Option<i64> {
    let mut bytes = [0; 8];
    OsEntropy.fill(&mut bytes).ok()?;
    Some(i64::from_le_bytes(bytes))
}

/// Слово в зірочках «Оля» пише жирним; самі зірочки лишаються.
fn spoken(text: &str) -> Vec<Span> {
    let mut parts = text.splitn(3, '*');
    let (Some(before), Some(word), Some(_)) = (parts.next(), parts.next(), parts.next()) else {
        return Vec::new();
    };
    let units = |text: &str| i32::try_from(text.encode_utf16().count()).unwrap_or(0);
    vec![Span {
        style: Style::Bold,
        start: units(before) + 1,
        len: units(word),
    }]
}
