//! Читання: рядки списку, шапка, суцільні шматки історії.
//!
//! Додаткове до повідомлень — однією вибіркою на всю частину, а не по запиту на кожне:
//! кожен розбір SQL коштує десятки виділень пам'яті, яку SQLCipher щоразу блокує й стирає
//! (`AUDIT.md` D261).

use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;

use super::folders::MUTED;
use super::secret::{Body, SealedBody, open_body};
use super::write::document;
use super::{
    Chats, Draft, Extra, File, Load, MediaId, OptionalExtension, Origin, Room, Shelf, SqlRow,
    Stirs, StoreError, message_flags, params, peer_flags, secret_id,
};

/// Рядок списку чатів.
#[derive(Clone, PartialEq, Eq)]
pub struct ChatRow {
    /// Шапка.
    pub header: Header,
    /// Останнє повідомлення, зокрема ще не надіслане. Текст — лише початок.
    pub last: Option<Shown>,
    /// Чернетка.
    pub draft: Option<Draft>,
}

/// Чат чи контакт, знайдений за назвою.
#[derive(Clone, PartialEq, Eq)]
pub struct Named {
    /// Номер.
    pub chat: i64,
    /// Вид.
    pub kind: u8,
    /// Назва.
    pub title: String,
    /// [`peer_flags`].
    pub flags: u32,
    /// Номер фото; 0 — немає.
    pub face: i64,
}

/// Чат без повідомлень.
#[derive(Clone, PartialEq, Eq)]
pub struct Header {
    /// Номер.
    pub chat: i64,
    /// Вид.
    pub kind: u8,
    /// Назва.
    pub title: String,
    /// [`peer_flags`].
    pub flags: u32,
    /// Останнє повідомлення на сервері; 0 — повідомлень немає.
    pub top: i32,
    /// До якого прочитали ми.
    pub read_in: i32,
    /// До якого прочитали нас.
    pub read_out: i32,
    /// Скільки непрочитаних.
    pub unread: u32,
    /// Згадки й реакції, яких не бачили.
    pub stirs: Stirs,
    /// Позначено непрочитаним руками.
    pub marked: bool,
    /// Закріплено.
    pub pinned: bool,
    /// В архіві.
    pub archived: bool,
    /// До якого часу мовчить; 0 — не мовчить.
    pub muted: i32,
    /// Номер фото; 0 — немає.
    pub face: i64,
    /// Скільки живуть нові повідомлення, секунд; 0 — завжди.
    pub lives: i32,
}

/// Повідомлення, як його показують.
#[derive(Clone, PartialEq, Eq)]
pub struct Shown {
    /// Номер; від'ємний — ще в черзі.
    pub id: i64,
    /// Тема; 0 — не група з темами.
    pub topic: i32,
    /// Час, Unix.
    pub date: i32,
    /// Хто написав; 0 — невідомо чи сам чат.
    pub sender: i64,
    /// Його ім'я; порожнє — не знаємо.
    pub author: String,
    /// Номер його фото; 0 — немає.
    pub face: i64,
    /// Чи своє.
    pub out: bool,
    /// Вид вмісту.
    pub content: u8,
    /// Текст чи підпис.
    pub text: String,
    /// Оформлення тексту.
    pub marks: Vec<u8>,
    /// Подробиця вмісту.
    pub detail: String,
    /// Від кого переслано; ім'я порожнє — не знаємо.
    pub origin: Option<Origin>,
    /// На що це відповідь.
    pub reply: Option<Quoted>,
    /// Чи редаговане.
    pub edited: bool,
    /// [`super::message_flags`].
    pub flags: u32,
    /// Чи відмовився сервер його прийняти.
    pub failed: bool,
    /// Фото чи документ.
    pub file: Option<Attached>,
    /// Реакції, опитування, звання автора; у списку чатів — порожнє.
    pub extra: Extra,
    /// Альбом: повідомлення з тим самим номером показують разом.
    pub album: Option<i64>,
    /// Його файл саме замінюється іншим.
    pub replacing: bool,
}

/// Файл повідомлення.
#[derive(Clone, PartialEq, Eq)]
pub enum Attached {
    /// На сервері.
    There {
        /// Який саме.
        file: File,
        /// Чи вже забрано.
        here: bool,
    },
    /// Чекає на надсилання.
    Queued(Load),
}

/// Повідомлення, на яке відповідають.
#[derive(Clone, PartialEq, Eq)]
pub struct Quoted {
    /// Номер у тому ж чаті; 0 — деінде.
    pub id: i32,
    /// Хто його написав.
    pub author: String,
    /// Вид вмісту; `None` — самого повідомлення тут немає.
    pub content: Option<u8>,
    /// Уривок.
    pub text: String,
    /// Оформлення всього тексту, від якого цей уривок: зі схованим його не показують.
    pub marks: Vec<u8>,
    /// Уривок вибрав сам автор відповіді.
    pub chosen: bool,
}

/// Суцільний шматок історії, від старіших до новіших.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Stretch {
    /// Повідомлення.
    pub messages: Vec<Shown>,
    /// Далі в той бік немає нічого.
    pub done: bool,
    /// Далі є, але тут цього немає: питати сервер.
    pub hole: bool,
}

/// Де починається непрочитане.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unread {
    /// Перше вхідне.
    At(i32),
    /// Усе прочитано.
    Nothing,
    /// Між прочитаним і рештою пропуск: питати сервер.
    Hole,
}

/// Уривок: із запасом, бо обрізає його ще й ядро.
const EXCERPT: u32 = 256;

const SHOWN: &str = "SELECT m.id, m.date, m.sender, coalesce(p.title, ''), m.out, m.content,
        substr(m.text, 1, ?4), m.detail, m.reply, m.quote, m.edited, m.flags, m.joined, m.file,
        m.place, f.media IS NOT NULL, m.cell, m.sealed, m.topic, m.marks, m.origin,
        coalesce(nullif(o.title, ''), m.origin_name), m.threaded, m.album,
        (SELECT t.photo FROM tg_face t WHERE t.space = m.space AND t.peer = m.sender)
    FROM tg_message m LEFT JOIN tg_peer p ON p.space = m.space AND p.id = m.sender
        LEFT JOIN tg_peer o ON o.space = m.space AND o.id = m.origin
        LEFT JOIN tg_file f ON f.space = m.space AND f.file = m.file
    WHERE m.space = ?1 AND m.chat = ?2 AND";

/// Рядки з цими номерами: перелік — один параметр, тож текст запиту той самий для будь-якого.
const LISTED: &str = "IN (SELECT value FROM json_each(?3))";

/// Перелік номерів для [`LISTED`].
pub(super) fn listing(ids: impl IntoIterator<Item = i64>) -> String {
    let ids: Vec<String> = ids.into_iter().map(|id| id.to_string()).collect();
    format!("[{}]", ids.join(","))
}

/// Скільки символів тексту брати: для показу — весь.
const WHOLE: u32 = u32::MAX;

impl Row {
    /// Чи немає пропуску перед ним у цій розмові.
    const fn is_joined(&self, room: Room) -> bool {
        if room.topic == 0 {
            self.joined
        } else {
            self.threaded
        }
    }
}

/// Рядок історії, як він лежить у базі.
struct Row {
    message: Shown,
    /// Чи немає пропуску перед ним у чаті.
    joined: bool,
    /// І в його темі.
    threaded: bool,
    /// Вміст секретного чату: у самому `message` його ще немає.
    sealed: Option<SealedBody>,
}

fn shown(r: &SqlRow<'_>) -> rusqlite::Result<Row> {
    let reply: Option<i32> = r.get(8)?;
    let quote: String = r.get(9)?;
    let origin: Option<i64> = r.get(20)?;
    let message = Shown {
        id: r.get(0)?,
        topic: r.get(18)?,
        date: r.get(1)?,
        sender: r.get(2)?,
        author: r.get(3)?,
        face: r.get::<_, Option<i64>>(24)?.unwrap_or(0),
        out: r.get(4)?,
        content: r.get(5)?,
        text: r.get(6)?,
        marks: r.get(19)?,
        detail: r.get(7)?,
        origin: match origin {
            Some(peer) => Some(Origin {
                peer,
                name: r.get(21)?,
            }),
            None => None,
        },
        reply: reply.map(|id| Quoted {
            id,
            author: String::new(),
            content: None,
            chosen: !quote.is_empty(),
            text: quote,
            marks: Vec::new(),
        }),
        edited: r.get(10)?,
        flags: r.get(11)?,
        failed: false,
        file: match r.get(13)? {
            Some(id) => Some(Attached::There {
                file: File {
                    id,
                    place: r.get::<_, Option<Vec<u8>>>(14)?.unwrap_or_default(),
                },
                here: r.get(15)?,
            }),
            None => None,
        },
        extra: Extra::default(),
        album: r.get(23)?,
        replacing: false,
    };
    let cell: Option<u16> = r.get(16)?;
    Ok(Row {
        message,
        joined: r.get(12)?,
        threaded: r.get(22)?,
        sealed: match cell {
            Some(cell) => Some(SealedBody {
                cell,
                bytes: r.get(17)?,
            }),
            None => None,
        },
    })
}

/// Чи є чат у списку: з каналу не вийшли, а з пошуку його не просто відкрили подивитись.
pub(super) fn listed() -> String {
    let hidden = peer_flags::HIDDEN;
    format!("p.flags & {hidden} = 0 AND (d.guest = 0 OR d.top > 0)")
}

/// `pinned` — чим каже закріплення: у папці воно своє.
fn header_sql(pinned: &str, joins: &str) -> String {
    format!(
        "SELECT d.chat, p.kind, p.title, p.flags, d.top, d.read_in, d.read_out,
             d.unread, d.marked, {pinned}, d.archived, {MUTED},
             (SELECT t.photo FROM tg_face t WHERE t.space = d.space AND t.peer = coalesce(
                 (SELECT s.user FROM tg_secret s WHERE s.space = d.space AND s.chat = d.chat),
                 d.chat)),
             d.mentions, d.reactions, d.lives, d.flat
         FROM tg_dialog d JOIN tg_peer p ON p.space = d.space AND p.id = d.chat {joins}
         WHERE d.space = ?1 AND"
    )
}

fn header(r: &SqlRow<'_>) -> rusqlite::Result<Header> {
    let mut flags = r.get(3)?;
    // Хто саме захистив чат, тут байдуже: копіювати не можна в обох випадках.
    if flags & peer_flags::GUARDED != 0 {
        flags |= peer_flags::PROTECTED;
    }
    if r.get(16)? {
        flags |= peer_flags::FLAT;
    }
    Ok(Header {
        chat: r.get(0)?,
        kind: r.get(1)?,
        title: r.get(2)?,
        flags,
        top: r.get(4)?,
        read_in: r.get(5)?,
        read_out: r.get(6)?,
        unread: r.get(7)?,
        marked: r.get(8)?,
        pinned: r.get(9)?,
        archived: r.get(10)?,
        muted: r.get(11)?,
        face: r.get::<_, Option<i64>>(12)?.unwrap_or(0),
        stirs: Stirs {
            mentions: r.get(13)?,
            reactions: r.get(14)?,
        },
        lives: r.get(15)?,
    })
}

impl Chats<'_> {
    /// Чи завантажено весь список чатів.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn is_listed(&self) -> Result<bool, StoreError> {
        let sql = "SELECT listed FROM tg_sync WHERE space = ?1";
        let row = self.conn.query_row(sql, [self.space], |r| r.get(0));
        Ok(row.optional()?.unwrap_or(false))
    }

    /// Рядки списку від `first` і скільки їх усього. `now` — щоб знати, які чати мовчать. Папки
    /// немає — немає й рядків.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn list(
        &self,
        shelf: Shelf,
        first: u32,
        count: u16,
        now: i32,
    ) -> Result<(u32, Vec<ChatRow>), StoreError> {
        let (folder, flags) = match shelf {
            Shelf::Folder(id) => match self.folder_flags(id)? {
                Some(flags) => (id, flags),
                None => return Ok((0, Vec::new())),
            },
            _ => (0, 0),
        };
        let (joins, only, pinned, order) = Self::shelf(shelf);
        let shown = format!("{} AND {only}", listed());
        // Параметри ті самі, що й нижче, хоч місце у списку тут ні до чого.
        let sql = format!(
            "SELECT count(*) FROM tg_dialog d JOIN tg_peer p
                 ON p.space = d.space AND p.id = d.chat {joins}
             WHERE d.space = ?1 AND {shown} AND ?5 >= 0 AND ?6 >= 0"
        );
        let place = params![self.space, folder, flags, now, first, count];
        let mut s = self.conn.prepare_cached(&sql)?;
        let total = s.query_row(place, |r| r.get(0))?;
        let sql = format!(
            "{} {shown} ORDER BY {order} LIMIT ?6 OFFSET ?5",
            header_sql(pinned, joins)
        );
        let mut s = self.conn.prepare_cached(&sql)?;
        let headers = s.query_map(place, header)?;
        // Ненадіслане й чернетки є в одиниць чатів: дешевше спитати, у яких, ніж питати про кожен.
        let (queued, mut drafts) = (self.queued_chats()?, self.chat_drafts()?);
        let rows = headers.map(|header| {
            let header = header?;
            let chat = header.chat;
            let waiting = if queued.contains(&chat) {
                self.last_queued(chat.into())?
            } else {
                None
            };
            Ok(ChatRow {
                last: match waiting {
                    Some(waiting) => Some(waiting),
                    None => self.excerpt(chat, header.top)?,
                },
                draft: drafts.remove(&chat),
                header,
            })
        });
        Ok((total, rows.collect::<Result<_, StoreError>>()?))
    }

    /// Чати, де щось чекає на надсилання.
    fn queued_chats(&self) -> Result<BTreeSet<i64>, StoreError> {
        let sql = "SELECT DISTINCT chat FROM tg_outbox
                   WHERE space = ?1 AND edit = 0 AND later = 0";
        let mut s = self.conn.prepare_cached(sql)?;
        let chats = s.query_map([self.space], |r| r.get(0))?;
        Ok(chats.collect::<Result<_, _>>()?)
    }

    /// Останнє в розмові: ненадіслане або `top`.
    pub(super) fn last(&self, room: Room, top: i32) -> Result<Option<Shown>, StoreError> {
        match self.last_queued(room)? {
            Some(queued) => Ok(Some(queued)),
            None => self.excerpt(room.chat, top),
        }
    }

    /// Найновіше з ненадісланого — без того, на що воно відповідає.
    fn last_queued(&self, room: Room) -> Result<Option<Shown>, StoreError> {
        Ok(self.queue(room, "AND later = 0", "DESC LIMIT 1")?.pop())
    }

    /// Повідомлення з початком тексту й без того, на що воно відповідає.
    pub(super) fn excerpt(&self, chat: i64, id: i32) -> Result<Option<Shown>, StoreError> {
        let mut row = self.row(chat, id, EXCERPT)?;
        // Рядок списку каже, що саме сталось, а решта з `tg_reach` йому ні до чого.
        if let Some(event) = &mut row
            && event.flags & message_flags::SERVICE != 0
        {
            self.reach_out(chat, std::slice::from_mut(event))?;
        }
        Ok(row)
    }

    fn row(&self, chat: i64, id: i32, length: u32) -> Result<Option<Shown>, StoreError> {
        let mut s = self.conn.prepare_cached(&format!("{SHOWN} m.id = ?3"))?;
        let row = s.query_row(params![self.space, chat, id, length], shown);
        let row = row.optional()?;
        row.map(|row| self.unseal(chat, row, length)).transpose()
    }

    /// Вміст секретного повідомлення — на місце.
    fn unseal(&self, chat: i64, row: Row, length: u32) -> Result<Shown, StoreError> {
        let mut message = row.message;
        if let Some(sealed) = row.sealed {
            let Some(ring) = self.ring else {
                // Список чатів мусить показатись і тоді, коли чип мовчить.
                message.file = None;
                message.flags |= message_flags::SEALED;
                return Ok(message);
            };
            let place = (self.space, chat, message.id);
            let body = match open_body(ring, place, sealed) {
                // Зіпсований рядок — ще не привід сховати решту чату чи весь список.
                Err(StoreError::Crypto(_) | StoreError::Corrupt) => {
                    message.file = None;
                    message.flags |= message_flags::SEALED;
                    return Ok(message);
                }
                body => body?,
            };
            message.flags |= body.flags();
            let Body {
                content,
                mut text,
                marks,
                detail,
                reply,
                file,
                ..
            } = body;
            if let Some((end, _)) = usize::try_from(length)
                .ok()
                .and_then(|length| text.char_indices().nth(length))
            {
                text.truncate(end);
            }
            message.content = content;
            message.text = text;
            message.marks = marks;
            message.detail = detail;
            message.reply = reply.map(|id| Quoted {
                id,
                author: String::new(),
                content: None,
                text: String::new(),
                marks: Vec::new(),
                chosen: false,
            });
            // У відкритій колонці — лише номер: чи він тут, а не що це.
            let here = matches!(message.file, Some(Attached::There { here: true, .. }));
            message.file = file.map(|file| Attached::There { file, here });
        }
        Ok(message)
    }

    /// Скільки чатів поза архівом мають непрочитане або позначені непрочитаними.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn count_unread(&self) -> Result<u32, StoreError> {
        // Ті самі чати, що й у списку: з решти людина прочитати нічого не може.
        let sql = format!(
            "SELECT count(*) FROM tg_dialog d
                 JOIN tg_peer p ON p.space = d.space AND p.id = d.chat
             WHERE d.space = ?1 AND d.archived = 0 AND {}
                 AND (d.unread > 0 OR d.marked)",
            listed()
        );
        let mut s = self.conn.prepare_cached(&sql)?;
        let count: i64 = s.query_row([self.space], |r| r.get(0))?;
        Ok(u32::try_from(count).unwrap_or(u32::MAX))
    }

    /// Шапка чату; `None` — такого чату в списку немає.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn header(&self, chat: i64) -> Result<Option<Header>, StoreError> {
        let sql = format!("{} d.chat = ?2", header_sql("d.pinned > 0", ""));
        let mut s = self.conn.prepare_cached(&sql)?;
        Ok(s.query_row([self.space, chat], header).optional()?)
    }

    /// Чат виду `kind`, якого в акаунта один: «Збережене». `None` — у списку його ще немає.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn only(&self, kind: u8) -> Result<Option<i64>, StoreError> {
        let mut s = self.conn.prepare_cached(
            "SELECT d.chat FROM tg_dialog d JOIN tg_peer p ON p.space = d.space AND p.id = d.chat
             WHERE d.space = ?1 AND p.kind = ?2 LIMIT 1",
        )?;
        Ok(s.query_row((self.space, kind), |r| r.get(0)).optional()?)
    }

    /// Чати зі списку й контакти, чия назва підходить: спершу ті, де говорили останніми. Шукає Rust,
    /// а не SQL: `LIKE` не знає великих літер кирилиці.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn named(
        &self,
        fits: impl Fn(&str) -> bool,
        limit: usize,
    ) -> Result<Vec<Named>, StoreError> {
        let sql = format!(
            "SELECT p.id, p.kind, p.title, p.flags,
                 (SELECT t.photo FROM tg_face t WHERE t.space = p.space AND t.peer = p.id)
             FROM tg_peer p
                 LEFT JOIN tg_dialog d ON d.space = p.space AND d.chat = p.id
             WHERE p.space = ?1 AND p.title <> ''
                 AND ((d.chat IS NOT NULL AND {}) OR p.flags & {} <> 0)
             ORDER BY coalesce(d.date, 0) DESC, p.title, p.id",
            listed(),
            peer_flags::CONTACT
        );
        let mut s = self.conn.prepare_cached(&sql)?;
        let mut rows = s.query([self.space])?;
        let mut found = Vec::new();
        while let Some(row) = rows.next()? {
            let title: String = row.get(2)?;
            if fits(&title) {
                found.push(Named {
                    chat: row.get(0)?,
                    kind: row.get(1)?,
                    title,
                    flags: row.get(3)?,
                    face: row.get::<_, Option<i64>>(4)?.unwrap_or(0),
                });
                if found.len() >= limit {
                    break;
                }
            }
        }
        Ok(found)
    }

    /// Ім'я людини чи назва чату; порожнє — невідомі.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn title(&self, id: i64) -> Result<String, StoreError> {
        let sql = "SELECT title FROM tg_peer WHERE space = ?1 AND id = ?2";
        let mut s = self.conn.prepare_cached(sql)?;
        let row = s.query_row([self.space, id], |r| r.get(0));
        Ok(row.optional()?.unwrap_or_default())
    }

    /// Номер фото людини чи чату; 0 — немає.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn photo(&self, id: i64) -> Result<i64, StoreError> {
        let sql = "SELECT photo FROM tg_face WHERE space = ?1 AND peer = ?2";
        let mut s = self.conn.prepare_cached(sql)?;
        let row = s.query_row([self.space, id], |r| r.get(0));
        Ok(row.optional()?.unwrap_or(0))
    }

    /// Прапорці людини чи чату; 0 — такого не знаємо.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn flags(&self, id: i64) -> Result<u32, StoreError> {
        let sql = "SELECT flags FROM tg_peer WHERE space = ?1 AND id = ?2";
        let mut s = self.conn.prepare_cached(sql)?;
        let row = s.query_row([self.space, id], |r| r.get(0));
        Ok(row.optional()?.unwrap_or(0))
    }

    /// Одне повідомлення; від'ємний номер — із черги.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn message(&self, chat: i64, id: i64) -> Result<Option<Shown>, StoreError> {
        let Ok(place) = i32::try_from(id) else {
            return Ok(None);
        };
        if id < 0 {
            let queued = self.outbox(chat.into())?;
            if let Some(found) = queued.into_iter().find(|m| m.id == id) {
                return Ok(Some(found));
            }
            let later = self.outbox_later(chat)?;
            return Ok(later.into_iter().find(|m| m.id == id));
        }
        let mut found: Vec<Shown> = self.row(chat, place, WHOLE)?.into_iter().collect();
        self.complete(chat, &mut found)?;
        Ok(found.pop())
    }

    /// Кілька повідомлень чату одразу, від найстарішого; від'ємні номери — із черги, після решти.
    /// Яких уже немає, тих немає й тут.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn messages(&self, chat: i64, ids: &[i64]) -> Result<Vec<Shown>, StoreError> {
        let mut found = self.rows(chat, ids.iter().copied().filter(|id| *id > 0), WHOLE)?;
        self.complete(chat, &mut found)?;
        if ids.iter().any(|id| *id < 0) {
            let queued = self.outbox(chat.into())?.into_iter();
            found.extend(queued.filter(|m| ids.contains(&m.id)));
        }
        Ok(found)
    }

    /// Повідомлення чату між `shown`, що відповідають на котресь із `origins`, і такі самі
    /// ненадіслані: уривок у них — від того самого тексту.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn answers(
        &self,
        chat: i64,
        shown: &RangeInclusive<i64>,
        origins: &BTreeSet<i64>,
    ) -> Result<Vec<i64>, StoreError> {
        if origins.is_empty() {
            return Ok(Vec::new());
        }
        let quotes = |m: &Shown| {
            let reply = m.reply.as_ref();
            reply.is_some_and(|reply| origins.contains(&reply.id.into()))
        };
        let secret = secret_id(chat).is_some();
        let mut s = self.conn.prepare_cached(
            "SELECT id FROM tg_message WHERE space = ?1 AND chat = ?2 AND id BETWEEN ?4 AND ?5
                 AND (?6 OR reply IN (SELECT value FROM json_each(?3)))",
        )?;
        let (first, last) = (shown.start(), shown.end());
        let origins = listing(origins.iter().copied());
        let place = params![self.space, chat, origins, first, last, secret];
        let ids = s.query_map(place, |r| r.get(0))?;
        let mut ids: Vec<i64> = ids.collect::<Result<_, _>>()?;
        if secret {
            // На що відповідають у секретному чаті, видно лише в запечатаному.
            let rows = self.rows(chat, ids, 0)?.into_iter();
            ids = rows.filter(quotes).map(|m| m.id).collect();
        }
        let queued = self.queue(chat.into(), "AND later = 0", "")?.into_iter();
        ids.extend(queued.filter(quotes).map(|m| m.id));
        Ok(ids)
    }

    /// Збережені рядки з цими номерами, від найстарішого.
    fn rows(
        &self,
        chat: i64,
        ids: impl IntoIterator<Item = i64>,
        length: u32,
    ) -> Result<Vec<Shown>, StoreError> {
        let ids = listing(ids);
        let sql = format!("{SHOWN} m.id {LISTED} ORDER BY m.id");
        let mut s = self.conn.prepare_cached(&sql)?;
        let rows = s.query_map(params![self.space, chat, ids, length], shown)?;
        rows.map(|row| self.unseal(chat, row?, length)).collect()
    }

    /// Скільки секунд живе повідомлення секретного чату після прочитання; 0 — без таймера.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn timer(&self, chat: i64, id: i64) -> Result<u32, StoreError> {
        let sql = "SELECT timer FROM tg_message WHERE space = ?1 AND chat = ?2 AND id = ?3";
        let row = self
            .conn
            .query_row(sql, [self.space, chat, id], |r| r.get::<_, Option<u32>>(0));
        Ok(row.optional()?.flatten().unwrap_or(0))
    }

    /// Ненадіслані повідомлення розмови, від найстарішого. Відкладеного тут немає.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn outbox(&self, room: Room) -> Result<Vec<Shown>, StoreError> {
        let mut queued = self.queue(room, "AND later = 0", "")?;
        self.complete(room.chat, &mut queued)?;
        Ok(queued)
    }

    /// Відкладене, якого сервер іще не має: у `date` — коли його надіслати.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn outbox_later(&self, chat: i64) -> Result<Vec<Shown>, StoreError> {
        let mut queued = self.queue(chat.into(), "AND later <> 0", "")?;
        self.complete(chat, &mut queued)?;
        Ok(queued)
    }

    /// `which` і `order` — сталий текст: значень у ньому немає.
    fn queue(
        &self,
        room: Room,
        which: &'static str,
        order: &'static str,
    ) -> Result<Vec<Shown>, StoreError> {
        let mut s = self.conn.prepare_cached(&format!(
            "SELECT num, iif(later = 0, date, later), text, reply, failed, content, detail, media,
                 size, width, height, seconds, album, length, wave, topic, marks, source, bare,
                 cover, spoiler, doc,
                 (SELECT d.place FROM tg_doc d WHERE d.space = tg_outbox.space AND d.id = doc),
                 excerpt
             FROM tg_outbox
             WHERE space = ?1 AND chat = ?2 AND edit = 0{} {which} ORDER BY num {order}",
            room.only(3)
        ))?;
        let rows = s.query_map(params![self.space, room.chat, room.topic], |r| {
            let (reply, excerpt): (i32, String) = (r.get(3)?, r.get(23)?);
            let (content, detail): (u8, String) = (r.get(5)?, r.get(6)?);
            let forwarded = r.get::<_, i64>(17)? != 0;
            let load = Load {
                content,
                name: detail.clone(),
                media: r.get::<_, Option<i64>>(7)?.map(MediaId::from_raw),
                size: r.get::<_, i64>(8)?.try_into().unwrap_or(0),
                sides: (r.get(9)?, r.get(10)?),
                seconds: r.get(11)?,
                length: r.get(13)?,
                wave: r.get(14)?,
                cover: r.get(19)?,
                spoiler: r.get(20)?,
                doc: document(r.get(21)?, r.get(22)?),
            };
            Ok(Shown {
                id: r.get::<_, i64>(0)?.saturating_neg(),
                topic: r.get(15)?,
                date: r.get(1)?,
                sender: 0,
                author: String::new(),
                face: 0,
                out: true,
                content,
                text: r.get(2)?,
                marks: r.get(16)?,
                detail,
                origin: None,
                reply: (reply != 0).then(|| Quoted {
                    id: reply,
                    author: String::new(),
                    content: None,
                    chosen: !excerpt.is_empty(),
                    text: excerpt,
                    marks: Vec::new(),
                }),
                edited: false,
                flags: if forwarded && r.get::<_, u8>(18)? == 0 {
                    message_flags::FORWARDED
                } else {
                    0
                },
                failed: r.get(4)?,
                file: (content != 0 && !forwarded).then_some(Attached::Queued(load)),
                extra: Extra::default(),
                album: r.get(12)?,
                replacing: false,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Додає уривки повідомлень, на які відповідають, якщо вони тут є, реакції й опитування.
    fn complete(&self, chat: i64, messages: &mut [Shown]) -> Result<(), StoreError> {
        let replies: BTreeSet<i32> = messages
            .iter()
            .filter_map(|m| m.reply.as_ref())
            .map(|reply| reply.id)
            .filter(|id| *id != 0)
            .collect();
        if !replies.is_empty() {
            let origins = self.rows(chat, replies.into_iter().map(i64::from), EXCERPT)?;
            let origins: BTreeMap<i64, Shown> = origins.into_iter().map(|m| (m.id, m)).collect();
            for reply in messages.iter_mut().filter_map(|m| m.reply.as_mut()) {
                if let Some(origin) = origins.get(&reply.id.into()) {
                    quote(reply, origin);
                }
            }
        }
        if messages.iter().any(|m| m.id > 0) {
            let replacing = self.replacing(chat)?;
            for m in messages.iter_mut() {
                m.replacing = replacing.iter().any(|id| i64::from(*id) == m.id);
            }
        }
        self.dress(chat, messages)?;
        self.reach_out(chat, messages)
    }

    /// Кінець розмови на сервері; 0 — повідомлень немає чи про неї нічого не відомо.
    fn end(&self, room: Room) -> Result<i32, StoreError> {
        Ok(if room.topic == 0 {
            self.header(room.chat)?.map_or(0, |header| header.top)
        } else {
            self.topic(room)?.map_or(0, |topic| topic.top)
        })
    }

    /// Чи є в розмові щось, сервер іще не казав: чат щойно відкрили з пошуку, або теми ми не
    /// знаємо.
    fn is_unasked(&self, room: Room) -> Result<bool, StoreError> {
        if room.topic != 0 {
            return Ok(self.topic(room)?.is_none());
        }
        let sql = "SELECT guest = 1 AND blank = 0 FROM tg_dialog WHERE space = ?1 AND chat = ?2";
        let mut s = self.conn.prepare_cached(sql)?;
        let row = s.query_row([self.space, room.chat], |r| r.get(0));
        Ok(row.optional()?.unwrap_or(false))
    }

    /// Старіші за `from`; `None` — від останнього на сервері. `fetched` — щойно прийшла сторінка,
    /// що закінчується перед `from`: самого його вже може й не бути.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn older(
        &self,
        room: Room,
        from: Option<i32>,
        limit: u16,
        fetched: bool,
    ) -> Result<Stretch, StoreError> {
        let known = self.end(room)?;
        let empty = known == 0 && !self.is_unasked(room)?;
        let whole = match from {
            Some(from) => self.is_joined(room, from)?.unwrap_or(empty),
            None if known == 0 => empty,
            None => self.is_joined(room, known)?.is_some(),
        };
        if !whole && !fetched {
            return Ok(Stretch {
                hole: true,
                ..Stretch::default()
            });
        }
        let mut s = self.conn.prepare_cached(&format!(
            "{SHOWN} m.id < ?3{} ORDER BY m.id DESC LIMIT ?5",
            room.is("m.topic", 6)
        ))?;
        let from = from.unwrap_or(i32::MAX);
        let place = params![self.space, room.chat, from, WHOLE, limit, room.topic];
        let rows = s.query_map(place, shown)?;
        let mut stretch = Stretch::default();
        for row in rows {
            let row = row?;
            let joined = row.is_joined(room);
            stretch.messages.push(self.unseal(room.chat, row, WHOLE)?);
            if !joined {
                stretch.hole = true;
                break;
            }
        }
        self.complete(room.chat, &mut stretch.messages)?;
        stretch.done = !stretch.hole && stretch.messages.len() < usize::from(limit);
        stretch.messages.reverse();
        Ok(stretch)
    }

    /// Новіші за `from`. `fetched` — щойно прийшла сторінка, що починається з `from`.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn newer(
        &self,
        room: Room,
        from: i32,
        limit: u16,
        fetched: bool,
    ) -> Result<Stretch, StoreError> {
        let top = self.end(room)?;
        let mut s = self.conn.prepare_cached(&format!(
            "{SHOWN} m.id > ?3{} ORDER BY m.id LIMIT ?5",
            room.is("m.topic", 6)
        ))?;
        let place = params![self.space, room.chat, from, WHOLE, limit, room.topic];
        let rows = s.query_map(place, shown)?;
        let mut stretch = Stretch::default();
        for row in rows {
            let row = row?;
            if !row.is_joined(room) && !(fetched && stretch.messages.is_empty()) {
                stretch.hole = true;
                break;
            }
            stretch.messages.push(self.unseal(room.chat, row, WHOLE)?);
        }
        self.complete(room.chat, &mut stretch.messages)?;
        if stretch.hole {
            return Ok(stretch);
        }
        let last = stretch.messages.last().map_or(from.into(), |m| m.id);
        stretch.done = last >= i64::from(top);
        // Рядки скінчились, а останнього на сервері серед них немає.
        stretch.hole = !stretch.done && stretch.messages.len() < usize::from(limit);
        Ok(stretch)
    }

    /// Перше вхідне після `after`.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn first_unread(&self, room: Room, after: i32) -> Result<Unread, StoreError> {
        let mut s = self.conn.prepare_cached(&format!(
            "SELECT id, out, {} FROM tg_message
             WHERE space = ?1 AND chat = ?2 AND id > ?3{} ORDER BY id",
            room.joined(),
            room.only(4)
        ))?;
        let mut rows = s.query(params![self.space, room.chat, after, room.topic])?;
        while let Some(r) = rows.next()? {
            if !r.get::<_, bool>(2)? {
                return Ok(Unread::Hole);
            }
            if !r.get::<_, bool>(1)? {
                return Ok(Unread::At(r.get(0)?));
            }
        }
        Ok(Unread::Nothing)
    }

    /// Збережене повідомлення, найближче до `id`: воно саме, далі новіше, далі старіше.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn nearest(&self, room: Room, id: i32) -> Result<Option<i32>, StoreError> {
        let only = room.only(4);
        let mut s = self.conn.prepare_cached(&format!(
            "SELECT coalesce(
                 (SELECT min(id) FROM tg_message
                  WHERE space = ?1 AND chat = ?2 AND id >= ?3{only}),
                 (SELECT max(id) FROM tg_message
                  WHERE space = ?1 AND chat = ?2 AND id < ?3{only}))"
        ))?;
        let place = params![self.space, room.chat, id, room.topic];
        Ok(s.query_row(place, |r| r.get(0))?)
    }

    /// Чи немає пропуску просто під повідомленням; `None` — його самого в розмові немає.
    fn is_joined(&self, room: Room, id: i32) -> Result<Option<bool>, StoreError> {
        let mut s = self.conn.prepare_cached(&format!(
            "SELECT {} FROM tg_message WHERE space = ?1 AND chat = ?2 AND id = ?3{}",
            room.joined(),
            room.only(4)
        ))?;
        let place = params![self.space, room.chat, id, room.topic];
        let row = s.query_row(place, |r| r.get(0));
        Ok(row.optional()?)
    }
}

/// Уривок повідомлення, на яке відповідають. Цитату, яку вибрав автор, він не заступає.
fn quote(reply: &mut Quoted, origin: &Shown) {
    reply.content = Some(origin.content);
    reply.author.clone_from(&origin.author);
    if reply.text.is_empty() {
        if origin.text.is_empty() {
            reply.text.clone_from(&origin.detail);
        } else {
            reply.marks.clone_from(&origin.marks);
            reply.text.clone_from(&origin.text);
        }
    }
}
