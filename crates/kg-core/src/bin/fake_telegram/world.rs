//! Вигаданий акаунт: чати, повідомлення, номери подій (`pts`) і відповіді на запити ядра.

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{SystemTime, UNIX_EPOCH};

use grammers_tl_types::{Deserializable, Identifiable, Serializable, enums, functions, types};

use crate::files::{Files, HOME, Media};
use crate::friend::{self, Friend};
use crate::say;

mod act;
mod duty;
mod reach;
mod scene;
mod stock;
mod talk;

use self::act::{Acts, ChatActs};
use self::duty::{ChatDuty, Duty};
use self::reach::Reach;
use self::scene::Scenery;
use self::stock::Stock;
use self::talk::{ChatTalk, LetterTalk};

/// Каналам передує `-100`, як у Bot API: так їх зве й ядро.
const CHANNELS: i64 = -1_000_000_000_000;
const DAY: i32 = 86_400;
/// Номер чужого альбому; своїм номер дає перше число.
const ALBUM: i64 = 555;

#[derive(Clone)]
pub enum Push {
    /// Оновлення, яких ніхто не просив.
    Updates(Vec<u8>),
    /// Відповідь на запит із цим номером.
    Reply(i64, Vec<u8>),
    /// Обірвати з'єднання.
    Drop,
}

pub struct Refusal {
    pub code: i32,
    pub name: String,
}

pub type Answer = Result<Vec<u8>, Refusal>;
pub type KeyId = [u8; 8];

struct Chat {
    id: i64,
    title: String,
    /// Людина чи супергрупа, а не канал, де пишуть лише адміністратори.
    writes: bool,
    pinned: bool,
    read_in: i32,
    read_out: i32,
    flow: Flow,
    talk: ChatTalk,
    duty: ChatDuty,
    acts: ChatActs,
    /// Номер фото; 0 — фото немає.
    face: i64,
}

struct Letter {
    chat: i64,
    id: i32,
    date: i32,
    out: bool,
    text: String,
    edited: bool,
    reply: Option<i32>,
    media: Option<Media>,
    /// Чи звертаються до власника акаунта.
    mentioned: bool,
    album: Option<i64>,
    /// Голосове вже прослухали.
    heard: bool,
    talk: LetterTalk,
}

/// Що сталося в потоці подій, по одному `pts` на кожну.
#[derive(Default)]
struct Flow {
    log: Vec<Event>,
    last_id: i32,
}

#[derive(Clone)]
struct Event {
    date: i32,
    what: What,
}

#[derive(Clone)]
enum What {
    New {
        chat: i64,
        id: i32,
    },
    Edited {
        chat: i64,
        id: i32,
    },
    Deleted {
        chat: i64,
        id: i32,
    },
    Read {
        chat: i64,
        upto: i32,
    },
    /// Власник прочитав на іншому пристрої.
    ReadThere {
        chat: i64,
        upto: i32,
    },
    Opened {
        id: i32,
    },
    Pinned {
        chat: i64,
        id: i32,
        on: bool,
    },
    Moved {
        chat: i64,
        folder_id: i32,
    },
}

pub struct World {
    /// Чий це акаунт.
    pub me: i64,
    name: &'static str,
    /// Те, що мають почути всі його з'єднання.
    pub pushes: Vec<Push>,
    /// Чий запит саме обробляємо.
    caller: KeyId,
    /// Постійні ключі, якими ввійшли.
    pub trusted: HashSet<KeyId>,
    /// Постійні ключі чужих датацентрів, куди перенесли вхід.
    pub guests: HashMap<KeyId, i32>,
    files: Files,
    chats: Vec<Chat>,
    letters: Vec<Letter>,
    /// Потік людей і груп; у каналів — свої.
    common: Flow,
    /// Випадкове число надісланого → чат і номер.
    randoms: HashMap<i64, (i64, i32)>,
    refusals: VecDeque<(String, Refusal)>,
    /// Секретний чат; `None` — на машині немає заблокованої пам'яті.
    friend: Option<Friend>,
    /// Те, про що ядро дізнається лише з різниці.
    later: Vec<enums::Update>,
    muted: bool,
    too_long: bool,
    folders: Vec<(i32, enums::DialogFilter)>,
    duty: Duty,
    acts: Acts,
    stock: Stock,
    scenery: Scenery,
    reach: Reach,
    /// Інші сесії акаунта: номер і чи не підтверджено.
    devices: Vec<(i64, bool)>,
    /// Чи є хмарний пароль.
    guarded: bool,
    /// Хто бачить «востаннє в мережі», і чи сховано час прочитання.
    seen_by: Vec<enums::PrivacyRule>,
    hides_read: bool,
    /// До якого часу мовчать сповіщення: чат чи `people`, `groups`, `channels`.
    hushed: HashMap<String, i32>,
}

pub fn now() -> i32 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    i32::try_from(now.map_or(0, |now| now.as_secs())).unwrap_or(i32::MAX)
}

/// Об'єкт, у якому немає нічого, крім обов'язкового.
/// Правило, яке надіслав застосунок, — таким, як його віддає сервер. Інших тут не буває.
fn kept_rule(rule: enums::InputPrivacyRule) -> Option<enums::PrivacyRule> {
    use enums::{InputPrivacyRule as In, PrivacyRule as Out};
    Some(match rule {
        In::InputPrivacyValueAllowAll => Out::PrivacyValueAllowAll,
        In::InputPrivacyValueAllowContacts => Out::PrivacyValueAllowContacts,
        In::InputPrivacyValueDisallowAll => Out::PrivacyValueDisallowAll,
        In::InputPrivacyValueDisallowUsers(own) => {
            let known = own.users.into_iter().map(|user| match user {
                enums::InputUser::User(user) if user.access_hash == hash(user.user_id) => {
                    Some(user.user_id)
                }
                _ => None,
            });
            let users = known.collect::<Option<_>>()?;
            types::PrivacyValueDisallowUsers { users }.into()
        }
        _ => return None,
    })
}

fn blank<T: Deserializable>(parts: &[&[u8]]) -> Option<T> {
    T::from_bytes(&parts.concat()).ok()
}

/// Запит виду `R`, якщо це він.
pub fn parse<R: Identifiable + Deserializable>(body: &[u8]) -> Option<R> {
    let body = body.strip_prefix(&R::CONSTRUCTOR_ID.to_le_bytes())?;
    R::from_bytes(body).ok()
}

pub fn refuse(code: i32, name: &str) -> Answer {
    let name = name.to_owned();
    Err(Refusal { code, name })
}

const fn is_channel(chat: i64) -> bool {
    chat <= CHANNELS
}

const fn channel_id(chat: i64) -> i64 {
    CHANNELS.saturating_sub(chat)
}

const fn hash(id: i64) -> i64 {
    id.saturating_mul(7).saturating_add(1)
}

fn peer(chat: i64) -> enums::Peer {
    if is_channel(chat) {
        let channel_id = channel_id(chat);
        types::PeerChannel { channel_id }.into()
    } else if chat < 0 {
        let chat_id = chat.saturating_neg();
        types::PeerChat { chat_id }.into()
    } else {
        types::PeerUser { user_id: chat }.into()
    }
}

/// Номер чату, якщо ядро знає його `access_hash`.
pub fn number(peer: &enums::InputPeer) -> Option<i64> {
    match peer {
        enums::InputPeer::User(p) => (p.access_hash == hash(p.user_id)).then_some(p.user_id),
        enums::InputPeer::Chat(p) => Some(p.chat_id.saturating_neg()),
        enums::InputPeer::Channel(p) => {
            let known = p.access_hash == hash(p.channel_id);
            known.then(|| CHANNELS.saturating_sub(p.channel_id))
        }
        _ => None,
    }
}

fn channel_number(channel: &enums::InputChannel) -> Option<i64> {
    match channel {
        enums::InputChannel::Channel(c) => {
            let known = c.access_hash == hash(c.channel_id);
            known.then(|| CHANNELS.saturating_sub(c.channel_id))
        }
        _ => None,
    }
}

/// Фото людини; 0 — немає.
fn portrait(photo_id: i64) -> Option<enums::UserProfilePhoto> {
    (photo_id != 0).then(|| {
        types::UserProfilePhoto {
            has_video: false,
            personal: false,
            photo_id,
            stripped_thumb: None,
            dc_id: HOME,
        }
        .into()
    })
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    let pairs = text.as_bytes().chunks(2);
    pairs
        .map(|pair| u8::from_str_radix(str::from_utf8(pair).ok()?, 16).ok())
        .collect()
}

impl Flow {
    fn pts(&self) -> i32 {
        // Нуля в справжнього сервера не буває.
        i32::try_from(self.log.len()).map_or(i32::MAX, |len| len.saturating_add(1))
    }

    /// Події після `pts`.
    fn since(&self, pts: i32) -> &[Event] {
        let from = usize::try_from(pts.saturating_sub(1)).unwrap_or(0);
        self.log.get(from..).unwrap_or_default()
    }
}

impl World {
    fn new(me: i64, name: &'static str) -> Self {
        Self {
            me,
            name,
            pushes: Vec::new(),
            caller: [0; 8],
            trusted: HashSet::new(),
            guests: HashMap::new(),
            files: Files::default(),
            chats: Vec::new(),
            letters: Vec::new(),
            common: Flow::default(),
            randoms: HashMap::new(),
            refusals: VecDeque::new(),
            friend: Friend::new(me),
            later: Vec::new(),
            muted: false,
            too_long: false,
            folders: Vec::new(),
            duty: Duty::default(),
            acts: Acts::default(),
            stock: Stock::default(),
            scenery: Scenery::default(),
            reach: Reach::default(),
            devices: vec![(11, false)],
            guarded: false,
            seen_by: vec![enums::PrivacyRule::PrivacyValueAllowAll],
            hides_read: false,
            hushed: HashMap::new(),
        }
    }

    /// Кілька чатів, один із них — із тією самою людиною, що й у першому акаунті.
    pub fn quiet(me: i64, name: &'static str) -> Self {
        let mut world = Self::new(me, name);
        let from = now().saturating_sub(3 * DAY);
        world.settle(200, "Сусід", true, 3, from);
        world.settle(5, "Оля", true, 5, from.saturating_add(DAY));
        world
    }

    /// Чатів — більше, ніж в одній сторінці списку, а в першому — довга історія.
    pub fn crowded() -> Self {
        let mut world = Self::new(7, "Перевірка");
        let from = now().saturating_sub(30 * DAY);
        for id in 0..130 {
            let title = format!("Знайомий {id}");
            world.settle(
                100 + id,
                &title,
                true,
                1 + usize::try_from(id % 3).unwrap_or(0),
                from,
            );
        }
        world.settle(-6, "Родина", true, 40, from.saturating_add(10 * DAY));
        world.settle(
            CHANNELS - 4,
            "Новини",
            false,
            120,
            from.saturating_add(12 * DAY),
        );
        world.settle(
            CHANNELS - 3,
            "Клуб",
            true,
            300,
            from.saturating_add(14 * DAY),
        );
        world.settle(5, "Оля", true, 400, from.saturating_add(20 * DAY));
        if let Some(chat) = world.chat(CHANNELS - 4) {
            chat.pinned = true;
        }
        world
    }

    /// Чат із `count` прочитаними повідомленнями, по одному на годину.
    fn settle(&mut self, id: i64, title: &str, writes: bool, count: usize, from: i32) {
        self.chats.push(Chat {
            id,
            title: title.to_owned(),
            writes,
            pinned: false,
            read_in: 0,
            read_out: 0,
            flow: Flow::default(),
            talk: ChatTalk::default(),
            duty: ChatDuty::default(),
            acts: ChatActs::default(),
            face: 0,
        });
        let mut date = from;
        for n in 1..=count {
            let long = if n % 7 == 0 {
                " Довше речення, щоб рядків було кілька.".repeat(n % 5)
            } else {
                String::new()
            };
            let out = writes && n % 3 == 0;
            let last = self.add(
                id,
                format!("{title}: повідомлення {n}.{long}"),
                out,
                None,
                date,
            );
            date = date.saturating_add(60 * 30);
            if let Some(chat) = self.chat(id) {
                (chat.read_in, chat.read_out) = (last, last);
            }
        }
    }

    fn chat(&mut self, id: i64) -> Option<&mut Chat> {
        self.chats.iter_mut().find(|chat| chat.id == id)
    }

    fn flow(&mut self, chat: i64) -> &mut Flow {
        if !is_channel(chat) {
            return &mut self.common;
        }
        match self.chats.iter_mut().find(|c| c.id == chat) {
            Some(chat) => &mut chat.flow,
            None => &mut self.common,
        }
    }

    fn happen(&mut self, chat: i64, what: What) {
        let date = now();
        self.flow(chat).log.push(Event { date, what });
    }

    fn add(&mut self, chat: i64, text: String, out: bool, reply: Option<i32>, date: i32) -> i32 {
        let flow = self.flow(chat);
        flow.last_id = flow.last_id.saturating_add(1);
        let id = flow.last_id;
        self.letters.push(Letter {
            chat,
            id,
            date,
            out,
            text,
            edited: false,
            reply,
            media: None,
            mentioned: false,
            album: None,
            heard: false,
            talk: LetterTalk::default(),
        });
        self.happen(chat, What::New { chat, id });
        id
    }

    fn letter(&mut self, chat: i64, id: i32) -> Option<&mut Letter> {
        self.letters
            .iter_mut()
            .find(|l| l.chat == chat && l.id == id)
    }

    /// Рядок від того, хто керує; `None` — незрозумілий.
    pub fn command(&mut self, line: &str) -> Option<()> {
        let (command, rest) = line.split_once(' ').unwrap_or((line, ""));
        let (first, rest) = rest.split_once(' ').unwrap_or((rest, ""));
        let chat = first.parse().unwrap_or(0);
        match command {
            // Нове повідомлення; `miss` — те, про яке ядру не сказали.
            "say" | "miss" | "mention" => {
                self.chat(chat)?;
                let id = self.add(chat, rest.to_owned(), false, None, now());
                if command == "mention" {
                    self.letter(chat, id)?.mentioned = true;
                }
                say(&format!("said {chat} {id}"));
                self.push_last(chat, command != "miss");
            }
            "photo" | "file" | "once" => {
                self.chat(chat)?;
                let (ttl, rest) = match command {
                    "once" => rest.split_once(' ')?,
                    _ => ("", rest),
                };
                let media = self.files.put(rest, ttl.parse().ok())?;
                let id = self.add(chat, String::new(), false, None, now());
                self.letter(chat, id)?.media = Some(media);
                say(&format!("said {chat} {id}"));
                self.push_last(chat, true);
            }
            // Чуже: `special <чат> <датацентр> <вид> <сторони чи секунди> <шлях>`.
            "special" => {
                self.chat(chat)?;
                let media = self.files.special(rest)?;
                let id = self.add(chat, String::new(), false, None, now());
                self.letter(chat, id)?.media = Some(media);
                say(&format!("said {chat} {id}"));
                self.push_last(chat, true);
            }
            // Чуже: `album <чат> <скільки> <датацентр> <сторони> <шлях>`.
            "album" => {
                self.chat(chat)?;
                let (count, rest) = rest.split_once(' ')?;
                for _ in 0..count.parse().ok()? {
                    let media = self.files.put(rest, None)?;
                    let id = self.add(chat, String::new(), false, None, now());
                    let letter = self.letter(chat, id)?;
                    (letter.media, letter.album) = (Some(media), Some(ALBUM));
                    say(&format!("said {chat} {id}"));
                    self.push_last(chat, true);
                }
            }
            "expire" => self.files.expire(),
            // Тут перше слово — ще не номер чату.
            "whisper" | "whisper-miss" | "whisper-for" => {
                let (ttl, text) = if command == "whisper-for" {
                    (first.parse().ok()?, rest)
                } else {
                    (0, line.split_once(' ')?.1)
                };
                let friend = self.friend.as_mut()?;
                let updates = friend.whisper(text, ttl)?;
                say(&format!("whispered {}", friend.qts));
                if command != "whisper-miss" {
                    self.push_updates(updates);
                }
            }
            "whisper-file" => {
                let ttl = first.parse().ok()?;
                let (note, bytes, key) = friend::sealed(rest)?;
                let file = self.files.seal(bytes, key)?;
                let friend = self.friend.as_mut()?;
                let updates = friend.hand(note, ttl, file)?;
                say(&format!("whispered {}", friend.qts));
                self.push_updates(updates);
            }
            "invite" => {
                let update = self.friend.as_mut()?.invite(first.parse().ok()?)?;
                self.push_updates(vec![update]);
            }
            "edit" => {
                let (id, text) = rest.split_once(' ')?;
                let id = id.parse().ok()?;
                let letter = self.letter(chat, id)?;
                text.clone_into(&mut letter.text);
                letter.edited = true;
                self.happen(chat, What::Edited { chat, id });
                self.push_last(chat, true);
            }
            "remove" => {
                self.remove(chat, rest.parse().ok()?)?;
                self.push_last(chat, true);
            }
            // Вимкнути сповіщення до вказаного часу; «-» — забути власне налаштування чату.
            "hush" => {
                let until = rest.parse().ok();
                let mut raw: types::PeerNotifySettings = blank(&[&[0; 4]])?;
                raw.mute_until = until;
                match until {
                    Some(until) => self.hushed.insert(first.to_owned(), until),
                    None => self.hushed.remove(first),
                };
                let peer = match first {
                    "people" => enums::NotifyPeer::NotifyUsers,
                    "groups" => enums::NotifyPeer::NotifyChats,
                    "channels" => enums::NotifyPeer::NotifyBroadcasts,
                    _ => types::NotifyPeer { peer: peer(chat) }.into(),
                };
                let notify_settings = raw.into();
                let update = types::UpdateNotifySettings {
                    peer,
                    notify_settings,
                };
                self.push_updates(vec![update.into()]);
            }
            "read-there" => {
                let upto = self.top(chat)?.id;
                self.chat(chat)?.read_in = upto;
                self.happen(chat, What::ReadThere { chat, upto });
                self.push_last(chat, true);
            }
            // Співрозмовник прочитав.
            "seen" => {
                let upto = rest.parse().ok()?;
                self.chat(chat)?.read_out = upto;
                self.happen(chat, What::Read { chat, upto });
                self.push_last(chat, true);
            }
            // Співрозмовник відкрив одноразове: на сервері його більше немає.
            "viewed" => {
                let id = rest.parse().ok()?;
                let letter = self.letter(chat, id).filter(|letter| letter.out)?;
                match letter.media.as_mut()? {
                    media if media.is_once() => media.open(),
                    _ => letter.heard = true,
                }
                self.happen(chat, What::Opened { id });
                self.push_last(chat, true);
            }
            "drop" => self.pushes.push(Push::Drop),
            "mute" => self.muted = first != "off",
            // Відмовити на наступний запит `first`, як каже `rest`: «420 FLOOD_WAIT_3». Код 0 —
            // обірвати з'єднання замість відповіді: «0 CUT».
            "refuse" => {
                let (code, name) = rest.split_once(' ')?;
                let (code, name) = (code.parse().ok()?, name.to_owned());
                let refusal = Refusal { code, name };
                self.refusals.push_back((first.to_owned(), refusal));
            }
            "rename" => rest.clone_into(&mut self.chat(chat)?.title),
            // Нове фото чату чи людини: `face <чат> <номер> <шлях>`; номер 0 — фото прибрали.
            "face" => {
                let (photo, path) = rest.split_once(' ').unwrap_or((rest, ""));
                let photo = photo.parse().ok()?;
                if photo != 0 {
                    self.files.face(chat, photo, std::fs::read(path).ok()?);
                }
                if chat == self.me {
                    self.scenery.face = photo;
                } else {
                    self.chat(chat)?.face = photo;
                }
            }
            // Дзвінки: відповідь на `phone <номер> <запит>` і оновлення, обидва — байтами.
            "reply" => {
                let (id, answer) = (first.parse().ok()?, unhex(rest)?);
                self.pushes.push(Push::Reply(id, answer));
            }
            "update" => {
                let update = enums::Update::from_bytes(&unhex(first)?).ok()?;
                let body = self.updates(vec![update]).to_bytes();
                self.pushes.push(Push::Updates(body));
            }
            "later" => {
                let update = enums::Update::from_bytes(&unhex(first)?).ok()?;
                self.later.push(update);
            }
            "too-long" => self.too_long = true,
            // Хтось увійшов в акаунт з іншого пристрою; `quiet` — оновлення про це загубилось.
            "intrude" => {
                self.devices.push((chat, true));
                if rest == "quiet" {
                    return Some(());
                }
                let update = types::UpdateNewAuthorization {
                    unconfirmed: true,
                    hash: chat,
                    date: Some(now()),
                    device: Some("Чужий".to_owned()),
                    // Дата, пристрій і місце — під одним прапорцем: або всі, або жодного.
                    location: Some("Київ".to_owned()),
                };
                self.push_updates(vec![update.into()]);
            }
            "guard" => self.guarded = first != "off",
            // Виняток, заданий в іншому застосунку.
            "hide-from" => {
                let users = vec![chat];
                self.seen_by
                    .insert(0, types::PrivacyValueDisallowUsers { users }.into());
                say("hidden");
            }
            // Сеанс завершили з іншого пристрою.
            "revoke" => self.trusted.clear(),
            "notice" => self.notice(line.split_once(' ')?.1),
            _ => {
                return self
                    .talk_command(command, chat, rest)
                    .or_else(|| self.duty_command(command, chat, rest))
                    .or_else(|| self.act_command(command, chat, rest))
                    .or_else(|| self.scene_command(command, chat, rest))
                    .or_else(|| self.stock_command(command, first, rest))
                    .or_else(|| self.reach_command(command, first, rest));
            }
        }
        Some(())
    }

    fn remove(&mut self, chat: i64, id: i32) -> Option<()> {
        self.letter(chat, id)?;
        self.letters.retain(|l| l.chat != chat || l.id != id);
        self.happen(chat, What::Deleted { chat, id });
        Some(())
    }

    fn push_updates(&mut self, updates: Vec<enums::Update>) {
        if !updates.is_empty() {
            let body = self.updates(updates).to_bytes();
            self.pushes.push(Push::Updates(body));
        }
    }

    /// Каже ядру про останню подію в потоці цього чату.
    fn push_last(&mut self, chat: i64, aloud: bool) {
        if let Some(update) = self.last_update(chat).filter(|_| aloud) {
            self.push_updates(vec![update]);
        }
    }

    fn last_update(&mut self, chat: i64) -> Option<enums::Update> {
        let flow = self.flow(chat);
        let (pts, event) = (flow.pts(), flow.log.last()?.clone());
        self.update(&event, pts)
    }

    fn update(&self, event: &Event, pts: i32) -> Option<enums::Update> {
        let pts_count = 1;
        Some(match event.what {
            What::New { chat, id } => {
                let message = self.raw(chat, id)?;
                if is_channel(chat) {
                    types::UpdateNewChannelMessage {
                        message,
                        pts,
                        pts_count,
                    }
                    .into()
                } else {
                    types::UpdateNewMessage {
                        message,
                        pts,
                        pts_count,
                    }
                    .into()
                }
            }
            What::Edited { chat, id } => {
                let message = self.raw(chat, id)?;
                if is_channel(chat) {
                    types::UpdateEditChannelMessage {
                        message,
                        pts,
                        pts_count,
                    }
                    .into()
                } else {
                    types::UpdateEditMessage {
                        message,
                        pts,
                        pts_count,
                    }
                    .into()
                }
            }
            What::Deleted { chat, id } => {
                let messages = vec![id];
                if is_channel(chat) {
                    let channel_id = channel_id(chat);
                    types::UpdateDeleteChannelMessages {
                        channel_id,
                        messages,
                        pts,
                        pts_count,
                    }
                    .into()
                } else {
                    types::UpdateDeleteMessages {
                        messages,
                        pts,
                        pts_count,
                    }
                    .into()
                }
            }
            What::Read { chat, upto: max_id } => types::UpdateReadHistoryOutbox {
                peer: peer(chat),
                max_id,
                pts,
                pts_count,
            }
            .into(),
            What::ReadThere { chat, upto: max_id } => {
                let mut update: types::UpdateReadHistoryInbox = blank(&[
                    &[0; 4],
                    &peer(chat).to_bytes(),
                    &max_id.to_le_bytes(),
                    &[0; 4],
                    &pts.to_le_bytes(),
                    &pts_count.to_le_bytes(),
                ])?;
                update.still_unread_count = 0;
                update.into()
            }
            What::Opened { id } => types::UpdateReadMessagesContents {
                messages: vec![id],
                pts,
                pts_count,
                date: Some(event.date),
            }
            .into(),
            ref what @ (What::Pinned { .. } | What::Moved { .. }) => Self::talk_update(what, pts)?,
        })
    }

    fn updates(&self, updates: Vec<enums::Update>) -> enums::Updates {
        types::Updates {
            updates,
            users: self.users(),
            chats: self.groups(),
            date: now(),
            seq: 0,
        }
        .into()
    }

    fn raw(&self, chat: i64, id: i32) -> Option<enums::Message> {
        let letter = self.letters.iter().find(|l| l.chat == chat && l.id == id)?;
        if let Some(service) = self.service(letter) {
            return Some(service);
        }
        let mut raw: types::Message = blank(&[
            &[0; 8],
            &id.to_le_bytes(),
            &peer(chat).to_bytes(),
            &letter.date.to_le_bytes(),
            &letter.text.to_bytes(),
        ])?;
        raw.out = letter.out;
        raw.mentioned = letter.mentioned;
        raw.post = is_channel(chat) && !self.chats.iter().any(|c| c.id == chat && c.writes);
        if letter.out {
            raw.from_id = Some(peer(self.me));
        } else if chat < 0 && !raw.post {
            raw.from_id = Some(peer(5));
        }
        raw.media = letter.media.and_then(|media| self.files.show(media));
        let voice = letter.media.is_some_and(|media| self.files.is_voice(media));
        raw.media_unread = (voice || letter.mentioned) && !letter.heard;
        raw.grouped_id = letter.album;
        raw.edit_date = letter.edited.then(now);
        if let Some(to) = letter.reply {
            let mut header: types::MessageReplyHeader = blank(&[&[0; 4]])?;
            header.reply_to_msg_id = Some(to);
            raw.reply_to = Some(header.into());
        }
        self.dress(&mut raw, letter)?;
        self.adorn(&mut raw, letter)?;
        self.arm(&mut raw, letter)?;
        Some(raw.into())
    }

    fn me(&self) -> Option<enums::User> {
        let mut user: types::User = blank(&[&[0; 8], &self.me.to_le_bytes()])?;
        user.is_self = true;
        user.premium = self.duty.premium;
        user.access_hash = Some(hash(self.me));
        user.first_name = Some(self.name.to_owned());
        // Свій номер сервер каже завжди: ним людина ділиться з ботом.
        user.phone = Some("380000000000".to_owned());
        user.photo = portrait(self.scenery.face);
        Some(user.into())
    }

    fn users(&self) -> Vec<enums::User> {
        let other = |chat: &&Chat| chat.id > 0 && chat.id != self.me;
        let people = self.chats.iter().filter(other);
        let people = people.filter_map(|chat| {
            let mut user: types::User = blank(&[&[0; 8], &chat.id.to_le_bytes()])?;
            user.access_hash = Some(hash(chat.id));
            user.first_name = Some(chat.title.clone());
            user.contact = !chat.duty.bot;
            if chat.duty.bot {
                (user.bot, user.bot_business) = (true, true);
                user.bot_info_version = Some(1);
            }
            self.arm_user(&mut user);
            user.scam = chat.duty.scam;
            user.photo = portrait(chat.face);
            user.status = self.status(chat.id);
            user.username.clone_from(&chat.talk.name);
            Some(user.into())
        });
        people.chain(self.me()).collect()
    }

    fn groups(&self) -> Vec<enums::Chat> {
        let group = |chat: &Chat| {
            let title = chat.title.to_bytes();
            let photo = types::ChatPhoto {
                has_video: false,
                photo_id: chat.face,
                stripped_thumb: None,
                dc_id: HOME,
            };
            let photo = match chat.face {
                0 => enums::ChatPhoto::Empty.to_bytes(),
                _ => enums::ChatPhoto::Photo(photo).to_bytes(),
            };
            if !is_channel(chat.id) {
                let id = chat.id.saturating_neg().to_le_bytes();
                let raw = [&[0; 4][..], &id, &title, &photo, &[0; 12]];
                return blank::<types::Chat>(&raw).map(Into::into);
            }
            let id = channel_id(chat.id);
            let raw = [&[0; 8][..], &id.to_le_bytes(), &title, &photo, &[0; 4]];
            let mut channel: types::Channel = blank(&raw)?;
            channel.access_hash = Some(hash(id));
            channel.megagroup = chat.writes;
            channel.broadcast = !chat.writes;
            channel.creator = chat.talk.forum || chat.acts.owned;
            channel.forum = chat.talk.forum;
            channel.left = chat.talk.away;
            channel.username.clone_from(&chat.talk.name);
            Some(channel.into())
        };
        self.chats
            .iter()
            .filter(|chat| chat.id < 0)
            .filter_map(group)
            .collect()
    }

    /// Відповідь тому, хто ввійшов цим постійним ключем. `None` — сервер мовчить.
    pub fn answer(&mut self, permanent: KeyId, body: &[u8]) -> Option<Answer> {
        self.caller = permanent;
        if let Some((_, answer)) = self.aside(body) {
            return (!self.muted).then_some(answer);
        }
        if let Some(answer) = self.file(permanent, body) {
            return (!self.muted).then_some(answer);
        }
        let (name, answer) = self
            .account(body)
            .unwrap_or(("unknown", refuse(400, "METHOD_INVALID")));
        (!self.muted || name == "bye").then_some(answer)
    }

    pub fn welcome(&self) -> Answer {
        let Some(user) = self.me() else {
            return refuse(500, "NO_USER");
        };
        let done: enums::auth::Authorization = types::auth::Authorization {
            setup_password_required: false,
            otherwise_relogin_days: None,
            tmp_sessions: None,
            future_auth_token: None,
            user,
        }
        .into();
        Ok(done.to_bytes())
    }

    fn privacy(&self) -> enums::account::PrivacyRules {
        types::account::PrivacyRules {
            rules: self.seen_by.clone(),
            chats: Vec::new(),
            users: self.users(),
        }
        .into()
    }

    /// Крім прочитання, людина змінила ще дещо — в іншому застосунку.
    fn settings(&self) -> enums::GlobalPrivacySettings {
        types::GlobalPrivacySettings {
            archive_and_mute_new_noncontact_peers: true,
            keep_archived_unmuted: false,
            keep_archived_folders: true,
            hide_read_marks: self.hides_read,
            new_noncontact_peers_require_premium: false,
            display_gifts_button: false,
            noncontact_peers_paid_stars: Some(5),
            disallowed_gifts: None,
        }
        .into()
    }

    /// Цей пристрій і решта.
    fn sessions_of_the_account(&self) -> enums::account::Authorizations {
        let session = |hash, current, unconfirmed| {
            types::Authorization {
                current,
                official_app: false,
                password_pending: false,
                encrypted_requests_disabled: false,
                call_requests_disabled: false,
                unconfirmed,
                sim_bind_primary: false,
                hash,
                device_model: format!("Пристрій {hash}"),
                platform: "Linux".to_owned(),
                system_version: String::new(),
                api_id: 1,
                app_name: "Kilogram".to_owned(),
                app_version: "0.1".to_owned(),
                date_created: now(),
                date_active: now(),
                ip: "192.0.2.7".to_owned(),
                country: "Україна".to_owned(),
                region: "Київ".to_owned(),
            }
            .into()
        };
        let others = self
            .devices
            .iter()
            .map(|(id, new)| session(*id, false, *new));
        types::account::Authorizations {
            authorization_ttl_days: 180,
            authorizations: std::iter::once(session(0, true, false))
                .chain(others)
                .collect(),
        }
        .into()
    }

    pub fn is_about_files(body: &[u8]) -> bool {
        let kinds = [
            functions::upload::GetFile::CONSTRUCTOR_ID,
            functions::upload::SaveFilePart::CONSTRUCTOR_ID,
            functions::upload::SaveBigFilePart::CONSTRUCTOR_ID,
        ];
        kinds
            .iter()
            .any(|kind| body.starts_with(&kind.to_le_bytes()))
    }

    /// Ці запити веде той, хто керує сервером. Групу ключа питають і секретні чати, тож її сервер
    /// каже сам.
    pub fn is_about_calls(body: &[u8]) -> bool {
        let kinds = [
            functions::phone::RequestCall::CONSTRUCTOR_ID,
            functions::phone::ReceivedCall::CONSTRUCTOR_ID,
            functions::phone::AcceptCall::CONSTRUCTOR_ID,
            functions::phone::ConfirmCall::CONSTRUCTOR_ID,
            functions::phone::SendSignalingData::CONSTRUCTOR_ID,
            functions::phone::DiscardCall::CONSTRUCTOR_ID,
        ];
        kinds
            .iter()
            .any(|kind| body.starts_with(&kind.to_le_bytes()))
    }

    /// Запит про файли: на них відповідає й чужий датацентр.
    fn file(&mut self, permanent: KeyId, body: &[u8]) -> Option<Answer> {
        let dc = self.guests.get(&permanent).copied().unwrap_or(HOME);
        if let Some(request) = parse::<functions::upload::GetFile>(body) {
            let refused = self.refused("get");
            return Some(refused.unwrap_or_else(|| self.files.get(&request, dc)));
        }
        if let Some(r) = parse::<functions::upload::SaveFilePart>(body) {
            let refused = self.refused("save");
            return Some(
                refused.unwrap_or_else(|| self.files.save(r.file_id, r.file_part, r.bytes)),
            );
        }
        if let Some(r) = parse::<functions::upload::SaveBigFilePart>(body) {
            let refused = self.refused("save");
            return Some(
                refused.unwrap_or_else(|| self.files.save(r.file_id, r.file_part, r.bytes)),
            );
        }
        if let Some(request) = parse::<functions::messages::UploadMedia>(body) {
            let refused = self.refused("upload");
            return Some(refused.unwrap_or_else(|| self.files.upload(&request.media)));
        }
        if let Some(request) = parse::<functions::messages::SendMultiMedia>(body) {
            let refused = self.refused("send-album");
            return Some(refused.unwrap_or_else(|| self.album(&request)));
        }
        // Опитування, місце й контакт — теж «медіа», але без файла: їх беруть `duty` і `reach`.
        if let Some(request) = parse::<functions::messages::SendMedia>(body)
            && !matches!(
                request.media,
                enums::InputMedia::Poll(_)
                    | enums::InputMedia::GeoPoint(_)
                    | enums::InputMedia::Contact(_)
            )
        {
            if let Some(refusal) = self.refused("send") {
                return Some(refusal);
            }
            let sent = Sent {
                peer: &request.peer,
                reply: request.reply_to.as_ref(),
                random_id: request.random_id,
                text: &request.message,
                entities: request.entities.as_ref(),
                silent: request.silent,
            };
            // Те саме число вдруге: файла вже немає, але й не треба.
            let media = match self.randoms.contains_key(&request.random_id) {
                true => None,
                false => match self.files.send(&request.media) {
                    Ok(media) => Some(media),
                    Err(refusal) => return Some(refusal),
                },
            };
            if let Some(date) = request.schedule_date {
                let made = self.postpone(&sent, media, None, date);
                let made = made.map(|made| self.updates(made).to_bytes());
                return Some(made.map_or_else(|| refuse(400, "PEER_ID_INVALID"), Ok));
            }
            let sent = self.send(&sent, media);
            return Some(sent.map_or_else(|| refuse(400, "PEER_ID_INVALID"), Ok));
        }
        None
    }

    /// Чи сказано відмовити на цей запит.
    pub fn refused(&mut self, name: &str) -> Option<Answer> {
        let place = self.refusals.iter().position(|(what, _)| what == name)?;
        self.refusals.remove(place).map(|(_, refusal)| Err(refusal))
    }

    /// Відповідь на запит виду `R`, якщо це він; `None` від `handle` — такого чату немає.
    fn on<R: Identifiable + Deserializable>(
        &mut self,
        name: &'static str,
        body: &[u8],
        handle: fn(&mut Self, R) -> Option<Vec<u8>>,
    ) -> Option<(&'static str, Answer)> {
        let request = parse::<R>(body)?;
        let answer = if let Some(refusal) = self.refused(name) {
            say(&format!("refused {name}"));
            refusal
        } else {
            handle(self, request).map_or_else(|| refuse(400, "PEER_ID_INVALID"), Ok)
        };
        Some((name, answer))
    }

    /// Запит того, хто ввійшов: як він зветься й що на нього відповісти.
    fn account(&mut self, body: &[u8]) -> Option<(&'static str, Answer)> {
        macro_rules! on {
            ($name:literal, $kind:ty, $handle:expr) => {
                if let Some(done) = self.on::<$kind>($name, body, $handle) {
                    return Some(done);
                }
            };
        }
        on!("log-out", functions::auth::LogOut, |world, _| {
            say("log-out");
            // Лише цей пристрій: решта сесій акаунта живуть далі.
            world.trusted.remove(&world.caller);
            let nothing = types::auth::LoggedOut {
                future_auth_token: None,
            };
            Some(enums::auth::LoggedOut::Out(nothing).to_bytes())
        });
        on!(
            "end-others",
            functions::auth::ResetAuthorizations,
            |world, _| {
                say("ended others");
                world.devices.clear();
                Some(true.to_bytes())
            }
        );
        on!(
            "devices",
            functions::account::GetAuthorizations,
            |world, _| Some(world.sessions_of_the_account().to_bytes())
        );
        on!(
            "end-device",
            functions::account::ResetAuthorization,
            |world, request| {
                let before = world.devices.len();
                world.devices.retain(|(id, _)| *id != request.hash);
                say(&format!("ended {}", request.hash));
                (world.devices.len() < before).then(|| true.to_bytes())
            }
        );
        on!(
            "confirm-device",
            functions::account::ChangeAuthorizationSettings,
            |world, request| {
                let mut devices = world.devices.iter_mut();
                let (_, unconfirmed) = devices.find(|(id, _)| *id == request.hash)?;
                *unconfirmed = !request.confirmed;
                say(&format!("confirmed {}", request.hash));
                Some(true.to_bytes())
            }
        );
        on!("two-factor", functions::account::GetPassword, |world, _| {
            let algo = enums::PasswordKdfAlgo::Unknown.to_bytes();
            let secure = enums::SecurePasswordKdfAlgo::Unknown.to_bytes();
            let salt = Vec::<u8>::new().to_bytes();
            let mut state: types::account::Password = blank(&[&[0; 4], &algo, &secure, &salt])?;
            state.has_password = world.guarded;
            if world.guarded {
                state.current_algo = Some(enums::PasswordKdfAlgo::Unknown);
                (state.srp_b, state.srp_id) = (Some(vec![1]), Some(1));
            }
            Some(enums::account::Password::Password(state).to_bytes())
        });
        on!("privacy", functions::account::GetPrivacy, |world, _| {
            Some(world.privacy().to_bytes())
        });
        on!(
            "set-privacy",
            functions::account::SetPrivacy,
            |world, request| {
                world.seen_by = request
                    .rules
                    .into_iter()
                    .map(kept_rule)
                    .collect::<Option<_>>()?;
                Some(world.privacy().to_bytes())
            }
        );
        on!(
            "settings",
            functions::account::GetGlobalPrivacySettings,
            |world, _| Some(world.settings().to_bytes())
        );
        on!(
            "set-settings",
            functions::account::SetGlobalPrivacySettings,
            |world, request| {
                let enums::GlobalPrivacySettings::Settings(asked) = request.settings;
                world.hides_read = asked.hide_read_marks;
                // Решту застосунок мусить повернути такою, як була.
                let enums::GlobalPrivacySettings::Settings(own) = world.settings();
                (asked == own).then(|| world.settings().to_bytes())
            }
        );
        on!("who", functions::users::GetUsers, |world, request| {
            let found = match request.id.first()? {
                enums::InputUser::User(asked) => {
                    let known = asked.access_hash == hash(asked.user_id);
                    let mut users = world.users().into_iter();
                    users.find(|user| known && user.id() == asked.user_id)?
                }
                _ => world.me()?,
            };
            Some(vec![found].to_bytes())
        });
        on!("state", functions::updates::GetState, |world, _| {
            say("asked state");
            Some(world.state().to_bytes())
        });
        on!(
            "difference",
            functions::updates::GetDifference,
            Self::difference
        );
        on!(
            "channel",
            functions::updates::GetChannelDifference,
            Self::channel_difference
        );
        on!("dialogs", functions::messages::GetDialogs, Self::dialogs);
        on!(
            "pins",
            functions::messages::GetPinnedDialogs,
            |world, request| {
                let pinned = world
                    .chats
                    .iter()
                    .filter(|c| c.pinned && request.folder_id == i32::from(c.talk.archived));
                let pinned = pinned.map(|chat| chat.id).collect::<Vec<_>>();
                world.peer_dialogs(&pinned)
            }
        );
        on!(
            "peek",
            functions::messages::GetPeerDialogs,
            |world, request| {
                let chats = request.peers.iter().map(|peer| match peer {
                    enums::InputDialogPeer::Peer(peer) => number(&peer.peer),
                    _ => None,
                });
                let chats: Vec<i64> = chats.collect::<Option<_>>()?;
                say(&format!("asked peek {chats:?}"));
                world.peer_dialogs(&chats)
            }
        );
        on!(
            "hush",
            functions::account::GetNotifySettings,
            |world, request| {
                let name = match request.peer {
                    enums::InputNotifyPeer::InputNotifyUsers => "people",
                    enums::InputNotifyPeer::InputNotifyChats => "groups",
                    enums::InputNotifyPeer::InputNotifyBroadcasts => "channels",
                    _ => return None,
                };
                say(&format!("asked hush {name}"));
                let mut raw: types::PeerNotifySettings = blank(&[&[0; 4]])?;
                raw.mute_until = world.hushed.get(name).copied();
                Some(enums::PeerNotifySettings::Settings(raw).to_bytes())
            }
        );
        on!("history", functions::messages::GetHistory, Self::history);
        on!(
            "send",
            functions::messages::SendMessage,
            |world, request| {
                if request.message.contains("://") {
                    say(&format!("visits {}", !request.no_webpage));
                }
                let sent = Sent {
                    peer: &request.peer,
                    reply: request.reply_to.as_ref(),
                    random_id: request.random_id,
                    text: &request.message,
                    entities: request.entities.as_ref(),
                    silent: request.silent,
                };
                world.send(&sent, None)
            }
        );
        on!(
            "letters",
            functions::messages::GetMessages,
            |world, request| {
                let common = |id| {
                    let own = |l: &&Letter| l.id == id && !is_channel(l.chat);
                    Some(world.letters.iter().find(own)?.chat)
                };
                let asked = numbers(&request.id);
                let found = asked.iter().filter_map(|id| Some((common(*id)?, *id)));
                Some(world.whole(&found.collect::<Vec<_>>()))
            }
        );
        on!(
            "letters",
            functions::channels::GetMessages,
            |world, request| {
                let chat = channel_number(&request.channel)?;
                let asked = numbers(&request.id);
                Some(world.whole(&asked.iter().map(|id| (chat, *id)).collect::<Vec<_>>()))
            }
        );
        on!(
            "opened",
            functions::messages::ReadMessageContents,
            |world, request| {
                for id in &request.id {
                    let mine = |l: &&mut Letter| l.id == *id && !is_channel(l.chat);
                    let letter = world.letters.iter_mut().find(mine)?;
                    let chat = letter.chat;
                    world.scenery.fresh.remove(&(chat, *id));
                    match letter.media.as_mut() {
                        Some(media) if media.is_once() => {
                            media.open();
                            say(&format!("opened {chat} {id}"));
                        }
                        _ => {
                            letter.heard = true;
                            say(&format!("heard {chat} {id}"));
                        }
                    }
                    world.happen(chat, What::Opened { id: *id });
                }
                let count = i32::try_from(request.id.len()).ok()?;
                Some(affected(world.common.pts(), count))
            }
        );
        on!(
            "opened",
            functions::channels::ReadMessageContents,
            |world, request| {
                let chat = channel_number(&request.channel)?;
                for id in &request.id {
                    world.letter(chat, *id)?.heard = true;
                    world.scenery.fresh.remove(&(chat, *id));
                    say(&format!("heard {chat} {id}"));
                }
                Some(true.to_bytes())
            }
        );
        on!(
            "export",
            functions::auth::ExportAuthorization,
            |world, request| {
                say(&format!("exported {}", request.dc_id));
                let ticket = types::auth::ExportedAuthorization {
                    id: world.me,
                    bytes: request.dc_id.to_le_bytes().to_vec(),
                };
                Some(enums::auth::ExportedAuthorization::Authorization(ticket).to_bytes())
            }
        );
        on!(
            "edit",
            functions::messages::EditMessage,
            |world, request| {
                let chat = number(&request.peer)?;
                if let Some(media) = &request.media {
                    let Ok(media) = world.files.send(media) else {
                        return None;
                    };
                    world.letter(chat, request.id)?.media = Some(media);
                    say(&format!("swapped {chat} {}", request.id));
                }
                let letter = world.letter(chat, request.id)?;
                letter.text = request.message?;
                letter.edited = true;
                say(&format!("edited {chat} {} {}", request.id, letter.text));
                world.happen(
                    chat,
                    What::Edited {
                        chat,
                        id: request.id,
                    },
                );
                let update = world.last_update(chat)?;
                Some(world.updates(vec![update]).to_bytes())
            }
        );
        on!(
            "delete",
            functions::messages::DeleteMessages,
            |world, request| {
                let chats: Vec<(i64, i32)> = world
                    .letters
                    .iter()
                    .filter(|l| !is_channel(l.chat))
                    .map(|l| (l.chat, l.id))
                    .collect();
                let mine = chats.into_iter().filter(|(_, id)| request.id.contains(id));
                let mut count = 0_i32;
                for (chat, id) in mine {
                    say(&format!("deleted {chat} {id} {}", request.revoke));
                    world.remove(chat, id)?;
                    count = count.saturating_add(1);
                }
                Some(affected(world.common.pts(), count))
            }
        );
        on!(
            "delete",
            functions::channels::DeleteMessages,
            |world, request| {
                let chat = channel_number(&request.channel)?;
                for id in &request.id {
                    say(&format!("deleted {chat} {id} true"));
                    world.remove(chat, *id)?;
                }
                let count = i32::try_from(request.id.len()).ok()?;
                Some(affected(world.flow(chat).pts(), count))
            }
        );
        on!(
            "read",
            functions::messages::ReadHistory,
            |world, request| {
                let chat = number(&request.peer)?;
                say(&format!("read {chat} {}", request.max_id));
                world.chat(chat)?.read_in = request.max_id;
                Some(affected(world.common.pts(), 0))
            }
        );
        on!(
            "read",
            functions::channels::ReadHistory,
            |world, request| {
                let chat = channel_number(&request.channel)?;
                say(&format!("read {chat} {}", request.max_id));
                world.chat(chat)?.read_in = request.max_id;
                Some(true.to_bytes())
            }
        );
        on!("typing", functions::messages::SetTyping, |_, request| {
            say(&format!("typing {}", number(&request.peer)?));
            Some(true.to_bytes())
        });
        on!("bye", functions::account::UpdateStatus, |_, request| {
            say(if request.offline { "offline" } else { "online" });
            Some(true.to_bytes())
        });
        self.talk(body)
            .or_else(|| self.duty(body))
            .or_else(|| self.acts(body))
            .or_else(|| self.stock(body))
            .or_else(|| self.scene(body))
            .or_else(|| self.reach(body))
            .or_else(|| self.secret(body))
    }

    /// Секретний чат: сервер лише переносить.
    fn secret(&mut self, body: &[u8]) -> Option<(&'static str, Answer)> {
        let sent = |done: Option<()>| {
            let sent = types::messages::SentEncryptedMessage { date: now() };
            let sent = enums::messages::SentEncryptedMessage::Message(sent).to_bytes();
            done.map_or_else(|| refuse(400, "CHAT_ID_INVALID"), |()| Ok(sent))
        };
        let invalid = || refuse(400, "ENCRYPTION_ID_INVALID");
        if let Some(request) = parse::<functions::messages::GetDhConfig>(body) {
            return Some(("group", Ok(Friend::config(&request))));
        }
        let friend = self.friend.as_mut()?;
        if let Some(request) = parse::<functions::messages::RequestEncryption>(body) {
            let asked = friend.asked(request.random_id, &request.g_a);
            let answer = asked.map(|(answer, update)| {
                self.push_updates(vec![update]);
                Ok(answer)
            });
            return Some(("start", answer.unwrap_or_else(invalid)));
        }
        if let Some(request) = parse::<functions::messages::AcceptEncryption>(body) {
            let enums::InputEncryptedChat::Chat(peer) = &request.peer;
            let done = friend.accepted(peer.chat_id, &request.g_b, request.key_fingerprint);
            return Some(("accept", done.map_or_else(invalid, Ok)));
        }
        if let Some(request) = parse::<functions::messages::SendEncrypted>(body) {
            let updates = friend.heard(&request.data, None);
            return Some(("whisper", sent(updates.map(|u| self.push_updates(u)))));
        }
        if let Some(request) = parse::<functions::messages::SendEncryptedFile>(body) {
            let (bytes, file) = match self.files.send_sealed(&request.file) {
                Ok(done) => done,
                Err(refusal) => return Some(("whisper-file", refusal)),
            };
            let Some(updates) = friend.heard(&request.data, Some(bytes)) else {
                return Some(("whisper-file", refuse(400, "CHAT_ID_INVALID")));
            };
            self.push_updates(updates);
            let sent = types::messages::SentEncryptedFile { date: now(), file };
            let sent = enums::messages::SentEncryptedMessage::SentEncryptedFile(sent);
            return Some(("whisper-file", Ok(sent.to_bytes())));
        }
        if let Some(request) = parse::<functions::messages::SendEncryptedService>(body) {
            let updates = friend.heard(&request.data, None);
            return Some(("whisper", sent(updates.map(|u| self.push_updates(u)))));
        }
        if let Some(request) = parse::<functions::messages::ReceivedQueue>(body) {
            friend.received(request.max_qts);
            return Some(("received", Ok(Vec::<i64>::new().to_bytes())));
        }
        if parse::<functions::messages::ReadEncryptedHistory>(body).is_some() {
            say("secret-read");
            return Some(("read", Ok(true.to_bytes())));
        }
        if parse::<functions::messages::DiscardEncryption>(body).is_some() {
            say("secret-closed");
            return Some(("discard", Ok(true.to_bytes())));
        }
        None
    }

    fn state(&self) -> enums::updates::State {
        types::updates::State {
            pts: self.common.pts(),
            qts: self.friend.as_ref().map_or(1, |friend| friend.qts),
            date: now(),
            seq: 1,
            unread_count: 0,
        }
        .into()
    }

    fn difference(&mut self, request: functions::updates::GetDifference) -> Option<Vec<u8>> {
        say(&format!("asked difference {}", request.pts));
        let pts = self.common.pts();
        if std::mem::take(&mut self.too_long) {
            let difference = types::updates::DifferenceTooLong { pts };
            return Some(enums::updates::Difference::TooLong(difference).to_bytes());
        }
        let events = self.common.since(request.pts).to_vec();
        // Про канали сервер каже лише, що там щось є.
        let late = |chat: &Chat| {
            let last = chat.flow.log.last()?;
            let ours = is_channel(chat.id) && !chat.talk.away;
            (ours && last.date >= request.date).then(|| {
                types::UpdateChannelTooLong {
                    channel_id: channel_id(chat.id),
                    pts: Some(chat.flow.pts()),
                    last_msg_id: None,
                    last_msg_date: None,
                }
                .into()
            })
        };
        let late: Vec<enums::Update> = self.chats.iter().filter_map(late).collect();
        let later = std::mem::take(&mut self.later);
        let friend = self.friend.as_ref();
        let (mail, news) =
            friend.map_or_else(Default::default, |f| f.since(request.qts, request.date));
        let quiet = mail.is_empty() && news.is_empty() && later.is_empty();
        if events.is_empty() && late.is_empty() && quiet {
            let nothing = types::updates::DifferenceEmpty {
                date: now(),
                seq: 1,
            };
            return Some(enums::updates::Difference::Empty(nothing).to_bytes());
        }
        let (new_messages, mut other_updates) = self.split(&events, request.pts);
        other_updates.extend(late);
        other_updates.extend(news);
        other_updates.extend(later);
        let difference = types::updates::Difference {
            topics: None,
            new_messages,
            new_encrypted_messages: mail,
            other_updates,
            chats: self.groups(),
            users: self.users(),
            state: self.state(),
        };
        Some(enums::updates::Difference::Difference(difference).to_bytes())
    }

    fn channel_difference(
        &mut self,
        request: functions::updates::GetChannelDifference,
    ) -> Option<Vec<u8>> {
        let chat = channel_number(&request.channel)?;
        say(&format!("asked channel {chat} {}", request.pts));
        let flow = &self.chats.iter().find(|c| c.id == chat)?.flow;
        let events = flow.since(request.pts);
        if events.is_empty() {
            let pts = flow.pts();
            let nothing = types::updates::ChannelDifferenceEmpty {
                r#final: true,
                pts,
                timeout: Some(30),
            };
            return Some(enums::updates::ChannelDifference::Empty(nothing).to_bytes());
        }
        // По дві: щоб ядро приходило по решту.
        let part = events.get(..2).unwrap_or(events).to_vec();
        let last = part.len() == events.len();
        let count = i32::try_from(part.len()).ok()?;
        let (new_messages, other_updates) = self.split(&part, request.pts);
        let difference = types::updates::ChannelDifference {
            r#final: last,
            pts: request.pts.saturating_add(count),
            timeout: Some(30),
            topics: None,
            new_messages,
            other_updates,
            chats: self.groups(),
            users: self.users(),
        };
        Some(enums::updates::ChannelDifference::Difference(difference).to_bytes())
    }

    fn split(&self, events: &[Event], from: i32) -> (Vec<enums::Message>, Vec<enums::Update>) {
        let (mut new, mut other) = (Vec::new(), Vec::new());
        for (event, pts) in events.iter().zip(from.saturating_add(1)..) {
            match event.what {
                What::New { chat, id } => {
                    new.extend(self.raw(chat, id));
                    // Своє ядро впізнає за числом, яке само й назвало.
                    let own = self.randoms.iter().find(|(_, at)| **at == (chat, id));
                    other.extend(
                        own.map(|(&random_id, _)| types::UpdateMessageId { id, random_id }.into()),
                    );
                }
                _ => other.extend(self.update(event, pts)),
            }
        }
        (new, other)
    }

    /// Останнє повідомлення чату.
    fn top(&self, chat: i64) -> Option<&Letter> {
        let own = self.letters.iter().filter(|l| l.chat == chat);
        own.max_by_key(|l| l.id)
    }

    fn dialog(&self, chat: &Chat) -> Option<enums::Dialog> {
        let mut raw: types::PeerNotifySettings = blank(&[&[0; 4]])?;
        raw.silent = None;
        raw.mute_until = self.hushed.get(&chat.id.to_string()).copied();
        let unread = |l: &&Letter| l.chat == chat.id && !l.out && l.id > chat.read_in;
        let unread = self.letters.iter().filter(unread).count();
        let (mentions, reactions) = self.stirred(chat.id);
        let acts = &chat.acts;
        Some(
            types::Dialog {
                pinned: chat.pinned,
                unread_mark: acts.marked,
                view_forum_as_messages: self.reach.flat.contains(&chat.id),
                spam: false,
                peer: peer(chat.id),
                top_message: self.top(chat.id).map_or(0, |l| l.id),
                read_inbox_max_id: chat.read_in,
                read_outbox_max_id: chat.read_out,
                unread_count: i32::try_from(unread).ok()?,
                unread_mentions_count: mentions,
                unread_reactions_count: reactions,
                unread_poll_votes_count: 0,
                notify_settings: raw.into(),
                pts: is_channel(chat.id).then(|| chat.flow.pts()),
                draft: None,
                folder_id: chat.talk.archived.then_some(1),
                ttl_period: acts.lives,
            }
            .into(),
        )
    }

    /// Діалоги й останні повідомлення.
    fn listed(&self, chats: &[i64]) -> (Vec<enums::Dialog>, Vec<enums::Message>) {
        let found = |id: &i64| self.chats.iter().find(|chat| chat.id == *id);
        let dialogs = chats
            .iter()
            .filter_map(found)
            .filter_map(|chat| self.dialog(chat));
        let tops = chats.iter().filter_map(|chat| self.top(*chat));
        let tops = tops.filter_map(|l| self.raw(l.chat, l.id));
        (dialogs.collect(), tops.collect())
    }

    fn peer_dialogs(&self, chats: &[i64]) -> Option<Vec<u8>> {
        let (dialogs, messages) = self.listed(chats);
        let dialogs = types::messages::PeerDialogs {
            topics: None,
            dialogs,
            messages,
            chats: self.groups(),
            users: self.users(),
            state: self.state(),
        };
        Some(enums::messages::PeerDialogs::Dialogs(dialogs).to_bytes())
    }

    fn dialogs(&mut self, request: functions::messages::GetDialogs) -> Option<Vec<u8>> {
        say(&format!(
            "asked dialogs {:?} {}",
            request.folder_id, request.offset_id
        ));
        let place = |chat: &Chat| {
            let top = self.top(chat.id).map_or((0, 0), |l| (l.date, l.id));
            (chat.pinned, top.0, top.1, chat.id)
        };
        let archived = request.folder_id == Some(1);
        let shown = |chat: &&Chat| chat.talk.archived == archived && !chat.talk.away;
        let mut all: Vec<_> = self.chats.iter().filter(shown).map(place).collect();
        all.sort_unstable_by(|a, b| b.cmp(a));
        all.retain(|(pinned, ..)| !(*pinned && request.exclude_pinned));
        let count = i32::try_from(all.len()).ok()?;
        if request.offset_id != 0 {
            let from = (request.offset_date, request.offset_id);
            all.retain(|(_, date, id, _)| (*date, *id) < from);
        }
        let limit = usize::try_from(request.limit).ok()?;
        let whole = all.len() <= limit;
        let page: Vec<i64> = all.iter().take(limit).map(|(.., chat)| *chat).collect();
        let (dialogs, messages) = self.listed(&page);
        let (chats, users) = (self.groups(), self.users());
        Some(if whole {
            let dialogs = types::messages::Dialogs {
                topics: None,
                dialogs,
                messages,
                chats,
                users,
            };
            enums::messages::Dialogs::Dialogs(dialogs).to_bytes()
        } else {
            let slice = types::messages::DialogsSlice {
                count,
                topics: None,
                dialogs,
                messages,
                chats,
                users,
            };
            enums::messages::Dialogs::Slice(slice).to_bytes()
        })
    }

    /// Вікно в списку від найновішого: `offset_id` — перше, старіше за яке, `add_offset` — зсув.
    fn history(&mut self, request: functions::messages::GetHistory) -> Option<Vec<u8>> {
        let place = (request.offset_id, request.add_offset, request.limit);
        let place = self.dated(number(&request.peer)?, request.offset_date, place);
        self.page(number(&request.peer)?, 0, place)
    }

    /// Місце за датою — те саме, що за першим повідомленням не старшим за неї.
    fn dated(&self, chat: i64, date: i32, place: (i32, i32, i32)) -> (i32, i32, i32) {
        if date == 0 || place.0 != 0 {
            return place;
        }
        let later = |l: &&Letter| l.chat == chat && l.date >= date;
        let first = self.letters.iter().filter(later).map(|l| l.id).min();
        (first.unwrap_or(0), place.1, place.2)
    }

    /// `topic` 0 — увесь чат.
    fn page(&mut self, chat: i64, topic: i32, place: (i32, i32, i32)) -> Option<Vec<u8>> {
        let (from, shift, limit) = place;
        let room = if topic == 0 {
            chat.to_string()
        } else {
            format!("{chat}/{topic}")
        };
        say(&format!("asked history {room} {from} {shift} {limit}"));
        let inside = |l: &&Letter| topic == 0 || l.talk.topic.max(1) == topic;
        let own = self
            .letters
            .iter()
            .filter(|l| l.chat == chat)
            .filter(inside);
        let mut ids: Vec<i32> = own.map(|l| l.id).collect();
        ids.sort_unstable_by(|a, b| b.cmp(a));
        let start = ids.iter().filter(|id| from != 0 && **id >= from).count();
        let start = i32::try_from(start).ok()?.saturating_add(shift);
        let end = usize::try_from(start.saturating_add(limit)).unwrap_or(0);
        let start = usize::try_from(start).unwrap_or(0);
        let page = ids.iter().take(end).skip(start);
        let messages = page.filter_map(|id| self.raw(chat, *id)).collect();
        let count = i32::try_from(ids.len()).ok()?;
        let (chats, users) = (self.groups(), self.users());
        Some(if is_channel(chat) {
            let pts = self.flow(chat).pts();
            let page = types::messages::ChannelMessages {
                inexact: false,
                pts,
                count,
                offset_id_offset: None,
                messages,
                topics: Vec::new(),
                chats,
                users,
            };
            enums::messages::Messages::ChannelMessages(page).to_bytes()
        } else {
            let page = types::messages::MessagesSlice {
                inexact: false,
                count,
                next_rate: None,
                offset_id_offset: None,
                search_flood: None,
                messages,
                topics: Vec::new(),
                chats,
                users,
            };
            enums::messages::Messages::Slice(page).to_bytes()
        })
    }

    /// Повідомлення, які просили за номерами.
    fn whole(&self, letters: &[(i64, i32)]) -> Vec<u8> {
        say(&format!("asked letters {letters:?}"));
        let messages = letters.iter().filter_map(|(chat, id)| self.raw(*chat, *id));
        let messages = types::messages::Messages {
            messages: messages.collect(),
            topics: Vec::new(),
            chats: self.groups(),
            users: self.users(),
        };
        enums::messages::Messages::Messages(messages).to_bytes()
    }

    /// Усі частини або жодна, як і в справжнього сервера.
    fn album(&mut self, request: &functions::messages::SendMultiMedia) -> Answer {
        let parts = request.multi_media.iter();
        let parts: Vec<_> = parts
            .map(|enums::InputSingleMedia::Media(part)| part)
            .collect();
        if !(2..=10).contains(&parts.len()) {
            return refuse(400, "MULTI_MEDIA_TOO_LONG");
        }
        let mut files = Vec::new();
        for part in &parts {
            match self.files.attach(&part.media) {
                Ok(media) => files.push(media),
                Err(refusal) => return refusal,
            }
        }
        let album = parts.first().map(|part| part.random_id.saturating_abs());
        let mut updates = Vec::new();
        for (part, media) in parts.iter().zip(files) {
            let sent = Sent {
                peer: &request.peer,
                reply: request.reply_to.as_ref(),
                random_id: part.random_id,
                text: &part.message,
                entities: part.entities.as_ref(),
                silent: request.silent,
            };
            if let Some(date) = request.schedule_date {
                let Some(made) = self.postpone(&sent, Some(media), album, date) else {
                    return refuse(400, "PEER_ID_INVALID");
                };
                updates.extend(made);
                continue;
            }
            let Some((chat, id)) = self.place(&sent, Some(media), album) else {
                return refuse(400, "PEER_ID_INVALID");
            };
            let random_id = part.random_id;
            updates.push(types::UpdateMessageId { id, random_id }.into());
            updates.extend(self.last_update(chat));
        }
        say(&format!("album {}", parts.len()));
        Ok(self.updates(updates).to_bytes())
    }

    fn send(&mut self, request: &Sent<'_>, media: Option<Media>) -> Option<Vec<u8>> {
        let (chat, id) = self.place(request, media, None)?;
        let random_id = request.random_id;
        let pts = self.flow(chat).pts();
        // Файл у короткій відповіді не вміщається: сервер шле повідомлення цілим.
        let short = self.letter(chat, id).is_none_or(|l| l.media.is_none());
        if chat > 0 && short {
            let sent = types::UpdateShortSentMessage {
                out: true,
                id,
                pts,
                pts_count: 1,
                date: now(),
                media: None,
                entities: None,
                ttl_period: None,
            };
            return Some(enums::Updates::UpdateShortSentMessage(sent).to_bytes());
        }
        let number = types::UpdateMessageId { id, random_id }.into();
        let new = self.update(
            &Event {
                date: now(),
                what: What::New { chat, id },
            },
            pts,
        )?;
        Some(self.updates(vec![number, new]).to_bytes())
    }

    /// Нове своє повідомлення: чат і номер.
    fn place(
        &mut self,
        request: &Sent<'_>,
        media: Option<Media>,
        album: Option<i64>,
    ) -> Option<(i64, i32)> {
        let chat = number(request.peer)?;
        let (topic, reply) = self.addressed(chat, request.reply);
        let random_id = request.random_id;
        // Те саме число вдруге — те саме повідомлення.
        let id = match self.randoms.get(&random_id) {
            Some((_, id)) => {
                say(&format!("sent again {chat} {id}"));
                *id
            }
            None => {
                let quote = self.quoted(chat, request.reply)?;
                let id = self.add(chat, request.text.to_owned(), true, reply, now());
                let letter = self.letter(chat, id)?;
                (letter.media, letter.album) = (media, album);
                letter.talk.topic = topic;
                letter.talk.quote = quote;
                letter.talk.entities = request.entities.cloned();
                if let Some(entities) = request.entities {
                    say(&format!("formatted {chat} {id} {}", entities.len()));
                }
                self.randoms.insert(random_id, (chat, id));
                if request.silent {
                    say(&format!("hushed {chat} {id}"));
                }
                if let Some(media) = media {
                    if media.hidden {
                        say(&format!("covered {chat} {id}"));
                    }
                    self.posted(media);
                }
                say(&format!("sent {chat} {id} {}", request.text));
                id
            }
        };
        Some((chat, id))
    }
}

/// Спільне для тексту й файла.
struct Sent<'a> {
    peer: &'a enums::InputPeer,
    reply: Option<&'a enums::InputReplyTo>,
    random_id: i64,
    text: &'a str,
    entities: Option<&'a Vec<enums::MessageEntity>>,
    silent: bool,
}

fn numbers(messages: &[enums::InputMessage]) -> Vec<i32> {
    let id = |message: &enums::InputMessage| match message {
        enums::InputMessage::Id(message) => Some(message.id),
        _ => None,
    };
    messages.iter().filter_map(id).collect()
}

fn affected(pts: i32, pts_count: i32) -> Vec<u8> {
    let affected = types::messages::AffectedMessages { pts, pts_count };
    enums::messages::AffectedMessages::Messages(affected).to_bytes()
}

/// `help.getConfig`: ядро лише дізнається, що сервер його слухає.
pub fn config() -> Vec<u8> {
    let (no, none) = (false.to_bytes(), Vec::<enums::DcOption>::new().to_bytes());
    let mut body = 0xcc1a_241e_u32.to_le_bytes().to_vec();
    body.extend([0; 12]);
    body.extend(no);
    body.extend(2_i32.to_le_bytes());
    body.extend(none);
    body.extend(String::new().to_bytes());
    // Двадцять одне число, адреса, ще три.
    body.extend([0; 21 * 4]);
    body.extend(String::new().to_bytes());
    body.extend([0; 3 * 4]);
    body
}
