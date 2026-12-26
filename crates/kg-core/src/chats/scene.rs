//! Вигляд чату й люди в мережі очима UI. Частина [`Book`].
//!
//! Хто коли був у мережі, живе лише в пам'яті: на диску це був би щоденник чужих звичок (інваріант
//! 18). Вигляд чату — навпаки, у базі: інакше перший кадр відкритого чату був би не того кольору.
//! Пишеться він лише тоді, коли змінився.

use std::collections::{HashMap, HashSet};

use kg_ipc::{
    ChatKind, ChatRefusal, ChatTheme, PRESENCE_MAX, Presence, Scene, SceneAsk, SceneNews, ToUi,
    Wall, Wearing,
};
use kg_store::StoreError;
use kg_store::chats::{Change, Chats, Header, peer_flags};

use super::{Answer, Book, Stamp, kind, stirs};
use crate::net::{Dress, Hung, LAYER, SceneTold, SceneWork, WallFile, Work, Worn, bare};
use crate::secret::is_secret;

/// Людей, про яких пам'ятаємо: більше контактів Telegram не дає.
const SEEN_MAX: usize = 20_000;
/// Груп, про які пам'ятаємо, скільки там у мережі, і шпалер, фото яких можуть попросити.
const KNOWN_MAX: usize = 500;
/// Через скільки нагадувань таймера (20 с) перепитати, скільки людей у мережі.
const RECOUNT: u8 = 3;

/// Чого хоче людина.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Dressing {
    Seen { chat: i64, id: i64 },
    Outfits,
    Wear { chat: i64, emoji: String },
    Hang { chat: i64, wall: i64, both: bool },
}

impl Dressing {
    /// `None` — це не до чатів: рух — налаштування профілю, а фото забирають файли.
    pub(crate) fn of(ask: SceneAsk<'_>) -> Option<Self> {
        Some(match ask {
            SceneAsk::Motion(_) | SceneAsk::Photo { .. } => return None,
            SceneAsk::Seen { chat, id } => Self::Seen { chat, id },
            SceneAsk::Outfits => Self::Outfits,
            SceneAsk::Wear { chat, emoji } => Self::Wear {
                chat,
                emoji: emoji.to_owned(),
            },
            SceneAsk::Hang { chat, wall, both } => Self::Hang { chat, wall, both },
        })
    }

    pub(super) const fn chat(&self) -> Option<i64> {
        match self {
            Self::Wear { chat, .. } | Self::Hang { chat, .. } => Some(*chat),
            _ => None,
        }
    }
}

/// Що про вигляд і людей знає книга одного акаунта.
#[derive(Default)]
pub(super) struct Scenes {
    /// Власник акаунта; 0 — невідомо.
    pub(super) me: i64,
    seen: HashMap<i64, Presence>,
    /// Кого UI вже бачив, і під якими номерами: секретний чат — та сама людина.
    shown: HashMap<i64, Vec<i64>>,
    /// Чий це секретний чат.
    whose: HashMap<i64, i64>,
    online: HashMap<i64, u32>,
    turns: u8,
    themes: Option<Vec<ChatTheme>>,
    /// Чати, вигляд яких названо темою, а тем ще немає.
    waits: HashMap<i64, Dress>,
    files: HashMap<i64, WallFile>,
    walls: Option<Vec<Hung>>,
    /// UI чекає на перелік.
    choosing: bool,
}

/// Щоб пам'ять не росла без кінця: забуте сервер скаже знову.
fn keep<K: std::hash::Hash + Eq, V>(map: &mut HashMap<K, V>, max: usize, key: K, value: V) {
    if map.len() >= max && !map.contains_key(&key) {
        map.clear();
    }
    map.insert(key, value);
}

fn told(news: SceneNews) -> ToUi {
    ToUi::Scene(news)
}

impl Scenes {
    /// Показані люди, про яких щось відомо, — UI.
    fn tell_seen(&self, users: impl IntoIterator<Item = i64>) -> Vec<ToUi> {
        let mut all = Vec::new();
        for user in users {
            let presence = self.seen.get(&user).copied();
            let names = self.shown.get(&user).into_iter().flatten();
            all.extend(names.filter_map(|name| Some((*name, presence?))));
        }
        let parts = all.chunks(PRESENCE_MAX);
        parts
            .map(|part| told(SceneNews::Presence(part.to_vec())))
            .collect()
    }

    /// UI показує цей чат: відтепер він чує, коли людина в мережі.
    fn show(&mut self, chat: i64) -> Option<i64> {
        let user = if is_secret(chat) {
            *self.whose.get(&chat)?
        } else {
            chat
        };
        if self.shown.len() >= SEEN_MAX {
            self.shown.clear();
        }
        let names = self.shown.entry(user).or_default();
        if !names.contains(&chat) {
            names.push(chat);
        }
        Some(user)
    }

    /// Додає до сказаного, коли бачили тих, кого воно показує.
    pub(super) fn accompany(&mut self, tell: &mut Vec<ToUi>) {
        let person = |kind: ChatKind| matches!(kind, ChatKind::Person | ChatKind::Secret);
        let mut chats = HashSet::new();
        for news in tell.iter() {
            match news {
                ToUi::Chats(list) => {
                    let rows = list.rows.iter().filter(|row| person(row.kind));
                    chats.extend(rows.map(|row| row.chat));
                }
                ToUi::Chat(info) if person(info.kind) => {
                    chats.insert(info.chat);
                }
                ToUi::Talk(kg_ipc::TalkNews::Found(found)) => {
                    let found = found.chats.iter().filter(|chat| person(chat.kind));
                    chats.extend(found.map(|chat| chat.chat));
                }
                ToUi::Duty(kg_ipc::DutyNews::Card(card)) if person(card.kind) => {
                    chats.insert(card.chat);
                }
                _ => {}
            }
        }
        let users: HashSet<i64> = chats
            .into_iter()
            .filter_map(|chat| self.show(chat))
            .collect();
        // Раніше за сам список: перший же кадр мусить бути з крапкою, а не дістати її наступним.
        tell.splice(0..0, self.tell_seen(users));
    }

    fn theme(&self, emoji: &str) -> Option<&ChatTheme> {
        let all = self.themes.as_deref().unwrap_or_default();
        all.iter().find(|theme| theme.emoji == emoji)
    }

    /// Вигляд словами UI; `None` — спершу потрібні теми.
    fn scene(&self, dress: &Dress) -> Option<Scene> {
        let hung = dress.wall.as_deref();
        // Шпалери каналу бувають від теми, і тоді названі вони її емодзі.
        let named = hung
            .map(|hung| hung.emoji.as_str())
            .filter(|e| !e.is_empty());
        let theme = match &dress.theme {
            Worn::Own(theme) => Some((**theme).clone()),
            Worn::Emoji(emoji) => {
                self.themes.as_ref()?;
                self.theme(emoji).cloned()
            }
            Worn::None => match named {
                Some(emoji) => {
                    self.themes.as_ref()?;
                    self.theme(emoji).cloned()
                }
                None => None,
            },
        };
        Some(Scene {
            theme,
            wall: hung
                .filter(|_| named.is_none())
                .map(|hung| hung.wall.clone()),
            theirs: dress.theirs,
        })
    }

    fn know(&mut self, hung: &Hung) {
        if let Some(file) = &hung.file {
            keep(&mut self.files, KNOWN_MAX, hung.wall.id, file.clone());
        }
    }

    fn outfits(&self) -> ToUi {
        let (themes, walls) = (self.themes.as_ref(), self.walls.as_ref());
        let state = if themes.is_some() && walls.is_some() {
            Wearing::Here
        } else {
            Wearing::Loading
        };
        told(SceneNews::Outfits {
            state,
            themes: themes.cloned().unwrap_or_default(),
            walls: walls.map_or_else(Vec::new, |walls| {
                walls.iter().map(|hung| hung.wall.clone()).collect()
            }),
        })
    }
}

impl Book {
    /// Чий це акаунт.
    pub(crate) fn of(mut self, me: i64) -> Self {
        self.scenes.me = me;
        self
    }

    /// Останнє перед тим, як сказане піде до UI.
    pub(crate) fn accompany(&mut self, answer: &mut Answer) {
        self.scenes.accompany(&mut answer.tell);
    }

    /// Де лежить фото шпалер, які UI вже бачив.
    pub(crate) fn wall_file(&self, wall: i64) -> Option<WallFile> {
        self.scenes.files.get(&wall).cloned()
    }

    /// Чиї секретні чати в списку: без цього не сказати, коли людину бачили.
    pub(super) fn know_whose(&mut self, db: &Chats<'_>, chat: i64) -> Result<(), StoreError> {
        if is_secret(chat)
            && !self.scenes.whose.contains_key(&chat)
            && let Some(secret) = db.secret(chat)?
        {
            keep(&mut self.scenes.whose, KNOWN_MAX, chat, secret.user);
        }
        Ok(())
    }

    pub(super) const fn is_me(&self, chat: i64) -> bool {
        self.scenes.me != 0 && self.scenes.me == chat
    }

    /// Хто ми: під цим номером UI просить і власне фото.
    pub(super) fn tell_me(&self, db: &Chats<'_>) -> Result<Option<ToUi>, StoreError> {
        let chat = self.scenes.me;
        if chat == 0 {
            return Ok(None);
        }
        let photo = db.photo(chat)?;
        Ok(Some(told(SceneNews::Me { chat, photo })))
    }

    /// Вигляд щойно відкритого чату: такий, яким він був минулого разу.
    pub(super) fn opened_scene(
        &mut self,
        db: &Chats<'_>,
        header: &Header,
    ) -> Result<Answer, StoreError> {
        let chat = header.chat;
        self.know_whose(db, chat)?;
        self.scenes.turns = 0;
        let mut answer = Answer::default();
        answer.tell.push(self.told_scene(db, chat)?);
        let online = self.scenes.online.get(&chat);
        answer.tell.extend(online.map(|online| {
            told(SceneNews::Crowd {
                chat,
                online: *online,
            })
        }));
        Ok(answer)
    }

    fn told_scene(&self, db: &Chats<'_>, chat: i64) -> Result<ToUi, StoreError> {
        let scene = Box::new(Scene::unpack(&db.scene(chat)?));
        Ok(told(SceneNews::Scene { chat, scene }))
    }

    fn is_open(&self, chat: i64) -> bool {
        let open = self.open.as_ref();
        open.is_some_and(|open| open.room.chat == chat)
    }

    /// Таймер відкритого чату: час від часу перепитати, скільки людей у мережі.
    pub(super) fn recount(
        &mut self,
        db: &Chats<'_>,
        chat: i64,
    ) -> Result<Option<Work>, StoreError> {
        self.scenes.turns = self.scenes.turns.wrapping_add(1);
        if !self.scenes.turns.is_multiple_of(RECOUNT) {
            return Ok(None);
        }
        let group = |header: &Header| kind(header) == ChatKind::Group && can_count(header);
        let group = db.header(chat)?.as_ref().is_some_and(group);
        Ok(group.then(|| SceneWork::Onlines(chat).into()))
    }

    fn crowd(&mut self, chat: i64, online: u32) -> Option<ToUi> {
        let told = told(SceneNews::Crowd { chat, online });
        keep(&mut self.scenes.online, KNOWN_MAX, chat, online);
        self.is_open(chat).then_some(told)
    }

    /// Прийшли повні відомості про чат.
    pub(super) fn dressed(
        &mut self,
        db: &Chats<'_>,
        chat: i64,
        (online, dress): (u32, &Dress),
    ) -> Result<Answer, StoreError> {
        let mut answer = Answer::default();
        if online > 0 {
            answer.tell.extend(self.crowd(chat, online));
        } else if chat < 0 && bare(chat).is_none() {
            // Про малу групу повні відомості цього не кажуть.
            answer.works.push(SceneWork::Onlines(chat).into());
        }
        if let Some(hung) = &dress.wall {
            self.scenes.know(hung);
        }
        match self.scenes.scene(dress) {
            Some(scene) => answer.tell.extend(self.wear(db, chat, &scene)?),
            None => {
                keep(&mut self.scenes.waits, KNOWN_MAX, chat, dress.clone());
                answer.works.push(SceneWork::Themes.into());
            }
        }
        Ok(answer)
    }

    /// Записує вигляд чату й каже про нього, якщо чат відкрито.
    fn wear(
        &mut self,
        db: &Chats<'_>,
        chat: i64,
        scene: &Scene,
    ) -> Result<Option<ToUi>, StoreError> {
        self.scenes.waits.remove(&chat);
        // Завелике чи неможливе — звичайний вигляд: чат від цього не гірший.
        let changed = db.set_scene(chat, &scene.pack().unwrap_or_default())?;
        // Фото UI просить, коли чує про вигляд, а де воно лежить, стало відомо лише тепер.
        let photo = scene.wall.as_ref().is_some_and(|wall| wall.photo);
        if self.is_open(chat) && (changed || photo) {
            return self.told_scene(db, chat).map(Some);
        }
        Ok(None)
    }

    /// Новини мережі про вигляд і людей.
    pub(super) fn heard_scene(
        &mut self,
        db: &Chats<'_>,
        news: SceneTold,
    ) -> Result<Answer, StoreError> {
        let mut answer = Answer::default();
        match news {
            SceneTold::Seen(all) => {
                let mut fresh = Vec::new();
                for (user, presence) in all {
                    if self.scenes.seen.get(&user) != Some(&presence) {
                        keep(&mut self.scenes.seen, SEEN_MAX, user, presence);
                        fresh.push(user);
                    }
                }
                fresh.sort_unstable();
                fresh.dedup();
                answer.tell = self.scenes.tell_seen(fresh);
            }
            SceneTold::Onlines { chat, online } => answer.tell.extend(self.crowd(chat, online)),
            SceneTold::Themes(None) | SceneTold::Walls(None) => {
                if std::mem::take(&mut self.scenes.choosing) {
                    answer.tell.push(told(SceneNews::Outfits {
                        state: Wearing::Failed,
                        themes: Vec::new(),
                        walls: Vec::new(),
                    }));
                }
            }
            SceneTold::Themes(Some(themes)) => {
                self.scenes.themes = Some(themes);
                for (chat, dress) in std::mem::take(&mut self.scenes.waits) {
                    if let Some(scene) = self.scenes.scene(&dress) {
                        answer.tell.extend(self.wear(db, chat, &scene)?);
                    }
                }
                answer.tell.extend(self.chosen_outfits());
            }
            SceneTold::Walls(Some(walls)) => {
                walls.iter().for_each(|hung| self.scenes.know(hung));
                self.scenes.walls = Some(walls);
                answer.tell.extend(self.chosen_outfits());
            }
            SceneTold::Changed(chat) => {
                if self.shows_card(chat) {
                    answer
                        .works
                        .push(Work::Duty(crate::net::DutyWork::Full(chat)));
                }
            }
        }
        Ok(answer)
    }

    fn chosen_outfits(&mut self) -> Option<ToUi> {
        let whole = self.scenes.themes.is_some() && self.scenes.walls.is_some();
        let shown = self.scenes.choosing.then(|| self.scenes.outfits());
        self.scenes.choosing &= !whole;
        shown
    }

    /// Чого чекали від попередньої синхронізації.
    pub(super) fn unanswered_scene(&self) -> Vec<Work> {
        let scenes = &self.scenes;
        let themes = scenes.choosing || !scenes.waits.is_empty();
        let themes = (themes && scenes.themes.is_none()).then_some(SceneWork::Themes);
        let walls = (scenes.choosing && scenes.walls.is_none()).then_some(SceneWork::Walls);
        themes.into_iter().chain(walls).map(Work::from).collect()
    }

    pub(super) fn dress(
        &mut self,
        db: &mut Chats<'_>,
        ask: Dressing,
        stamp: Stamp,
    ) -> Result<Answer, StoreError> {
        match ask {
            Dressing::Seen { chat, id } => {
                let id = i32::try_from(id)
                    .ok()
                    .filter(|id| *id > 0 && !is_secret(chat));
                // Переглянуте без прочитання так і лишається «не баченим».
                let peeks = self.open.as_ref();
                let peeks = peeks.is_some_and(|open| open.room.chat == chat && open.peek);
                let Some(id) = id.filter(|_| !peeks) else {
                    return Ok(Answer::default());
                };
                // Голосове, якого не слухали, сервер назвав би прослуханим.
                if !db
                    .messages(chat, &[id.into()])?
                    .iter()
                    .any(|m| stirs(m.flags))
                {
                    return Ok(Answer::default());
                }
                let touched = db.apply(LAYER, &[Change::SeenHere { chat, id }])?;
                let fresh = touched.messages.contains_key(&(chat, id.into()));
                let mut answer = self.show(db, touched, stamp.now)?;
                answer
                    .works
                    .extend(fresh.then_some(Work::Heard { chat, id }));
                Ok(answer)
            }
            Dressing::Outfits => {
                self.scenes.choosing = self.scenes.themes.is_none() || self.scenes.walls.is_none();
                let mut answer = Answer::default();
                answer.tell.push(self.scenes.outfits());
                answer.works = self.unanswered_scene();
                Ok(answer)
            }
            Dressing::Wear { chat, emoji } => {
                let theme = self.scenes.theme(&emoji).cloned();
                if !is_person(db, chat)? || (theme.is_none() && !emoji.is_empty()) {
                    return Ok(Answer::refuse(chat, ChatRefusal::Forbidden));
                }
                let scene = Scene {
                    theme,
                    ..Scene::unpack(&db.scene(chat)?)
                };
                let mut answer = Answer::default();
                answer.tell.extend(self.wear(db, chat, &scene)?);
                answer.works.push(SceneWork::Wear { chat, emoji }.into());
                Ok(answer)
            }
            Dressing::Hang { chat, wall, both } => {
                let old = Scene::unpack(&db.scene(chat)?);
                let all = self.scenes.walls.as_deref().unwrap_or_default();
                let hung = all.iter().find(|hung| hung.wall.id == wall).cloned();
                if !is_person(db, chat)? || (hung.is_none() && wall != 0) {
                    return Ok(Answer::refuse(chat, ChatRefusal::Forbidden));
                }
                let scene = Scene {
                    wall: hung
                        .as_ref()
                        .map(|hung: &Hung| -> Wall { hung.wall.clone() }),
                    theirs: false,
                    ..old
                };
                let mut answer = Answer::default();
                answer.tell.extend(self.wear(db, chat, &scene)?);
                let work = SceneWork::Hang {
                    chat,
                    wall: hung.map(Box::new),
                    // Чужі шпалери не знімають, а міняють на свої попередні.
                    both: if wall == 0 { old.theirs } else { both },
                };
                answer.works.push(work.into());
                Ok(answer)
            }
        }
    }
}

/// Скільки в мережі, питають лише там, де ми є.
const fn can_count(header: &Header) -> bool {
    header.flags & peer_flags::HIDDEN == 0
}

/// Тему й шпалери ставлять лише в розмові з людиною.
fn is_person(db: &Chats<'_>, chat: i64) -> Result<bool, StoreError> {
    let header = db.header(chat)?;
    Ok(header.is_some_and(|header| kind(&header) == ChatKind::Person))
}
