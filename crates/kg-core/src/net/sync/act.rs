//! Дії над чатами й повідомленнями: звук, очищення, вихід, автовидалення, переходи, хто прочитав,
//! скарга, посилання й запрошення в папки. Частина [`Sync`].
//!
//! Усе це людина просить прямо, крім «побачено» ([`ActWork::Looked`]): його каже екран.

use grammers_mtsender::RpcError;
use grammers_tl_types::{Deserializable, Serializable, enums, functions, types};
use kg_ipc::{ChatRefusal, LINE_MAX, ReportStep, TITLE_MAX, URL_MAX};
use kg_store::chats::{Change, Mark, Peer, Room};

use super::{Kind, Sync, Told, Work};
use crate::net::extra;
use crate::net::parse::{self, bare, line, one_line};

/// Згадок за раз: стрибають до однієї, решта — щоб минути ту, на якій уже стоять.
const UNSEEN: i32 = 10;
/// Повідомлень навколо дати.
const DATED: i32 = 5;
/// Людей у переліку «хто прочитав»: у більших групах сервер його не дає.
const PEOPLE_MAX: usize = 200;
/// Реакцій у переліку за раз.
const REACTED: i32 = 100;
/// Варіантів скарги.
const OPTIONS_MAX: usize = 50;
/// Чим сервер називає варіант скарги; довше — не його.
const OPTION_MAX: usize = 256;
/// Посилань однієї папки й чатів у запрошенні: більше сервер не дозволяє нікому.
const INVITES_MAX: usize = 100;
/// Найдовше ім'я запрошення.
const SLUG_MAX: usize = 128;

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum ActWork {
    /// До якого часу чат мовчить; 0 — не мовчить.
    Mute {
        chat: i64,
        until: i32,
    },
    /// Позначити непрочитаним.
    Mark(i64),
    /// Людина побачила згадки чи реакції цих повідомлень.
    Looked {
        chat: i64,
        ids: Vec<i32>,
    },
    /// Усі згадки (`mentions`) чи реакції розмови побачено.
    AllLooked {
        room: Room,
        mentions: bool,
    },
    /// Стерти історію, а чат лишити. `upto` — останнє повідомлення.
    Clear {
        chat: i64,
        both: bool,
        upto: i32,
    },
    /// Стерти історію разом із чатом.
    Drop {
        chat: i64,
        both: bool,
    },
    /// Вийти зі звичайної групи, а тоді прибрати її.
    Quit(i64),
    /// Видалити свою групу чи канал в усіх.
    Destroy(i64),
    /// Скільки секунд живуть нові повідомлення.
    Lives {
        chat: i64,
        seconds: i32,
    },
    /// Де згадка чи реакція, якої ще не бачили, після повідомлення `after`.
    Unseen {
        room: Room,
        mentions: bool,
        after: i32,
    },
    /// Де перше повідомлення з цього часу.
    Date {
        room: Room,
        date: i32,
    },
    /// Хто прочитав своє повідомлення.
    Readers {
        chat: i64,
        id: i32,
    },
    /// Імена тих, хто прочитав: сервер назвав лише їхні числа.
    Members {
        chat: i64,
        id: i32,
        read: Vec<(i64, i32)>,
    },
    /// Хто відреагував.
    Reacted {
        chat: i64,
        id: i32,
    },
    Report {
        chat: i64,
        ids: Vec<i32>,
        option: Vec<u8>,
        comment: String,
    },
    /// Посилання на повідомлення.
    Link {
        room: Room,
        id: i32,
        album: bool,
    },
    /// Посилання папки.
    Invites(i32),
    Invite {
        folder: i32,
        chats: Vec<i64>,
    },
    Uninvite {
        folder: i32,
        slug: String,
    },
    /// Куди веде запрошення.
    Invited(String),
    Accept {
        slug: String,
        chats: Vec<i64>,
    },
    /// Чи показувати теги папок.
    Tags(bool),
}

/// Посилання папки.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Invite {
    pub(crate) slug: String,
    pub(crate) url: String,
    pub(crate) chats: u16,
}

/// Запрошення в папку.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Invitation {
    pub(crate) slug: String,
    pub(crate) title: String,
    /// Яка це папка в нас; `None` — нова.
    pub(crate) folder: Option<i32>,
    /// Чати, яких у ній ще немає.
    pub(crate) missing: Vec<i64>,
    /// І ті, що вже є.
    pub(crate) there: Vec<i64>,
    pub(crate) peers: Vec<Peer>,
}

/// Хто відреагував, коли й чим.
pub(crate) type Reacted = (i64, i32, Mark);

/// Відповідь сервера, якої в базі не буде.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum ActTold {
    /// Де те, що шукали; 0 — такого немає.
    Place {
        room: Room,
        id: i32,
        /// Шукали згадку (`true`) чи реакцію; `None` — дату.
        unseen: Option<bool>,
    },
    Read {
        chat: i64,
        id: i32,
        /// `None` — сервер не каже.
        read: Option<Vec<(i64, i32)>>,
        peers: Vec<Peer>,
    },
    Reacted {
        chat: i64,
        id: i32,
        all: Vec<Reacted>,
        peers: Vec<Peer>,
    },
    Report {
        chat: i64,
        step: ReportStep,
        title: String,
        options: Vec<(String, Vec<u8>)>,
    },
    /// Порожнє — його немає.
    Link { chat: i64, id: i32, url: String },
    Invites {
        folder: i32,
        all: Result<Vec<Invite>, ChatRefusal>,
    },
    /// `None` — запрошення недійсне.
    Invited(Option<Box<Invitation>>),
}

// Коментар до скарги й запрошення — вміст (інваріант 8).
impl std::fmt::Debug for ActWork {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ActWork(..)")
    }
}

// Хто прочитав і кого запрошують — теж.
impl std::fmt::Debug for ActTold {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ActTold(..)")
    }
}

impl ActWork {
    pub(super) const fn kind(&self) -> Kind {
        match self {
            // Про побачене каже екран, а не людина: його пауза решті заважати не мусить.
            Self::Looked { .. } => Kind::Looks,
            Self::Mark(_) => Kind::Read,
            _ => Kind::Other,
        }
    }

    pub(super) const fn lasts(&self) -> bool {
        matches!(self, Self::Looked { .. })
    }

    /// Чи `old` уже ні до чого.
    pub(super) fn replaces(&self, old: &Self) -> bool {
        match (self, old) {
            (Self::Mute { chat, .. }, Self::Mute { chat: old, .. })
            | (Self::Lives { chat, .. }, Self::Lives { chat: old, .. })
            | (Self::Mark(chat), Self::Mark(old)) => chat == old,
            (Self::Unseen { .. } | Self::Date { .. }, Self::Unseen { .. } | Self::Date { .. })
            | (Self::Readers { .. } | Self::Reacted { .. }, Self::Members { .. })
            | (Self::Invited(_), Self::Invited(_))
            | (Self::Tags(_), Self::Tags(_)) => true,
            (Self::Readers { chat, id }, Self::Readers { chat: c, id: i })
            | (Self::Reacted { chat, id }, Self::Reacted { chat: c, id: i }) => {
                (chat, id) != (c, i)
            }
            (Self::Invites(new), Self::Invites(old)) => new == old,
            (
                Self::AllLooked { room, mentions },
                Self::AllLooked {
                    room: old,
                    mentions: kind,
                },
            ) => (room, mentions) == (old, kind),
            _ => false,
        }
    }

    /// Чат, про який людині сказати «не вдалось»; `None` — дізнається інакше чи не просила.
    pub(super) const fn blames(&self) -> Option<i64> {
        match self {
            Self::Mute { chat, .. }
            | Self::Mark(chat)
            | Self::Clear { chat, .. }
            | Self::Drop { chat, .. }
            | Self::Quit(chat)
            | Self::Destroy(chat)
            | Self::Lives { chat, .. } => Some(*chat),
            Self::AllLooked { room, .. } | Self::Unseen { room, .. } | Self::Date { room, .. } => {
                Some(room.chat)
            }
            Self::Tags(_) | Self::Accept { .. } => Some(0),
            _ => None,
        }
    }
}

/// Адреса, яку можна показати й скопіювати.
fn address(url: &str) -> Option<String> {
    let plain = line(url) == url && url.len() <= URL_MAX && url.starts_with("https://");
    plain.then(|| url.to_owned())
}

/// Ім'я запрошення — кінець його адреси.
fn slug(url: &str) -> Option<String> {
    let (_, slug) = url.rsplit_once("addlist/")?;
    let named = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
    (!slug.is_empty() && slug.len() <= SLUG_MAX && slug.chars().all(named)).then(|| slug.to_owned())
}

fn invite(raw: &enums::ExportedChatlistInvite) -> Option<Invite> {
    let enums::ExportedChatlistInvite::Invite(raw) = raw;
    Some(Invite {
        url: address(&raw.url)?,
        slug: slug(&raw.url)?,
        chats: u16::try_from(raw.peers.len()).unwrap_or(u16::MAX),
    })
}

fn numbers(peers: &[enums::Peer]) -> Vec<i64> {
    let known = peers.iter().filter_map(parse::number);
    known.take(INVITES_MAX).collect()
}

fn chatlist(filter_id: i32) -> enums::InputChatlist {
    types::InputChatlistDialogFilter { filter_id }.into()
}

const fn quiet(until: i32) -> types::InputPeerNotifySettings {
    types::InputPeerNotifySettings {
        show_previews: None,
        silent: None,
        mute_until: Some(until),
        sound: None,
        stories_muted: None,
        stories_hide_sender: None,
        stories_sound: None,
    }
}

const fn dated(message: &enums::Message) -> Option<i32> {
    match message {
        enums::Message::Empty(_) => None,
        enums::Message::Message(m) => Some(m.date),
        enums::Message::Service(m) => Some(m.date),
    }
}

impl Sync {
    /// Те, що до черги не йде: `true` — уже зроблено.
    pub(super) fn add_act(&mut self, new: &ActWork) -> bool {
        // Побачене поспіль — одним запитом: гортають швидше, ніж сервер відповідає.
        // Те, що вже в дорозі, не доповнюємо: сервер почув би лише старе, а побаченим стало б усе.
        if let ActWork::Looked { chat, ids } = new {
            let sent = self.looking;
            for queued in self.works.iter_mut().filter(|q| q.number != sent) {
                if let Work::Act(ActWork::Looked {
                    chat: old,
                    ids: all,
                }) = &mut queued.work
                    && old == chat
                    && all.len().saturating_add(ids.len()) <= kg_ipc::MESSAGES_MAX
                {
                    all.extend(ids);
                    all.sort_unstable();
                    all.dedup();
                    return true;
                }
            }
        }
        self.works
            .retain(|q| !matches!(&q.work, Work::Act(old) if new.replaces(old)));
        false
    }

    fn tell_act(&mut self, told: ActTold) {
        self.told.push(Told::Act(Box::new(told)));
    }

    /// Відповідь не розібрати.
    fn garbled(&mut self, work: &ActWork) -> bool {
        self.refuse(&Work::Act(work.clone()), ChatRefusal::Failed, 0);
        false
    }

    pub(super) fn act_request(&self, work: &ActWork) -> Option<Vec<u8>> {
        use functions::{account, channels, chatlists, messages};
        // «General» — теж тема: без неї сервер узяв би всю групу.
        let inside = |room: &Room| (room.topic != 0).then_some(room.topic);
        Some(match work {
            ActWork::Mute { chat, until } => account::UpdateNotifySettings {
                peer: types::InputNotifyPeer {
                    peer: self.input(*chat)?,
                }
                .into(),
                settings: quiet(*until).into(),
            }
            .to_bytes(),
            ActWork::Mark(chat) => messages::MarkDialogUnread {
                unread: true,
                parent_peer: None,
                peer: self.input_dialog(*chat)?,
            }
            .to_bytes(),
            ActWork::Looked { chat, ids } => {
                let id = ids.clone();
                match self.input_channel(*chat) {
                    Some(channel) => channels::ReadMessageContents { channel, id }.to_bytes(),
                    // Каналу не знаємо, а його номери в особистих чатах означали б інше.
                    None if bare(*chat).is_some() => return None,
                    None => messages::ReadMessageContents { id }.to_bytes(),
                }
            }
            ActWork::AllLooked {
                room,
                mentions: true,
            } => messages::ReadMentions {
                peer: self.input(room.chat)?,
                top_msg_id: inside(room),
            }
            .to_bytes(),
            ActWork::AllLooked { room, .. } => messages::ReadReactions {
                peer: self.input(room.chat)?,
                top_msg_id: inside(room),
                saved_peer_id: None,
            }
            .to_bytes(),
            ActWork::Clear { chat, both, upto } => match self.input_channel(*chat) {
                Some(channel) => channels::DeleteHistory {
                    for_everyone: false,
                    channel,
                    max_id: *upto,
                }
                .to_bytes(),
                None => self.erase(*chat, true, *both)?,
            },
            ActWork::Drop { chat, both } => self.erase(*chat, false, *both)?,
            ActWork::Quit(chat) => messages::DeleteChatUser {
                revoke_history: false,
                chat_id: self.group(*chat)?,
                user_id: enums::InputUser::UserSelf,
            }
            .to_bytes(),
            ActWork::Destroy(chat) => match self.input_channel(*chat) {
                Some(channel) => channels::DeleteChannel { channel }.to_bytes(),
                None => messages::DeleteChat {
                    chat_id: self.group(*chat)?,
                }
                .to_bytes(),
            },
            ActWork::Lives { chat, seconds } => messages::SetHistoryTtl {
                peer: self.input(*chat)?,
                period: *seconds,
            }
            .to_bytes(),
            ActWork::Unseen {
                room,
                mentions,
                after,
            } => {
                // Від найстарішої: з неї починають і офіційні застосунки.
                // Сама `after` у переліку вже могла й не лишитись: її щойно побачили.
                let offset_id = after.saturating_add(1);
                let add_offset = UNSEEN.saturating_neg();
                let (peer, top_msg_id) = (self.input(room.chat)?, inside(room));
                if *mentions {
                    messages::GetUnreadMentions {
                        peer,
                        top_msg_id,
                        offset_id,
                        add_offset,
                        limit: UNSEEN,
                        max_id: 0,
                        min_id: 0,
                    }
                    .to_bytes()
                } else {
                    messages::GetUnreadReactions {
                        peer,
                        top_msg_id,
                        saved_peer_id: None,
                        offset_id,
                        add_offset,
                        limit: UNSEEN,
                        max_id: 0,
                        min_id: 0,
                    }
                    .to_bytes()
                }
            }
            ActWork::Date { room, date } => {
                let peer = self.input(room.chat)?;
                let (offset_id, offset_date) = (0, *date);
                // Кілька новіших за дату й кілька старіших: пізніше за останнє — теж дата.
                let (add_offset, limit) = (DATED.saturating_sub(2).saturating_neg(), DATED);
                let (max_id, min_id, hash) = (0, 0, 0);
                if room.topic == 0 {
                    messages::GetHistory {
                        peer,
                        offset_id,
                        offset_date,
                        add_offset,
                        limit,
                        max_id,
                        min_id,
                        hash,
                    }
                    .to_bytes()
                } else {
                    messages::GetReplies {
                        peer,
                        msg_id: room.topic,
                        offset_id,
                        offset_date,
                        add_offset,
                        limit,
                        max_id,
                        min_id,
                        hash,
                    }
                    .to_bytes()
                }
            }
            ActWork::Readers { chat, id } => match self.input(*chat)? {
                peer @ enums::InputPeer::User(_) => {
                    messages::GetOutboxReadDate { peer, msg_id: *id }.to_bytes()
                }
                peer => messages::GetMessageReadParticipants { peer, msg_id: *id }.to_bytes(),
            },
            ActWork::Members { chat, .. } => channels::GetParticipants {
                channel: self.input_channel(*chat)?,
                filter: enums::ChannelParticipantsFilter::ChannelParticipantsRecent,
                offset: 0,
                limit: i32::try_from(PEOPLE_MAX).unwrap_or(i32::MAX),
                hash: 0,
            }
            .to_bytes(),
            ActWork::Reacted { chat, id } => messages::GetMessageReactionsList {
                peer: self.input(*chat)?,
                id: *id,
                reaction: None,
                offset: None,
                limit: REACTED,
            }
            .to_bytes(),
            ActWork::Report {
                chat,
                ids,
                option,
                comment,
            } => messages::Report {
                peer: self.input(*chat)?,
                id: ids.clone(),
                option: option.clone(),
                message: comment.clone(),
            }
            .to_bytes(),
            ActWork::Link { room, id, album } => channels::ExportMessageLink {
                grouped: *album,
                thread: room.topic != 0,
                channel: self.input_channel(room.chat)?,
                id: *id,
            }
            .to_bytes(),
            ActWork::Invites(folder) => chatlists::GetExportedInvites {
                chatlist: chatlist(*folder),
            }
            .to_bytes(),
            ActWork::Invite { folder, chats } => chatlists::ExportChatlistInvite {
                chatlist: chatlist(*folder),
                title: String::new(),
                peers: self.inputs(chats)?,
            }
            .to_bytes(),
            ActWork::Uninvite { folder, slug } => chatlists::DeleteExportedInvite {
                chatlist: chatlist(*folder),
                slug: slug.clone(),
            }
            .to_bytes(),
            ActWork::Invited(slug) => {
                chatlists::CheckChatlistInvite { slug: slug.clone() }.to_bytes()
            }
            ActWork::Accept { slug, chats } => chatlists::JoinChatlistInvite {
                slug: slug.clone(),
                peers: self.inputs(chats)?,
            }
            .to_bytes(),
            ActWork::Tags(on) => messages::ToggleDialogFilterTags { enabled: *on }.to_bytes(),
        })
    }

    /// Стерти історію не каналу: чат лишається (`just_clear`) чи зникає разом із нею.
    fn erase(&self, chat: i64, just_clear: bool, revoke: bool) -> Option<Vec<u8>> {
        let request = functions::messages::DeleteHistory {
            just_clear,
            revoke,
            peer: self.input(chat)?,
            max_id: 0,
            min_date: None,
            max_date: None,
        };
        Some(request.to_bytes())
    }

    /// Номер звичайної групи.
    fn group(&self, chat: i64) -> Option<i64> {
        match self.input(chat)? {
            enums::InputPeer::Chat(c) => Some(c.chat_id),
            _ => None,
        }
    }

    /// Усі названі чати або жодного: мовчки не викидаємо нікого.
    fn inputs(&self, chats: &[i64]) -> Option<Vec<enums::InputPeer>> {
        chats.iter().map(|chat| self.input(*chat)).collect()
    }

    /// Сервер зробив. `true` — лише частину: просити ще.
    pub(super) fn act_done(&mut self, work: &ActWork, body: &[u8]) -> bool {
        let told = match work {
            ActWork::Mute { chat, until } => {
                self.changes.push(Change::Hush {
                    whom: kg_store::chats::Hush::Chat(*chat),
                    until: Some(*until),
                });
                return false;
            }
            ActWork::Mark(chat) => {
                let (chat, on) = (*chat, true);
                self.changes.push(Change::Marked { chat, on });
                return false;
            }
            ActWork::Looked { chat, ids } => {
                let (chat, ids) = (*chat, ids.clone());
                self.changes.push(Change::Looked { chat, ids });
                return false;
            }
            ActWork::AllLooked { room, mentions } => {
                if self.erased(room.chat, body) {
                    return true;
                }
                let (room, mentions) = (*room, *mentions);
                self.changes.push(Change::AllLooked { room, mentions });
                return false;
            }
            ActWork::Clear { chat, .. } => {
                if bare(*chat).is_none() && self.erased(*chat, body) {
                    return true;
                }
                self.changes.push(Change::Cleared(*chat));
                return false;
            }
            ActWork::Drop { chat, .. } => {
                if self.erased(*chat, body) {
                    return true;
                }
                self.leave(*chat);
                return false;
            }
            ActWork::Quit(chat) => {
                let (chat, both) = (*chat, false);
                self.push(Work::Act(ActWork::Drop { chat, both }));
                return false;
            }
            ActWork::Destroy(chat) => {
                self.leave(*chat);
                return false;
            }
            ActWork::Lives { chat, seconds } => {
                let (chat, seconds) = (*chat, *seconds);
                self.changes.push(Change::Lives { chat, seconds });
                return false;
            }
            ActWork::Unseen {
                room,
                mentions,
                after,
            } => {
                let Some(all) = self.places(body) else {
                    return self.garbled(work);
                };
                let next = all.iter().map(|(id, _)| *id).filter(|id| id > after).min();
                let (room, mentions) = (*room, *mentions);
                match next {
                    // Далі немає: з початку.
                    None if *after > 0 => {
                        let after = 0;
                        self.push(Work::Act(ActWork::Unseen {
                            room,
                            mentions,
                            after,
                        }));
                        return false;
                    }
                    // Сервер каже, що побачено все: наш лічильник помилявся.
                    None => self.changes.push(Change::AllLooked { room, mentions }),
                    Some(_) => {}
                }
                ActTold::Place {
                    room,
                    id: next.unwrap_or(0),
                    unseen: Some(mentions),
                }
            }
            ActWork::Date { room, date } => {
                let Some(all) = self.places(body) else {
                    return self.garbled(work);
                };
                let later = all.iter().filter(|(_, at)| at >= date);
                let first = later.map(|(id, _)| *id).min();
                let last = all.iter().map(|(id, _)| *id).max();
                ActTold::Place {
                    room: *room,
                    id: first.or(last).unwrap_or(0),
                    unseen: None,
                }
            }
            ActWork::Readers { chat, id } => return self.readers(*chat, *id, body),
            ActWork::Members { chat, id, read } => {
                use enums::channels::ChannelParticipants as P;
                let peers = match P::from_bytes(body) {
                    Ok(P::Participants(found)) => self.met(&found.users, &found.chats),
                    _ => Vec::new(),
                };
                ActTold::Read {
                    chat: *chat,
                    id: *id,
                    read: Some(read.clone()),
                    peers,
                }
            }
            ActWork::Reacted { chat, id } => {
                let found = enums::messages::MessageReactionsList::from_bytes(body);
                let Ok(enums::messages::MessageReactionsList::List(found)) = found else {
                    return self.garbled(work);
                };
                let one = |raw: &enums::MessagePeerReaction| {
                    let enums::MessagePeerReaction::Reaction(raw) = raw;
                    let mark = extra::marks(std::slice::from_ref(&raw.reaction)).pop()?;
                    Some((parse::number(&raw.peer_id)?, raw.date.max(0), mark))
                };
                ActTold::Reacted {
                    chat: *chat,
                    id: *id,
                    all: found
                        .reactions
                        .iter()
                        .filter_map(one)
                        .take(PEOPLE_MAX)
                        .collect(),
                    peers: self.met(&found.users, &found.chats),
                }
            }
            ActWork::Report { chat, .. } => match enums::ReportResult::from_bytes(body) {
                Ok(raw) => reported(*chat, raw),
                Err(_) => return self.garbled(work),
            },
            ActWork::Link { room, id, .. } => {
                let found = enums::ExportedMessageLink::from_bytes(body).ok();
                let url = found.and_then(|enums::ExportedMessageLink::Link(l)| address(&l.link));
                ActTold::Link {
                    chat: room.chat,
                    id: *id,
                    url: url.unwrap_or_default(),
                }
            }
            ActWork::Invites(folder) => {
                use enums::chatlists::ExportedInvites as E;
                let Ok(E::Invites(found)) = E::from_bytes(body) else {
                    return self.garbled(work);
                };
                self.peers(&found.users, &found.chats);
                let all = found.invites.iter().filter_map(invite);
                ActTold::Invites {
                    folder: *folder,
                    all: Ok(all.take(INVITES_MAX).collect()),
                }
            }
            ActWork::Invite { folder, .. } => {
                use enums::chatlists::ExportedChatlistInvite as E;
                // Папка від цього стає спільною: далі її правлять інакше.
                if let Ok(E::Invite(made)) = E::from_bytes(body) {
                    let shared = parse::server_folder(&made.filter, self.me);
                    self.changes.extend(shared.map(Change::Folder));
                }
                self.push(Work::Act(ActWork::Invites(*folder)));
                return false;
            }
            ActWork::Uninvite { folder, .. } => {
                self.push(Work::Act(ActWork::Invites(*folder)));
                return false;
            }
            ActWork::Invited(slug) => ActTold::Invited(self.invited(slug, body).map(Box::new)),
            // Папку й чати назвуть оновлення з відповіді.
            ActWork::Accept { .. } => return false,
            ActWork::Tags(on) => {
                self.changes.push(Change::Tags(*on));
                return false;
            }
        };
        self.tell_act(told);
        false
    }

    /// Номери й дати повідомлень відповіді.
    fn places(&mut self, body: &[u8]) -> Option<Vec<(i32, i32)>> {
        let found = enums::messages::Messages::from_bytes(body).ok()?;
        let (messages, _) = self.unpacked(found)?;
        let all = messages.iter().filter_map(|m| Some((m.id(), dated(m)?)));
        Some(all.filter(|(id, _)| *id > 0).collect())
    }

    fn readers(&mut self, chat: i64, id: i32, body: &[u8]) -> bool {
        let read = if chat > 0 {
            let when = enums::OutboxReadDate::from_bytes(body);
            when.ok()
                .map(|enums::OutboxReadDate::Date(when)| vec![(chat, when.date.max(0))])
        } else {
            let all = Vec::<enums::ReadParticipantDate>::from_bytes(body);
            all.ok().map(|all| {
                let one = |enums::ReadParticipantDate::Date(one): &enums::ReadParticipantDate| {
                    (one.user_id, one.date.max(0))
                };
                all.iter().map(one).take(PEOPLE_MAX).collect()
            })
        };
        // Кого ми ще не чули, того назве перелік учасників: самі числа людині нічого не скажуть.
        let stranger = |(user, _): &(i64, i32)| *user != self.me && !self.hashes.contains_key(user);
        if let Some(read) = &read
            && read.iter().any(stranger)
            && bare(chat).is_some()
        {
            let read = read.clone();
            self.push(Work::Act(ActWork::Members { chat, id, read }));
            return false;
        }
        self.tell_act(ActTold::Read {
            chat,
            id,
            read,
            peers: Vec::new(),
        });
        false
    }

    fn invited(&mut self, slug: &str, body: &[u8]) -> Option<Invitation> {
        use enums::chatlists::ChatlistInvite as I;
        let blank = Invitation {
            slug: slug.to_owned(),
            title: String::new(),
            folder: None,
            missing: Vec::new(),
            there: Vec::new(),
            peers: Vec::new(),
        };
        Some(match I::from_bytes(body).ok()? {
            I::Invite(found) => {
                let enums::TextWithEntities::Entities(title) = &found.title;
                Invitation {
                    title: one_line(&title.text, TITLE_MAX.min(LINE_MAX)),
                    missing: numbers(&found.peers),
                    peers: self.met(&found.users, &found.chats),
                    ..blank
                }
            }
            I::Already(found) => Invitation {
                folder: Some(found.filter_id),
                missing: numbers(&found.missing_peers),
                there: numbers(&found.already_peers),
                peers: self.met(&found.users, &found.chats),
                ..blank
            },
        })
    }

    /// Не вийшло, а UI чекає на відповідь саме про це.
    pub(super) fn act_failed(&mut self, work: &ActWork, why: ChatRefusal) {
        let told = match work {
            ActWork::Readers { chat, id } => ActTold::Read {
                chat: *chat,
                id: *id,
                read: None,
                peers: Vec::new(),
            },
            ActWork::Members { chat, id, read } => ActTold::Read {
                chat: *chat,
                id: *id,
                read: Some(read.clone()),
                peers: Vec::new(),
            },
            ActWork::Reacted { chat, id } => ActTold::Reacted {
                chat: *chat,
                id: *id,
                all: Vec::new(),
                peers: Vec::new(),
            },
            ActWork::Report { chat, .. } => ActTold::Report {
                chat: *chat,
                step: ReportStep::Failed,
                title: String::new(),
                options: Vec::new(),
            },
            ActWork::Link { room, id, .. } => ActTold::Link {
                chat: room.chat,
                id: *id,
                url: String::new(),
            },
            ActWork::Invites(folder)
            | ActWork::Invite { folder, .. }
            | ActWork::Uninvite { folder, .. } => ActTold::Invites {
                folder: *folder,
                all: Err(why),
            },
            ActWork::Invited(_) => ActTold::Invited(None),
            _ => return,
        };
        self.tell_act(told);
    }

    /// Відмови, які кажуть більше, ніж «не вийшло». `true` — уже враховано.
    pub(super) fn act_refused(&mut self, work: &ActWork, error: &RpcError) -> bool {
        match (work, error.name.as_str()) {
            // Нас там уже немає: лишилось прибрати чат.
            (ActWork::Quit(chat), "USER_NOT_PARTICIPANT" | "CHAT_ID_INVALID") => {
                let (chat, both) = (*chat, false);
                self.push(Work::Act(ActWork::Drop { chat, both }));
            }
            // Співрозмовник ще не читав: відповідь, а не відмова.
            (ActWork::Readers { chat, id }, "MESSAGE_NOT_READ_YET") => {
                self.tell_act(ActTold::Read {
                    chat: *chat,
                    id: *id,
                    read: Some(Vec::new()),
                    peers: Vec::new(),
                });
            }
            _ => return false,
        }
        true
    }
}

fn reported(chat: i64, raw: enums::ReportResult) -> ActTold {
    use enums::ReportResult as R;
    let (step, title, options) = match raw {
        R::ChooseOption(choose) => {
            let options = choose.options.iter().filter_map(|option| {
                let enums::MessageReportOption::Option(option) = option;
                let known = !option.option.is_empty() && option.option.len() <= OPTION_MAX;
                known.then(|| (line(&option.text), option.option.clone()))
            });
            let options = options.take(OPTIONS_MAX).collect();
            (ReportStep::Choose, line(&choose.title), options)
        }
        // Далі йде той самий варіант, лише з поясненням.
        R::AddComment(add) if add.option.len() <= OPTION_MAX => {
            let step = if add.optional {
                ReportStep::Explain
            } else {
                ReportStep::MustExplain
            };
            (step, String::new(), vec![(String::new(), add.option)])
        }
        R::AddComment(_) => (ReportStep::Failed, String::new(), Vec::new()),
        R::Reported => (ReportStep::Done, String::new(), Vec::new()),
    };
    ActTold::Report {
        chat,
        step,
        title,
        options,
    }
}
