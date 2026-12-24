//! Медіа в контейнері (ARCHITECTURE.md §5): рядок бази з екстентами й загорнутим ключем файла,
//! а блоки — формат медіа v1 `kg-crypto` під цим ключем.
//!
//! **Рядок іде попереду блоків.** Стан «пишеться» комітиться до першого блока, «видаляється» —
//! до стирання. Збій лишає рядок, за яким стирання доробить наступне відкриття, а не читабельні
//! блоки без власника (інваріант 1, `AUDIT.md` S33).
//!
//! **Видалення — це два кроки.** [`Database::delete_media`] одразу знищує ключ файла, і прочитати
//! його вже не можна; блоки стають шумом частинами, у [`Database::erase_step`]. Шум на місці двох
//! гігабайтів — це секунди, і блокування за ними не чекає (`AUDIT.md` S70).
//!
//! **Ключ файла (FK)** випадковий на кожен файл і лежить загорнутим під `K_media` з AAD — id
//! медіа: рядок не переставити на чужий ключ. Видалення `K_media` з keyring стирає всі медіа
//! криптографічно (інваріант 5), видалення рядка — одне.
//!
//! **Замок** ([`Lock`]) має лише файл секретного чату: справжній ключ — FK ⊕ замок, а замок лежить
//! тільки в запечатаному вмісті повідомлення, під коміркою кільця (інваріант 16). Стерто комірку —
//! файла не прочитати й тому, хто має старі сторінки флешу й ключі профілю.

use std::fmt;
use std::ops::Range;

use kg_crypto::{
    CryptoError, Entropy, Extent, KeyKind, KeyringBody, MEDIA_SALT_LEN, MediaLayout, MediaReader,
    MediaWriter, NS_NAME_TAG_LEN, Namespace, SEALED_CHUNK_LEN, first_sealed_len, ns_name_tag,
    ns_plain_len, ns_sealed_len, open_media, open_ns_value, seal_ns_value,
};
use kg_secmem::{Arena, SecretArray};
use rusqlite::{OptionalExtension, params};

use crate::container::to_usize;
use crate::db::Database;
use crate::{ContainerError, StoreError};

/// Міграція 2: медіа. id — випадковий, а не лічильник: він не видає ні кількості, ні порядку.
/// `state`: 0 — пишеться, 1 — готове, 2 — видаляється. `size` — довжина файла у форматі медіа,
/// уже після Padmé.
pub(crate) const MIGRATION_2: &str = "\
CREATE TABLE media (
    id INTEGER PRIMARY KEY CHECK (id > 0),
    state INTEGER NOT NULL CHECK (state IN (0, 1, 2)),
    format INTEGER NOT NULL CHECK (format = 1),
    size INTEGER NOT NULL CHECK (size > 0),
    key BLOB NOT NULL CHECK (length(key) = 105),
    extents BLOB NOT NULL CHECK (length(extents) BETWEEN 8 AND 8192 AND length(extents) % 8 = 0)
) STRICT;
CREATE INDEX media_unfinished ON media (state) WHERE state <> 1;";

/// Версія схеми, з якої є таблиця `media`.
pub(crate) const SINCE: usize = 2;

const WRITING: i64 = 0;
const READY: i64 = 1;
const DELETING: i64 = 2;

/// Екстентів на один файл; стільки ж пропускає `CHECK`.
const MAX_EXTENTS: usize = 1024;
const EXTENT_LEN: usize = 8;
const PAGE: usize = 4096;
/// Скільки сторінок стирає один [`Database::erase_step`]: 8 МіБ, частки секунди й на HDD.
const ERASE_STEP: u32 = 2048;
/// Відкритий текст загорнутого FK: 6 + 8 + 32 Б, доповнені Padmé до підлоги простору імен.
const KEY_PLAIN: usize = 64;
/// Загорнутий FK; стільки ж вимагає `CHECK`.
const SEALED_KEY: usize = 105;
/// Сторінок, яких торкається один запечатаний чанк.
const CHUNK_PAGES: usize = SEALED_CHUNK_LEN.div_ceil(PAGE) + 1;

/// Друга половина ключа файла: 32 випадкові байти. Сама нічого не відкриває.
pub type Lock = [u8; 32];

/// Накладає замок на ключ чи знімає: дія та сама.
fn turn_lock(fk: &mut [u8; 32], lock: Option<&Lock>) {
    for (key, lock) in fk.iter_mut().zip(lock.into_iter().flatten()) {
        *key ^= lock;
    }
}

/// Готове медіа в базі.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct MediaId(i64);

impl MediaId {
    /// Число для посилання з інших рядків бази.
    #[must_use]
    pub const fn get(self) -> i64 {
        self.0
    }

    /// Посилання, прочитане з бази. Чи є таке медіа, скаже [`Database::media`].
    #[must_use]
    pub const fn from_raw(id: i64) -> Self {
        Self(id)
    }
}

// Посилання на конкретне медіа в лозі — метадані (інваріант 8).
impl fmt::Debug for MediaId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("MediaId(..)")
    }
}

impl Database {
    /// Починає запис файла з `len` байтів. `keys` — відкритий keyring профілю, `lock` — замок, без
    /// якого файла вже не прочитати.
    ///
    /// # Errors
    /// [`StoreError::NoNamespaceKey`] — немає `K_media`; [`ContainerError::NoSpace`];
    /// [`StoreError::Crypto`] — файл завеликий чи немає ентропії; помилка SQLite.
    pub fn create_media(
        &self,
        len: u64,
        lock: Option<&Lock>,
        keys: &KeyringBody<'_>,
        rng: &mut dyn Entropy,
        arena: &Arena,
    ) -> Result<MediaUpload, StoreError> {
        let space = self.space()?;
        let k_media = media_key(keys)?;
        let writer = MediaWriter::new(len, rng)?;
        let size = writer.layout().file_len();
        let pages = u32::try_from(size.div_ceil(PAGE as u64))
            .map_err(|_| StoreError::Container(ContainerError::NoSpace))?;
        let mut fk = arena.array::<32>()?;
        rng.fill(fk.expose_mut())?;
        let mut id = [0u8; 8];
        rng.fill(&mut id)?;
        let id = (i64::from_le_bytes(id) & i64::MAX).max(1);
        let mut tag = [0u8; NS_NAME_TAG_LEN];
        // В арені: FK шифрується на місці, тож мить лежить тут відкрито (інваріант 3).
        let mut key = arena.array::<SEALED_KEY>()?;
        if ns_sealed_len(id.to_le_bytes().len(), 32)? != SEALED_KEY {
            return Err(StoreError::Unexpected);
        }
        seal_ns_value(
            k_media,
            Namespace::MEDIA_KEYS,
            &id.to_le_bytes(),
            fk.expose(),
            rng,
            &mut tag,
            key.expose_mut(),
        )?;
        turn_lock(fk.expose_mut(), lock);
        let extents = space.alloc(pages, MAX_EXTENTS)?;
        let row = self
            .conn
            .prepare(
                "INSERT INTO media (id, state, format, size, key, extents) \
                 VALUES (?1, ?2, 1, ?3, ?4, ?5)",
            )
            .and_then(|mut s| {
                let size = i64::try_from(size).unwrap_or(i64::MAX);
                s.execute(params![
                    id,
                    WRITING,
                    size,
                    key.expose().as_slice(),
                    encode(&extents)
                ])
            });
        // Не вийшло — блоки зайняті до наступного відкриття: кадр коміту міг лишитись у журналі
        // й після відкоту, і тоді відновлений рядок претендував би на них (`AUDIT.md` S33).
        row?;
        let mut upload = MediaUpload {
            id: MediaId(id),
            fk,
            writer,
            extents,
            next_page: 0,
            tail: Vec::with_capacity(PAGE),
            rest: Vec::new(),
            work: Box::new([0; SEALED_CHUNK_LEN]),
        };
        let salt = *upload.writer.salt();
        match upload.put(self, &salt) {
            Ok(()) => Ok(upload),
            Err(e) => {
                self.abandon_media(upload);
                Err(e)
            }
        }
    }

    /// Видаляє недописане. Не вийшло — рядок «пишеться» лишився, і видалить його наступне
    /// відкриття.
    pub fn abandon_media(&self, upload: MediaUpload) {
        // Позначка потрібна й тут: `finish` міг не дізнатись, що «готове» вже в журналі.
        let _ = self.delete_media(upload.id);
    }

    /// Байти готового медіа від `from`, не більше за `len`; за кінцем — порожньо.
    ///
    /// # Errors
    /// Як [`media`](Self::media).
    pub fn read_media(
        &self,
        id: MediaId,
        lock: Option<&Lock>,
        keys: &KeyringBody<'_>,
        arena: &Arena,
        from: u64,
        len: usize,
    ) -> Result<Vec<u8>, StoreError> {
        let mut file = self.media(id, lock, keys, arena)?;
        let (total, chunks) = (file.layout()?.len(), file.layout()?.chunk_count());
        let end = from.saturating_add(len as u64).min(total);
        let mut out = Vec::new();
        let Some((mut chunk, _)) = file.layout()?.locate(from).filter(|_| from < end) else {
            return Ok(out);
        };
        out.reserve_exact(usize::try_from(end.saturating_sub(from)).unwrap_or(0));
        let mut work = Box::new([0u8; SEALED_CHUNK_LEN]);
        while chunk < chunks {
            let place = file.layout()?.chunk_data_range(chunk);
            let place = place.ok_or(ContainerError::Damaged)?;
            if place.start >= end {
                break;
            }
            let read = file.read_chunk(chunk, &mut work);
            let data = read.map(|range| work.get(range).unwrap_or_default());
            let taken = data.map(|data| {
                let at = |n: u64| usize::try_from(n.saturating_sub(place.start)).unwrap_or(0);
                let range = at(from)..at(end).min(data.len());
                out.extend_from_slice(data.get(range).unwrap_or_default());
            });
            kg_secmem::wipe(work.as_mut_slice());
            taken?;
            chunk = chunk.saturating_add(1);
        }
        Ok(out)
    }

    /// Відкриває готове медіа.
    ///
    /// # Errors
    /// [`StoreError::NoMedia`]; [`StoreError::NoNamespaceKey`]; [`StoreError::Crypto`] — інший
    /// ключ чи замок або підмінений рядок; [`ContainerError::Damaged`].
    pub fn media(
        &self,
        id: MediaId,
        lock: Option<&Lock>,
        keys: &KeyringBody<'_>,
        arena: &Arena,
    ) -> Result<MediaFile<'_>, StoreError> {
        let k_media = media_key(keys)?;
        let row: Option<(i64, Vec<u8>, Vec<u8>)> = self
            .conn
            .prepare("SELECT size, key, extents FROM media WHERE id = ?1 AND state = ?2")?
            .query_row(params![id.0, READY], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .optional()?;
        let (size, key, extents) = row.ok_or(StoreError::NoMedia)?;
        let size = u64::try_from(size).map_err(|_| ContainerError::Damaged)?;
        let extents = decode(&extents)?;
        let name = id.0.to_le_bytes();
        let mut tag = [0u8; NS_NAME_TAG_LEN];
        ns_name_tag(k_media, Namespace::MEDIA_KEYS, &name, &mut tag)?;
        // Довжина блоба стала (`CHECK` 105): відкритий текст — рівно 64 Б, в арені.
        let mut plain = arena.array::<KEY_PLAIN>()?;
        if ns_plain_len(key.len())? != KEY_PLAIN {
            return Err(ContainerError::Damaged.into());
        }
        let entry = open_ns_value(
            k_media,
            Namespace::MEDIA_KEYS,
            &tag,
            &key,
            plain.expose_mut(),
        )?;
        let mut fk = arena.array::<32>()?;
        let value = plain.expose().get(entry.value.clone());
        fk.expose_mut().copy_from_slice(
            value
                .filter(|v| v.len() == 32)
                .ok_or(ContainerError::Damaged)?,
        );
        turn_lock(fk.expose_mut(), lock);
        let mut file = MediaFile {
            db: self,
            fk,
            reader: None,
            extents,
            pages: vec![[0; PAGE]; CHUNK_PAGES],
        };
        let first = first_sealed_len(size)?;
        let end = MEDIA_SALT_LEN
            .checked_add(first)
            .ok_or(ContainerError::Damaged)?;
        let range = 0..end as u64;
        file.load(&range)?;
        let (salt, sealed) = slice(&file.pages, &range)?
            .split_first_chunk::<MEDIA_SALT_LEN>()
            .ok_or(ContainerError::Damaged)?;
        let mut work = Box::new([0u8; SEALED_CHUNK_LEN]);
        let opened = open_media(file.fk.expose(), salt, size, sealed, &mut work);
        kg_secmem::wipe(work.as_mut_slice());
        file.reader = Some(opened?.0);
        Ok(file)
    }

    /// Видаляє медіа: ключа більше немає, а блоки зітре [`erase_step`](Self::erase_step).
    /// `false` — його не було.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn delete_media(&self, id: MediaId) -> Result<bool, StoreError> {
        let marked = self
            .conn
            .prepare(
                "UPDATE media SET state = 2, key = zeroblob(105) WHERE id = ?1 AND state <> 2",
            )?
            .execute(params![id.0])?;
        Ok(marked > 0)
    }

    /// Стирає частину одного видаленого файла, від кінця: сторінка, що стала шумом, рядкові вже
    /// не належить. Повертає, скільки сторінок стерто; 0 — видаленого немає.
    ///
    /// # Errors
    /// Помилка SQLite чи контейнера; тоді стирання доробить наступний крок чи відкриття.
    pub fn erase_step(&self) -> Result<u32, StoreError> {
        let row: Option<(i64, Vec<u8>)> = self
            .conn
            .prepare("SELECT id, extents FROM media WHERE state = ?1 AND state <> 1 LIMIT 1")?
            .query_row(params![DELETING], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        let Some((id, extents)) = row else {
            return Ok(0);
        };
        let mut kept = decode(&extents)?;
        let cut = cut_tail(&mut kept, ERASE_STEP);
        self.space()?.erase(&cut)?;
        if kept.is_empty() {
            self.conn
                .prepare("DELETE FROM media WHERE id = ?1")?
                .execute(params![id])?;
        } else {
            // Розмір іде слідом: за ним рахують, скільки місця ще звільниться.
            let size = i64::from(pages(&kept)).saturating_mul(4096);
            self.conn
                .prepare("UPDATE media SET extents = ?2, size = ?3 WHERE id = ?1")?
                .execute(params![id, encode(&kept), size])?;
        }
        // Коміт уже на диску (`synchronous = FULL`): рядок на ці блоки більше не претендує.
        self.space()?.release(&cut)?;
        Ok(pages(&cut))
    }

    /// Видаляє все, що не дописали. Кликати, коли відкритих [`MediaUpload`] немає: дописати їх
    /// уже не вийде.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn delete_unfinished(&self) -> Result<(), StoreError> {
        self.conn
            .prepare(
                "UPDATE media SET state = 2, key = zeroblob(105) WHERE state = 0 AND state <> 1",
            )?
            .execute([])?;
        Ok(())
    }

    /// Екстенти всіх медіа, у будь-якому стані.
    pub(crate) fn media_extents(&self) -> Result<Vec<Extent>, StoreError> {
        let mut s = self.conn.prepare("SELECT extents FROM media")?;
        let mut rows = s.query([])?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            out.extend(decode(
                row.get_ref(0)?.as_blob().map_err(|_| StoreError::Other)?,
            )?);
        }
        Ok(out)
    }
}

fn pages(extents: &[Extent]) -> u32 {
    extents.iter().fold(0, |sum, e| sum.saturating_add(e.len))
}

/// Відрізає з кінця не більше ніж `most` сторінок.
fn cut_tail(extents: &mut Vec<Extent>, most: u32) -> Vec<Extent> {
    let mut left = most;
    let mut cut = Vec::new();
    while left > 0
        && let Some(mut last) = extents.pop()
    {
        let len = last.len.min(left);
        let keep = last.len.saturating_sub(len);
        let start = last.start.saturating_add(keep);
        cut.push(Extent { start, len });
        if keep > 0 {
            last.len = keep;
            extents.push(last);
        }
        left = left.saturating_sub(len);
    }
    cut
}

/// Файл, що пишеться. База йому потрібна лише на час виклику: частини приходять із мережі, і між
/// ними вона робить інше. Кинутий без [`finish`](Self::finish) чи [`Database::abandon_media`]
/// займає місце до наступного відкриття, а тоді стирається.
#[must_use]
pub struct MediaUpload {
    id: MediaId,
    fk: SecretArray<32>,
    writer: MediaWriter,
    extents: Vec<Extent>,
    next_page: u32,
    /// Запечатане, що не склало сторінки.
    tail: Vec<u8>,
    /// Ще відкрите, що не склало чанка.
    rest: Vec<u8>,
    work: Box<[u8; SEALED_CHUNK_LEN]>,
}

impl fmt::Debug for MediaUpload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("MediaUpload(..)")
    }
}

impl Drop for MediaUpload {
    fn drop(&mut self) {
        kg_secmem::wipe(&mut self.rest);
    }
}

impl MediaUpload {
    /// Дописує наступні байти файла — скільки завгодно, аби не більше, ніж обіцяно.
    ///
    /// # Errors
    /// [`StoreError::Unexpected`] — байтів більше, ніж обіцяно; помилка контейнера.
    pub fn write(&mut self, db: &Database, mut data: &[u8]) -> Result<(), StoreError> {
        while let Some(want) = self.writer.next_data_len() {
            let more = want.saturating_sub(self.rest.len());
            let Some((head, tail)) = data.split_at_checked(more) else {
                self.rest.reserve_exact(more);
                self.rest.extend_from_slice(data);
                return Ok(());
            };
            data = tail;
            if self.rest.is_empty() {
                self.seal(db, head)?;
            } else {
                self.rest.extend_from_slice(head);
                let mut chunk = std::mem::take(&mut self.rest);
                let sealed = self.seal(db, &chunk);
                kg_secmem::wipe(&mut chunk);
                sealed?;
            }
        }
        if data.is_empty() {
            Ok(())
        } else {
            Err(StoreError::Unexpected)
        }
    }

    /// Запечатує й пише один чанк.
    fn seal(&mut self, db: &Database, data: &[u8]) -> Result<(), StoreError> {
        let n = self
            .writer
            .seal_next(self.fk.expose(), data, &mut self.work)?;
        let sealed = self
            .work
            .get(..n)
            .ok_or(ContainerError::OutOfRange)?
            .to_vec();
        self.put(db, &sealed)
    }

    fn put(&mut self, db: &Database, sealed: &[u8]) -> Result<(), StoreError> {
        self.tail.extend_from_slice(sealed);
        let (pages, rest) = self.tail.as_chunks::<PAGE>();
        if !pages.is_empty() {
            db.space()?.write(&self.extents, self.next_page, pages)?;
            let n = u32::try_from(pages.len()).map_err(|_| ContainerError::OutOfRange)?;
            self.next_page = self.next_page.saturating_add(n);
            self.tail = rest.to_vec();
        }
        Ok(())
    }

    /// Фіксує файл. Доки метод не повернувся, медіа для решти немає; не вдалось — стирає його.
    ///
    /// # Errors
    /// [`StoreError::Unexpected`] — записано не все; помилка контейнера чи SQLite.
    pub fn finish(mut self, db: &Database) -> Result<MediaId, StoreError> {
        let done = self.settle(db);
        if done.is_err() {
            db.abandon_media(self);
        }
        done
    }

    fn settle(&mut self, db: &Database) -> Result<MediaId, StoreError> {
        // Порожній файл — теж чанк, а дописувати в нього нічого.
        self.write(db, &[])?;
        if !self.writer.is_finished() {
            return Err(StoreError::Unexpected);
        }
        if !self.tail.is_empty() {
            let mut last = [0u8; PAGE];
            let tail = last
                .get_mut(..self.tail.len())
                .ok_or(ContainerError::OutOfRange)?;
            tail.copy_from_slice(&self.tail);
            db.space()?.write(&self.extents, self.next_page, &[last])?;
        }
        db.space()?.barrier()?;
        let ready = db
            .conn
            .prepare("UPDATE media SET state = ?2 WHERE id = ?1 AND state = ?3")?
            .execute(params![self.id.0, READY, WRITING])?;
        if ready != 1 {
            return Err(StoreError::Unexpected);
        }
        Ok(self.id)
    }
}

/// Відкрите медіа.
pub struct MediaFile<'a> {
    db: &'a Database,
    fk: SecretArray<32>,
    /// `None` — лише до звірки чанка 0.
    reader: Option<MediaReader>,
    extents: Vec<Extent>,
    pages: Vec<[u8; PAGE]>,
}

impl fmt::Debug for MediaFile<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("MediaFile(..)")
    }
}

impl MediaFile<'_> {
    /// Розкладка: довжина й чанки.
    ///
    /// # Errors
    /// Не буває для відкритого файла.
    pub fn layout(&self) -> Result<&MediaLayout, StoreError> {
        Ok(self
            .reader
            .as_ref()
            .ok_or(ContainerError::Damaged)?
            .layout())
    }

    /// Розшифровує чанк `i` у `work`; повертає діапазон даних у ньому. Стирає `work` викликач.
    ///
    /// # Errors
    /// [`StoreError::Crypto`] — чанка немає чи його змінено; [`ContainerError::Damaged`]. Після
    /// помилки `work` обнулено.
    pub fn read_chunk(
        &mut self,
        i: u32,
        work: &mut [u8; SEALED_CHUNK_LEN],
    ) -> Result<Range<usize>, StoreError> {
        let result = self.read_into(i, work);
        if result.is_err() {
            kg_secmem::wipe(work);
        }
        result
    }

    fn read_into(
        &mut self,
        i: u32,
        work: &mut [u8; SEALED_CHUNK_LEN],
    ) -> Result<Range<usize>, StoreError> {
        let range = self.layout()?.chunk_file_range(i);
        let range = range.ok_or(StoreError::Crypto(CryptoError::OutOfOrder))?;
        self.load(&range)?;
        let sealed = slice(&self.pages, &range)?;
        let reader = self.reader.as_ref().ok_or(ContainerError::Damaged)?;
        Ok(reader.open_chunk(self.fk.expose(), i, sealed, work)?)
    }

    /// Сторінки, що накривають байти `range` файла, — у `pages`.
    fn load(&mut self, range: &Range<u64>) -> Result<(), StoreError> {
        let page = PAGE as u64;
        let first = range.start.checked_div(page);
        let first = first
            .and_then(|p| u32::try_from(p).ok())
            .ok_or(ContainerError::Damaged)?;
        let last = u32::try_from(range.end.div_ceil(page)).map_err(|_| ContainerError::Damaged)?;
        let n = to_usize(last.saturating_sub(first));
        let pages = self.pages.get_mut(..n).ok_or(ContainerError::Damaged)?;
        self.db.space()?.read(&self.extents, first, pages)
    }
}

/// Байти файла `range` у сторінках, прочитаних від тієї, де він починається.
fn slice<'a>(pages: &'a [[u8; PAGE]], range: &Range<u64>) -> Result<&'a [u8], StoreError> {
    let damaged = StoreError::Container(ContainerError::Damaged);
    let from = range.start.checked_rem(PAGE as u64).ok_or(damaged)?;
    let len = range.end.checked_sub(range.start).ok_or(damaged)?;
    let from = usize::try_from(from).map_err(|_| damaged)?;
    let len = usize::try_from(len).map_err(|_| damaged)?;
    let to = from.checked_add(len).ok_or(damaged)?;
    pages.as_flattened().get(from..to).ok_or(damaged)
}

fn media_key<'a>(keys: &'a KeyringBody<'_>) -> Result<&'a [u8; 32], StoreError> {
    keys.get(KeyKind::MEDIA, 0)
        .ok_or(StoreError::NoNamespaceKey)
}

/// (початок u32 LE ‖ довжина u32 LE) на екстент.
pub(crate) fn encode(extents: &[Extent]) -> Vec<u8> {
    let pairs = extents.iter().flat_map(|e| [e.start, e.len]);
    pairs.flat_map(u32::to_le_bytes).collect()
}

pub(crate) fn decode(bytes: &[u8]) -> Result<Vec<Extent>, StoreError> {
    let (chunks, rest) = bytes.as_chunks::<EXTENT_LEN>();
    if chunks.is_empty() || chunks.len() > MAX_EXTENTS || !rest.is_empty() {
        return Err(ContainerError::Damaged.into());
    }
    let extents = chunks.iter().map(|[a, b, c, d, e, f, g, h]| Extent {
        start: u32::from_le_bytes([*a, *b, *c, *d]),
        len: u32::from_le_bytes([*e, *f, *g, *h]),
    });
    Ok(extents.collect())
}

#[cfg(test)]
#[cfg(unix)]
#[allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]
pub(crate) mod tests;
