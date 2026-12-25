//! Вигляд чату й «у мережі»: що спитати й про що сказати книзі чатів.

use grammers_tl_types::{Deserializable, Serializable, enums, functions, types};
use kg_ipc::{ChatTheme, Presence};

use super::{Kind, Sync, Told, Work};
use crate::net::parse;
use crate::net::scene::{self, Hung};

/// Людей в одному слові: решта — наступним.
const SEEN_MAX: usize = 4096;

/// Що зробити.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum SceneWork {
    /// Скільки учасників у мережі.
    Onlines(i64),
    /// Теми чатів.
    Themes,
    /// Шпалери.
    Walls,
    /// Вдягнути чат; порожнє — зняти тему.
    Wear { chat: i64, emoji: String },
    /// Поставити шпалери; `None` — зняти.
    Hang {
        chat: i64,
        wall: Option<Box<Hung>>,
        /// І співрозмовнику; а знімають — то чи це шпалери, які поставив він.
        both: bool,
    },
}

/// Що сталось.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum SceneTold {
    Seen(Vec<(i64, Presence)>),
    Onlines {
        chat: i64,
        online: u32,
    },
    /// `None` — не вийшло.
    Themes(Option<Vec<ChatTheme>>),
    Walls(Option<Vec<Hung>>),
    /// Вигляд чату змінився: спитати, який він тепер.
    Changed(i64),
}

impl std::fmt::Debug for SceneTold {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SceneTold(..)")
    }
}

impl SceneWork {
    pub(super) const fn kind(&self) -> Kind {
        match self {
            // Про них нагадує таймер.
            Self::Onlines(_) => Kind::Refresh,
            Self::Themes | Self::Walls => Kind::Card,
            Self::Wear { .. } | Self::Hang { .. } => Kind::Other,
        }
    }

    /// Останнє бажане: попереднє такого самого роду вже ні до чого.
    pub(super) fn replaces(&self, old: &Self) -> bool {
        match (self, old) {
            (Self::Onlines(_), Self::Onlines(_))
            | (Self::Themes, Self::Themes)
            | (Self::Walls, Self::Walls) => true,
            (Self::Wear { chat, .. }, Self::Wear { chat: old, .. })
            | (Self::Hang { chat, .. }, Self::Hang { chat: old, .. }) => chat == old,
            _ => false,
        }
    }

    /// Чия це дія: про відмову людина мусить почути.
    pub(super) const fn blamed(&self) -> Option<i64> {
        match self {
            Self::Wear { chat, .. } | Self::Hang { chat, .. } => Some(*chat),
            _ => None,
        }
    }
}

impl Sync {
    fn tell_scene(&mut self, told: SceneTold) {
        self.told.push(Told::Scene(Box::new(told)));
    }

    /// Кого й коли бачили. Одним словом: з одного списку чатів їх буває сотня.
    pub(super) fn saw(&mut self, new: impl IntoIterator<Item = (i64, Presence)>) {
        let mut new = new.into_iter().peekable();
        if new.peek().is_none() {
            return;
        }
        let last = self.told.last_mut();
        if let Some(Told::Scene(told)) = last
            && let SceneTold::Seen(all) = &mut **told
            && all.len() < SEEN_MAX
        {
            all.extend(new);
            return;
        }
        self.tell_scene(SceneTold::Seen(new.collect()));
    }

    pub(super) fn scene_request(&self, work: &SceneWork) -> Option<Vec<u8>> {
        use functions::{account, messages};
        Some(match work {
            SceneWork::Onlines(chat) => {
                let peer = self.input(*chat)?;
                messages::GetOnlines { peer }.to_bytes()
            }
            SceneWork::Themes => account::GetChatThemes { hash: 0 }.to_bytes(),
            SceneWork::Walls => account::GetWallPapers { hash: 0 }.to_bytes(),
            SceneWork::Wear { chat, emoji } => messages::SetChatTheme {
                peer: self.input(*chat)?,
                theme: if emoji.is_empty() {
                    enums::InputChatTheme::Empty
                } else {
                    let emoticon = emoji.clone();
                    types::InputChatTheme { emoticon }.into()
                },
            }
            .to_bytes(),
            SceneWork::Hang { chat, wall, both } => {
                let wall = wall.as_deref();
                messages::SetChatWallPaper {
                    for_both: *both && wall.is_some(),
                    revert: *both && wall.is_none(),
                    peer: self.input(*chat)?,
                    wallpaper: wall.map(|hung| match hung.hash {
                        Some(access_hash) => types::InputWallPaper {
                            id: hung.wall.id,
                            access_hash,
                        }
                        .into(),
                        None => types::InputWallPaperNoFile { id: hung.wall.id }.into(),
                    }),
                    settings: wall
                        .and_then(|hung| enums::WallPaperSettings::from_bytes(&hung.settings).ok()),
                    id: None,
                }
                .to_bytes()
            }
        })
    }

    pub(super) fn scene_done(&mut self, work: &SceneWork, body: &[u8]) {
        let told = match work {
            SceneWork::Onlines(chat) => {
                let Ok(enums::ChatOnlines::Onlines(found)) = enums::ChatOnlines::from_bytes(body)
                else {
                    return;
                };
                SceneTold::Onlines {
                    chat: *chat,
                    online: found.onlines.max(0).unsigned_abs(),
                }
            }
            SceneWork::Themes => match enums::account::Themes::from_bytes(body) {
                Ok(enums::account::Themes::Themes(all)) => {
                    SceneTold::Themes(Some(scene::themes(&all.themes)))
                }
                _ => SceneTold::Themes(None),
            },
            SceneWork::Walls => match enums::account::WallPapers::from_bytes(body) {
                Ok(enums::account::WallPapers::Papers(all)) => {
                    SceneTold::Walls(Some(scene::walls(&all.wallpapers)))
                }
                _ => SceneTold::Walls(None),
            },
            // Відповідь — оновлення зі службовим повідомленням, але воно буває й мовчазним.
            SceneWork::Wear { chat, .. } | SceneWork::Hang { chat, .. } => {
                SceneTold::Changed(*chat)
            }
        };
        self.tell_scene(told);
    }

    pub(super) fn scene_failed(&mut self, work: &SceneWork) {
        match work {
            SceneWork::Themes => self.tell_scene(SceneTold::Themes(None)),
            SceneWork::Walls => self.tell_scene(SceneTold::Walls(None)),
            // Вигляд уже показано новим: який він насправді, скаже сервер.
            SceneWork::Wear { chat, .. } | SceneWork::Hang { chat, .. } => {
                self.tell_scene(SceneTold::Changed(*chat));
            }
            SceneWork::Onlines(_) => {}
        }
    }

    /// Оновлення про вигляд. `true` — більше нікому воно не потрібне.
    pub(super) fn overhear_scene(&mut self, update: &enums::Update) -> bool {
        match update {
            enums::Update::UserStatus(u) => {
                let user = parse::user_number(u.user_id).filter(|user| *user != self.me);
                self.saw(user.map(|user| (user, scene::presence(&u.status))));
            }
            enums::Update::PeerWallpaper(u) => {
                if let Some(chat) = parse::number(&u.peer) {
                    self.tell_scene(SceneTold::Changed(chat));
                }
            }
            enums::Update::NewMessage(u) => {
                self.redressed(&u.message);
                return false;
            }
            enums::Update::NewChannelMessage(u) => {
                self.redressed(&u.message);
                return false;
            }
            _ => return false,
        }
        true
    }

    /// Службове про тему чи шпалери: який чат тепер, скажуть лише повні відомості.
    fn redressed(&mut self, message: &enums::Message) {
        if let enums::Message::Service(m) = message
            && matches!(
                m.action,
                enums::MessageAction::SetChatTheme(_) | enums::MessageAction::SetChatWallPaper(_)
            )
            && let Some(chat) = parse::number(&m.peer_id)
        {
            self.tell_scene(SceneTold::Changed(chat));
        }
    }
}

/// [`SceneWork`] як робота.
impl From<SceneWork> for Work {
    fn from(work: SceneWork) -> Self {
        Self::Scene(work)
    }
}
