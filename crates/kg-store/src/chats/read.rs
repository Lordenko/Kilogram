//! Читання: рядки списку, шапка, суцільні шматки історії.

use super::secret::{Body, SealedBody, open_body};
use super::{
    Chats, File, Load, MediaId, OptionalExtension, SqlRow, StoreError, message_flags, params,
    peer_flags,
};

/// Рядок списку чатів.
#[derive(Clone, PartialEq, Eq)]
pub struct ChatRow {
    /// Шапка.
    pub header: Header,
    /// Останнє повідомлення, зокрема ще не надіслане. Текст — лише початок.
    pub last: Option<Shown>,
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
    /// Позначено непрочитаним руками.
    pub marked: bool,
    /// Закріплено.
    pub pinned: bool,
    /// В архіві.
    pub archived: bool,
}

/// Повідомлення, як його показують.
#[derive(Clone, PartialEq, Eq)]
pub struct Shown {
    /// Номер; від'ємний — ще в черзі.
    pub id: i64,
    /// Час, Unix.
    pub date: i32,
    /// Хто написав; 0 — невідомо чи сам чат.
    pub sender: i64,
    /// Його ім'я; порожнє — не знаємо.
    pub author: String,
    /// Чи своє.
    pub out: bool,
    /// Вид вмісту.
    pub content: u8,
    /// Текст чи підпис.
    pub text: String,
    /// Подробиця вмісту.
    pub detail: String,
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
    /// Альбом: повідомлення з тим самим номером показують разом.
    pub album: Option<i64>,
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
        m.place, f.media IS NOT NULL, m.cell, m.sealed, m.album
    FROM tg_message m LEFT JOIN tg_peer p ON p.space = m.space AND p.id = m.sender
        LEFT JOIN tg_file f ON f.space = m.space AND f.file = m.file
    WHERE m.space = ?1 AND m.chat = ?2 AND";

/// Скільки символів тексту брати: для показу — весь.
const WHOLE: u32 = u32::MAX;

/// Рядок історії, як він лежить у базі.
struct Row {
    message: Shown,
    joined: bool,
    /// Вміст секретного чату: у самому `message` його ще немає.
    sealed: Option<SealedBody>,
}

fn shown(r: &SqlRow<'_>) -> rusqlite::Result<Row> {
    let reply: Option<i32> = r.get(8)?;
    let quote: String = r.get(9)?;
    let message = Shown {
        id: r.get(0)?,
        date: r.get(1)?,
        sender: r.get(2)?,
        author: r.get(3)?,
        out: r.get(4)?,
        content: r.get(5)?,
        text: r.get(6)?,
        detail: r.get(7)?,
        reply: reply.map(|id| Quoted {
            id,
            author: String::new(),
            content: None,
            text: quote,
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
        album: r.get(18)?,
    };
    let cell: Option<u16> = r.get(16)?;
    Ok(Row {
        message,
        joined: r.get(12)?,
        sealed: match cell {
            Some(cell) => Some(SealedBody {
                cell,
                bytes: r.get(17)?,
            }),
            None => None,
        },
    })
}

const HEADER: &str = "SELECT d.chat, p.kind, p.title, p.flags, d.top, d.read_in, d.read_out,
        d.unread, d.marked, d.pinned > 0, d.archived
    FROM tg_dialog d JOIN tg_peer p ON p.space = d.space AND p.id = d.chat
    WHERE d.space = ?1 AND";

fn header(r: &SqlRow<'_>) -> rusqlite::Result<Header> {
    Ok(Header {
        chat: r.get(0)?,
        kind: r.get(1)?,
        title: r.get(2)?,
        flags: r.get(3)?,
        top: r.get(4)?,
        read_in: r.get(5)?,
        read_out: r.get(6)?,
        unread: r.get(7)?,
        marked: r.get(8)?,
        pinned: r.get(9)?,
        archived: r.get(10)?,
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

    /// Рядки списку від `first` і скільки їх усього.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn list(&self, first: u32, count: u16) -> Result<(u32, Vec<ChatRow>), StoreError> {
        let shown = format!("p.flags & {} = 0", peer_flags::HIDDEN);
        let sql = format!(
            "SELECT count(*) FROM tg_dialog d JOIN tg_peer p
                 ON p.space = d.space AND p.id = d.chat WHERE d.space = ?1 AND {shown}"
        );
        let total = self
            .conn
            .prepare(&sql)?
            .query_row([self.space], |r| r.get(0))?;
        let sql = format!(
            "{HEADER} {shown} ORDER BY d.archived, d.pinned DESC, d.date DESC, d.chat
             LIMIT ?3 OFFSET ?2"
        );
        let mut s = self.conn.prepare(&sql)?;
        let headers = s.query_map(params![self.space, first, count], header)?;
        let rows = headers.map(|header| {
            let header = header?;
            let last = self.last(&header)?;
            Ok(ChatRow { header, last })
        });
        Ok((total, rows.collect::<Result<_, StoreError>>()?))
    }

    fn last(&self, header: &Header) -> Result<Option<Shown>, StoreError> {
        if let Some(queued) = self.outbox(header.chat)?.pop() {
            return Ok(Some(queued));
        }
        self.row(header.chat, header.top, EXCERPT)
    }

    fn row(&self, chat: i64, id: i32, length: u32) -> Result<Option<Shown>, StoreError> {
        let mut s = self.conn.prepare(&format!("{SHOWN} m.id = ?3"))?;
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
            let Body {
                content,
                mut text,
                detail,
                reply,
                file,
            } = body;
            if let Some((end, _)) = usize::try_from(length)
                .ok()
                .and_then(|length| text.char_indices().nth(length))
            {
                text.truncate(end);
            }
            message.content = content;
            message.text = text;
            message.detail = detail;
            message.reply = reply.map(|id| Quoted {
                id,
                author: String::new(),
                content: None,
                text: String::new(),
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
             WHERE d.space = ?1 AND d.archived = 0 AND p.flags & {} = 0
                 AND (d.unread > 0 OR d.marked)",
            peer_flags::HIDDEN
        );
        let count: i64 = self.conn.query_row(&sql, [self.space], |r| r.get(0))?;
        Ok(u32::try_from(count).unwrap_or(u32::MAX))
    }

    /// Шапка чату; `None` — такого чату в списку немає.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn header(&self, chat: i64) -> Result<Option<Header>, StoreError> {
        let mut s = self.conn.prepare(&format!("{HEADER} d.chat = ?2"))?;
        Ok(s.query_row([self.space, chat], header).optional()?)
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
            let queued = self.outbox(chat)?;
            return Ok(queued.into_iter().find(|m| m.id == id));
        }
        let found = self.row(chat, place, WHOLE)?;
        found.map(|m| self.quoted(chat, m)).transpose()
    }

    /// Ненадіслані повідомлення чату, від найстарішого.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn outbox(&self, chat: i64) -> Result<Vec<Shown>, StoreError> {
        let mut s = self.conn.prepare(
            "SELECT num, date, text, reply, failed, content, detail, media, size, width, height,
                 seconds, album, length, wave, cover
             FROM tg_outbox WHERE space = ?1 AND chat = ?2 ORDER BY num",
        )?;
        let rows = s.query_map([self.space, chat], |r| {
            let reply: i32 = r.get(3)?;
            let (content, detail): (u8, String) = (r.get(5)?, r.get(6)?);
            let load = Load {
                content,
                name: detail.clone(),
                media: r.get::<_, Option<i64>>(7)?.map(MediaId::from_raw),
                size: r.get::<_, i64>(8)?.try_into().unwrap_or(0),
                sides: (r.get(9)?, r.get(10)?),
                seconds: r.get(11)?,
                length: r.get(13)?,
                wave: r.get(14)?,
                cover: r.get(15)?,
            };
            Ok(Shown {
                id: r.get::<_, i64>(0)?.saturating_neg(),
                date: r.get(1)?,
                sender: 0,
                author: String::new(),
                out: true,
                content,
                text: r.get(2)?,
                detail,
                reply: (reply != 0).then(|| Quoted {
                    id: reply,
                    author: String::new(),
                    content: None,
                    text: String::new(),
                }),
                edited: false,
                flags: 0,
                failed: r.get(4)?,
                file: (content != 0).then_some(Attached::Queued(load)),
                album: r.get(12)?,
            })
        })?;
        rows.map(|m| self.quoted(chat, m?)).collect()
    }

    /// Додає уривок повідомлення, на яке відповідають, якщо воно тут є.
    fn quoted(&self, chat: i64, mut message: Shown) -> Result<Shown, StoreError> {
        if let Some(reply) = &mut message.reply
            && reply.id != 0
            && let Some(origin) = self.row(chat, reply.id, EXCERPT)?
        {
            reply.content = Some(origin.content);
            reply.author = origin.author;
            if reply.text.is_empty() {
                reply.text = if origin.text.is_empty() {
                    origin.detail
                } else {
                    origin.text
                };
            }
        }
        Ok(message)
    }

    /// Старіші за `from`; `None` — від останнього на сервері. `fetched` — щойно прийшла сторінка,
    /// що закінчується перед `from`: самого його вже може й не бути.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn older(
        &self,
        chat: i64,
        from: Option<i32>,
        limit: u16,
        fetched: bool,
    ) -> Result<Stretch, StoreError> {
        let known = self.header(chat)?.map_or(0, |header| header.top);
        let whole = match from {
            Some(from) => self.is_joined(chat, from)?.unwrap_or(known == 0),
            None => known == 0 || self.is_joined(chat, known)?.is_some(),
        };
        if !whole && !fetched {
            return Ok(Stretch {
                hole: true,
                ..Stretch::default()
            });
        }
        let mut s = self
            .conn
            .prepare(&format!("{SHOWN} m.id < ?3 ORDER BY m.id DESC LIMIT ?5"))?;
        let from = from.unwrap_or(i32::MAX);
        let rows = s.query_map(params![self.space, chat, from, WHOLE, limit], shown)?;
        let mut stretch = Stretch::default();
        for row in rows {
            let row = row?;
            let joined = row.joined;
            let message = self.unseal(chat, row, WHOLE)?;
            stretch.messages.push(self.quoted(chat, message)?);
            if !joined {
                stretch.hole = true;
                break;
            }
        }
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
        chat: i64,
        from: i32,
        limit: u16,
        fetched: bool,
    ) -> Result<Stretch, StoreError> {
        let top = self.header(chat)?.map_or(0, |header| header.top);
        let mut s = self
            .conn
            .prepare(&format!("{SHOWN} m.id > ?3 ORDER BY m.id LIMIT ?5"))?;
        let rows = s.query_map(params![self.space, chat, from, WHOLE, limit], shown)?;
        let mut stretch = Stretch::default();
        for row in rows {
            let row = row?;
            if !row.joined && !(fetched && stretch.messages.is_empty()) {
                stretch.hole = true;
                return Ok(stretch);
            }
            let message = self.unseal(chat, row, WHOLE)?;
            stretch.messages.push(self.quoted(chat, message)?);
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
    pub fn first_unread(&self, chat: i64, after: i32) -> Result<Unread, StoreError> {
        let mut s = self.conn.prepare(
            "SELECT id, out, joined FROM tg_message WHERE space = ?1 AND chat = ?2 AND id > ?3
             ORDER BY id",
        )?;
        let mut rows = s.query(params![self.space, chat, after])?;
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
    pub fn nearest(&self, chat: i64, id: i32) -> Result<Option<i32>, StoreError> {
        let mut s = self.conn.prepare(
            "SELECT coalesce(
                 (SELECT min(id) FROM tg_message WHERE space = ?1 AND chat = ?2 AND id >= ?3),
                 (SELECT max(id) FROM tg_message WHERE space = ?1 AND chat = ?2 AND id < ?3))",
        )?;
        Ok(s.query_row(params![self.space, chat, id], |r| r.get(0))?)
    }

    /// Чи немає пропуску просто під повідомленням; `None` — його самого немає.
    fn is_joined(&self, chat: i64, id: i32) -> Result<Option<bool>, StoreError> {
        let mut s = self
            .conn
            .prepare("SELECT joined FROM tg_message WHERE space = ?1 AND chat = ?2 AND id = ?3")?;
        let row = s.query_row(params![self.space, chat, id], |r| r.get(0));
        Ok(row.optional()?)
    }
}
