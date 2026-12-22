//! Файли повідомлень: де лежить забране, скільки йому жити й що забути, коли бракує місця.
//!
//! Рядок `tg_file` і медіа — не одна транзакція: стирання блоків іде після неї. Тому правду каже
//! рядок, а медіа без рядка — сміття, яке називає [`Database::lost_files`]: після видалення
//! повідомлень і на початку роботи з акаунтом.

use kg_crypto::{Entropy, KeyringBody};
use kg_secmem::Arena;

use super::{MediaId, OptionalExtension, StoreError, params};
use crate::ContainerError;
use crate::db::Database;
use crate::media::MediaUpload;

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
        let mut s = self.conn.prepare(sql)?;
        let row = s.query_row(params![space, file, now], |r| {
            Ok(Stored {
                media: MediaId::from_raw(r.get(0)?),
                size: r.get::<_, i64>(1)?.try_into().unwrap_or(0),
            })
        });
        Ok(row.optional()?)
    }

    /// Файл `file` — це `media`. Попередній, якщо був, назве [`lost_files`](Self::lost_files).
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
            .prepare("INSERT OR REPLACE INTO tg_file VALUES (?1, ?2, ?3, ?4, ?5)")?
            .execute(params![space, file, stored.media.get(), size, now])?;
        Ok(())
    }

    /// Починає запис файла повідомлення. Бракує місця — спершу забуває забрані файли, від тих,
    /// яких давно не відкривали: сервер віддасть їх знову.
    ///
    /// # Errors
    /// Як [`create_media`](Self::create_media); [`ContainerError::NoSpace`] — не помогло й це.
    pub fn create_file(
        &self,
        len: u64,
        keys: &KeyringBody<'_>,
        rng: &mut dyn Entropy,
        arena: &Arena,
    ) -> Result<MediaUpload, StoreError> {
        // Не влізе й без решти файлів — забувати їх нема заради чого.
        let cached = "SELECT coalesce(sum(size), 0) FROM tg_file";
        let cached: i64 = self.conn.query_row(cached, [], |r| r.get(0))?;
        let room = u64::from(self.space()?.room()?).saturating_mul(4096);
        if len > room.saturating_add(cached.try_into().unwrap_or(0)) {
            return Err(ContainerError::NoSpace.into());
        }
        loop {
            match self.create_media(len, keys, rng, arena) {
                Err(StoreError::Container(
                    e @ (ContainerError::NoSpace | ContainerError::ExtentLimit),
                )) => {
                    if !self.forget_oldest()? {
                        return Err(e.into());
                    }
                }
                done => return done,
            }
        }
    }

    /// `false` — забувати нічого.
    fn forget_oldest(&self) -> Result<bool, StoreError> {
        let sql = "DELETE FROM tg_file WHERE (space, file) IN
                       (SELECT space, file FROM tg_file ORDER BY used LIMIT 1)
                   RETURNING media";
        let oldest = self.conn.prepare(sql)?.query_row([], |r| r.get(0));
        let Some(media) = oldest.optional()? else {
            return Ok(false);
        };
        self.delete_media(MediaId::from_raw(media))?;
        Ok(true)
    }

    /// Забуває файли, чиїх повідомлень уже немає, і називає медіа, на які не посилається ніхто:
    /// стерти кожне — [`delete_media`](Self::delete_media). Не самі, бо гігабайти шуму — це
    /// секунди, і вирішувати, що може зачекати, мусить викликач.
    ///
    /// Нова таблиця з посиланнями на медіа мусить бути й тут: інакше її файли зникнуть.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn lost_files(&self) -> Result<Vec<MediaId>, StoreError> {
        self.conn
            .prepare(
                "DELETE FROM tg_file WHERE NOT EXISTS (SELECT 1 FROM tg_message m
                 INDEXED BY tg_message_file WHERE m.file IS NOT NULL
                     AND m.space = tg_file.space AND m.file = tg_file.file)",
            )?
            .execute([])?;
        let lost: Vec<i64> = self
            .conn
            .prepare(
                "SELECT id FROM media WHERE state = 1
                 AND id NOT IN (SELECT media FROM tg_file)
                 AND id NOT IN (SELECT media FROM tg_outbox WHERE media IS NOT NULL)",
            )?
            .query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        Ok(lost.into_iter().map(MediaId::from_raw).collect())
    }
}
