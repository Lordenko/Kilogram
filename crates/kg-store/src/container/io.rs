//! Блоки однієї смуги. Увесь запис, крім наповнення нового місця, іде через [`Io::put`] за
//! індексом смуги, тож у чужу смугу рушій не пише за побудовою.

use kg_crypto::{
    BLOCK_LEN, BLOCK_PAYLOAD_LEN, BlockClass, DW_NONCE_LEN, Entropy, Extent, PAYLOAD_START,
    noise_blocks, open_blocks_each, seal_blocks,
};

use super::places::Places;
use super::{Device, PAGE, Page, crypto};
use crate::{ContainerError, StoreError};

/// Блоків за один виклик шифру: ключ і стирання стека — раз на пакет.
pub(super) const BATCH: usize = 32;

pub(super) struct Io<D> {
    pub(super) dev: D,
    pub(super) places: Places,
    pub(super) rng: Box<dyn Entropy + Send>,
    blocks: Vec<[u8; BLOCK_LEN]>,
    /// Є записи після останнього `sync`.
    pub(super) unsynced: bool,
    /// Лічильник записів: чи встигла невдала операція щось змінити.
    pub(super) writes: u64,
}

/// Початок nonce блока: ним маніфест упізнає копію.
pub(super) type NonceHead = [u8; DW_NONCE_LEN];

impl<D: Device> Io<D> {
    pub(super) fn new(dev: D, places: Places, rng: Box<dyn Entropy + Send>) -> Self {
        Self {
            dev,
            places,
            rng,
            blocks: vec![[0; BLOCK_LEN]; BATCH],
            unsynced: false,
            writes: 0,
        }
    }

    /// Запечатує сторінки й пише їх за індексами; `sealed` отримує початок nonce кожної.
    pub(super) fn write(
        &mut self,
        mk: &[u8; 32],
        class: BlockClass,
        pages: &[(u32, &Page)],
        mut sealed: impl FnMut(NonceHead),
    ) -> Result<(), StoreError> {
        for batch in pages.chunks(BATCH) {
            let numbers = self.numbers(batch.iter().map(|(index, _)| *index))?;
            let blocks = take(&mut self.blocks, batch.len())?;
            for (block, (_, page)) in blocks.iter_mut().zip(batch) {
                payload_mut(block)?.copy_from_slice(*page);
            }
            seal_blocks(mk, class, &numbers, blocks, self.rng.as_mut()).map_err(crypto)?;
            for block in blocks.iter() {
                sealed(*block.first_chunk().ok_or(ContainerError::Damaged)?);
            }
            self.put(&numbers)?;
        }
        Ok(())
    }

    /// Затирає блоки шумом.
    pub(super) fn noise(&mut self, indexes: impl Iterator<Item = u32>) -> Result<(), StoreError> {
        let mut indexes = indexes.peekable();
        while indexes.peek().is_some() {
            let numbers = self.numbers(indexes.by_ref().take(BATCH))?;
            let blocks = take(&mut self.blocks, numbers.len())?;
            noise_blocks(blocks, self.rng.as_mut()).map_err(crypto)?;
            self.put(&numbers)?;
        }
        Ok(())
    }

    /// Читає блоки; `each` отримує порядковий номер, nonce і сторінку, а для блока, що не
    /// відкрився, — `None`.
    pub(super) fn read(
        &mut self,
        mk: &[u8; 32],
        class: BlockClass,
        indexes: &[u32],
        mut each: impl FnMut(usize, Option<(NonceHead, &Page)>) -> Result<(), StoreError>,
    ) -> Result<(), StoreError> {
        let mut n = 0usize;
        for batch in indexes.chunks(BATCH) {
            let numbers = self.numbers(batch.iter().copied())?;
            let blocks = take(&mut self.blocks, batch.len())?;
            for (block, number) in blocks.iter_mut().zip(&numbers) {
                self.dev.read_at(offset(*number)?, block)?;
            }
            // Відкрите стирається й тоді, коли `each` відмовив: тут може бути медіа.
            let result = open_batch(mk, class, &numbers, blocks, &mut n, &mut each);
            kg_secmem::wipe(blocks.as_flattened_mut());
            result?;
        }
        Ok(())
    }

    /// Один блок; `None` — не відкрився.
    pub(super) fn read_one(
        &mut self,
        mk: &[u8; 32],
        class: BlockClass,
        index: u32,
    ) -> Result<Option<Box<Page>>, StoreError> {
        let mut out = None;
        self.read(mk, class, &[index], |_, page| {
            out = page.map(|(_, page)| Box::new(*page));
            Ok(())
        })?;
        Ok(out)
    }

    pub(super) fn sync(&mut self) -> Result<(), StoreError> {
        self.dev.sync()?;
        self.unsynced = false;
        Ok(())
    }

    pub(super) fn sync_if_needed(&mut self) -> Result<(), StoreError> {
        if self.unsynced { self.sync() } else { Ok(()) }
    }

    /// Блок, як він лежить на пристрої.
    pub(super) fn read_sealed(
        &self,
        number: u64,
        out: &mut [u8; BLOCK_LEN],
    ) -> Result<(), StoreError> {
        Ok(self.dev.read_at(offset(number)?, out)?)
    }

    pub(super) fn numbers(
        &mut self,
        indexes: impl Iterator<Item = u32>,
    ) -> Result<Vec<u64>, StoreError> {
        indexes.map(|index| self.places.number(index)).collect()
    }

    /// Єдиний запис блоків у наявне місце.
    fn put(&mut self, numbers: &[u64]) -> Result<(), StoreError> {
        for (number, block) in numbers.iter().zip(&self.blocks) {
            self.unsynced = true;
            self.writes = self.writes.wrapping_add(1);
            self.dev.write_at(offset(*number)?, block)?;
        }
        Ok(())
    }
}

fn open_batch(
    mk: &[u8; 32],
    class: BlockClass,
    numbers: &[u64],
    blocks: &mut [[u8; BLOCK_LEN]],
    n: &mut usize,
    each: &mut impl FnMut(usize, Option<(NonceHead, &Page)>) -> Result<(), StoreError>,
) -> Result<(), StoreError> {
    let mut opened = [false; BATCH];
    let opened = opened
        .get_mut(..blocks.len())
        .ok_or(ContainerError::Damaged)?;
    open_blocks_each(mk, class, numbers, blocks, opened).map_err(crypto)?;
    for (block, opened) in blocks.iter_mut().zip(opened.iter()) {
        let nonce = *block.first_chunk().ok_or(ContainerError::Damaged)?;
        each(*n, opened.then_some((nonce, &*payload_mut(block)?)))?;
        *n = n.saturating_add(1);
    }
    Ok(())
}

fn take(
    blocks: &mut [[u8; BLOCK_LEN]],
    n: usize,
) -> Result<&mut [[u8; BLOCK_LEN]], ContainerError> {
    blocks.get_mut(..n).ok_or(ContainerError::OutOfRange)
}

fn payload_mut(block: &mut [u8; BLOCK_LEN]) -> Result<&mut Page, ContainerError> {
    block
        .get_mut(PAYLOAD_START..)
        .and_then(|rest| rest.first_chunk_mut::<BLOCK_PAYLOAD_LEN>())
        .ok_or(ContainerError::Damaged)
}

fn offset(number: u64) -> Result<u64, ContainerError> {
    number
        .checked_mul(BLOCK_LEN as u64)
        .ok_or(ContainerError::OutOfRange)
}

/// Індекси смуги, на яких лежать сторінки [`from`, `to`) об'єкта з такими екстентами. Чужі
/// екстенти пропускаються цілком: медіа читають з будь-якого місця.
pub(super) fn pages(extents: &[Extent], from: u32, to: u32) -> impl Iterator<Item = u32> + '_ {
    let mut base = 0u32;
    extents.iter().flat_map(move |e| {
        let first = from.saturating_sub(base).min(e.len);
        let last = to.saturating_sub(base).min(e.len);
        base = base.saturating_add(e.len);
        e.start.saturating_add(first)..e.start.saturating_add(last.max(first))
    })
}

/// Скільки сторінок в екстентах.
pub(super) fn capacity(extents: &[Extent]) -> u32 {
    extents.iter().fold(0, |sum, e| sum.saturating_add(e.len))
}

const _: () = assert!(PAGE == BLOCK_PAYLOAD_LEN);
