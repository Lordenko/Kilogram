//! Файли повідомлень: де лежить забране, скільки йому жити й що забути, коли бракує місця.
//!
//! Рядок `tg_file` і медіа — не одна транзакція: стирання блоків іде після неї. Тому правду каже
//! рядок, а медіа без рядка — сміття, яке видаляє [`Database::delete_lost_files`]: після видалення
//! повідомлень і на початку роботи з акаунтом.
//!
//! `held` — на сервері цього файла ще немає (своє ненадіслане в секретному чаті): забути його, щоб
//! звільнити місце, не можна.

use kg_crypto::{Entropy, KeyringBody};
use kg_secmem::Arena;

use super::{MediaId, OptionalExtension, StoreError, params};
use crate::ContainerError;
use crate::db::Database;
use crate::media::{Lock, MediaUpload};

/// Забраний файл.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Stored {
    /// Де він.
    pub media: MediaId,
    /// Довжина.
    pub size: u64,
}

impl Database {
    /// Файл `file`, якщо його вже забрано, — і позначка, що його щойно відкривали.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn stored_file(
        &self,
        space: u32,
        file: i64,
        now: i32,
    ) -> Result<Option<Stored>, StoreError> {
        let sql = "UPDATE tg_file SET used = max(used, ?3) WHERE space = ?1 AND file = ?2
                   RETURNING media, size";
        let mut s = self.conn.prepare_cached(sql)?;
        let row = s.query_row(params![space, file, now], |r| {
            Ok(Stored {
                media: MediaId::from_raw(r.get(0)?),
                size: r.get::<_, i64>(1)?.try_into().unwrap_or(0),
            })
        });
        Ok(row.optional()?)
    }

    /// Файл `file` — це `media`. Попередній, якщо був, видалить
    /// [`delete_lost_files`](Self::delete_lost_files).
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn keep_file(
        &self,
        space: u32,
        file: i64,
        stored: Stored,
        now: i32,
    ) -> Result<(), StoreError> {
        let size = i64::try_from(stored.size).unwrap_or(i64::MAX);
        self.conn
            .prepare_cached(
                "INSERT OR REPLACE INTO tg_file (space, file, media, size, used)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )?
            .execute(params![space, file, stored.media.get(), size, now])?;
        Ok(())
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
        let freed = "SELECT (SELECT coalesce(sum(size), 0) FROM tg_file WHERE held = 0)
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
                if self.erase_step()? > 0 || self.forget_oldest(u64::MAX)? {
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
        let sql = "SELECT coalesce(sum(size), 0) FROM tg_file WHERE held = 0";
        let size: i64 = self.conn.query_row(sql, [], |r| r.get(0))?;
        Ok(size.try_into().unwrap_or(0))
    }

    /// Один крок до межі: забрані файли разом важать більше за `limit` байтів — забути той, якого
    /// найдавніше відкривали. `false` — забувати вже нема чого. По одному, щоб між кроками потік
    /// узяв блокування (`AUDIT.md` S70). Файл, який і сам не вміщається, іде першим: інакше одне
    /// надіслане відео забрало б із собою всі картинки.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn trim_files(&self, limit: u64) -> Result<bool, StoreError> {
        Ok(self.files_size()? > limit && self.forget_oldest(limit)?)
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
    fn forget_oldest(&self, large: u64) -> Result<bool, StoreError> {
        let sql = "DELETE FROM tg_file WHERE (space, file) IN
                       (SELECT space, file FROM tg_file WHERE held = 0 ORDER BY size > ?1 DESC, used LIMIT 1)
                   RETURNING media";
        let large = i64::try_from(large).unwrap_or(i64::MAX);
        let oldest = self
            .conn
            .prepare_cached(sql)?
            .query_row([large], |r| r.get(0));
        let Some(media) = oldest.optional()? else {
            return Ok(false);
        };
        self.delete_media(MediaId::from_raw(media))?;
        Ok(true)
    }

    /// Видаляє файли, чиїх повідомлень уже немає, і медіа, на які не посилається ніхто. Блоки
    /// стирає [`erase_step`](Self::erase_step).
    ///
    /// Обкладинка відео лежить під `!file`: номери файлів у Telegram додатні. Живе вона стільки ж,
    /// скільки повідомлення з відео. Номер файла секретного чату — від'ємний і випадковий: серверний
    /// видав би, що це за файл, тому, хто має ключ бази.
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
        Ok(())
    }
}
