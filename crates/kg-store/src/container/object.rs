//! База й журнал тома: байтовий доступ, черга, подвійний запис і його відновлення.
//!
//! **База** переписується на місці, тож кожна закомічена сторінка спершу лягає копією в ділянку
//! подвійного запису. Без цього обірваний запис сторінки 1 губив би всю базу: у її перших 16
//! байтах сіль, з якої SQLCipher виводить ключ HMAC, і цілий журнал тоді не рятує
//! (`AUDIT.md` S32).
//!
//! **Журнал** копій не має: обірваний кадр SQLite відкидає сам, а блок, що не відкрився, тут —
//! нулі, і для відновлення це кінець журналу. Ціна: дописати в уже синхронізовану сторінку
//! означає ризикнути нею всією. Тому VFS каже SQLite `xSectorSize` = 4096 без
//! `SQLITE_IOCAP_POWERSAFE_OVERWRITE`, а база — `synchronous = FULL`: тоді SQLite доповнює
//! транзакцію до межі сторінки, і наступна починається з нової.

use std::collections::{BTreeMap, BTreeSet};

use kg_crypto::{
    BlockClass, DW_MAX_ENTRIES, DwEntry, DwManifest, Extent, SB_MAX_EXTENTS, object_kind,
};

use super::io::{capacity, pages};
use super::{
    Container, DATABASE_BASE, Device, GROW_EXTENTS, Object, PAGE, Page, VolumeId, bytes, crypto,
    find_mut, to_usize, wal_base, whole_pages,
};
use crate::{ContainerError, StoreError};

/// Формат журналу SQLite (sqlite.org/fileformat2.html#walformat): заголовок файла, далі кадри —
/// заголовок кадру, що починається номером сторінки бази (u32 BE), і сама сторінка. SQLCipher
/// заголовків не змінює (`AUDIT.md` S27).
const WAL_HEADER: u64 = 32;
const FRAME_HEADER: usize = 24;
const FRAME: u64 = (FRAME_HEADER + PAGE) as u64;

/// Скільки незаписаних сторінок журналу тримати.
const WAL_QUEUE: usize = 32;

impl<D: Device> Container<D> {
    /// Довжина об'єкта в байтах разом із незакоміченим.
    ///
    /// # Errors
    /// [`ContainerError::OutOfRange`] — чужий том; [`ContainerError::Poisoned`].
    pub fn object_len(&self, id: VolumeId, object: Object) -> Result<u64, StoreError> {
        self.check()?;
        let volume = self.volume(id)?;
        Ok(match object {
            Object::Database => bytes(volume.database_pages),
            Object::Wal => volume.wal_len,
        })
    }

    /// Читає від `offset`; повертає, скільки байтів є (менше — об'єкт скінчився). Решту `out`
    /// не змінено.
    ///
    /// # Errors
    /// [`ContainerError::Damaged`] — сторінка бази не відкрилась; [`StoreError::Device`].
    pub fn read_at(
        &mut self,
        id: VolumeId,
        object: Object,
        offset: u64,
        out: &mut [u8],
    ) -> Result<usize, StoreError> {
        let len = self.object_len(id, object)?;
        let left = usize::try_from(len.saturating_sub(offset)).unwrap_or(usize::MAX);
        let n = out.len().min(left);
        let mut rest = out.get_mut(..n).ok_or(ContainerError::OutOfRange)?;
        let mut at = offset;
        while !rest.is_empty() {
            let (page, skip) = split(at)?;
            let take = PAGE.saturating_sub(skip).min(rest.len());
            let content = self.load(id, object, page)?;
            let (head, tail) = rest
                .split_at_mut_checked(take)
                .ok_or(ContainerError::OutOfRange)?;
            let part = content.iter().skip(skip);
            head.iter_mut().zip(part).for_each(|(to, from)| *to = *from);
            rest = tail;
            at = at.saturating_add(take as u64);
        }
        Ok(n)
    }

    /// Сторінка об'єкта: з черги чи з диска.
    fn load(&mut self, id: VolumeId, object: Object, page: u32) -> Result<Box<Page>, StoreError> {
        let (io, volume) = self.parts(id)?;
        let (queue, kind) = match object {
            Object::Database => (&volume.database, object_kind::DATABASE),
            Object::Wal => (&volume.wal, object_kind::WAL),
        };
        if let Some(content) = queue.get(&page) {
            return Ok(content.clone());
        }
        if object == Object::Wal && page >= volume.wal_used {
            return Ok(zero_page());
        }
        let index = nth(&volume.object(kind)?.extents, page)?;
        let content = io.read_one(volume.mk.expose(), BlockClass::Data, index)?;
        match (content, object) {
            (Some(content), _) => Ok(content),
            (None, Object::Wal) => Ok(zero_page()),
            (None, Object::Database) => Err(ContainerError::Damaged.into()),
        }
    }

    /// Пише від `offset`. База — лише цілі вирівняні сторінки. До [`sync`](Self::sync) дані
    /// можуть лишатись у пам'яті.
    ///
    /// # Errors
    /// [`ContainerError::NoSpace`], [`ContainerError::ExtentLimit`] — об'єкт не виріс, записане
    /// раніше ціле; [`ContainerError::OutOfRange`]; [`StoreError::Device`].
    pub fn write_at(
        &mut self,
        id: VolumeId,
        object: Object,
        offset: u64,
        data: &[u8],
    ) -> Result<(), StoreError> {
        self.guarded(|c| match object {
            Object::Database => {
                let (chunks, tail) = data.as_chunks::<PAGE>();
                let first = whole_pages(offset).filter(|_| tail.is_empty());
                let mut page = first.ok_or(ContainerError::OutOfRange)?;
                for chunk in chunks {
                    c.write_page(id, page, Box::new(*chunk))?;
                    page = page.checked_add(1).ok_or(ContainerError::OutOfRange)?;
                }
                Ok(())
            }
            Object::Wal => c.write_wal(id, offset, data),
        })
    }

    fn write_page(&mut self, id: VolumeId, page: u32, data: Box<Page>) -> Result<(), StoreError> {
        let need = page.checked_add(1).ok_or(ContainerError::OutOfRange)?;
        let extents = &self.volume(id)?.object(object_kind::DATABASE)?.extents;
        if need > capacity(extents) {
            self.extend_object(id, object_kind::DATABASE, need)?;
        }
        // SQLite пропускає звільнені сторінки, коли база росте: у файлі на їх місці були б
        // нулі, тож і тут нулі, а не блок, що не відкриється.
        while self.volume(id)?.database_pages < page {
            let gap = self.volume(id)?.database_pages;
            self.queue_page(id, gap, zero_page())?;
        }
        self.queue_page(id, page, data)
    }

    fn queue_page(&mut self, id: VolumeId, page: u32, data: Box<Page>) -> Result<(), StoreError> {
        let (_, volume) = self.parts(id)?;
        volume.database.insert(page, data);
        volume.database_pages = volume.database_pages.max(page.saturating_add(1));
        let full = batch_len(&volume.object(object_kind::DOUBLEWRITE)?.extents);
        if volume.database.len() >= full {
            self.flush(id)?;
        }
        Ok(())
    }

    /// Пише чергу бази. Сторінки закоміченої частини — через подвійний запис; нові — одразу:
    /// поки суперблок не називає їх частиною бази, їх втрата нешкідлива.
    fn flush(&mut self, id: VolumeId) -> Result<(), StoreError> {
        let (io, volume) = self.parts(id)?;
        if volume.database.is_empty() {
            return Ok(());
        }
        let database = volume.object(object_kind::DATABASE)?;
        let doublewrite = &volume.object(object_kind::DOUBLEWRITE)?.extents;
        let committed = whole_pages(database.size).ok_or(ContainerError::Damaged)?;
        let mk = volume.mk.expose();
        let mut in_place = Vec::new();
        let mut fresh = Vec::new();
        for (page, data) in &volume.database {
            let entry = (nth(&database.extents, *page)?, &**data);
            if *page < committed {
                in_place.push(entry);
            } else {
                fresh.push(entry);
            }
        }
        // Маніфест — за зростанням місця, а екстенти йдуть у довільному порядку.
        in_place.sort_unstable_by_key(|(home, _)| *home);
        let slots: Vec<u32> = pages(doublewrite, 0, u32::MAX).collect();
        let (manifest_at, copies_at) = slots.split_first().ok_or(ContainerError::Damaged)?;
        let mut used = 0usize;
        for batch in in_place.chunks(batch_len(doublewrite)) {
            let copies: Vec<(u32, &Page)> = copies_at
                .iter()
                .zip(batch)
                .map(|(at, (_, data))| (*at, *data))
                .collect();
            let mut entries = Vec::with_capacity(batch.len());
            let mut homes = batch.iter().map(|(home, _)| *home);
            io.write(mk, BlockClass::Data, &copies, |nonce| {
                entries.extend(homes.next().map(|home| DwEntry { home, nonce }));
            })?;
            let manifest = DwManifest {
                seq: volume.sb.seq,
                entries,
            };
            let mut payload = [0u8; PAGE];
            manifest.encode(&mut payload).map_err(crypto)?;
            io.write(mk, BlockClass::Data, &[(*manifest_at, &payload)], |_| {})?;
            // Копії мусять бути стійкі до першого запису на місце, а записи на місце — до
            // того, як наступний пакет затре копії.
            io.sync()?;
            io.write(mk, BlockClass::Data, batch, |_| {})?;
            io.sync()?;
            used = used.max(batch.len().saturating_add(1));
        }
        io.write(mk, BlockClass::Data, &fresh, |_| {})?;
        let used = u32::try_from(used).unwrap_or(u32::MAX);
        volume.doublewrite_used = volume.doublewrite_used.max(used);
        volume.database.clear();
        Ok(())
    }

    fn write_wal(&mut self, id: VolumeId, offset: u64, data: &[u8]) -> Result<(), StoreError> {
        if data.is_empty() {
            return Ok(());
        }
        let end = offset
            .checked_add(data.len() as u64)
            .ok_or(ContainerError::OutOfRange)?;
        let need =
            u32::try_from(end.div_ceil(PAGE as u64)).map_err(|_| ContainerError::OutOfRange)?;
        if let Some(page) = frame_page(offset, data) {
            // Місце для сторінки — у базі вже зараз. Якби його забрав журнал, контрольна точка не
            // змогла б перенести сторінку, журнал — очиститись, і повна смуга назавжди лишила б
            // базу без запису, навіть без видалення (`AUDIT.md` S35).
            let database = self.volume(id)?.object(object_kind::DATABASE)?;
            if page > capacity(&database.extents) {
                self.extend_object(id, object_kind::DATABASE, page)?;
            }
        }
        let wal = self.volume(id)?.object(object_kind::WAL)?;
        if need > capacity(&wal.extents) {
            self.extend_object(id, object_kind::WAL, need)?;
        } else if wal.size == 0 {
            // Спершу суперблок каже «у журналі щось є», потім перший кадр: інакше після збою
            // закомічена транзакція лежала б у журналі, якого ніхто не прочитає.
            self.commit(id, mark_wal)?;
        }
        let mut rest = data;
        let mut at = offset;
        while !rest.is_empty() {
            let (page, skip) = split(at)?;
            let take = PAGE.saturating_sub(skip).min(rest.len());
            let (part, tail) = rest
                .split_at_checked(take)
                .ok_or(ContainerError::OutOfRange)?;
            let mut content = if take == PAGE {
                zero_page()
            } else {
                self.load(id, Object::Wal, page)?
            };
            let target = content.iter_mut().skip(skip);
            target.zip(part).for_each(|(to, from)| *to = *from);
            let (_, volume) = self.parts(id)?;
            volume.wal.insert(page, content);
            if volume.wal.len() > WAL_QUEUE {
                self.flush_wal(id, Some(page))?;
            }
            rest = tail;
            at = at.saturating_add(take as u64);
        }
        let (_, volume) = self.parts(id)?;
        volume.wal_len = volume.wal_len.max(end);
        Ok(())
    }

    /// Пише чергу журналу; `keep` — сторінка, яку ще дописують.
    pub(super) fn flush_wal(&mut self, id: VolumeId, keep: Option<u32>) -> Result<(), StoreError> {
        let (io, volume) = self.parts(id)?;
        let extents = &volume.object(object_kind::WAL)?.extents;
        let mut list = Vec::with_capacity(volume.wal.len());
        for (page, data) in volume.wal.iter().filter(|(page, _)| Some(**page) != keep) {
            list.push((nth(extents, *page)?, &**data));
        }
        io.write(volume.mk.expose(), BlockClass::Data, &list, |_| {})?;
        let last = volume.wal.keys().next_back().copied();
        let used = last.map_or(0, |page| page.saturating_add(1));
        volume.wal_used = volume.wal_used.max(used);
        volume.wal.retain(|page, _| Some(*page) == keep);
        Ok(())
    }

    /// Усе записане в об'єкт переживе збій живлення. Для журналу — доки в ту саму сторінку не
    /// пишуть знову (див. початок модуля).
    ///
    /// # Errors
    /// [`StoreError::Device`]: контейнер отруєно.
    pub fn sync(&mut self, id: VolumeId, object: Object) -> Result<(), StoreError> {
        self.guarded(|c| match object {
            Object::Database => c.sync_database(id),
            Object::Wal => {
                c.flush_wal(id, None)?;
                c.io.sync_if_needed()
            }
        })
    }

    fn sync_database(&mut self, id: VolumeId) -> Result<(), StoreError> {
        self.flush(id)?;
        let volume = self.volume(id)?;
        let size = bytes(volume.database_pages);
        if volume.object(object_kind::DATABASE)?.size == size {
            return self.io.sync_if_needed();
        }
        // SQLite звіряє кількість сторінок у своєму заголовку з довжиною файла.
        self.commit(id, |sb| {
            find_mut(sb, object_kind::DATABASE)?.size = size;
            Ok(())
        })
    }

    /// Змінює довжину об'єкта; відрізане затирається шумом.
    ///
    /// # Errors
    /// [`ContainerError::OutOfRange`] — база не цілими сторінками; як
    /// [`write_at`](Self::write_at).
    pub fn truncate(&mut self, id: VolumeId, object: Object, len: u64) -> Result<(), StoreError> {
        self.guarded(|c| match object {
            Object::Database => {
                let new = whole_pages(len).ok_or(ContainerError::OutOfRange)?;
                let old = c.volume(id)?.database_pages;
                match new.cmp(&old) {
                    std::cmp::Ordering::Equal => Ok(()),
                    std::cmp::Ordering::Less => c.shrink_database(id, new),
                    std::cmp::Ordering::Greater => {
                        c.write_page(id, new.saturating_sub(1), zero_page())
                    }
                }
            }
            Object::Wal if len == 0 => c.reset_wal(id),
            Object::Wal => c.cut_wal(id, len),
        })
    }

    /// Скорочення журналу не до нуля: SQLite так відрізає старі кадри, вже перенесені в базу.
    /// Місце прибере повне очищення.
    fn cut_wal(&mut self, id: VolumeId, len: u64) -> Result<(), StoreError> {
        let (io, volume) = self.parts(id)?;
        let extents = &volume.object(object_kind::WAL)?.extents;
        let keep = u32::try_from(len.div_ceil(PAGE as u64))
            .ok()
            .filter(|keep| *keep <= capacity(extents))
            .ok_or(ContainerError::OutOfRange)?;
        io.noise(pages(extents, keep, volume.wal_used))?;
        volume.wal.retain(|page, _| *page < keep);
        volume.wal_used = volume.wal_used.min(keep);
        volume.wal_len = len;
        Ok(())
    }

    fn shrink_database(&mut self, id: VolumeId, new: u32) -> Result<(), StoreError> {
        // Відрізане не мусить пройти ще й через подвійний запис, а те, що вже пройшло, — піти.
        self.parts(id)?.1.database.retain(|page, _| *page < new);
        self.flush(id)?;
        let volume = self.volume(id)?;
        let extents = volume.object(object_kind::DATABASE)?.extents.clone();
        let total = capacity(&extents);
        // Запас лишаємо: база, що дихає, не подрібнює смугу.
        let keep = new
            .saturating_add((new >> 3).clamp(DATABASE_BASE, 65_536))
            .min(total);
        let (kept, cut) = split_extents(&extents, keep);
        // Аж до кінця місця: за старою довжиною могли лишитись сторінки контрольної точки, яку
        // обірвав збій.
        self.io.noise(pages(&extents, new, total))?;
        self.clear_doublewrite(id)?;
        self.commit(id, |sb| {
            let database = find_mut(sb, object_kind::DATABASE)?;
            database.size = bytes(new);
            database.extents = kept;
            Ok(())
        })?;
        cut.iter().for_each(|e| self.map.release(*e));
        self.parts(id)?.1.database_pages = new;
        Ok(())
    }

    /// Повне очищення журналу після контрольної точки — і копій подвійного запису: у них ті
    /// самі сторінки.
    fn reset_wal(&mut self, id: VolumeId) -> Result<(), StoreError> {
        let base = wal_base(self.map.blocks());
        let (io, volume) = self.parts(id)?;
        volume.wal.clear();
        volume.wal_len = 0;
        let wal = volume.object(object_kind::WAL)?;
        if wal.size == 0 {
            return Ok(());
        }
        let extents = wal.extents.clone();
        // Спершу сама сторінка із заголовком журналу. Якби збій стер хвіст, а заголовок лишив,
        // SQLite відновив би старіший коміт і накрив би ним новішу базу.
        io.noise(pages(&extents, 0, 1))?;
        io.sync()?;
        io.noise(pages(&extents, 1, volume.wal_used.max(1)))?;
        let (kept, cut) = split_extents(&extents, base);
        if volume.slack {
            let database = volume.object(object_kind::DATABASE)?;
            io.noise(pages(&database.extents, volume.database_pages, u32::MAX))?;
        }
        self.clear_doublewrite(id)?;
        self.commit(id, |sb| {
            let wal = find_mut(sb, object_kind::WAL)?;
            wal.size = 0;
            wal.extents = kept;
            Ok(())
        })?;
        cut.iter().for_each(|e| self.map.release(*e));
        let (_, volume) = self.parts(id)?;
        volume.wal_used = 0;
        volume.slack = false;
        Ok(())
    }

    /// Затирає копії подвійного запису. Сторінки на місці вже стійкі: `flush` синхронізує їх.
    pub(super) fn clear_doublewrite(&mut self, id: VolumeId) -> Result<(), StoreError> {
        let (io, volume) = self.parts(id)?;
        let extents = &volume.object(object_kind::DOUBLEWRITE)?.extents;
        io.noise(pages(extents, 0, volume.doublewrite_used))?;
        volume.doublewrite_used = 0;
        Ok(())
    }

    /// Розширює об'єкт щонайменше до `need` сторінок. Екстенти комітяться до першого запису в
    /// них, тож блок із даними завжди комусь належить.
    fn extend_object(&mut self, id: VolumeId, kind: u16, need: u32) -> Result<(), StoreError> {
        if !self.may_alloc {
            return Err(ContainerError::NotReady.into());
        }
        let volume = self.volume(id)?;
        let mut extents = volume.object(kind)?.extents.clone();
        let count = volume.sb.objects.iter().map(|o| o.extents.len()).sum();
        let total = capacity(&extents);
        let exact = need.saturating_sub(total);
        let step = match kind {
            object_kind::WAL => (total >> 1).clamp(64, 4096),
            _ => (total >> 3).clamp(DATABASE_BASE, 65_536),
        };
        let room = SB_MAX_EXTENTS.saturating_sub(count).min(GROW_EXTENTS);
        let added = match self.add(&mut extents, exact.max(step), room) {
            Err(StoreError::Container(ContainerError::NoSpace | ContainerError::ExtentLimit)) => {
                self.add(&mut extents, exact, room)?
            }
            added => added?,
        };
        let result = self.commit(id, |sb| {
            let object = find_mut(sb, kind)?;
            object.extents = extents;
            if kind == object_kind::WAL {
                object.size = bytes(capacity(&object.extents));
            }
            Ok(())
        });
        if result.is_err() {
            added.iter().for_each(|e| self.map.release(*e));
        }
        result
    }

    /// Додає `n` сторінок: спершу продовжує останній екстент, решту розміщує. Не вийшло —
    /// `extents` і карта без змін.
    fn add(
        &mut self,
        extents: &mut Vec<Extent>,
        n: u32,
        room: usize,
    ) -> Result<Vec<Extent>, StoreError> {
        let end = extents.last().map(|e| e.start.saturating_add(e.len));
        let len = end.map_or(0, |end| self.map.free_after(end, n));
        let next = end.map(|start| Extent { start, len }).filter(|e| e.len > 0);
        let mut added: Vec<Extent> = next.into_iter().collect();
        self.map.take(&added)?;
        match self
            .map
            .alloc(n.saturating_sub(len), room, self.io.rng.as_mut())
        {
            Ok(more) => {
                if let Some(last) = extents.last_mut() {
                    last.len = last.len.saturating_add(len);
                }
                extents.extend_from_slice(&more);
                added.extend(more);
                Ok(added)
            }
            Err(e) => {
                added.iter().for_each(|e| self.map.release(*e));
                Err(e)
            }
        }
    }

    /// Завершує обірваний пакет подвійного запису й затирає копії.
    ///
    /// Пакет застосовується, лише якщо він від чинного суперблока й усі копії — саме його (за
    /// nonce). Неповний означає, що або на місце ще не писали, або вже дописали й почали
    /// наступний пакет; старший за суперблок — уже завершений.
    pub(super) fn recover_doublewrite(&mut self, id: VolumeId) -> Result<(), StoreError> {
        let (io, volume) = self.parts(id)?;
        let mk = volume.mk.expose();
        let slots: Vec<u32> = pages(
            &volume.object(object_kind::DOUBLEWRITE)?.extents,
            0,
            u32::MAX,
        )
        .collect();
        let mut manifest = None;
        let mut copies = BTreeMap::new();
        io.read(mk, BlockClass::Data, &slots, |n, page| {
            match (n, page) {
                (_, None) => {}
                (0, Some((_, page))) => {
                    manifest = Some(DwManifest::parse(page).map_err(crypto)?);
                }
                (n, Some((nonce, page))) => {
                    copies.insert(n, (nonce, Box::new(*page)));
                }
            }
            Ok(())
        })?;
        // Журнал не очищено — закрились не чисто: в ділянці може бути й обірвана копія, яку
        // ключ розшифрує без перевірки тегу.
        if manifest.is_none() && copies.is_empty() && volume.wal_used == 0 {
            return Ok(());
        }
        if let Some(manifest) = manifest {
            if manifest.seq > volume.sb.seq {
                return Err(ContainerError::Damaged.into());
            }
            let batch: Vec<(u32, &Page)> = manifest
                .entries
                .iter()
                .zip(1usize..)
                .filter_map(|(entry, n)| {
                    let (nonce, page) = copies.get(&n)?;
                    (*nonce == entry.nonce).then_some((entry.home, &**page))
                })
                .collect();
            if manifest.seq == volume.sb.seq && batch.len() == manifest.entries.len() {
                let database = volume.object(object_kind::DATABASE)?;
                let committed = whole_pages(database.size).ok_or(ContainerError::Damaged)?;
                let homes: BTreeSet<u32> = pages(&database.extents, 0, committed).collect();
                if !batch.iter().all(|(home, _)| homes.contains(home)) {
                    return Err(ContainerError::Damaged.into());
                }
                io.write(mk, BlockClass::Data, &batch, |_| {})?;
                io.sync()?;
            }
        }
        io.noise(slots.into_iter())?;
        io.sync()
    }
}

fn mark_wal(sb: &mut kg_crypto::Superblock) -> Result<(), ContainerError> {
    let wal = find_mut(sb, object_kind::WAL)?;
    wal.size = bytes(capacity(&wal.extents));
    Ok(())
}

/// Скільки копій влазить у ділянку подвійного запису за раз.
fn batch_len(doublewrite: &[Extent]) -> usize {
    to_usize(capacity(doublewrite).saturating_sub(1)).clamp(1, DW_MAX_ENTRIES)
}

fn nth(extents: &[Extent], page: u32) -> Result<u32, ContainerError> {
    let mut left = page;
    for e in extents {
        match left.checked_sub(e.len) {
            Some(rest) => left = rest,
            None => return Ok(e.start.saturating_add(left)),
        }
    }
    Err(ContainerError::OutOfRange)
}

/// Перші `keep` сторінок і решта.
fn split_extents(extents: &[Extent], keep: u32) -> (Vec<Extent>, Vec<Extent>) {
    let (mut kept, mut cut) = (Vec::new(), Vec::new());
    let mut left = keep;
    for e in extents {
        let here = e.len.min(left);
        left = left.saturating_sub(here);
        if here > 0 {
            kept.push(Extent { len: here, ..*e });
        }
        if here < e.len {
            cut.push(Extent {
                start: e.start.saturating_add(here),
                len: e.len.saturating_sub(here),
            });
        }
    }
    (kept, cut)
}

/// Номер сторінки бази (від 1), якщо це заголовок кадру. SQLite пише його окремо від сторінки;
/// розрізає навпіл лише в доповненні транзакції, а воно повторює вже враховану сторінку.
fn frame_page(offset: u64, data: &[u8]) -> Option<u32> {
    let frames = offset.checked_sub(WAL_HEADER)?;
    if data.len() != FRAME_HEADER || !frames.is_multiple_of(FRAME) {
        return None;
    }
    data.first_chunk::<4>()
        .map(|page| u32::from_be_bytes(*page))
}

fn split(offset: u64) -> Result<(u32, usize), ContainerError> {
    let page = offset
        .checked_div(PAGE as u64)
        .and_then(|page| u32::try_from(page).ok());
    let skip = offset
        .checked_rem(PAGE as u64)
        .and_then(|skip| usize::try_from(skip).ok());
    page.zip(skip).ok_or(ContainerError::OutOfRange)
}

fn zero_page() -> Box<Page> {
    Box::new([0; PAGE])
}
