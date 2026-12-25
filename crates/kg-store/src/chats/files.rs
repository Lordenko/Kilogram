//! Файли повідомлень: де лежить забране, скільки йому жити й що забути, коли бракує місця.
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

/// Що відкривали, відколи відкрито базу: котрим за ліком і якого дня.
#[derive(Default)]
pub(crate) struct Views {
    last: u64,
    seen: BTreeMap<(u32, i64), (u64, i32)>,
}

impl Views {
    fn saw(&mut self, space: u32, file: i64, now: i32) {
        self.last = self.last.saturating_add(1);
        self.seen.insert((space, file), (self.last, day(now)));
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
    const fn sql(self) -> &'static str {
        match self {
            Self::All => "held = 0",
            Self::Media => "held = 0 AND media > 0",
            Self::Small => "held = 0 AND media < 0",
        }
    }
}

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
            self.views.borrow_mut().saw(space, file, now);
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
            let mut s = tx.prepare(sql)?;
            for ((space, file), (_, day)) in seen {
                s.execute(params![space, file, day])?;
            }
        }
        Ok(tx.commit()?)
    }

    /// Забуває, коли що відкривали, нічого не пишучи.
    pub fn forget_views(&self) {
        self.views.borrow_mut().seen.clear();
    }

    /// Чи є повідомлення, якому файл `file` належить. Поки копія писалась, його могли видалити, і
    /// прибирання вже пройшло.
    fn is_wanted(&self, space: u32, file: i64) -> Result<bool, StoreError> {
        let sql = "SELECT EXISTS (SELECT 1 FROM tg_message INDEXED BY tg_message_file
                   WHERE file IS NOT NULL AND space = ?1 AND file IN (?2, ~?2))";
        Ok(self
            .conn
            .query_row(sql, params![space, file], |r| r.get(0))?)
    }

    /// Файл `file` — це `bytes`, до [`SMALL_MAX`]. Попередній, якщо був, видалить
    /// [`delete_lost_files`](Self::delete_lost_files). `false` — повідомлення вже немає, і файл не
    /// записано.
    ///
    /// # Errors
    /// [`StoreError::Unexpected`] — завеликий чи порожній; помилка SQLite.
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
        self.views.borrow_mut().saw(space, file, now);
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
        self.views.borrow_mut().saw(space, file, now);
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

    /// Скільки важать забрані файли всіх акаунтів профілю: ті, які сервер віддасть знову.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn files_size(&self) -> Result<u64, StoreError> {
        self.size_of(Which::All)
    }

    fn size_of(&self, which: Which) -> Result<u64, StoreError> {
        let which = which.sql();
        let sql = format!("SELECT coalesce(sum(size), 0) FROM tg_file WHERE {which}");
        let size: i64 = self.conn.query_row(&sql, [], |r| r.get(0))?;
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
        self.delete_lost_files()
    }

    /// Файли, більші за `large`, — раніше за давні. `false` — забувати нічого.
    ///
    /// База знає лише день, тож відкрите, відколи вона відкрита, іде після решти і в тому порядку, в
    /// якому його відкривали: інакше гортання забувало б те, на що дивляться.
    fn forget_oldest(&self, large: u64, which: Which) -> Result<bool, StoreError> {
        let which = which.sql();
        let sql = format!(
            "SELECT space, file, media, size > ?1 FROM tg_file WHERE {which}
             ORDER BY size > ?1 DESC, used, abs(media)"
        );
        let large = i64::try_from(large).unwrap_or(i64::MAX);
        let mut oldest: Option<(u64, (u32, i64), i64, bool)> = None;
        {
            let views = self.views.borrow();
            let mut s = self.conn.prepare_cached(&sql)?;
            let mut rows = s.query([large])?;
            while let Some(r) = rows.next()? {
                let (place, media, large) = ((r.get(0)?, r.get(1)?), r.get(2)?, r.get(3)?);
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
        let Some((_, (space, file), media, _)) = oldest else {
            return Ok(false);
        };
        self.views.borrow_mut().seen.remove(&(space, file));
        // Рядок — першим: обірветься тут — решту прибере `delete_lost_files`.
        self.conn
            .prepare("DELETE FROM tg_file WHERE space = ?1 AND file = ?2")?
            .execute(params![space, file])?;
        if media < 0 {
            let sql = "DELETE FROM tg_small WHERE id = -?1";
            self.conn.prepare(sql)?.execute([media])?;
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
                     AND m.space = tg_file.space AND m.file IN (tg_file.file, ~tg_file.file))",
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
            .prepare("DELETE FROM tg_small WHERE -id NOT IN (SELECT media FROM tg_file)")?
            .execute([])?;
        Ok(())
    }
}
