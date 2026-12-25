//! Дії над чатами й повідомленнями очима UI: кілька чатів одразу, видалення й пересилання пачкою,
//! переходи, хто прочитав, скарга, запрошення й теги папок. Частина [`Book`].
//!
//! Що з чатом можна, каже [`acts`], і лише він: UI показує те саме, а прохання про решту — мимо.
//! Фрагмент для цитати ядро бере зі своєї бази: UI називає лише його межі (інваріант 17).

use std::collections::BTreeSet;

use kg_ipc::{
    ActAsk, ActNews, COMMENT_MAX, ChatKind, ChatRefusal, ChatView, Content, FORWARD_MAX, InviteAsk,
    InviteChat, InviteInfo, InviteList, Invited, MESSAGES_MAX, PICKED_MAX, ReplyTo, ReportInfo,
    ReportStep, RowAct, Someone, TAG_COLORS, TagAsk, TagList, ToUi, WhoList, chat_acts, cover,
    unpack,
};
use kg_store::StoreError;
use kg_store::chats::{
    Change, Chats, Folder, Header, Hush, Outgoing, Peer, Quote, Room, Shown, message_flags,
    peer_flags,
};

use super::duty::is_premium;
use super::talk::{can_leave, highest, place, room_of, shelf};
use super::{
    Answer, Ask, Book, Cargo, Parcel, Stamp, View, content_of, extra, join, kind, own_marks,
};
use crate::files::Envelope;
use crate::net::{self, ActTold, ActWork, Invitation, Invite, LAYER, TalkWork, Work, line};
use crate::secret::{Wish, is_secret};

/// Найдовша цитата, одиниць UTF-16: `quote_length_max`.
const QUOTE_MAX: usize = 1024;
/// Скільки сервер пам'ятає, хто прочитав: `chat_read_mark_expire_period` і
/// `pm_read_date_expire_period`.
const READ_KEPT: i64 = 7 * 24 * 60 * 60;
/// Доба: автовидалення сервер міряє ними.
const DAY: u32 = 24 * 60 * 60;
/// Найдовше автовидалення.
const LIVES_MAX: u32 = 366 * DAY;

/// Чого хоче UI.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Acting {
    Chats {
        act: RowAct,
        chats: Vec<i64>,
    },
    ReadAll(ChatView),
    Lives {
        chat: i64,
        seconds: u32,
    },
    Spread {
        from: i64,
        to: Vec<Room>,
        bare: kg_ipc::Bare,
        ids: Vec<i64>,
    },
    Seek {
        room: Room,
        to: kg_ipc::Seek,
    },
    Who {
        chat: i64,
        id: i64,
    },
    Report {
        chat: i64,
        option: Option<u8>,
        comment: String,
        ids: Vec<i64>,
    },
    Link {
        chat: i64,
        id: i64,
    },
    ShowInvites(i32),
    NewInvite {
        folder: i32,
        chats: Vec<i64>,
    },
    DropInvite {
        folder: i32,
        at: u16,
    },
    Accept(Vec<i64>),
    Tags(TagAsk),
    Seen {
        chat: i64,
        ids: Vec<i64>,
    },
}

impl Acting {
    /// Кому сказати про відмову; 0 — це не про один чат.
    pub(super) const fn chat(&self) -> i64 {
        match self {
            Self::Chats { chats, .. } => match chats.as_slice() {
                [chat] => *chat,
                _ => 0,
            },
            Self::Spread { from, .. } => *from,
            Self::Seek { room, .. } => room.chat,
            Self::Lives { chat, .. }
            | Self::Who { chat, .. }
            | Self::Report { chat, .. }
            | Self::Link { chat, .. }
            | Self::Seen { chat, .. } => *chat,
            Self::ReadAll(_)
            | Self::ShowInvites(_)
            | Self::NewInvite { .. }
            | Self::DropInvite { .. }
            | Self::Accept(_)
            | Self::Tags(_) => 0,
        }
    }

    /// Чи `old`, що ще чекає, уже ні до чого.
    pub(crate) fn replaces(&self, old: &Self) -> bool {
        match (self, old) {
            (Self::Seek { .. }, Self::Seek { to, .. }) => {
                !matches!(to, kg_ipc::Seek::MentionsSeen | kg_ipc::Seek::ReactionsSeen)
            }
            (Self::Who { .. }, Self::Who { .. }) => true,
            (Self::ShowInvites(new), Self::ShowInvites(old)) => new == old,
            (Self::ReadAll(new), Self::ReadAll(old)) => new == old,
            _ => false,
        }
    }
}

impl From<ActAsk<'_>> for Ask {
    fn from(ask: ActAsk<'_>) -> Self {
        Self::Act(Box::new(match ask {
            ActAsk::Chats { act, chats } => Acting::Chats {
                act,
                chats: distinct(chats.all()),
            },
            ActAsk::ReadAll(view) => Acting::ReadAll(view),
            ActAsk::Lives { chat, seconds } => Acting::Lives { chat, seconds },
            ActAsk::Delete { chat, for_all, ids } => {
                let ids = distinct(ids.all());
                return Self::Delete { chat, ids, for_all };
            }
            ActAsk::Spread {
                from,
                bare,
                to,
                ids,
            } => {
                let mut rooms: Vec<Room> = Vec::new();
                for (chat, topic) in to.all() {
                    let room = Room { chat, topic };
                    if !rooms.contains(&room) {
                        rooms.push(room);
                    }
                }
                Acting::Spread {
                    from,
                    to: rooms,
                    bare,
                    ids: ids.all().collect(),
                }
            }
            ActAsk::Seek { chat, topic, to } => Acting::Seek {
                room: Room { chat, topic },
                to,
            },
            ActAsk::Who { chat, id } => Acting::Who { chat, id },
            ActAsk::Report {
                chat,
                option,
                comment,
                ids,
            } => Acting::Report {
                chat,
                option,
                comment: comment.trim().to_owned(),
                ids: distinct(ids.all()),
            },
            ActAsk::Link { chat, id } => Acting::Link { chat, id },
            ActAsk::Peek { chat, topic, at } => {
                let room = Room { chat, topic };
                // Секретний відкривають лише по-справжньому: надіслане в нього перегляду не знімає.
                let peek = !is_secret(chat);
                return Self::Open { room, at, peek };
            }
            ActAsk::Invites(InviteAsk::Show(folder)) => Acting::ShowInvites(folder),
            ActAsk::Invites(InviteAsk::New { folder, chats }) => Acting::NewInvite {
                folder,
                chats: distinct(chats.all()),
            },
            ActAsk::Invites(InviteAsk::Drop { folder, at }) => Acting::DropInvite { folder, at },
            ActAsk::Invites(InviteAsk::Join(chats)) => Acting::Accept(distinct(chats.all())),
            ActAsk::Tags(ask) => Acting::Tags(ask),
            // Файл — справа вибраного (`Files::replace`): сюди воно приходить уже поштою.
            ActAsk::Replace { chat, .. } => Acting::Seen {
                chat,
                ids: Vec::new(),
            },
            ActAsk::Seen { chat, ids } => Acting::Seen {
                chat,
                ids: distinct(ids.all()),
            },
        }))
    }
}

/// Без повторів і в тому самому порядку.
fn distinct(all: impl Iterator<Item = i64>) -> Vec<i64> {
    let mut seen = std::collections::HashSet::new();
    all.filter(|one| seen.insert(*one)).collect()
}

/// Скарга, на яку сервер щойно спитав, на що саме.
struct Reporting {
    chat: i64,
    ids: Vec<i32>,
    /// Чим він називає варіанти: UI знає лише їхні номери.
    options: Vec<Vec<u8>>,
}

/// Чия відповідь ще не прийшла.
struct Asking {
    chat: i64,
    id: i32,
    /// Відповідей, яких ще чекаємо.
    waits: u8,
    known: bool,
    read: Vec<(i64, i32)>,
    reacted: Vec<(i64, i32, kg_store::chats::Mark)>,
    peers: Vec<Peer>,
}

/// Що з цього зараз показано.
#[derive(Default)]
pub(super) struct Deeds {
    /// Згадка (`true`) чи реакція, на якій людина вже стоїть: далі — наступна.
    at: Option<(Room, bool, i32)>,
    who: Option<Asking>,
    report: Option<Reporting>,
    /// Посилання папки, кожне під своїм номером: ним його й відкликають.
    invites: Option<(i32, Vec<(u16, Invite)>)>,
    /// Номер наступного посилання.
    numbered: u16,
    /// Групи, які позначено прочитаними раніше, ніж завантажились їхні теми.
    reading: BTreeSet<i64>,
    invited: Option<Invitation>,
    /// Що про теги вже сказано.
    tags: Option<TagList>,
}

impl Deeds {
    /// Чат закрито: відповіді про нього вже ні до чого.
    pub(super) fn closed(&mut self) {
        (self.at, self.who, self.report) = (None, None, None);
    }

    /// Папки спитано знову: сказати про теги ще раз.
    pub(super) fn retell(&mut self) {
        self.tags = None;
    }
}

const fn told(news: ActNews) -> ToUi {
    ToUi::Act(news)
}

const fn act(work: ActWork) -> Work {
    Work::Act(work)
}

/// Що можна зробити з чатом: [`chat_acts`].
pub(super) fn acts(header: &Header) -> u16 {
    use chat_acts as can;
    let has = |flag| header.flags & flag != 0;
    let on = |yes: bool, act: u16| if yes { act } else { 0 };
    let kind = kind(header);
    // Канал чи супергрупа: повідомлення там одне на всіх.
    let shared = net::bare(header.chat).is_some() && !is_secret(header.chat);
    let group = matches!(kind, ChatKind::Group | ChatKind::Channel);
    let talks = matches!(kind, ChatKind::Person | ChatKind::Bot);
    if has(peer_flags::HIDDEN) {
        return on(shared, can::REPORT | can::LINK);
    }
    if kind == ChatKind::Secret {
        // Стерте тут стирається в обох, тож і вибору немає.
        return can::CLEAR | can::DELETE | can::DELETE_BOTH | can::MUTE | can::MARK;
    }
    let owner = has(peer_flags::OWNER);
    // Публічну групу читають і ті, хто не в ній: стерти її «в себе» сервер не дає.
    let clears = talks
        || kind == ChatKind::Saved
        || (kind == ChatKind::Group
            && (!shared || !has(peer_flags::PUBLIC) || has(peer_flags::DELETE)));
    on(clears, can::CLEAR)
        | on(kind == ChatKind::Person, can::CLEAR_BOTH | can::DELETE_BOTH)
        // Свій канал не лишають, а видаляють.
        | on(!(owner && shared), can::DELETE)
        | on(group && !(owner && shared), can::LEAVE)
        | on(group && owner, can::DESTROY)
        | on(
            kind == ChatKind::Person || (group && has(peer_flags::INFO)),
            can::LIVES,
        )
        | on(kind != ChatKind::Saved, can::MUTE)
        | on(kind != ChatKind::Saved && !owner, can::REPORT)
        | on(shared, can::LINK)
        | can::MARK
}

/// Чи є тут згадка чи реакція, якої людина ще не бачила. Чуже голосове й одноразове сюди не
/// входять: «побачено» сервер зрозумів би як «прослухано» (`forks.md` §5, п. 1.4).
pub(super) fn is_fresh(shown: &Shown) -> bool {
    let has = |flag| shown.flags & flag != 0;
    let opens =
        !shown.out && (has(message_flags::UNHEARD) || content_of(shown) == Content::OneTime);
    shown.id > 0 && has(message_flags::MENTION | message_flags::REACTED) && !opens
}

/// На що відповідають: повідомлення, його фрагмент і той самий фрагмент для показу.
#[derive(Default)]
pub(super) struct Answering {
    pub(super) reply: i32,
    pub(super) quote: Option<Quote>,
    pub(super) excerpt: String,
}

/// Розбирає, на що відповідають. Фрагмент захищеного чи одноразового не цитується: у цитаті він
/// вийшов би з повідомлення, яке копіювати не можна.
pub(super) fn answering(
    db: &Chats<'_>,
    chat: i64,
    to: ReplyTo,
) -> Result<Result<Answering, ChatRefusal>, StoreError> {
    let reply = super::reply_to(to.id);
    let plain = Answering {
        reply,
        ..Answering::default()
    };
    if to.len == 0 || reply == 0 || is_secret(chat) {
        return Ok(Ok(plain));
    }
    let (Some(header), Some(shown)) = (db.header(chat)?, db.message(chat, to.id)?) else {
        return Ok(Err(ChatRefusal::Gone));
    };
    let view = View::new(&header, 0).message(&shown);
    if view.protected || view.content == Content::OneTime {
        return Ok(Err(ChatRefusal::Forbidden));
    }
    let Some(quote) = fragment(&shown.text, &shown.marks, to.start, to.len) else {
        return Ok(Err(ChatRefusal::Gone));
    };
    if quote.text.encode_utf16().count() > QUOTE_MAX {
        return Ok(Err(ChatRefusal::TooLong));
    }
    Ok(Ok(Answering {
        reply,
        excerpt: line(&cover(&quote.text, &quote.marks)),
        quote: Some(quote),
    }))
}

/// Фрагмент тексту з `start`, `len` одиниць UTF-16, без пробілів по краях. `None` — такого в тексті
/// вже немає, або межа ріже літеру.
fn fragment(text: &str, marks: &[u8], start: u16, len: u16) -> Option<Quote> {
    let place = |units: usize| {
        let mut left = units;
        for (at, c) in text.char_indices() {
            if left == 0 {
                return Some(at);
            }
            left = left.checked_sub(c.len_utf16())?;
        }
        (left == 0).then_some(text.len())
    };
    let end = usize::from(start).saturating_add(len.into());
    let picked = text.get(place(start.into())?..place(end)?)?;
    let part = picked.trim();
    let skipped = picked.len().saturating_sub(picked.trim_start().len());
    let skipped = picked.get(..skipped)?.encode_utf16().count();
    let at = usize::from(start).saturating_add(skipped);
    let whole = part.encode_utf16().count();
    let clip = |place: u16| usize::from(place).clamp(at, at.saturating_add(whole));
    let marks = unpack(text, marks).unwrap_or_default().into_iter();
    let marks = marks.filter_map(|mark| {
        let (from, to) = (clip(mark.start), clip(mark.start.saturating_add(mark.len)));
        let (from, to) = (from.saturating_sub(at), to.saturating_sub(at));
        let len = u16::try_from(to.saturating_sub(from))
            .ok()
            .filter(|len| *len > 0)?;
        Some(kg_ipc::Mark {
            start: u16::try_from(from).ok()?,
            len,
            ..mark
        })
    });
    let marks = kg_ipc::pack(part, marks.collect()).0;
    (!part.is_empty()).then(|| Quote {
        // Посилання й згадки в цитаті — просто текст.
        marks: own_marks(part, &marks, part),
        text: part.to_owned(),
        at: i32::try_from(at).unwrap_or(i32::MAX),
    })
}

impl Book {
    pub(super) fn act(
        &mut self,
        db: &mut Chats<'_>,
        acting: Acting,
        stamp: Stamp,
    ) -> Result<Answer, StoreError> {
        let now = stamp.now;
        let refuse = |chat, why| Ok(Answer::refuse(chat, why));
        let mut answer = Answer::default();
        match acting {
            Acting::Chats { act, chats } => self.act_on(db, act, &chats, now),
            Acting::ReadAll(view) => {
                let all = db.unseen(shelf(view), now)?;
                let all: Vec<i64> = all.into_iter().map(|one| one.chat).collect();
                self.read_whole(db, &all, now)
            }
            Acting::Lives { chat, seconds } => {
                let may = db
                    .header(chat)?
                    .is_some_and(|header| acts(&header) & chat_acts::LIVES != 0);
                if !may {
                    return refuse(chat, ChatRefusal::Forbidden);
                }
                if seconds % DAY != 0 || seconds > LIVES_MAX {
                    return refuse(chat, ChatRefusal::Failed);
                }
                let seconds = i32::try_from(seconds).unwrap_or(0);
                answer
                    .works
                    .push(self::act(ActWork::Lives { chat, seconds }));
                Ok(answer)
            }
            Acting::Spread {
                from,
                to,
                bare,
                ids,
            } => self.forward(db, (from, &ids), &to, bare, now),
            Acting::Seek { room, to } => self.jump(db, room, to),
            Acting::Who { chat, id } => self.ask_who(db, chat, id, now),
            Acting::Report {
                chat,
                option,
                comment,
                ids,
            } => self.report(db, (chat, &ids), option, comment),
            Acting::Link { chat, id } => {
                let header = db.header(chat)?;
                let may = header.is_some_and(|header| acts(&header) & chat_acts::LINK != 0);
                let shown = db.message(chat, id)?.filter(|_| may);
                let (Some(shown), Ok(id)) = (shown, i32::try_from(id)) else {
                    let url = String::new();
                    answer.tell.push(told(ActNews::Link { chat, id, url }));
                    return Ok(answer);
                };
                answer.works.push(self::act(ActWork::Link {
                    room: Room {
                        chat,
                        topic: shown.topic,
                    },
                    id,
                    album: shown.album.is_some(),
                }));
                Ok(answer)
            }
            Acting::ShowInvites(folder) => self.show_invites(db, folder),
            Acting::NewInvite { folder, chats } => {
                let known = shareable(db, folder)?.unwrap_or_default();
                let may = |chat: &i64| known.iter().any(|one| one.on && one.chat == *chat);
                if chats.is_empty() || !chats.iter().all(may) {
                    return refuse(0, ChatRefusal::Forbidden);
                }
                answer
                    .works
                    .push(self::act(ActWork::Invite { folder, chats }));
                Ok(answer)
            }
            Acting::DropInvite { folder, at } => {
                let known = self.deeds.invites.as_ref().filter(|(id, _)| *id == folder);
                let invite = known.and_then(|(_, all)| all.iter().find(|(one, _)| *one == at));
                let Some(slug) = invite.map(|(_, invite)| invite.slug.clone()) else {
                    return refuse(0, ChatRefusal::Gone);
                };
                answer
                    .works
                    .push(self::act(ActWork::Uninvite { folder, slug }));
                Ok(answer)
            }
            Acting::Accept(chats) => {
                let Some(invited) = &self.deeds.invited else {
                    return refuse(0, ChatRefusal::Gone);
                };
                let known = |chat: &i64| invited.missing.contains(chat);
                if chats.is_empty() || !chats.iter().all(known) {
                    return refuse(0, ChatRefusal::Failed);
                }
                let slug = invited.slug.clone();
                answer
                    .works
                    .push(self::act(ActWork::Accept { slug, chats }));
                Ok(answer)
            }
            Acting::Tags(ask) => self.tag(db, ask, now),
            Acting::Seen { chat, ids } => {
                let open = self.open.as_ref();
                if is_secret(chat) || open.is_none_or(|open| open.room.chat != chat || open.peek) {
                    return Ok(answer);
                }
                let shown = db.messages(chat, &ids)?;
                let ids = shown.iter().filter(|shown| is_fresh(shown));
                let ids: Vec<i32> = ids.filter_map(|m| i32::try_from(m.id).ok()).collect();
                if !ids.is_empty() {
                    answer.works.push(self::act(ActWork::Looked { chat, ids }));
                }
                Ok(answer)
            }
        }
    }

    /// Одне й те саме з кількома чатами. Чого з котримось не можна, те минаємо, а коли не можна з
    /// жодним — відмовляємо.
    fn act_on(
        &mut self,
        db: &mut Chats<'_>,
        act: RowAct,
        chats: &[i64],
        now: i32,
    ) -> Result<Answer, StoreError> {
        if chats.len() > PICKED_MAX {
            return Ok(Answer::refuse(0, ChatRefusal::TooMany));
        }
        let mut known = Vec::with_capacity(chats.len());
        for chat in chats {
            known.extend(db.header(*chat)?.map(|header| (acts(&header), header)));
        }
        match act {
            RowAct::Read(true) => {
                let all: Vec<i64> = known.iter().map(|(_, header)| header.chat).collect();
                return self.read_whole(db, &all, now);
            }
            RowAct::Pin(ChatView::Folder(id), on) => {
                let all: Vec<i64> = known.iter().map(|(_, header)| header.chat).collect();
                return self.pin_in(db, id, &all, on, now);
            }
            _ => {}
        }
        // Секретних чатів сервер не знає: їхні звук, архів і закріплення — лише тут.
        let (mut answer, mut here, mut away) = (Answer::default(), Vec::new(), Vec::new());
        let mut wishes = Vec::new();
        for (may, header) in &known {
            let (chat, secret) = (header.chat, is_secret(header.chat));
            let can = |act| may & act != 0;
            let work = match act {
                RowAct::Mute(until) if can(chat_acts::MUTE) && secret => {
                    let (whom, until) = (Hush::Chat(chat), Some(until));
                    here.push(Change::Hush { whom, until });
                    continue;
                }
                RowAct::Mute(until) if can(chat_acts::MUTE) => ActWork::Mute { chat, until },
                RowAct::Read(_) if can(chat_acts::MARK) && secret => {
                    here.push(Change::Marked { chat, on: true });
                    continue;
                }
                RowAct::Read(_) if can(chat_acts::MARK) => ActWork::Mark(chat),
                RowAct::Archive(on) if secret => {
                    here.push(Change::Archived { chat, on });
                    continue;
                }
                RowAct::Archive(_) => {
                    away.push(chat);
                    continue;
                }
                RowAct::Pin(_, on) if secret => {
                    here.push(Change::Pinned { chat, on });
                    continue;
                }
                RowAct::Pin(_, on) => {
                    let work = TalkWork::PinChat { chat, on };
                    answer.works.push(Work::Talk(work));
                    continue;
                }
                RowAct::Clear { .. } if can(chat_acts::CLEAR) && secret => {
                    wishes.push(Wish::Clear(chat));
                    continue;
                }
                RowAct::Clear { both } if can(chat_acts::CLEAR) => ActWork::Clear {
                    chat,
                    both: both && can(chat_acts::CLEAR_BOTH),
                    upto: header.top,
                },
                RowAct::Delete { both } if can(chat_acts::DELETE) && secret => {
                    let (forget, for_all) = (true, both);
                    wishes.push(Wish::Close {
                        chat,
                        forget,
                        for_all,
                    });
                    continue;
                }
                RowAct::Delete { .. } if can(chat_acts::DELETE) && can_leave(header) => {
                    let work = TalkWork::Join { chat, on: false };
                    answer.works.push(Work::Talk(work));
                    continue;
                }
                RowAct::Delete { .. } if can(chat_acts::DELETE) && can(chat_acts::LEAVE) => {
                    ActWork::Quit(chat)
                }
                RowAct::Delete { both } if can(chat_acts::DELETE) => ActWork::Drop {
                    chat,
                    both: both && can(chat_acts::DELETE_BOTH),
                },
                RowAct::Destroy if can(chat_acts::DESTROY) => ActWork::Destroy(chat),
                _ => continue,
            };
            answer.works.push(self::act(work));
        }
        if let RowAct::Archive(on) = act
            && !away.is_empty()
        {
            let work = TalkWork::Archive { chats: away, on };
            answer.works.push(Work::Talk(work));
        }
        if answer.works.is_empty() && here.is_empty() && wishes.is_empty() {
            let chat = match chats {
                [chat] => *chat,
                _ => 0,
            };
            return Ok(Answer::refuse(chat, ChatRefusal::Forbidden));
        }
        if !here.is_empty() {
            let touched = db.apply(LAYER, &here)?;
            join(&mut answer, self.show(db, touched, now)?);
        }
        join(&mut answer, self.grant(db, wishes, now)?);
        Ok(answer)
    }

    /// Усе в цих чатах прочитано: і повідомлення, і згадки, і позначка, поставлена руками.
    fn read_whole(
        &mut self,
        db: &mut Chats<'_>,
        chats: &[i64],
        now: i32,
    ) -> Result<Answer, StoreError> {
        let (mut answer, mut rooms, mut here) = (Answer::default(), Vec::new(), Vec::new());
        let mut wishes = Vec::new();
        for chat in chats {
            let Some(header) = db.header(*chat)? else {
                continue;
            };
            let chat = header.chat;
            if is_secret(chat) {
                if header.marked {
                    here.push(Change::Marked { chat, on: false });
                }
                let upto = header.top;
                wishes.push(Wish::Read { chat, upto });
                continue;
            }
            if header.marked {
                answer.works.push(Work::Unmark(chat));
            }
            let room = Room::from(chat);
            for (count, mentions) in [(header.mentions, true), (header.reactions, false)] {
                if count > 0 {
                    let work = ActWork::AllLooked { room, mentions };
                    answer.works.push(self::act(work));
                }
            }
            if header.flags & peer_flags::FORUM != 0 {
                rooms.extend(db.unseen_topics(chat)?);
                if !db.has_topics(chat)? {
                    // Непрочитане в темах, про які ми ще не чули, дочитає `read_late`.
                    self.deeds.reading.insert(chat);
                    answer.works.push(Work::Talk(TalkWork::Topics(chat)));
                }
            } else {
                rooms.push((room, header.top));
            }
        }
        if !here.is_empty() {
            let touched = db.apply(LAYER, &here)?;
            join(&mut answer, self.show(db, touched, now)?);
        }
        join(&mut answer, self.grant(db, wishes, now)?);
        join(&mut answer, self.read_rooms(db, &rooms, now)?);
        Ok(answer)
    }

    fn read_rooms(
        &mut self,
        db: &mut Chats<'_>,
        rooms: &[(Room, i32)],
        now: i32,
    ) -> Result<Answer, StoreError> {
        let (touched, fresh) = db.read_all(rooms)?;
        let mut answer = self.show(db, touched, now)?;
        let reads = fresh.into_iter();
        answer
            .works
            .extend(reads.map(|(room, upto)| Work::Read { room, upto }));
        Ok(answer)
    }

    /// Теми групи, яку вже позначено прочитаною, щойно завантажились: прочитати і їх.
    pub(super) fn read_late(&mut self, db: &mut Chats<'_>, now: i32) -> Result<Answer, StoreError> {
        let mut rooms = Vec::new();
        for chat in std::mem::take(&mut self.deeds.reading) {
            if db.has_topics(chat)? {
                rooms.extend(db.unseen_topics(chat)?);
            } else {
                self.deeds.reading.insert(chat);
            }
        }
        if rooms.is_empty() {
            return Ok(Answer::default());
        }
        self.read_rooms(db, &rooms, now)
    }

    /// Чиїх тем ще чекаємо, щоб прочитати: нова синхронізація про них не знає.
    pub(super) fn late(&self) -> impl Iterator<Item = i64> + '_ {
        self.deeds.reading.iter().copied()
    }

    /// Тем не буде: прочитаним чат уже не стане.
    pub(super) fn never(&mut self, chat: i64) {
        self.deeds.reading.remove(&chat);
    }

    /// Закріплює чи відкріплює чати в папці; секретний сервер у ній не знає.
    fn pin_in(
        &mut self,
        db: &mut Chats<'_>,
        id: i32,
        chats: &[i64],
        on: bool,
        now: i32,
    ) -> Result<Answer, StoreError> {
        let own = id < 0;
        self.change_folder(db, id, now, |folder: &mut Folder| {
            // Перший із вибраних лишається найвищим.
            for chat in chats.iter().rev().filter(|chat| own || !is_secret(**chat)) {
                let how = if on {
                    highest(folder).saturating_add(1)
                } else {
                    0
                };
                match folder.chats.iter_mut().find(|(c, _)| c == chat) {
                    // Закріплений лишається на своєму місці.
                    Some((_, old)) if on && *old > 0 => {}
                    Some((_, old)) => *old = how,
                    None if on => folder.chats.push((*chat, how)),
                    None => {}
                }
            }
        })
    }

    fn jump(&self, db: &Chats<'_>, room: Room, to: kg_ipc::Seek) -> Result<Answer, StoreError> {
        use kg_ipc::Seek;
        let chat = room.chat;
        let Some(header) = db.header(chat)? else {
            return Ok(Answer::refuse(chat, ChatRefusal::Gone));
        };
        let (asked, room) = (room, room_of(&header, room));
        let there = |id: i32| {
            let mut answer = Answer::default();
            answer.tell.push(told(ActNews::Place {
                chat,
                topic: asked.topic,
                id: id.into(),
            }));
            answer
        };
        let unseen = |mentions| {
            let before = self
                .deeds
                .at
                .filter(|(old, kind, _)| (*old, *kind) == (room, mentions));
            ActWork::Unseen {
                room,
                mentions,
                after: before.map_or(0, |(.., id)| id),
            }
        };
        let work = match to {
            Seek::Start => return Ok(there(room.topic.max(1))),
            Seek::Date(date) if is_secret(chat) => {
                return Ok(there(db.dated(chat, date)?.unwrap_or(0)));
            }
            _ if is_secret(chat) => return Ok(there(0)),
            Seek::Date(date) => ActWork::Date { room, date },
            Seek::Mention => unseen(true),
            Seek::Reaction => unseen(false),
            // Розмов, про які ми не чули, безліч, а черга одна (правило 12).
            Seek::MentionsSeen | Seek::ReactionsSeen
                if room.topic != 0 && db.topic(room)?.is_none() =>
            {
                return Ok(Answer::refuse(chat, ChatRefusal::Failed));
            }
            Seek::MentionsSeen | Seek::ReactionsSeen => ActWork::AllLooked {
                room,
                mentions: to == Seek::MentionsSeen,
            },
        };
        let mut answer = Answer::default();
        answer.works.push(act(work));
        Ok(answer)
    }

    /// Хто прочитав своє й хто відреагував. Прочитане сервер пам'ятає тиждень і лише в малих групах.
    fn ask_who(
        &mut self,
        db: &Chats<'_>,
        chat: i64,
        id: i64,
        now: i32,
    ) -> Result<Answer, StoreError> {
        let (header, shown) = (db.header(chat)?, db.message(chat, id)?);
        let ids = i32::try_from(id)
            .ok()
            .filter(|id| *id > 0 && !is_secret(chat));
        let (Some(header), Some(shown), Some(id)) = (header, shown, ids) else {
            return Ok(Answer::refuse(chat, ChatRefusal::Gone));
        };
        let kind = kind(&header);
        let age = i64::from(now).saturating_sub(shown.date.into());
        let reads =
            shown.out && matches!(kind, ChatKind::Person | ChatKind::Group) && age < READ_KEPT;
        // У каналі, хто відреагував, не знає й власник.
        let reacted = !shown.extra.reactions.is_empty() && kind != ChatKind::Channel;
        let mut answer = Answer::default();
        if reads {
            answer.works.push(act(ActWork::Readers { chat, id }));
        }
        if reacted {
            answer.works.push(act(ActWork::Reacted { chat, id }));
        }
        self.deeds.who = Some(Asking {
            chat,
            id,
            waits: u8::from(reads).saturating_add(reacted.into()),
            known: false,
            read: Vec::new(),
            reacted: Vec::new(),
            peers: Vec::new(),
        });
        answer.tell.extend(self.who(db)?);
        Ok(answer)
    }

    fn who(&self, db: &Chats<'_>) -> Result<Option<ToUi>, StoreError> {
        let Some(who) = &self.deeds.who else {
            return Ok(None);
        };
        let someone = |peer: i64, date, mark| -> Result<Someone, StoreError> {
            let met = who.peers.iter().find(|one| one.id == peer);
            Ok(Someone {
                peer,
                name: match met {
                    Some(met) => met.title.clone(),
                    None => db.title(peer)?,
                },
                photo: db.photo(peer)?,
                date,
                mark,
            })
        };
        let mut all = Vec::new();
        for (peer, date, mark) in &who.reacted {
            all.push(someone(*peer, *date, Some(extra::mark(mark)))?);
        }
        let reacted = |peer: &i64| who.reacted.iter().any(|(one, ..)| one == peer);
        for (peer, date) in who.read.iter().filter(|(peer, _)| !reacted(peer)) {
            all.push(someone(*peer, *date, None)?);
        }
        Ok(Some(told(ActNews::Who(WhoList {
            chat: who.chat,
            id: who.id.into(),
            loading: who.waits > 0,
            known: who.known,
            all,
        }))))
    }

    /// Скарга йде кроками: сервер питає, на що саме, доки йому не досить.
    fn report(
        &mut self,
        db: &Chats<'_>,
        (chat, ids): (i64, &[i64]),
        option: Option<u8>,
        comment: String,
    ) -> Result<Answer, StoreError> {
        let failed = || {
            let mut answer = Answer::default();
            answer.tell.push(reported(chat, ReportStep::Failed));
            Ok(answer)
        };
        let (ids, option) = match option {
            None => {
                let may = db
                    .header(chat)?
                    .is_some_and(|header| acts(&header) & chat_acts::REPORT != 0);
                let shown = db.messages(chat, ids)?;
                let ids: Vec<i32> = shown
                    .iter()
                    .filter_map(|shown| i32::try_from(shown.id).ok().filter(|id| *id > 0))
                    .take(MESSAGES_MAX)
                    .collect();
                if !may || ids.is_empty() {
                    self.deeds.report = None;
                    return failed();
                }
                (ids, Vec::new())
            }
            Some(at) => {
                let asked = self.deeds.report.as_ref().filter(|one| one.chat == chat);
                let option = asked.and_then(|one| one.options.get(usize::from(at)));
                match asked.zip(option) {
                    Some((asked, option)) => (asked.ids.clone(), option.clone()),
                    None => return failed(),
                }
            }
        };
        self.deeds.report = Some(Reporting {
            chat,
            ids: ids.clone(),
            options: Vec::new(),
        });
        let comment = net::cut(comment, COMMENT_MAX);
        let mut answer = Answer::default();
        answer.works.push(act(ActWork::Report {
            chat,
            ids,
            option,
            comment,
        }));
        Ok(answer)
    }

    /// Відоме посилання лишається під своїм номером, нове дістає наступний.
    fn number(&mut self, old: &[(u16, Invite)], all: Vec<Invite>) -> Vec<(u16, Invite)> {
        let number = |invite: Invite| {
            let known = old.iter().find(|(_, one)| one.slug == invite.slug);
            let at = known.map_or_else(
                || {
                    self.deeds.numbered = self.deeds.numbered.wrapping_add(1);
                    self.deeds.numbered
                },
                |(at, _)| *at,
            );
            (at, invite)
        };
        all.into_iter().map(number).collect()
    }

    fn show_invites(&mut self, db: &Chats<'_>, folder: i32) -> Result<Answer, StoreError> {
        let mut answer = Answer::default();
        let chats = shareable(db, folder)?;
        self.deeds.invites = None;
        // Папку з правилами чи лише цього пристрою сервер не дасть нікому.
        let why = chats.is_none().then_some(ChatRefusal::Forbidden);
        if why.is_none() {
            answer.works.push(act(ActWork::Invites(folder)));
        }
        answer.tell.push(told(ActNews::Invites(InviteList {
            folder,
            loading: why.is_none(),
            why,
            invites: Vec::new(),
            chats: chats.unwrap_or_default(),
        })));
        Ok(answer)
    }

    fn tag(&mut self, db: &mut Chats<'_>, ask: TagAsk, now: i32) -> Result<Answer, StoreError> {
        if !is_premium(db)? {
            return Ok(Answer::refuse(0, ChatRefusal::Forbidden));
        }
        match ask {
            TagAsk::Show(on) => {
                let mut answer = Answer::default();
                answer.works.push(act(ActWork::Tags(on)));
                Ok(answer)
            }
            TagAsk::Color { folder, color } => {
                let color = color.filter(|color| *color < TAG_COLORS).map(i32::from);
                self.change_folder(db, folder, now, |folder| folder.color = color)
            }
        }
    }

    /// Теги папок, якщо про них ще не сказано саме це.
    pub(super) fn tag_list(
        &mut self,
        db: &Chats<'_>,
        now: i32,
    ) -> Result<Option<ToUi>, StoreError> {
        let folders = db.folders(now)?.into_iter();
        let colors = folders.filter_map(|row| {
            let color = row.folder.color?;
            Some((row.folder.id, u8::try_from(color).ok()?))
        });
        let list = TagList {
            on: db.has_tags()?,
            allowed: is_premium(db)?,
            colors: colors.collect(),
        };
        if self.deeds.tags.as_ref() == Some(&list) {
            return Ok(None);
        }
        self.deeds.tags = Some(list.clone());
        Ok(Some(told(ActNews::Tags(list))))
    }

    /// Замінює файл надісланого повідомлення: лише тоді, коли його можна й редагувати.
    pub(super) fn replace(
        &mut self,
        db: &mut Chats<'_>,
        envelope: &Envelope,
        parcels: Vec<Parcel>,
        now: i32,
    ) -> Result<Answer, StoreError> {
        let (chat, id) = (envelope.chat, envelope.edit);
        let refuse = |why| Ok(Answer::refuse(chat, why));
        let (Some(header), Some(shown)) = (db.header(chat)?, db.message(chat, id)?) else {
            return refuse(ChatRefusal::Gone);
        };
        let message = View::new(&header, now).message(&shown);
        // Голосове лишається голосовим, а текст — текстом.
        let holds = matches!(
            message.content,
            Content::Photo | Content::Video | Content::File | Content::Audio | Content::Animation
        );
        let Some(edit) = i32::try_from(id).ok().filter(|_| message.can_edit && holds) else {
            return refuse(ChatRefusal::Forbidden);
        };
        if db.replacing(chat)?.contains(&edit) {
            return refuse(ChatRefusal::TooMany);
        }
        let (text, marks) = match super::clean(&envelope.text, &envelope.marks, super::CAPTION_MAX)
        {
            Ok(caption) => caption,
            Err(why) => return refuse(why),
        };
        let Ok([parcel]) = <[Parcel; 1]>::try_from(parcels) else {
            return refuse(ChatRefusal::Failed);
        };
        let Cargo::Stored(stash) = parcel.cargo else {
            return refuse(ChatRefusal::Forbidden);
        };
        let out = Outgoing {
            num: 0,
            random: parcel.random,
            chat,
            topic: shown.topic,
            text,
            marks,
            reply: 0,
            quote: None,
            excerpt: String::new(),
            edit,
            load: Some(super::load(parcel.letter, Some(stash.media))),
            album: None,
            forward: None,
        };
        let Some(queued) = db.enqueue(vec![out], now)? else {
            return refuse(ChatRefusal::TooMany);
        };
        let mut answer = self.show(db, queued.touched, now)?;
        answer.works.extend(queued.all.into_iter().map(Work::Send));
        Ok(answer)
    }

    /// Відповідь сервера, якої в базі не буде.
    pub(super) fn heard_act(
        &mut self,
        db: &Chats<'_>,
        news: ActTold,
    ) -> Result<Answer, StoreError> {
        let mut answer = Answer::default();
        match news {
            ActTold::Place { room, id, unseen } => {
                // Чат уже закрили чи відкрили інший.
                let Some(open) = self.open.as_ref().filter(|open| open.room == room) else {
                    return Ok(answer);
                };
                let topic = open.asked.topic;
                if let Some(mentions) = unseen {
                    self.deeds.at = (id != 0).then_some((room, mentions, id));
                }
                answer.tell.push(told(ActNews::Place {
                    chat: room.chat,
                    topic,
                    id: id.into(),
                }));
            }
            ActTold::Read {
                chat,
                id,
                read,
                peers,
            } => {
                if let Some(who) = self.asking(chat, id) {
                    who.known = read.is_some();
                    who.read = read.unwrap_or_default();
                    who.peers.extend(peers);
                    answer.tell.extend(self.who(db)?);
                }
            }
            ActTold::Reacted {
                chat,
                id,
                all,
                peers,
            } => {
                if let Some(who) = self.asking(chat, id) {
                    who.reacted = all;
                    who.peers.extend(peers);
                    answer.tell.extend(self.who(db)?);
                }
            }
            ActTold::Report {
                chat,
                step,
                title,
                options,
            } => {
                let asked = self.deeds.report.as_mut().filter(|one| one.chat == chat);
                let Some(asked) = asked else {
                    return Ok(answer);
                };
                let (names, codes): (Vec<String>, _) = options.into_iter().unzip();
                asked.options = codes;
                if matches!(step, ReportStep::Done | ReportStep::Failed) {
                    self.deeds.report = None;
                }
                let info = ReportInfo {
                    chat,
                    step,
                    title,
                    options: if step == ReportStep::Choose {
                        names
                    } else {
                        Vec::new()
                    },
                };
                answer.tell.push(told(ActNews::Reported(info)));
            }
            ActTold::Link { chat, id, url } => {
                let id = id.into();
                answer.tell.push(told(ActNews::Link { chat, id, url }));
            }
            ActTold::Invites { folder, all } => {
                let old = self.deeds.invites.take().filter(|(id, _)| *id == folder);
                let old = old.map_or_else(Vec::new, |(_, all)| all);
                let (why, all) = match all {
                    Ok(all) => (None, self.number(&old, all)),
                    // Не вийшла одна дія, а посилання лишились.
                    Err(why) => (Some(why), old),
                };
                let invites = all.iter().map(|(at, invite)| InviteInfo {
                    at: *at,
                    url: invite.url.clone(),
                    chats: invite.chats,
                });
                answer.tell.push(told(ActNews::Invites(InviteList {
                    folder,
                    loading: false,
                    why,
                    invites: invites.collect(),
                    chats: shareable(db, folder)?.unwrap_or_default(),
                })));
                self.deeds.invites = Some((folder, all));
            }
            ActTold::Invited(invitation) => {
                let invitation = invitation.map(|one| *one);
                let shown = invitation
                    .as_ref()
                    .map(|one| invited(db, one))
                    .transpose()?;
                answer.tell.push(told(ActNews::Invited(shown)));
                self.deeds.invited = invitation;
            }
        }
        Ok(answer)
    }

    /// Чекаємо саме на цю відповідь — тоді однією менше.
    fn asking(&mut self, chat: i64, id: i32) -> Option<&mut Asking> {
        let who = self.deeds.who.as_mut();
        let who = who.filter(|who| (who.chat, who.id) == (chat, id))?;
        who.waits = who.waits.saturating_sub(1);
        Some(who)
    }

    /// Відкритий чат, у який щойно написали, вже не просто переглядають.
    pub(super) fn spoke(&mut self, chat: i64) {
        if let Some(open) = self.open.as_mut().filter(|open| open.room.chat == chat) {
            open.peek = false;
        }
    }
}

const fn reported(chat: i64, step: ReportStep) -> ToUi {
    told(ActNews::Reported(ReportInfo {
        chat,
        step,
        title: String::new(),
        options: Vec::new(),
    }))
}

fn invited(db: &Chats<'_>, invitation: &Invitation) -> Result<Invited, StoreError> {
    let title = match invitation.folder {
        Some(id) => db
            .folder(id)?
            .map_or_else(String::new, |(folder, _)| folder.title),
        None => invitation.title.clone(),
    };
    let missing = invitation.missing.iter().map(|chat| (*chat, false));
    let there = invitation.there.iter().map(|chat| (*chat, true));
    let mut chats = Vec::new();
    for (chat, on) in missing.chain(there) {
        let met = invitation.peers.iter().find(|peer| peer.id == chat);
        let title = match met {
            Some(met) => met.title.clone(),
            None => db.title(chat)?,
        };
        chats.push(InviteChat { chat, title, on });
    }
    Ok(Invited {
        title,
        joined: invitation.folder.is_some(),
        chats,
    })
}

/// Чати папки, якою можна поділитись; `None` — цією не можна. Кликати дозволено в публічні й туди,
/// де ми самі роздаємо запрошення.
fn shareable(db: &Chats<'_>, id: i32) -> Result<Option<Vec<InviteChat>>, StoreError> {
    use kg_store::chats::folder_flags;
    let Some((folder, _)) = db.folder(id)?.filter(|_| id > 0) else {
        return Ok(None);
    };
    let named = folder.chats.iter().all(|(_, how)| *how >= 0);
    if folder.flags & !folder_flags::SHARED != 0 || !named {
        return Ok(None);
    }
    let mut chats = Vec::new();
    for (chat, _) in folder.chats {
        let header = db.header(chat)?;
        let on = header.is_some_and(|header| {
            net::bare(chat).is_some()
                && header.flags & (peer_flags::PUBLIC | peer_flags::INVITE) != 0
                && header.flags & peer_flags::HIDDEN == 0
        });
        let title = db.title(chat)?;
        chats.push(InviteChat { chat, title, on });
    }
    Ok(Some(chats))
}

/// Куди пересилають: чат 0 — «Збережене», номера свого акаунта UI не знає.
pub(super) fn target(db: &Chats<'_>, to: Room) -> Result<Result<Room, ChatRefusal>, StoreError> {
    let to = match to.chat {
        0 => match db.only(ChatKind::Saved.code())? {
            Some(own) => Room::from(own),
            None => return Ok(Err(ChatRefusal::Failed)),
        },
        _ => to,
    };
    let Some(header) = db.header(to.chat)? else {
        return Ok(Err(ChatRefusal::Gone));
    };
    let to = room_of(&header, to);
    let writes = place(db, to)?.is_some_and(|place| place.flags & peer_flags::WRITE != 0);
    // У секретний чат чужого не несуть: сервер не вміє цього сам.
    if writes && !is_secret(to.chat) {
        Ok(Ok(to))
    } else {
        Ok(Err(ChatRefusal::Forbidden))
    }
}

/// Скільки за раз пересилати: і повідомлень, і місць, і всього разом.
pub(super) fn is_bearable(ids: usize, to: usize) -> bool {
    let all = ids.saturating_mul(to);
    ids > 0 && to > 0 && ids <= FORWARD_MAX && all <= kg_store::chats::OUTBOX_MAX as usize
}
