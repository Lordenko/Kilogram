//! Файли повідомлень і аватари: де лежить забране, скільки йому жити й що забути, коли бракує місця.
//!
//! Рядок `tg_file` і медіа — не одна транзакція: стирання блоків іде після неї. Тому правду каже
//! рядок, а медіа без рядка — сміття, яке видаляє [`Database::delete_lost_files`]: після видалення
//! повідомлень і на початку роботи з акаунтом.
//!
//! `held` — на сервері цього файла ще немає (своє ненадіслане в секретному чаті): забути його, щоб
//! звільнити місце, не можна.
//!
//! **Дрібне лежить у самій базі** (`tg_small`), а не в контейнері: відкриття профілю читає місця
//! всіх його файлів, і тисячі стікерів сповільнили б вхід (`AUDIT.md` D262). `tg_file.media` у
//! такого — від'ємний номер рядка `tg_small`. Файлів секретних чатів тут не буває: їхній замок — лише
//! в контейнері (інваріант 16).
//!
//! **Аватар** — рядок `tg_face` на співрозмовника, у якого є фото, разом із самою картинкою, коли її
//! забрано. Номером файла він бути не може: фото профілю люди пересилають і повідомленням, а це вже
//! інший розмір того самого номера. Змінилось фото — старе зникає тим самим записом.
//!
//! **Перегляд на диск не пише.** Коли файл відкривали, пам'ятає [`Views`], а в базу це йде раз, перед
//! закриттям, і лише днем: за двома знімками диска не має бути видно, що людина щось гортала
//! (інваріант 18, `AUDIT.md` D260).

use std::collections::BTreeMap;

use kg_crypto::{Entropy, KeyringBody};
use kg_secmem::Arena;

use super::{MediaId, OptionalExtension, StoreError, params};
use crate::ContainerError;
use crate::db::Database;
use crate::media::{Lock, MediaUpload};

/// Міграція 12: дрібні файли — у самій базі, а час перегляду — з точністю до дня.
pub(crate) const MIGRATION: &str = "\
CREATE TABLE tg_small (
    id INTEGER PRIMARY KEY,
    space INTEGER NOT NULL,
    data BLOB NOT NULL
) STRICT;
UPDATE tg_file SET used = used - used % 86400;";

/// Міграція 14: аватари. `hash` — право звертатись, з яким фото можна забрати: його має й неповний
/// об'єкт, чиє право для решти запитів не годиться.
pub(crate) const MIGRATION_14: &str = "\
CREATE TABLE tg_face (
    space INTEGER NOT NULL,
    peer INTEGER NOT NULL,
    photo INTEGER NOT NULL,
    dc INTEGER NOT NULL,
    hash INTEGER NOT NULL,
    used INTEGER NOT NULL DEFAULT 0,
    size INTEGER NOT NULL DEFAULT 0,
    data BLOB,
    PRIMARY KEY (space, peer)
) STRICT;
CREATE INDEX tg_face_used ON tg_face (used, space, peer, size) WHERE size > 0;
CREATE INDEX tg_small_id ON tg_small (id);";

/// Забуває картинку, а не те, яке фото в людини.
pub(crate) const NO_FACE: &str = "UPDATE tg_face SET used = 0, size = 0, data = NULL";

/// Файл, не більший за стільки, лягає в базу, а не в контейнер.
pub const SMALL_MAX: usize = 64 * 1024;
/// Скільки такі важать разом: база росте з ними, а менша після них не стає.
const SMALL_ALL: u64 = 64 * 1024 * 1024;

/// Забраний файл.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Stored {
    /// Де він.
    pub media: MediaId,
    /// Довжина.
    pub size: u64,
}

/// Забраний файл: де він лежить.
#[derive(Clone, PartialEq, Eq)]
pub enum Kept {
    /// У контейнері.
    Media(Stored),
    /// У базі: ось він увесь.
    Small(Vec<u8>),
}

/// Фото співрозмовника.
#[derive(Clone, PartialEq, Eq)]
pub struct Face {
    /// Чиє: у секретного чату — людини, з якою він.
    pub peer: i64,
    /// Номер на сервері.
    pub photo: i64,
    /// Датацентр, де воно лежить.
    pub dc: i32,
    /// Право звертатись до його власника.
    pub hash: i64,
    /// Сама картинка; порожньо — ще не забрано.
    pub data: Vec<u8>,
}

/// Чий це час перегляду.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Seen {
    File(u32, i64),
    Face(u32, i64),
}

/// Що відкривали, відколи відкрито базу: котрим за ліком і якого дня.
#[derive(Default)]
pub(crate) struct Views {
    last: u64,
    seen: BTreeMap<Seen, (u64, i32)>,
}

impl Views {
    fn saw(&mut self, what: Seen, now: i32) {
        self.last = self.last.saturating_add(1);
        self.seen.insert(what, (self.last, day(now)));
    }
}

/// Котрі файли забувати.
#[derive(Clone, Copy)]
enum Which {
    All,
    /// Лише ті, що займають місце в контейнері.
    Media,
    /// Лише ті, що в базі.
    Small,
}

impl Which {
    /// Такі файли: простір, номер, медіа (0 — аватар), розмір, якого дня відкривали.
    const fn sql(self) -> &'static str {
        match self {
            Self::All => {
                "SELECT space, file, media, size, used FROM tg_file WHERE held = 0
                 UNION ALL SELECT space, peer, 0, size, used FROM tg_face WHERE size > 0"
            }
            Self::Media => {
                "SELECT space, file, media, size, used FROM tg_file WHERE held = 0 AND media > 0"
            }
            Self::Small => {
                "SELECT space, file, media, size, used FROM tg_file WHERE held = 0 AND media < 0
                 UNION ALL SELECT space, peer, 0, size, used FROM tg_face WHERE size > 0"
            }
        }
    }
}

/// Вміст повідомлення чи документа, чий це файл; 0 — секретного чату або нічий. Файл буває й під `~`: це менша
/// картинка того самого.
const CONTENT: &str = "coalesce((SELECT m.content FROM tg_message m INDEXED BY tg_message_file
    WHERE m.file IS NOT NULL AND m.space = tg_file.space
        AND m.file IN (tg_file.file, ~tg_file.file) LIMIT 1),
    (SELECT d.content FROM tg_doc d WHERE d.space = tg_file.space
        AND d.id IN (tg_file.file, ~tg_file.file) LIMIT 1), 0)";

/// Початок дня.
pub(super) const fn day(now: i32) -> i32 {
    now.saturating_sub(now.rem_euclid(24 * 60 * 60))
}

impl Database {
    /// Файл `file`, якщо його вже забрано. Що його відкривали, пам'ятає лише база в пам'яті.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn stored_file(&self, space: u32, file: i64, now: i32) -> Result<Option<Kept>, StoreError> {
        let sql = "SELECT media, size, (SELECT data FROM tg_small WHERE id = -media)
                   FROM tg_file WHERE space = ?1 AND file = ?2";
        let row = self
            .conn
            .prepare_cached(sql)?
            .query_row(params![space, file], |r| {
                let media: i64 = r.get(0)?;
                if media < 0 {
                    return Ok(r.get::<_, Option<Vec<u8>>>(2)?.map(Kept::Small));
                }
                Ok(Some(Kept::Media(Stored {
                    media: MediaId::from_raw(media),
                    size: r.get::<_, i64>(1)?.try_into().unwrap_or(0),
                })))
            });
        let kept = row.optional()?.flatten();
        if kept.is_some() {
            self.views.borrow_mut().saw(Seen::File(space, file), now);
        }
        Ok(kept)
    }

    /// Фото чату `chat`: `None` — немає. У секретного чату — людини, з якою він.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn face(&self, space: u32, chat: i64, now: i32) -> Result<Option<Face>, StoreError> {
        let sql = "SELECT peer, photo, dc, hash, data FROM tg_face WHERE space = ?1 AND peer =
                   coalesce((SELECT user FROM tg_secret WHERE space = ?1 AND chat = ?2), ?2)";
        let row = self
            .conn
            .prepare_cached(sql)?
            .query_row(params![space, chat], |r| {
                Ok(Face {
                    peer: r.get(0)?,
                    photo: r.get(1)?,
                    dc: r.get(2)?,
                    hash: r.get(3)?,
                    data: r.get::<_, Option<Vec<u8>>>(4)?.unwrap_or_default(),
                })
            });
        let face = row.optional()?;
        if let Some(face) = face.as_ref().filter(|face| !face.data.is_empty()) {
            self.views
                .borrow_mut()
                .saw(Seen::Face(space, face.peer), now);
        }
        Ok(face)
    }

    /// Фото `photo` співрозмовника `peer` — це `bytes`, до [`SMALL_MAX`]. `false` — у нього вже інше
    /// або жодного, і нічого не записано.
    ///
    /// # Errors
    /// [`StoreError::Unexpected`] — завелике чи порожнє; [`ContainerError::NoSpace`] — спершу
    /// [`free_step`](Self::free_step); помилка SQLite.
    pub fn keep_face(
        &self,
        space: u32,
        (peer, photo): (i64, i64),
        bytes: &[u8],
        now: i32,
    ) -> Result<bool, StoreError> {
        if !(1..=SMALL_MAX).contains(&bytes.len()) {
            return Err(StoreError::Unexpected);
        }
        if !self.has_room(bytes.len())? {
            return Err(ContainerError::NoSpace.into());
        }
        let sql = "UPDATE tg_face SET data = ?4, size = length(?4), used = ?5
                   WHERE space = ?1 AND peer = ?2 AND photo = ?3";
        let place = params![space, peer, photo, bytes, day(now)];
        let kept = self.conn.prepare_cached(sql)?.execute(place)? != 0;
        if kept {
            self.views.borrow_mut().saw(Seen::Face(space, peer), now);
        }
        Ok(kept)
    }

    /// Записує, якого дня що відкривали: раз, перед закриттям. Кому й коли це потрібно, вирішує ядро:
    /// при стиранні — нікому.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn save_views(&self) -> Result<(), StoreError> {
        let seen = std::mem::take(&mut self.views.borrow_mut().seen);
        let tx = self.conn.unchecked_transaction()?;
        {
            let sql = "UPDATE tg_file SET used = ?3 WHERE space = ?1 AND file = ?2 AND used < ?3";
            let mut files = tx.prepare_cached(sql)?;
            // Картинку тим часом забули — забуто й те, що її бачили.
            let sql = "UPDATE tg_face SET used = ?3
                       WHERE space = ?1 AND peer = ?2 AND used < ?3 AND size > 0";
            let mut faces = tx.prepare_cached(sql)?;
            for (what, (_, day)) in seen {
                match what {
                    Seen::File(space, file) => files.execute(params![space, file, day])?,
                    Seen::Face(space, peer) => faces.execute(params![space, peer, day])?,
                };
            }
        }
        Ok(tx.commit()?)
    }

    /// Забуває, коли що відкривали, нічого не пишучи.
    pub fn forget_views(&self) {
        self.views.borrow_mut().seen.clear();
    }

    /// Чи влізе в базу стільки байтів. Запасу, який лишає їй контейнер, кеш не чіпає: без нього не
    /// записати було б ні повідомлення, ні навіть видалення. Удвічі — бо шматок спершу лягає в журнал.
    fn has_room(&self, len: usize) -> Result<bool, StoreError> {
        let sql = "PRAGMA freelist_count";
        let free: u32 = self.conn.query_row(sql, [], |r| r.get(0))?;
        let room = u64::from(self.space()?.room()?).saturating_add(free.into());
        Ok(room.saturating_mul(4096) >= (len as u64).saturating_mul(2))
    }

    /// Крок до вільного місця: стирає видалене або забуває те, чого найдовше не відкривали. `false` —
    /// забувати вже нема чого.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn free_step(&self) -> Result<bool, StoreError> {
        Ok(self.erase_step()? > 0 || self.forget_oldest(u64::MAX, Which::All)?)
    }

    /// Чи є повідомлення або документ, якому файл `file` належить. Поки копія писалась, його могли видалити, і
    /// прибирання вже пройшло.
    fn is_wanted(&self, space: u32, file: i64) -> Result<bool, StoreError> {
        let sql = "SELECT EXISTS (SELECT 1 FROM tg_message INDEXED BY tg_message_file
                   WHERE file IS NOT NULL AND space = ?1 AND file IN (?2, ~?2))
               OR EXISTS (SELECT 1 FROM tg_doc WHERE space = ?1 AND id IN (?2, ~?2))";
        Ok(self
            .conn
            .query_row(sql, params![space, file], |r| r.get(0))?)
    }

    /// Файл `file` — це `bytes`, до [`SMALL_MAX`]. Попередній, якщо був, видалить
    /// [`delete_lost_files`](Self::delete_lost_files). `false` — повідомлення вже немає, і файл не
    /// записано.
    ///
    /// # Errors
    /// [`StoreError::Unexpected`] — завеликий чи порожній; [`ContainerError::NoSpace`] — спершу
    /// [`free_step`](Self::free_step); помилка SQLite.
    pub fn keep_small(
        &self,
        space: u32,
        file: i64,
        bytes: &[u8],
        now: i32,
    ) -> Result<bool, StoreError> {
        if !(1..=SMALL_MAX).contains(&bytes.len()) {
            return Err(StoreError::Unexpected);
        }
        if !self.is_wanted(space, file)? {
            return Ok(false);
        }
        if !self.has_room(bytes.len())? {
            return Err(ContainerError::NoSpace.into());
        }
        let size = i64::try_from(bytes.len()).unwrap_or(i64::MAX);
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM tg_small WHERE id =
                 (SELECT -media FROM tg_file WHERE space = ?1 AND file = ?2)",
            params![space, file],
        )?;
        tx.execute(
            "INSERT INTO tg_small (space, data) VALUES (?1, ?2)",
            params![space, bytes],
        )?;
        tx.execute(
            "INSERT OR REPLACE INTO tg_file (space, file, media, size, used)
             VALUES (?1, ?2, -last_insert_rowid(), ?3, ?4)",
            params![space, file, size, day(now)],
        )?;
        tx.commit()?;
        // Щойно показане — не те, чого найдовше не відкривали.
        self.views.borrow_mut().saw(Seen::File(space, file), now);
        Ok(true)
    }

    /// Файл `file` — це `media`. Попередній, якщо був, видалить
    /// [`delete_lost_files`](Self::delete_lost_files). `false` — повідомлення вже немає, і медіа
    /// видалено.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn keep_file(
        &self,
        space: u32,
        file: i64,
        stored: Stored,
        now: i32,
    ) -> Result<bool, StoreError> {
        if !self.is_wanted(space, file)? {
            self.delete_media(stored.media)?;
            return Ok(false);
        }
        let size = i64::try_from(stored.size).unwrap_or(i64::MAX);
        self.conn
            .prepare_cached(
                "INSERT OR REPLACE INTO tg_file (space, file, media, size, used)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )?
            .execute(params![space, file, stored.media.get(), size, day(now)])?;
        self.views.borrow_mut().saw(Seen::File(space, file), now);
        Ok(true)
    }

    /// Починає запис файла повідомлення. Бракує місця — стирає видалене, а тоді забуває забрані
    /// файли, від тих, яких давно не відкривали: сервер віддасть їх знову.
    ///
    /// `None` — місця ще немає, але частину звільнено: спитати знову. Не все одразу, бо перед
    /// двома гігабайтами забутого чекало б і блокування (`AUDIT.md` S70).
    ///
    /// # Errors
    /// Як [`create_media`](Self::create_media); [`ContainerError::NoSpace`] — не поможе й це.
    pub fn create_file(
        &self,
        len: u64,
        lock: Option<&Lock>,
        keys: &KeyringBody<'_>,
        rng: &mut dyn Entropy,
        arena: &Arena,
    ) -> Result<Option<MediaUpload>, StoreError> {
        // Не влізе й без решти файлів — забувати їх нема заради чого.
        let freed = "SELECT (SELECT coalesce(sum(size), 0) FROM tg_file WHERE held = 0 AND media > 0)
                         + (SELECT coalesce(sum(size), 0) FROM media WHERE state = 2 AND state <> 1)";
        let freed: i64 = self.conn.query_row(freed, [], |r| r.get(0))?;
        let room = u64::from(self.space()?.room()?).saturating_mul(4096);
        if len > room.saturating_add(freed.try_into().unwrap_or(0)) {
            return Err(ContainerError::NoSpace.into());
        }
        match self.create_media(len, lock, keys, rng, arena) {
            Err(StoreError::Container(
                e @ (ContainerError::NoSpace | ContainerError::ExtentLimit),
            )) => {
                if self.erase_step()? > 0 || self.forget_oldest(u64::MAX, Which::Media)? {
                    Ok(None)
                } else {
                    Err(e.into())
                }
            }
            done => done.map(Some),
        }
    }

    /// Скільки важать забрані файли й аватари всіх акаунтів профілю: те, що сервер віддасть знову.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn files_size(&self) -> Result<u64, StoreError> {
        self.size_of(Which::All)
    }

    fn size_of(&self, which: Which) -> Result<u64, StoreError> {
        let which = which.sql();
        let sql = format!("SELECT coalesce(sum(size), 0) FROM ({which})");
        let size: i64 = self.conn.query_row(&sql, [], |r| r.get(0))?;
        Ok(size.try_into().unwrap_or(0))
    }

    /// Скільки важать забрані файли за вмістом їхніх повідомлень; 0 — секретних чатів: що в них, у
    /// відкритих колонках не пишеться.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn files_by_content(&self) -> Result<Vec<(u8, u64)>, StoreError> {
        let sql = format!(
            "SELECT content, sum(size) FROM
                 (SELECT {CONTENT} AS content, size FROM tg_file WHERE held = 0) GROUP BY content"
        );
        let mut s = self.conn.prepare_cached(&sql)?;
        let rows = s.query_map([], |r| Ok((r.get(0)?, r.get::<_, i64>(1)?)))?;
        let rows = rows.map(|row| row.map(|(kind, size)| (kind, size.try_into().unwrap_or(0))));
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Скільки важать аватари.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn faces_size(&self) -> Result<u64, StoreError> {
        let sql = "SELECT coalesce(sum(size), 0) FROM tg_face WHERE size > 0";
        let size: i64 = self.conn.query_row(sql, [], |r| r.get(0))?;
        Ok(size.try_into().unwrap_or(0))
    }

    /// Один крок до межі: забрані файли разом важать більше за `limit` байтів — забути той, якого
    /// найдавніше відкривали. `false` — забувати вже нема чого. По одному, щоб між кроками потік
    /// узяв блокування (`AUDIT.md` S70). Файл, який і сам не вміщається, іде першим: інакше одне
    /// надіслане відео забрало б із собою всі картинки. У дрібних, що лежать у базі, є ще й своя межа.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn trim_files(&self, limit: u64) -> Result<bool, StoreError> {
        if self.files_size()? > limit {
            return self.forget_oldest(limit, Which::All);
        }
        Ok(
            self.size_of(Which::Small)? > SMALL_ALL
                && self.forget_oldest(u64::MAX, Which::Small)?,
        )
    }

    /// Забуває всі забрані файли: сервер віддасть їх знову. Те, що чекає на надсилання,
    /// лишається. Блоки стирає [`erase_step`](Self::erase_step).
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn forget_files(&self) -> Result<(), StoreError> {
        let sql = "DELETE FROM tg_file WHERE held = 0";
        self.conn.prepare_cached(sql)?.execute([])?;
        self.forget_faces()?;
        self.delete_lost_files()
    }

    /// Те саме, але лише файли повідомлень із таким вмістом, як у [`files_by_content`]
    /// (Self::files_by_content).
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn forget_files_of(&self, contents: &[u8]) -> Result<(), StoreError> {
        let sql = format!("DELETE FROM tg_file WHERE held = 0 AND {CONTENT} = ?1");
        let mut s = self.conn.prepare_cached(&sql)?;
        for content in contents {
            s.execute([content])?;
        }
        self.delete_lost_files()
    }

    /// Забуває картинки аватарів; у кого яка, лишається.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn forget_faces(&self) -> Result<(), StoreError> {
        let sql = format!("{NO_FACE} WHERE size > 0");
        self.conn.prepare_cached(&sql)?.execute([])?;
        let seen = &mut self.views.borrow_mut().seen;
        seen.retain(|what, _| matches!(what, Seen::File(..)));
        Ok(())
    }

    /// Файли, більші за `large`, — раніше за давні. `false` — забувати нічого.
    ///
    /// База знає лише день, тож відкрите, відколи вона відкрита, іде після решти і в тому порядку, в
    /// якому його відкривали: інакше гортання забувало б те, на що дивляться.
    fn forget_oldest(&self, large: u64, which: Which) -> Result<bool, StoreError> {
        let which = which.sql();
        let sql = format!(
            "SELECT space, file, media, size > ?1 FROM ({which})
             ORDER BY size > ?1 DESC, used, abs(media)"
        );
        let large = i64::try_from(large).unwrap_or(i64::MAX);
        let mut oldest: Option<(u64, Seen, i64, bool)> = None;
        {
            let views = self.views.borrow();
            let mut s = self.conn.prepare_cached(&sql)?;
            let mut rows = s.query([large])?;
            while let Some(r) = rows.next()? {
                let (space, number, media, large) = (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?);
                let place = match media {
                    0 => Seen::Face(space, number),
                    _ => Seen::File(space, number),
                };
                if oldest.is_some_and(|(.., was)| was != large) {
                    break;
                }
                let seen = views.seen.get(&place).map_or(0, |(turn, _)| *turn);
                if oldest.is_none_or(|(turn, ..)| seen < turn) {
                    oldest = Some((seen, place, media, large));
                }
                if seen == 0 {
                    break;
                }
            }
        }
        let Some((_, place, media, _)) = oldest else {
            return Ok(false);
        };
        self.views.borrow_mut().seen.remove(&place);
        let (space, file) = match place {
            Seen::File(space, file) => (space, file),
            Seen::Face(space, peer) => {
                let sql = format!("{NO_FACE} WHERE space = ?1 AND peer = ?2");
                self.conn
                    .prepare_cached(&sql)?
                    .execute(params![space, peer])?;
                return Ok(true);
            }
        };
        // Рядок — першим: обірветься тут — решту прибере `delete_lost_files`.
        self.conn
            .prepare_cached("DELETE FROM tg_file WHERE space = ?1 AND file = ?2")?
            .execute(params![space, file])?;
        if media < 0 {
            let sql = "DELETE FROM tg_small WHERE id = -?1";
            self.conn.prepare_cached(sql)?.execute([media])?;
        } else {
            self.delete_media(MediaId::from_raw(media))?;
        }
        Ok(true)
    }

    /// Видаляє файли, чиїх повідомлень уже немає, і медіа, на які не посилається ніхто. Блоки
    /// стирає [`erase_step`](Self::erase_step).
    ///
    /// Обкладинка відео лежить під `!file`: номери файлів у Telegram додатні. Живе вона стільки ж,
    /// скільки повідомлення з відео. Номер файла секретного чату — від'ємний і випадковий: серверний
    /// видав би, що це за файл, тому, хто має ключ бази.
    ///
    /// Дрібні з `tg_small` зникають так само.
    ///
    /// Нова таблиця з посиланнями на медіа мусить бути й тут: інакше її файли зникнуть.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn delete_lost_files(&self) -> Result<(), StoreError> {
        self.conn
            .prepare_cached(
                "DELETE FROM tg_file WHERE NOT EXISTS (SELECT 1 FROM tg_message m
                 INDEXED BY tg_message_file WHERE m.file IS NOT NULL
                     AND m.space = tg_file.space AND m.file IN (tg_file.file, ~tg_file.file))
                 AND NOT EXISTS (SELECT 1 FROM tg_doc d WHERE d.space = tg_file.space
                     AND d.id IN (tg_file.file, ~tg_file.file))",
            )?
            .execute([])?;
        self.conn
            .prepare_cached(
                "UPDATE media SET state = 2, key = zeroblob(105) WHERE state = 1
                 AND id NOT IN (SELECT media FROM tg_file)
                 AND id NOT IN (SELECT media FROM tg_outbox WHERE media IS NOT NULL)",
            )?
            .execute([])?;
        self.conn
            // Номери — з індексу: таблиця лежить упереміш із самими картинками, і прочитати її всю
            // одразу після пароля — це секунда.
            .prepare_cached(
                "DELETE FROM tg_small WHERE id IN (SELECT id FROM tg_small INDEXED BY tg_small_id
                 WHERE -id NOT IN (SELECT media FROM tg_file))",
            )?
            .execute([])?;
        Ok(())
    }
}
