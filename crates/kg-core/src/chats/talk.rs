//! Теми, папки, закріплене, пересилання, чернетки й «набирає» очима UI. Частина [`Book`].
//!
//! Що показано, те й оновлюємо: список тем однієї групи, папки, закріплене й чернетка відкритої
//! розмови. Чого сервер ще не підтвердив, того UI не бачить: папка чи тема міняється в базі лише
//! після його відповіді.

use kg_crypto::{Entropy, OsEntropy};
use kg_ipc::{
    Bare, ChatAct, ChatKind, ChatPrefs, ChatRefusal, ChatView, Content, DraftInfo, FolderAsk,
    FolderBody, FolderChat, FolderInfo, FolderList, Notice, PLACES_MAX, PinAct, PinList, ReplyTo,
    RowAct, TOPIC_ROWS_MAX, TalkAsk, TalkNews, ToUi, TopicAct, TopicInfo, TopicList, TopicRow,
    TypingInfo, cover, unpack,
};
use kg_store::StoreError;
use kg_store::chats::{
    self, Change, Chats, Draft, Folder, Forward, GENERAL, Header, Outgoing, Room, Shelf, Topic,
    Touched, folder_flags, peer_flags, topic_flags,
};

use super::acts::{Acting, answering, is_bearable, target};
use super::search::Seek;
use super::{
    Answer, Ask, Book, FRAME, Stamp, TEXT_MAX, View, delivery, excerpt, fits, kind, own_marks,
};
use crate::net::{self, LAYER, TalkWork, TopicEdit, Within, Work, line};
use crate::secret::is_secret;

/// Закріплених повідомлень, які бачить UI.
const PINS_SHOWN: u16 = 100;
/// Символів у назві папки: більше не бере сервер.
const FOLDER_TITLE: usize = 12;
/// І в назві теми.
const TOPIC_TITLE: usize = 128;
/// Папки сервера починаються звідси: 0 — «Усі чати», 1 він лишив собі.
const FIRST_FOLDER: i32 = 2;
/// Папок лише на цьому пристрої.
const OWN_FOLDERS_MAX: usize = 100;
/// Прапорці папки, які вибирає людина.
const FOLDER_FLAGS: u32 =
    folder_flags::NO_MUTED | folder_flags::NO_READ | folder_flags::NO_ARCHIVED | FOLDER_KINDS;
const FOLDER_KINDS: u32 = folder_flags::CONTACTS
    | folder_flags::STRANGERS
    | folder_flags::GROUPS
    | folder_flags::BROADCASTS
    | folder_flags::BOTS;

/// Чого хоче UI від тем, папок і закріпленого.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Talking {
    /// Вікно списку тем; порожнє — його вже не видно.
    Topics {
        chat: i64,
        first: u32,
        count: u16,
    },
    Topic {
        room: Room,
        edit: TopicEdit,
    },
    Folders,
    Folder(i32),
    SaveFolder {
        folder: Folder,
        local: bool,
    },
    DropFolder(i32),
    OrderFolders(Vec<i32>),
    OrderChats {
        view: ChatView,
        chats: Vec<i64>,
    },
    Pin {
        chat: i64,
        id: i64,
        act: PinAct,
    },
    Forward {
        from: i64,
        to: Room,
        bare: Bare,
        ids: Vec<i64>,
    },
    Draft(Draft, ReplyTo),
    Search(Seek),
    Join {
        chat: i64,
        on: bool,
    },
    /// Про що перепитувати. Відповідає сховище профілю, а не [`Book`].
    Prefs(Option<ChatPrefs>),
}

impl Talking {
    /// Кому сказати про відмову; 0 — це про папку.
    pub(super) const fn chat(&self) -> i64 {
        match self {
            Self::Topics { chat, .. } | Self::Join { chat, .. } | Self::Pin { chat, .. } => *chat,
            // «Збережене» UI за номером не знає, тож про невдачу каже чат, звідки пересилали.
            Self::Forward { to, from, .. } if to.chat == 0 => *from,
            Self::Topic { room, .. } | Self::Forward { to: room, .. } => room.chat,
            Self::Draft(draft, _) => draft.room.chat,
            Self::Folders
            | Self::Folder(_)
            | Self::SaveFolder { .. }
            | Self::DropFolder(_)
            | Self::OrderFolders(_)
            | Self::OrderChats { .. }
            | Self::Search(_)
            | Self::Prefs(_) => 0,
        }
    }

    /// Чи `old`, що ще чекає, уже ні до чого.
    pub(crate) fn replaces(&self, old: &Self) -> bool {
        match (self, old) {
            (Self::Topics { .. }, Self::Topics { .. }) | (Self::Folders, Self::Folders) => true,
            // Дочитати знайдене чи просто спитати — не привід забути новий пошук чи новий вибір.
            (Self::Search(Seek::More(_)), Self::Search(old)) => matches!(old, Seek::More(_)),
            (Self::Search(_), Self::Search(_)) => true,
            (Self::Prefs(new), Self::Prefs(old)) => new.is_some() || old.is_none(),
            (Self::Draft(new, _), Self::Draft(old, _)) => new.room == old.room,
            _ => false,
        }
    }
}

impl From<TalkAsk<'_>> for Ask {
    fn from(ask: TalkAsk<'_>) -> Self {
        Self::Talk(match ask {
            TalkAsk::Topics { chat, first, count } => Talking::Topics { chat, first, count },
            TalkAsk::OpenTopic { chat, topic, at } => {
                let room = Room { chat, topic };
                return Self::Open {
                    room,
                    at,
                    peek: false,
                };
            }
            TalkAsk::Topic { chat, topic, act } => Talking::Topic {
                room: Room { chat, topic },
                edit: edit(act),
            },
            TalkAsk::Folders(FolderAsk::Watch) => Talking::Folders,
            TalkAsk::Folders(FolderAsk::Show(id)) => Talking::Folder(id),
            TalkAsk::Folders(FolderAsk::Delete(id)) => Talking::DropFolder(id),
            TalkAsk::Folders(FolderAsk::Order(ids)) => {
                Talking::OrderFolders(ids.all().filter_map(|id| id.try_into().ok()).collect())
            }
            TalkAsk::Folders(FolderAsk::Save {
                id,
                local,
                flags,
                title,
                emoticon,
                chats,
            }) => Talking::SaveFolder {
                folder: Folder {
                    id,
                    title: line(title).trim().to_owned(),
                    emoticon: line(emoticon),
                    flags: flags & FOLDER_FLAGS,
                    // Колір тегу вибирають окремо: `save_folder` лишає той, що був.
                    color: None,
                    tl: Vec::new(),
                    chats: chats.all().collect(),
                },
                local,
            },
            TalkAsk::Arrange(ChatAct::Archive { chat, on }) => {
                return Self::arrange(RowAct::Archive(on), chat);
            }
            TalkAsk::Arrange(ChatAct::Pin { view, chat, on }) => {
                return Self::arrange(RowAct::Pin(view, on), chat);
            }
            TalkAsk::Arrange(ChatAct::Order { view, chats }) => Talking::OrderChats {
                view,
                chats: chats.all().collect(),
            },
            TalkAsk::Arrange(ChatAct::Join { chat, on }) => Talking::Join { chat, on },
            TalkAsk::Search(ask) => Talking::Search(ask.into()),
            TalkAsk::Prefs(prefs) => Talking::Prefs(prefs),
            TalkAsk::Pin { chat, id, act } => Talking::Pin { chat, id, act },
            TalkAsk::Forward {
                from,
                to,
                topic,
                bare,
                ids,
            } => Talking::Forward {
                from,
                to: Room { chat: to, topic },
                bare,
                ids: ids.all().collect(),
            },
            TalkAsk::Draft {
                chat,
                topic,
                reply,
                marks,
                text,
            } => Talking::Draft(
                Draft {
                    room: Room { chat, topic },
                    text: text.to_owned(),
                    marks: marks.to_vec(),
                    reply: super::reply_to(reply.id),
                    quote: None,
                    date: 0,
                },
                reply,
            ),
        })
    }
}

impl Ask {
    /// Те саме, що й із кількома чатами, лише з одним.
    fn arrange(act: RowAct, chat: i64) -> Self {
        let chats = vec![chat];
        Self::Act(Box::new(Acting::Chats { act, chats }))
    }
}

fn edit(act: TopicAct<'_>) -> TopicEdit {
    let named = |title: &str| line(title).trim().to_owned();
    match act {
        TopicAct::Create { title, color, icon } => TopicEdit::Create {
            title: named(title),
            color,
            icon,
            random: 0,
        },
        TopicAct::Rename { title, icon } => TopicEdit::Rename {
            title: named(title),
            icon,
        },
        TopicAct::Close(on) => TopicEdit::Close(on),
        TopicAct::Pin(on) => TopicEdit::Pin(on),
        TopicAct::Hide(on) => TopicEdit::Hide(on),
        TopicAct::Delete => TopicEdit::Delete,
    }
}

/// Що з тем, папок і чернеток зараз бачить UI.
#[derive(Default)]
pub(super) struct Watching {
    /// Група, чий список тем показано, і його вікно.
    topics: Option<(i64, u32, u16)>,
    folders: bool,
    /// Що про папки вже сказано: їхні лічильники міняються рідше, ніж чати.
    told: Option<FolderList>,
    /// Чернетки секретних чатів: лише в пам'яті. На сервер їм не можна, а у відкриту колонку бази —
    /// тим паче (інваріант 16).
    secret: std::collections::HashMap<i64, Draft>,
}

/// Розмова, про яку насправді йдеться: у групі з темами сказане без теми — у «General», якщо її не
/// показують одним чатом. Без тем окремою розмовою буває лише гілка коментарів чи чиєсь «Збережене».
pub(super) fn room_of(db: &Chats<'_>, header: &Header, room: Room) -> Result<Room, StoreError> {
    let topic = if header.flags & peer_flags::FORUM != 0 {
        if room.topic == 0 && header.flags & peer_flags::FLAT != 0 {
            0
        } else {
            room.topic.max(GENERAL)
        }
    } else if room.topic != 0 && db.is_thread(room)? {
        room.topic
    } else {
        0
    };
    Ok(Room { topic, ..room })
}

/// Чим розмова `room` є для сервера: про кожну він хоче чути інакше.
pub(super) fn within(db: &Chats<'_>, header: &Header, room: Room) -> Result<Within, StoreError> {
    Ok(match db.saved_from(room)? {
        0 if room.topic != 0 && header.flags & peer_flags::FORUM == 0 => Within::Comments,
        0 => Within::Topic,
        from => Within::Saved(from),
    })
}

/// Чи теми групи показано одним чатом.
pub(super) const fn is_whole(header: &Header, room: Room) -> bool {
    const FLAT: u32 = peer_flags::FORUM | peer_flags::FLAT;
    room.topic == 0 && header.flags & FLAT == FLAT
}

/// Де лежить набране в цій розмові: сказане в групі з темами без теми йде в «General».
fn drafted(header: &Header, room: Room) -> Room {
    let topic = if is_whole(header, room) {
        GENERAL
    } else {
        room.topic
    };
    Room { topic, ..room }
}

/// Чи можна писати в гілці чату без тем. У чуже «Збережене» — ні: нове йде в чат цілий. А коментувати
/// здебільшого можна й не вступивши.
fn may_reply(db: &Chats<'_>, header: &Header) -> Result<bool, StoreError> {
    if kind(header) == ChatKind::Saved {
        return Ok(false);
    }
    if header.flags & (peer_flags::WRITE | peer_flags::HIDDEN) != peer_flags::HIDDEN {
        return Ok(header.flags & peer_flags::WRITE != 0);
    }
    let raw = db.raw_peer(header.chat)?;
    Ok(raw.is_some_and(|(layer, tl)| net::takes_comments(layer, &tl)))
}

/// Розмова очима решти коду: права й назва — від чату, а межі прочитаного й лічильник у теми свої.
pub(super) fn place(db: &Chats<'_>, room: Room) -> Result<Option<Header>, StoreError> {
    let Some(mut header) = db.header(room.chat)? else {
        return Ok(None);
    };
    if room.topic != 0 {
        let topic = db.topic(room)?;
        if topic
            .as_ref()
            .is_some_and(|topic| !may_write(&header, topic))
        {
            header.flags &= !peer_flags::WRITE;
        }
        if header.flags & peer_flags::FORUM == 0 {
            let may = may_reply(db, &header)?;
            header.flags &= !peer_flags::WRITE;
            header.flags |= if may { peer_flags::WRITE } else { 0 };
        }
        let topic = topic.as_ref();
        header.top = topic.map_or(0, |topic| topic.top);
        header.read_in = topic.map_or(0, |topic| topic.read_in);
        header.read_out = topic.map_or(0, |topic| topic.read_out);
        header.unread = topic.map_or(0, |topic| topic.unread);
        header.stirs = topic.map_or_else(Default::default, |topic| topic.stirs);
        header.muted = topic.and_then(|topic| topic.muted).unwrap_or(header.muted);
    }
    Ok(Some(header))
}

/// Канал чи супергрупа: приєднатись і вийти можна лише там.
fn is_channel(header: &Header) -> bool {
    net::bare(header.chat).is_some()
}

pub(super) fn can_join(header: &Header) -> bool {
    is_channel(header) && header.flags & peer_flags::HIDDEN != 0
}

pub(super) fn can_leave(header: &Header) -> bool {
    is_channel(header) && header.flags & peer_flags::HIDDEN == 0
}

/// Чи можна міняти тему: свою або будь-яку, якщо керуєш усіма.
fn may_edit(header: &Header, topic: &Topic) -> bool {
    header.flags & peer_flags::ALL_TOPICS != 0 || topic.flags & topic_flags::MINE != 0
}

fn may_write(header: &Header, topic: &Topic) -> bool {
    topic.flags & topic_flags::CLOSED == 0 || may_edit(header, topic)
}

/// Уривок чернетки для списку: сховане спойлером сховане й тут.
pub(super) fn draft_line(draft: &Draft) -> String {
    line(&cover(&draft.text, &draft.marks))
}

pub(super) fn topic_info(header: &Header, topic: &Topic, now: i32) -> TopicInfo {
    TopicInfo {
        topic: topic.room.topic,
        title: topic.title.clone(),
        color: topic.color,
        icon: topic.icon,
        closed: topic.flags & topic_flags::CLOSED != 0,
        hidden: topic.flags & topic_flags::HIDDEN != 0,
        pinned: topic.pinned,
        muted: topic.muted.unwrap_or(header.muted) > now,
        can_edit: may_edit(header, topic),
    }
}

fn topic_row(header: &Header, row: &chats::TopicRow, now: i32) -> TopicRow {
    let topic = &row.topic;
    let last = row.last.as_ref();
    let (content, text) = last.map_or((Content::Text, String::new()), excerpt);
    TopicRow {
        info: topic_info(header, topic, now),
        author: last
            .filter(|last| !last.out)
            .map_or_else(String::new, |last| last.author.clone()),
        out: last.is_some_and(|last| last.out),
        read: last.is_some_and(|last| last.id > 0 && last.id <= topic.read_out.into()),
        delivery: last.map_or(kg_ipc::Delivery::Sent, delivery),
        content,
        text,
        date: last.map_or(0, |last| last.date),
        unread: topic.unread,
        mentions: topic.stirs.mentions,
        reactions: topic.stirs.reactions,
        draft: row.draft.as_ref().map_or_else(String::new, draft_line),
        deed: last.and_then(super::reach::deed),
    }
}

pub(super) const fn shelf(view: ChatView) -> Shelf {
    match view {
        ChatView::All => Shelf::All,
        ChatView::Main => Shelf::Main,
        ChatView::Archive => Shelf::Archive,
        ChatView::Folder(id) => Shelf::Folder(id),
    }
}

/// Кінець списку закріплених у папці: щойно закріплений — найперший.
pub(super) fn highest(folder: &Folder) -> i32 {
    let ranks = folder.chats.iter().map(|(_, how)| *how);
    ranks.max().unwrap_or(0).max(0)
}

fn told(news: TalkNews) -> ToUi {
    ToUi::Talk(news)
}

fn draft_info(room: Room, draft: Option<Draft>) -> TalkNews {
    let Some(draft) = draft else {
        return TalkNews::Draft(DraftInfo {
            chat: room.chat,
            topic: room.topic,
            reply: ReplyTo::default(),
            marks: Vec::new(),
            text: String::new(),
        });
    };
    // Межі, які не влазять, — не цитата: відповідь лишається на все повідомлення.
    let place = draft.quote.as_ref().and_then(|quote| {
        let len = u16::try_from(quote.text.encode_utf16().count()).ok()?;
        Some((u16::try_from(quote.at).ok()?, len))
    });
    let (start, len) = place.unwrap_or_default();
    TalkNews::Draft(DraftInfo {
        chat: room.chat,
        topic: room.topic,
        reply: ReplyTo {
            id: draft.reply.into(),
            start,
            len,
        },
        marks: unpack(&draft.text, &draft.marks).unwrap_or_default(),
        text: draft.text,
    })
}

impl Book {
    pub(super) fn talk(
        &mut self,
        db: &mut Chats<'_>,
        talking: Talking,
        stamp: Stamp,
    ) -> Result<Answer, StoreError> {
        let mut answer = Answer::default();
        match talking {
            Talking::Topics { chat, first, count } => {
                self.watching.topics = None;
                if count == 0 {
                    return Ok(answer);
                }
                let forum = |header: &Header| header.flags & peer_flags::FORUM != 0;
                if !db.header(chat)?.as_ref().is_some_and(forum) {
                    return Ok(Answer::refuse(chat, ChatRefusal::Gone));
                }
                self.watching.topics = Some((chat, first, count.min(TOPIC_ROWS_MAX)));
                answer.tell.extend(self.topic_list(db, stamp.now)?);
                if !db.has_topics(chat)? {
                    answer.works.push(Work::Talk(TalkWork::Topics(chat)));
                }
                Ok(answer)
            }
            Talking::Topic { room, edit } => edit_topic(db, room, edit, stamp),
            Talking::Folders => {
                self.watching.folders = true;
                self.watching.told = None;
                self.deeds.retell();
                answer.tell.extend(self.folder_list(db, stamp.now)?);
                Ok(answer)
            }
            Talking::Folder(id) => show_folder(db, id),
            Talking::SaveFolder { folder, local } => self.save_folder(db, folder, local, stamp.now),
            Talking::DropFolder(id) => match id {
                0 => Ok(Answer::refuse(0, ChatRefusal::Forbidden)),
                id => {
                    let touched = db.apply(LAYER, &[Change::FolderGone(id)])?;
                    let mut answer = self.show(db, touched, stamp.now)?;
                    if id > 0 {
                        answer.works.push(Work::Talk(TalkWork::FolderGone(id)));
                    }
                    Ok(answer)
                }
            },
            Talking::OrderFolders(order) => self.order_folders(db, order, stamp.now),
            Talking::OrderChats {
                view: ChatView::Folder(id),
                chats,
            } => self.change_folder(db, id, stamp.now, |folder| {
                let ranks = (1..).zip(chats.iter().rev());
                let ranks: std::collections::HashMap<i64, i32> =
                    ranks.map(|(rank, chat)| (*chat, rank)).collect();
                for (chat, how) in folder.chats.iter_mut().filter(|(_, how)| *how > 0) {
                    *how = ranks.get(chat).copied().unwrap_or(0);
                }
            }),
            Talking::OrderChats { view, chats } => {
                answer.works.push(Work::Talk(TalkWork::ChatOrder {
                    archived: view == ChatView::Archive,
                    order: chats,
                }));
                Ok(answer)
            }
            Talking::Pin { chat, id, act } => self.pin(db, chat, id, act, stamp.now),
            Talking::Forward {
                from,
                to,
                bare,
                ids,
            } => self.forward(db, (from, &ids), &[to], bare, stamp.now),
            Talking::Draft(draft, _) if is_secret(draft.room.chat) => self.whisper_draft(db, draft),
            Talking::Draft(draft, reply) => self.draft(db, draft, reply, stamp.now),
            Talking::Search(seek) => self.seek(db, seek),
            Talking::Join { chat, on } => {
                let header = db.header(chat)?;
                // Приєднуються туди, де нас немає, а виходять звідти, де ми є.
                let may = header.is_some_and(|header| {
                    if on {
                        can_join(&header)
                    } else {
                        can_leave(&header)
                    }
                });
                if !may {
                    return Ok(Answer::refuse(chat, ChatRefusal::Forbidden));
                }
                answer.works.push(Work::Talk(TalkWork::Join { chat, on }));
                Ok(answer)
            }
            Talking::Prefs(_) => Ok(answer),
        }
    }

    /// Чернетка секретного чату: лише в пам'яті, тож і межі їй ставимо самі (`AUDIT.md` S120).
    fn whisper_draft(&mut self, db: &Chats<'_>, draft: Draft) -> Result<Answer, StoreError> {
        let chat = draft.room.chat;
        if draft.text.is_empty() {
            self.watching.secret.remove(&chat);
        } else if db.header(chat)?.is_none() {
            return Ok(Answer::refuse(chat, ChatRefusal::Gone));
        } else if draft.text.encode_utf16().count() > TEXT_MAX {
            return Ok(Answer::refuse(chat, ChatRefusal::TooLong));
        } else {
            self.watching.secret.insert(chat, draft);
        }
        let list = true;
        Ok(Answer {
            list,
            ..Answer::default()
        })
    }

    /// Сказане чи стертий чат роблять чернетку секретного чату зайвою.
    pub(super) fn whispered(&mut self, chat: i64) {
        self.watching.secret.remove(&chat);
    }

    /// Уривок чернетки секретного чату для списку.
    pub(super) fn secret_draft(&self, chat: i64) -> String {
        let draft = self.watching.secret.get(&chat);
        draft.map_or_else(String::new, draft_line)
    }

    fn topic_list(&self, db: &Chats<'_>, now: i32) -> Result<Option<ToUi>, StoreError> {
        let Some((chat, first, count)) = self.watching.topics else {
            return Ok(None);
        };
        let Some(header) = db.header(chat)? else {
            return Ok(None);
        };
        let manages = header.flags & peer_flags::ALL_TOPICS != 0;
        let (total, rows) = db.topics(chat, first, count, manages)?;
        Ok(Some(told(TalkNews::Topics(TopicList {
            chat,
            first,
            total,
            loading: !db.has_topics(chat)?,
            can_create: header.flags & peer_flags::TOPICS != 0,
            can_manage: manages,
            rows: rows
                .iter()
                .map(|row| topic_row(&header, row, now))
                .collect(),
        }))))
    }

    /// Папки, якщо про них ще не сказано саме це.
    fn folder_list(&mut self, db: &Chats<'_>, now: i32) -> Result<Vec<ToUi>, StoreError> {
        if !self.watching.folders {
            return Ok(Vec::new());
        }
        let mut tell = Vec::from_iter(self.tag_list(db, now)?);
        let list = FolderList {
            folders: db
                .folders(now)?
                .into_iter()
                .map(|row| FolderInfo {
                    id: row.folder.id,
                    title: row.folder.title,
                    emoticon: row.folder.emoticon,
                    unread: row.unread,
                })
                .collect(),
            archived: db.list(Shelf::Archive, 0, 0, now)?.0,
            archived_unread: db.unread_in(true)?,
        };
        if self.watching.told.as_ref() != Some(&list) {
            self.watching.told = Some(list.clone());
            tell.push(told(TalkNews::Folders(list)));
        }
        Ok(tell)
    }

    /// Закріплене в розмові.
    fn pin_list(
        db: &Chats<'_>,
        header: &Header,
        room: Room,
        now: i32,
    ) -> Result<PinList, StoreError> {
        let (total, pinned) = db.pinned(room, PINS_SHOWN)?;
        let (view, mut size) = (View::new(header, now), 0);
        let messages = pinned.iter().map(|shown| view.message(shown));
        Ok(PinList {
            chat: room.chat,
            topic: room.topic,
            total,
            messages: messages
                .take_while(|m| fits(m.wire_len(), &mut size, FRAME))
                .collect(),
        })
    }

    /// Чого UI ще не знає про щойно відкриту розмову.
    pub(super) fn opened_talk(
        &self,
        db: &Chats<'_>,
        header: &Header,
        room: Room,
        now: i32,
    ) -> Result<Answer, StoreError> {
        let mut answer = Answer::default();
        let chat = room.chat;
        if is_secret(chat) {
            let draft = self.watching.secret.get(&chat).cloned();
            let draft = draft.map(|draft| told(draft_info(room, Some(draft))));
            answer.tell.extend(draft);
            return Ok(answer);
        }
        // Порожні — теж: UI показує чат таким, яким його закрили, а стерти чи відкріпити могли потім.
        let draft = db.draft(drafted(header, room))?;
        answer.tell.push(told(draft_info(room, draft)));
        let pins = Self::pin_list(db, header, room, now)?;
        if pins.total > 0 || db.has_pins(chat)? {
            answer.tell.push(told(TalkNews::Pins(pins)));
        }
        answer.works.extend(Self::unknown(db, room)?);
        Ok(answer)
    }

    /// Чого про розмову не знаємо й самі.
    fn unknown(db: &Chats<'_>, room: Room) -> Result<Vec<Work>, StoreError> {
        let mut works = Vec::new();
        if !is_secret(room.chat) && !db.has_pins(room.chat)? {
            works.push(TalkWork::Pins(room.chat));
        }
        if room.topic != 0 && db.topic(room)?.is_none() {
            works.push(TalkWork::TopicPeek(vec![room]));
        }
        // Прочитане серверу кажуть про кожну тему окремо, а котрі вони, треба ще знати.
        let whole = db.header(room.chat)?.is_some_and(|h| is_whole(&h, room));
        if whole && !db.has_topics(room.chat)? {
            works.push(TalkWork::Topics(room.chat));
        }
        Ok(works.into_iter().map(Work::Talk).collect())
    }

    /// Чого чекали від попередньої синхронізації.
    pub(super) fn unanswered_talk(&self, db: &Chats<'_>) -> Result<Vec<Work>, StoreError> {
        let mut works = Vec::new();
        if let Some((chat, ..)) = self.watching.topics
            && !db.has_topics(chat)?
        {
            works.push(Work::Talk(TalkWork::Topics(chat)));
        }
        works.extend(self.late().map(|chat| Work::Talk(TalkWork::Topics(chat))));
        if let Some(open) = &self.open {
            works.extend(Self::unknown(db, open.room)?);
        }
        Ok(works)
    }

    /// Показує, що змінилось у темах, папках, закріпленому й чернетках.
    pub(super) fn show_talk(
        &mut self,
        db: &Chats<'_>,
        touched: &Touched,
        now: i32,
    ) -> Result<Answer, StoreError> {
        let mut answer = Answer::default();
        // Коментарі й розмови «Збереженого» — не теми: про них так не питають.
        let mut rooms = touched.unsure_topics.clone();
        let mut threads = Vec::new();
        for room in &rooms {
            if db.is_thread(*room)? {
                threads.push(*room);
            }
        }
        rooms.retain(|room| !threads.contains(room));
        if !rooms.is_empty() {
            let rooms = rooms.into_iter().collect();
            answer.works.push(Work::Talk(TalkWork::TopicPeek(rooms)));
        }
        answer.works.extend(self.said_late(db)?);
        let pins = touched.unsure_pins.iter().copied();
        let pins = pins.map(|chat| Work::Talk(TalkWork::Pins(chat)));
        answer.works.extend(pins);
        if let Some((chat, ..)) = self.watching.topics {
            let forgotten = [None, Some(chat)]
                .iter()
                .any(|chat| touched.forgotten.contains(chat));
            if forgotten && !db.has_topics(chat)? {
                answer.works.push(Work::Talk(TalkWork::Topics(chat)));
            }
            if forgotten || touched.topics.contains(&chat) || touched.headers.contains(&chat) {
                answer.tell.extend(self.topic_list(db, now)?);
            }
        }
        if touched.folders || touched.list {
            answer.tell.extend(self.folder_list(db, now)?);
        }
        let Some(room) = self.open.as_ref().map(|open| open.room) else {
            return Ok(answer);
        };
        let of_room = |chat: &i64| *chat == room.chat;
        if touched.drafts.iter().map(|room| &room.chat).any(of_room)
            && let Some(header) = db.header(room.chat)?
        {
            let kept = drafted(&header, room);
            if touched.drafts.contains(&kept) {
                let draft = db.draft(kept)?;
                answer.tell.push(told(draft_info(room, draft)));
            }
        }
        if touched.pins.contains(&room.chat)
            && let Some(header) = db.header(room.chat)?
        {
            let pins = Self::pin_list(db, &header, room, now)?;
            answer.tell.push(told(TalkNews::Pins(pins)));
        }
        Ok(answer)
    }

    /// Прочитане в групі, теми якої показано одним чатом і щойно назвав сервер.
    fn said_late(&mut self, db: &Chats<'_>) -> Result<Vec<Work>, StoreError> {
        let Some(open) = self.open.as_mut().filter(|open| open.unsaid != 0) else {
            return Ok(Vec::new());
        };
        if !db.has_topics(open.room.chat)? {
            return Ok(Vec::new());
        }
        let upto = std::mem::take(&mut open.unsaid);
        let rooms = db.unread_topics(open.room.chat, upto)?;
        let read = |room| Work::Read { room, upto };
        Ok(rooms.into_iter().map(read).collect())
    }

    /// Те, що сказав сервер, а в базі йому нема місця.
    pub(super) fn overheard(
        &self,
        db: &Chats<'_>,
        (room, who): (Room, i64),
        act: kg_ipc::TypingAct,
    ) -> Result<Option<ToUi>, StoreError> {
        let Some(header) = db.header(room.chat)? else {
            return Ok(None);
        };
        let group = kind(&header) == ChatKind::Group;
        let name = if group { db.title(who)? } else { String::new() };
        Ok(Some(told(TalkNews::Typing(TypingInfo {
            chat: room.chat,
            topic: room_of(db, &header, room)?.topic,
            who,
            name,
            act,
        }))))
    }

    fn save_folder(
        &mut self,
        db: &mut Chats<'_>,
        mut folder: Folder,
        local: bool,
        now: i32,
    ) -> Result<Answer, StoreError> {
        let refuse = |why| Ok(Answer::refuse(0, why));
        if folder.title.is_empty() {
            return refuse(ChatRefusal::Failed);
        }
        if folder.title.chars().count() > FOLDER_TITLE {
            return refuse(ChatRefusal::TooLong);
        }
        // Порожньої папки сервер не бере, та й у своїй немає сенсу.
        let named = folder.chats.iter().any(|(_, how)| *how >= 0);
        if folder.flags & FOLDER_KINDS == 0 && !named {
            return refuse(ChatRefusal::Failed);
        }
        if folder.id < 0 || (folder.id == 0 && local) {
            if folder.id < 0 {
                let Some((old, _)) = db.folder(folder.id)? else {
                    return refuse(ChatRefusal::Gone);
                };
                folder.color = old.color;
            }
            // Серверних рахує сервер, а цих — ніхто: список папок мусить улізти в один кадр.
            let own = |id: i32| id < 0;
            if folder.id == 0
                && db
                    .folders(now)?
                    .iter()
                    .filter(|row| own(row.folder.id))
                    .count()
                    >= OWN_FOLDERS_MAX
            {
                return refuse(ChatRefusal::TooMany);
            }
            let (touched, _) = db.save_folder(&folder)?;
            return self.show(db, touched, now);
        }
        // Про секретні чати сервер дізнатись не мусить.
        if folder.chats.iter().any(|(chat, _)| is_secret(*chat)) {
            return refuse(ChatRefusal::Forbidden);
        }
        if folder.id == 0 {
            let taken: Vec<i32> = db.folders(now)?.iter().map(|row| row.folder.id).collect();
            let free = (FIRST_FOLDER..=255).find(|id| !taken.contains(id));
            let Some(free) = free else {
                return refuse(ChatRefusal::TooMany);
            };
            folder.id = free;
        } else {
            let Some((old, _)) = db.folder(folder.id)? else {
                return refuse(ChatRefusal::Gone);
            };
            folder.flags |= old.flags & folder_flags::SHARED;
            (folder.tl, folder.color) = (old.tl, old.color);
        }
        self.shared_folder(db, folder, now)
    }

    /// Серверна папка міняється тут одразу, а серверу йде цілою: наступна зміна мусить іти від цієї,
    /// хоч би відповіді ще й не було. Відмовить — мережа перечитає папки (`AUDIT.md` C124).
    fn shared_folder(
        &mut self,
        db: &mut Chats<'_>,
        folder: Folder,
        now: i32,
    ) -> Result<Answer, StoreError> {
        let touched = db.apply(LAYER, &[Change::Folder(folder.clone())])?;
        let mut answer = self.show(db, touched, now)?;
        answer.works.push(Work::Talk(TalkWork::Folder(folder)));
        Ok(answer)
    }

    pub(super) fn change_folder(
        &mut self,
        db: &mut Chats<'_>,
        id: i32,
        now: i32,
        change: impl FnOnce(&mut Folder),
    ) -> Result<Answer, StoreError> {
        let Some((mut folder, _)) = db.folder(id)?.filter(|_| id != 0) else {
            return Ok(Answer::refuse(0, ChatRefusal::Gone));
        };
        change(&mut folder);
        if folder.chats.len() > PLACES_MAX {
            return Ok(Answer::refuse(0, ChatRefusal::TooMany));
        }
        if id < 0 {
            let (touched, _) = db.save_folder(&folder)?;
            return self.show(db, touched, now);
        }
        if folder.chats.iter().any(|(chat, _)| is_secret(*chat)) {
            return Ok(Answer::refuse(0, ChatRefusal::Forbidden));
        }
        self.shared_folder(db, folder, now)
    }

    /// Свої папки сервер не бачить: якщо його порядку не чіпали, то й питати його нема про що.
    fn order_folders(
        &mut self,
        db: &mut Chats<'_>,
        order: Vec<i32>,
        now: i32,
    ) -> Result<Answer, StoreError> {
        let known: Vec<i32> = db.folders(now)?.iter().map(|row| row.folder.id).collect();
        let theirs = |ids: &[i32]| -> Vec<i32> {
            let common = ids.iter().filter(|id| **id >= 0 && order.contains(id));
            common.copied().collect()
        };
        if theirs(&known) == theirs(&order) {
            let touched = db.apply(LAYER, &[Change::FolderOrder(order)])?;
            return self.show(db, touched, now);
        }
        let mut answer = Answer::default();
        answer.works.push(Work::Talk(TalkWork::FolderOrder(order)));
        Ok(answer)
    }

    fn pin(
        &self,
        db: &Chats<'_>,
        chat: i64,
        id: i64,
        act: PinAct,
        now: i32,
    ) -> Result<Answer, StoreError> {
        let Some(header) = db.header(chat)? else {
            return Ok(Answer::refuse(chat, ChatRefusal::Gone));
        };
        let mut answer = Answer::default();
        if act == PinAct::UnpinAll {
            if header.flags & peer_flags::PIN == 0 || is_secret(chat) {
                return Ok(Answer::refuse(chat, ChatRefusal::Forbidden));
            }
            let open = self.open.as_ref().map(|open| open.room);
            let room = open.filter(|room| room.chat == chat);
            let room = match room {
                Some(room) => room,
                None => room_of(db, &header, chat.into())?,
            };
            let within = within(db, &header, room)?;
            let work = TalkWork::UnpinAll { room, within };
            answer.works.push(Work::Talk(work));
            return Ok(answer);
        }
        let Some(shown) = db.message(chat, id)? else {
            return Ok(Answer::refuse(chat, ChatRefusal::Gone));
        };
        let may = View::new(&header, now).message(&shown).can_pin;
        let Some(id) = i32::try_from(id).ok().filter(|_| may) else {
            return Ok(Answer::refuse(chat, ChatRefusal::Forbidden));
        };
        let (on, loud, both) = match act {
            PinAct::Pin { loud, both } => (true, loud, both),
            _ => (false, false, true),
        };
        answer.works.push(Work::Talk(TalkWork::Pin {
            chat,
            id,
            on,
            loud,
            both,
        }));
        Ok(answer)
    }

    /// Захищене, одноразове й секретне не виходить зі свого чату, а в секретний чужого не несуть:
    /// сервер не вміє цього сам.
    pub(super) fn forward(
        &mut self,
        db: &mut Chats<'_>,
        (from, ids): (i64, &[i64]),
        to: &[Room],
        bare: Bare,
        now: i32,
    ) -> Result<Answer, StoreError> {
        // Відмову чує чат, у який несли, а коли їх кілька чи це «Збережене» — той, звідки.
        let heard = match to {
            [Room { chat, .. }] if *chat != 0 => *chat,
            _ => from,
        };
        let refuse = |why| Ok(Answer::refuse(heard, why));
        let mut ids = ids.to_vec();
        ids.sort_unstable();
        ids.dedup();
        if !is_bearable(ids.len(), to.len()) {
            return refuse(ChatRefusal::TooMany);
        }
        let Some(source) = db.header(from)? else {
            return refuse(ChatRefusal::Gone);
        };
        if is_secret(from) {
            return refuse(ChatRefusal::Forbidden);
        }
        // Спершу всі місця: переслане в половину чатів людина мусила б розшукувати сама.
        let mut rooms = Vec::with_capacity(to.len());
        for to in to {
            match target(db, *to)? {
                Ok(room) if rooms.contains(&room) => {}
                Ok(room) => rooms.push(room),
                Err(why) => return refuse(why),
            }
        }
        let view = View::new(&source, now);
        let mut picked = Vec::with_capacity(ids.len());
        for id in ids {
            let (Some(shown), Ok(id)) = (db.message(from, id)?, i32::try_from(id)) else {
                return refuse(ChatRefusal::Gone);
            };
            if !view.message(&shown).can_forward {
                return refuse(ChatRefusal::Forbidden);
            }
            let caption = bare == Bare::Caption && shown.content != Content::Text.code();
            let whole = !caption;
            picked.push(Outgoing {
                num: 0,
                random: 0,
                chat: 0,
                topic: 0,
                text: if whole { shown.text } else { String::new() },
                marks: if whole { shown.marks } else { Vec::new() },
                reply: 0,
                quote: None,
                excerpt: String::new(),
                edit: 0,
                load: None,
                album: None,
                forward: Some(Forward {
                    chat: from,
                    id,
                    content: shown.content,
                    bare: bare.code(),
                }),
                quiet: false,
                later: 0,
            });
        }
        let mut queue = Vec::with_capacity(picked.len().saturating_mul(rooms.len()));
        for room in rooms {
            for one in &picked {
                let mut random = [0; 8];
                OsEntropy.fill(&mut random)?;
                queue.push(Outgoing {
                    random: i64::from_le_bytes(random),
                    chat: room.chat,
                    topic: room.topic,
                    ..one.clone()
                });
            }
        }
        let Some(queued) = db.enqueue(queue, now)? else {
            return refuse(ChatRefusal::TooMany);
        };
        let mut answer = self.show(db, queued.touched, now)?;
        answer.works.extend(queued.all.into_iter().map(Work::Send));
        Ok(answer)
    }

    pub(super) fn draft(
        &mut self,
        db: &mut Chats<'_>,
        mut draft: Draft,
        reply: ReplyTo,
        now: i32,
    ) -> Result<Answer, StoreError> {
        let chat = draft.room.chat;
        let Some(header) = db.header(chat)? else {
            return Ok(Answer::refuse(chat, ChatRefusal::Gone));
        };
        if draft.text.encode_utf16().count() > TEXT_MAX {
            return Ok(Answer::refuse(chat, ChatRefusal::TooLong));
        }
        // Фрагмента вже немає чи цитувати його не можна — лишається відповідь на все повідомлення.
        let to = answering(db, chat, reply)?.unwrap_or_default();
        if to.reply != 0 {
            draft.quote = to.quote.map(|quote| *quote);
        }
        draft.room = room_of(db, &header, draft.room)?;
        // У розмови «Збереженого» писати не можна, а її номера сервер не знає.
        if db.saved_from(draft.room)? != 0 {
            return Ok(Answer::default());
        }
        draft.marks = own_marks(&draft.text, &draft.marks, &draft.text);
        draft.date = now;
        let Some((touched, kept)) = db.set_draft(&draft)? else {
            return Ok(Answer::default());
        };
        let mut answer = self.show(db, touched, now)?;
        answer.works.push(Work::Talk(TalkWork::Draft(kept)));
        Ok(answer)
    }
}

/// Сповіщення від самого Telegram: показати його — умова API.
pub(super) fn notice(notice: net::Notice) -> ToUi {
    told(TalkNews::Notice(Notice {
        popup: notice.popup,
        marks: unpack(&notice.text, &notice.marks).unwrap_or_default(),
        text: notice.text,
    }))
}

fn edit_topic(
    db: &Chats<'_>,
    room: Room,
    mut edit: TopicEdit,
    stamp: Stamp,
) -> Result<Answer, StoreError> {
    let refuse = |why| Ok(Answer::refuse(room.chat, why));
    let Some(header) = db.header(room.chat)? else {
        return refuse(ChatRefusal::Gone);
    };
    let has = |flag| header.flags & flag != 0;
    if !has(peer_flags::FORUM) {
        return refuse(ChatRefusal::Gone);
    }
    let known = db.topic(room)?;
    let mine = known.as_ref().is_some_and(|topic| may_edit(&header, topic));
    let may = match &edit {
        TopicEdit::Create { .. } => has(peer_flags::TOPICS),
        TopicEdit::Rename { .. } | TopicEdit::Close(_) => mine,
        TopicEdit::Hide(_) => has(peer_flags::ALL_TOPICS) && room.topic == GENERAL,
        TopicEdit::Pin(_) => has(peer_flags::ALL_TOPICS),
        TopicEdit::Delete => has(peer_flags::DELETE) && room.topic != GENERAL,
    };
    if known.is_none() && !matches!(edit, TopicEdit::Create { .. }) {
        return refuse(ChatRefusal::Gone);
    }
    if !may {
        return refuse(ChatRefusal::Forbidden);
    }
    if let TopicEdit::Create { title, .. } | TopicEdit::Rename { title, .. } = &edit {
        if title.is_empty() {
            return refuse(ChatRefusal::Failed);
        }
        if title.chars().count() > TOPIC_TITLE {
            return refuse(ChatRefusal::TooLong);
        }
    }
    if let TopicEdit::Create { random, .. } = &mut edit {
        *random = stamp.random;
    }
    let mut answer = Answer::default();
    let work = TalkWork::Topic { room, edit };
    answer.works.push(Work::Talk(work));
    Ok(answer)
}

fn show_folder(db: &Chats<'_>, id: i32) -> Result<Answer, StoreError> {
    let Some((folder, _)) = db.folder(id)?.filter(|_| id != 0) else {
        return Ok(Answer::refuse(0, ChatRefusal::Gone));
    };
    let mut chats = Vec::with_capacity(folder.chats.len());
    for (chat, how) in folder.chats {
        let title = db.title(chat)?;
        chats.push(FolderChat { chat, how, title });
    }
    let mut answer = Answer::default();
    answer.tell.push(told(TalkNews::Folder(FolderBody {
        id,
        title: folder.title,
        emoticon: folder.emoticon,
        flags: folder.flags,
        chats,
    })));
    Ok(answer)
}
