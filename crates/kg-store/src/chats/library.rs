//! Стікери, збережені GIF і власні емодзі (`ARCHITECTURE.md` §1.19): документи, що не належать
//! жодному повідомленню, набори й самі переліки.
//!
//! Перелік сервер міняє лише цілим, тож і лежить він цілим рядком: номери підряд. Документ, якого
//! немає в жодному переліку (власне емодзі з чужого повідомлення, знайдене в пошуку), живе, доки не
//! витіснять новіші: інакше база росла б від самого читання чатів.

use std::collections::BTreeSet;

use super::write::Writer;
use super::{Chats, OptionalExtension, Params, SqlRow, StoreError, Transaction, params};

/// Скільки документів поза переліками пам'ятаємо.
const LOOSE_MAX: usize = 2000;
/// Скільки чужих наборів, які людина лише дивилась.
const GUESTS_MAX: usize = 50;
/// На стільки більше можна назбирати, перш ніж прибирати: інакше прибирання йшло б щоразу.
const SLACK: usize = 200;

/// Міграція 15. `seq` каже, що записано раніше: прибирають від найдавнішого. `place` — звідки файл
/// брати, як у `tg_message`; `content` — вид вмісту: за ним рахують, що скільки займає. `version` —
/// якої редакції набір і його перелік. `items` у `tg_shelf` — номери по вісім байтів, а останні
/// емодзі — як їх пише ядро.
///
/// У черзі надсилання: `quiet` — без звуку, `spoiler` — під спойлером, `doc` — документ, який на
/// сервері вже є.
pub(crate) const MIGRATION_15: &str = "\
ALTER TABLE tg_outbox ADD COLUMN quiet INTEGER NOT NULL DEFAULT 0 CHECK (quiet IN (0, 1));
ALTER TABLE tg_outbox ADD COLUMN spoiler INTEGER NOT NULL DEFAULT 0 CHECK (spoiler IN (0, 1));
ALTER TABLE tg_outbox ADD COLUMN doc INTEGER NOT NULL DEFAULT 0;
CREATE TABLE tg_doc (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    space INTEGER NOT NULL,
    id INTEGER NOT NULL,
    content INTEGER NOT NULL,
    place BLOB NOT NULL,
    emoji TEXT NOT NULL,
    flags INTEGER NOT NULL,
    UNIQUE (space, id)
) STRICT;
CREATE TABLE tg_set (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    space INTEGER NOT NULL,
    id INTEGER NOT NULL,
    hash INTEGER NOT NULL,
    version INTEGER NOT NULL,
    title TEXT NOT NULL,
    count INTEGER NOT NULL CHECK (count >= 0),
    flags INTEGER NOT NULL,
    cover INTEGER NOT NULL,
    UNIQUE (space, id)
) STRICT;
CREATE TABLE tg_shelf (
    space INTEGER NOT NULL,
    kind INTEGER NOT NULL,
    owner INTEGER NOT NULL,
    hash INTEGER NOT NULL,
    items BLOB NOT NULL,
    PRIMARY KEY (space, kind, owner)
) STRICT;";

/// Прапорці документа.
pub mod doc_flags {
    /// Одноколірний: фарбується в колір тексту.
    pub const TINT: u32 = 1;
    /// Надіслати може лише Premium.
    pub const PREMIUM: u32 = 1 << 1;
}

/// Прапорці набору.
pub mod set_flags {
    /// Власні емодзі.
    pub const EMOJI: u32 = 1;
}

/// Документ.
#[derive(Clone, PartialEq, Eq)]
pub struct Doc {
    /// Номер.
    pub id: i64,
    /// Вид вмісту: той самий код, що й у повідомлення з ним.
    pub content: u8,
    /// Де він на сервері: що це значить, знає ядро.
    pub place: Vec<u8>,
    /// Емодзі, якому відповідає.
    pub emoji: String,
    /// [`doc_flags`].
    pub flags: u32,
}

/// Набір.
#[derive(Clone, PartialEq, Eq)]
pub struct Pack {
    /// Номер.
    pub id: i64,
    /// Право звертатись.
    pub hash: i64,
    /// Якої редакції.
    pub version: i32,
    /// Назва.
    pub title: String,
    /// Скільки в ньому.
    pub count: u32,
    /// [`set_flags`].
    pub flags: u32,
    /// Документ, яким його позначити; 0 — невідомо.
    pub cover: i64,
}

/// Перелік.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum List {
    /// Нещодавні стікери.
    Recent,
    /// Улюблені.
    Faved,
    /// Збережені GIF.
    Gifs,
    /// Свої набори стікерів.
    Stickers,
    /// Свої набори емодзі.
    Emoji,
    /// Вміст набору.
    Set(i64),
}

impl List {
    const fn place(self) -> (i64, i64) {
        match self {
            Self::Recent => (0, 0),
            Self::Faved => (1, 0),
            Self::Gifs => (2, 0),
            Self::Stickers => (3, 0),
            Self::Emoji => (4, 0),
            Self::Set(id) => (5, id),
        }
    }
}

/// Останні емодзі: не перелік сервера, а своє.
const USED: i64 = 6;

/// Перелік цілком.
#[derive(Clone, PartialEq, Eq)]
pub struct Listed {
    /// Котрий.
    pub list: List,
    /// Чим сервер впізнає, що він не змінився.
    pub hash: i64,
    /// Номери, за порядком.
    pub ids: Vec<i64>,
}

/// Що сервер розповів про все це.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Stock {
    /// Документи.
    pub docs: Vec<Doc>,
    /// Набори.
    pub packs: Vec<Pack>,
    /// Переліки.
    pub lists: Vec<Listed>,
}

fn doc(r: &SqlRow<'_>) -> rusqlite::Result<Doc> {
    Ok(Doc {
        id: r.get(0)?,
        content: r.get(1)?,
        place: r.get(2)?,
        emoji: r.get(3)?,
        flags: r.get(4)?,
    })
}

fn pack(r: &SqlRow<'_>) -> rusqlite::Result<Pack> {
    Ok(Pack {
        id: r.get(0)?,
        hash: r.get(1)?,
        version: r.get(2)?,
        title: r.get(3)?,
        count: r.get(4)?,
        flags: r.get(5)?,
        cover: r.get(6)?,
    })
}

fn unpacked(items: &[u8]) -> Vec<i64> {
    let (ids, _) = items.as_chunks();
    ids.iter().map(|id| i64::from_le_bytes(*id)).collect()
}

/// Перелік номерів для `json_each`: текст запиту мусить лишатись сталим.
fn json(ids: &[i64]) -> String {
    let ids: Vec<String> = ids.iter().map(i64::to_string).collect();
    format!("[{}]", ids.join(","))
}

/// Ставить знайдене в тому порядку, у якому питали.
fn ordered<T>(ids: &[i64], mut found: Vec<T>, id: impl Fn(&T) -> i64) -> Vec<T> {
    let place = |one: &T| ids.iter().position(|wanted| *wanted == id(one));
    found.sort_by_cached_key(place);
    found
}

impl Chats<'_> {
    /// Перелік; `None` — сервер його ще не називав.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn listed(&self, list: List) -> Result<Option<Listed>, StoreError> {
        let (kind, owner) = list.place();
        let sql = "SELECT hash, items FROM tg_shelf WHERE space = ?1 AND kind = ?2 AND owner = ?3";
        let row = self
            .conn
            .prepare_cached(sql)?
            .query_row([self.space, kind, owner], |r| {
                Ok(Listed {
                    list,
                    hash: r.get(0)?,
                    ids: unpacked(&r.get::<_, Vec<u8>>(1)?),
                })
            });
        Ok(row.optional()?)
    }

    /// Документи з такими номерами, у тому самому порядку; невідомих немає.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn docs(&self, ids: &[i64]) -> Result<Vec<Doc>, StoreError> {
        let mut s = self.conn.prepare_cached(
            "SELECT id, content, place, emoji, flags FROM tg_doc
             WHERE space = ?1 AND id IN (SELECT value FROM json_each(?2))",
        )?;
        let found = s.query_map(params![self.space, json(ids)], doc)?;
        Ok(ordered(ids, found.collect::<Result<_, _>>()?, |doc| doc.id))
    }

    /// Те саме про набори.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn packs(&self, ids: &[i64]) -> Result<Vec<Pack>, StoreError> {
        let mut s = self.conn.prepare_cached(
            "SELECT id, hash, version, title, count, flags, cover FROM tg_set
             WHERE space = ?1 AND id IN (SELECT value FROM json_each(?2))",
        )?;
        let found = s.query_map(params![self.space, json(ids)], pack)?;
        Ok(ordered(ids, found.collect::<Result<_, _>>()?, |pack| {
            pack.id
        }))
    }

    /// Емодзі, якими людина користувалась: байти, які дали [`set_used`](Self::set_used).
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn used(&self) -> Result<Vec<u8>, StoreError> {
        let sql = "SELECT items FROM tg_shelf WHERE space = ?1 AND kind = ?2 AND owner = 0";
        let row = self
            .conn
            .prepare_cached(sql)?
            .query_row([self.space, USED], |r| r.get(0));
        Ok(row.optional()?.unwrap_or_default())
    }

    /// Замінює їх. Ті самі — на диск не пишеться нічого.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn set_used(&self, items: &[u8]) -> Result<(), StoreError> {
        self.conn
            .prepare_cached(
                "INSERT INTO tg_shelf VALUES (?1, ?2, 0, 0, ?3)
                 ON CONFLICT DO UPDATE SET items = excluded.items WHERE items <> excluded.items",
            )?
            .execute(params![self.space, USED, items])?;
        Ok(())
    }
}

impl Writer<'_> {
    pub(super) fn stock(&mut self, stock: &Stock) -> Result<(), StoreError> {
        for doc in &stock.docs {
            self.touched.docs.insert(doc.id);
            if self.has_doc(doc)? {
                continue;
            }
            // Новий рядок, а не правка старого: `seq` каже, що документ знову потрібен.
            self.tx
                .prepare_cached(
                    "INSERT OR REPLACE INTO tg_doc (space, id, content, place, emoji, flags)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                )?
                .execute(params![
                    self.space,
                    doc.id,
                    doc.content,
                    doc.place,
                    doc.emoji,
                    doc.flags
                ])?;
        }
        for pack in &stock.packs {
            self.touched.packs.insert(pack.id);
            if self.has_pack(pack)? {
                continue;
            }
            // Чим його позначити, кажуть не всі відповіді.
            self.tx
                .prepare_cached(
                    "INSERT INTO tg_set (space, id, hash, version, title, count, flags, cover)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                     ON CONFLICT (space, id) DO UPDATE SET hash = excluded.hash,
                         version = excluded.version, title = excluded.title,
                         count = excluded.count, flags = excluded.flags,
                         cover = iif(excluded.cover = 0, cover, excluded.cover)",
                )?
                .execute(params![
                    self.space,
                    pack.id,
                    pack.hash,
                    pack.version,
                    pack.title,
                    pack.count,
                    pack.flags,
                    pack.cover
                ])?;
        }
        for Listed { list, hash, ids } in &stock.lists {
            let (kind, owner) = list.place();
            let items: Vec<u8> = ids.iter().flat_map(|id| id.to_le_bytes()).collect();
            self.tx
                .prepare_cached(
                    "INSERT INTO tg_shelf VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT DO UPDATE SET hash = excluded.hash, items = excluded.items
                     WHERE hash <> excluded.hash OR items <> excluded.items",
                )?
                .execute(params![self.space, kind, owner, hash, items])?;
            self.touched.lists.insert(*list);
        }
        trim(self.tx, self.space)
    }

    /// Чи вже є саме такий: та сама відповідь сервера на диск не пишеться, інакше за двома знімками
    /// видно було б, що панель відкривали. Давній однаково переписується: прибирання починає з
    /// найдавніших, і потрібний зник би.
    fn has_doc(&self, doc: &Doc) -> Result<bool, StoreError> {
        let near = i64::try_from(LOOSE_MAX / 2).unwrap_or(0);
        self.is_there(
            "SELECT 1 FROM tg_doc WHERE space = ?1 AND id = ?2 AND content = ?3 AND place = ?4
             AND emoji = ?5 AND flags = ?6 AND seq > (SELECT max(seq) FROM tg_doc) - ?7",
            params![
                self.space,
                doc.id,
                doc.content,
                doc.place,
                doc.emoji,
                doc.flags,
                near
            ],
        )
    }

    fn has_pack(&self, pack: &Pack) -> Result<bool, StoreError> {
        self.is_there(
            "SELECT 1 FROM tg_set WHERE space = ?1 AND id = ?2 AND hash = ?3 AND version = ?4
             AND title = ?5 AND count = ?6 AND flags = ?7 AND ?8 IN (0, cover)",
            params![
                self.space,
                pack.id,
                pack.hash,
                pack.version,
                pack.title,
                pack.count,
                pack.flags,
                pack.cover
            ],
        )
    }

    fn is_there(&self, sql: &'static str, what: impl Params) -> Result<bool, StoreError> {
        Ok(self.tx.prepare_cached(sql)?.exists(what)?)
    }
}

/// Забуває найдавніше з того, чого немає в жодному переліку.
fn trim(tx: &Transaction<'_>, space: i64) -> Result<(), StoreError> {
    let count = |sql: &str| -> Result<usize, StoreError> {
        let count: i64 = tx.prepare_cached(sql)?.query_row([space], |r| r.get(0))?;
        Ok(usize::try_from(count).unwrap_or(0))
    };
    let sets = count("SELECT count(*) FROM tg_set WHERE space = ?1")?;
    let docs = count("SELECT count(*) FROM tg_doc WHERE space = ?1")?;
    if sets <= GUESTS_MAX.saturating_add(SLACK) && docs <= LOOSE_MAX.saturating_add(SLACK) {
        return Ok(());
    }
    let mut own = BTreeSet::new();
    for list in [List::Stickers, List::Emoji] {
        own.extend(ids_of(tx, space, list)?);
    }
    let seqs = "SELECT id FROM tg_set WHERE space = ?1 ORDER BY seq DESC";
    for id in loose(tx, space, seqs, &own, GUESTS_MAX)? {
        let (kind, owner) = List::Set(id).place();
        tx.prepare_cached("DELETE FROM tg_set WHERE space = ?1 AND id = ?2")?
            .execute([space, id])?;
        tx.prepare_cached("DELETE FROM tg_shelf WHERE space = ?1 AND kind = ?2 AND owner = ?3")?
            .execute([space, kind, owner])?;
    }
    let mut listed = BTreeSet::new();
    let sql = "SELECT items FROM tg_shelf WHERE space = ?1 AND kind IN (0, 1, 2, 5)";
    let mut s = tx.prepare_cached(sql)?;
    for items in s.query_map([space], |r| r.get::<_, Vec<u8>>(0))? {
        listed.extend(unpacked(&items?));
    }
    let seqs = "SELECT id FROM tg_doc WHERE space = ?1
                AND id NOT IN (SELECT doc FROM tg_outbox WHERE space = ?1) ORDER BY seq DESC";
    for id in loose(tx, space, seqs, &listed, LOOSE_MAX)? {
        tx.prepare_cached("DELETE FROM tg_doc WHERE space = ?1 AND id = ?2")?
            .execute([space, id])?;
    }
    Ok(())
}

fn ids_of(tx: &Transaction<'_>, space: i64, list: List) -> Result<Vec<i64>, StoreError> {
    let (kind, owner) = list.place();
    let sql = "SELECT items FROM tg_shelf WHERE space = ?1 AND kind = ?2 AND owner = ?3";
    let row = tx
        .prepare_cached(sql)?
        .query_row([space, kind, owner], |r| r.get::<_, Vec<u8>>(0));
    Ok(unpacked(&row.optional()?.unwrap_or_default()))
}

/// Котрі з названих від найновішого зайві: не свої й понад `most`.
fn loose(
    tx: &Transaction<'_>,
    space: i64,
    seqs: &'static str,
    own: &BTreeSet<i64>,
    most: usize,
) -> Result<Vec<i64>, StoreError> {
    let mut s = tx.prepare_cached(seqs)?;
    let ids = s.query_map([space], |r| r.get::<_, i64>(0))?;
    let ids: Vec<i64> = ids.collect::<Result<_, _>>()?;
    Ok(ids
        .into_iter()
        .filter(|id| !own.contains(id))
        .skip(most)
        .collect())
}
