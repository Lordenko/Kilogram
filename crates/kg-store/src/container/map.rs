//! Карта зайнятого в смузі. На диску її немає: вона виводиться при відкритті з якорів,
//! суперблоків і рядків медіа, тож сироти після збою звільняються самі.

use kg_crypto::{Entropy, Extent};

use super::{crypto, to_usize};
use crate::{ContainerError, StoreError};

pub(super) struct FreeMap {
    /// Біт на блок: 1 — зайнятий.
    used: Vec<u8>,
    blocks: u32,
}

impl FreeMap {
    pub(super) fn new(blocks: u32) -> Self {
        Self {
            used: vec![0; to_usize(blocks.div_ceil(8))],
            blocks,
        }
    }

    pub(super) const fn blocks(&self) -> u32 {
        self.blocks
    }

    /// Смуга виросла: нові блоки вільні.
    pub(super) fn extend(&mut self, blocks: u32) {
        self.blocks = self.blocks.max(blocks);
        self.used.resize(to_usize(self.blocks.div_ceil(8)), 0);
    }

    fn is_used(&self, block: u32) -> bool {
        let byte = self.used.get(to_usize(block >> 3)).copied();
        block >= self.blocks || byte.is_none_or(|b| b & mask(block) != 0)
    }

    /// Кінець екстента, якщо він непорожній і в межах смуги.
    fn end(&self, e: Extent) -> Option<u32> {
        e.start
            .checked_add(e.len)
            .filter(|end| e.len > 0 && *end <= self.blocks)
    }

    /// Чи весь екстент вільний; `None` — поза смугою.
    pub(super) fn is_free(&self, e: Extent) -> Option<bool> {
        let end = self.end(e)?;
        Some((e.start..end).all(|b| !self.is_used(b)))
    }

    /// Чи весь екстент зайнятий; `None` — поза смугою.
    pub(super) fn is_taken(&self, e: Extent) -> Option<bool> {
        let end = self.end(e)?;
        Some((e.start..end).all(|b| self.is_used(b)))
    }

    /// Займає всі екстенти або жодного.
    pub(super) fn take(&mut self, extents: &[Extent]) -> Result<(), ContainerError> {
        for (n, e) in extents.iter().enumerate() {
            let free = self.is_free(*e);
            if free != Some(true) {
                // Відкат: перші n уже зайняті цим самим викликом.
                extents.iter().take(n).for_each(|e| self.release(*e));
                return Err(match free {
                    None => ContainerError::OutOfRange,
                    Some(_) => ContainerError::Overlap,
                });
            }
            self.set(*e, true);
        }
        Ok(())
    }

    pub(super) fn release(&mut self, e: Extent) {
        self.set(e, false);
    }

    fn set(&mut self, e: Extent, used: bool) {
        for block in e.start..e.start.saturating_add(e.len).min(self.blocks) {
            if let Some(byte) = self.used.get_mut(to_usize(block >> 3)) {
                if used {
                    *byte |= mask(block);
                } else {
                    *byte &= !mask(block);
                }
            }
        }
    }

    /// Скільки блоків вільно.
    pub(super) fn free_blocks(&self) -> u32 {
        let used = self.used.iter().map(|b| b.count_ones()).sum();
        self.blocks.saturating_sub(used)
    }

    /// Найближчий від `from` блок стану `used` у межах `to`.
    fn next(&self, from: u32, to: u32, used: bool) -> Option<u32> {
        let whole = if used { 0x00 } else { 0xff };
        let mut at = from;
        while at < to {
            // Цілий байт протилежного стану — одним кроком.
            if at.trailing_zeros() >= 3 && self.used.get(to_usize(at >> 3)) == Some(&whole) {
                at = at.saturating_add(8);
            } else if self.is_used(at) == used {
                return Some(at);
            } else {
                at = at.saturating_add(1);
            }
        }
        None
    }

    /// Вільні пробіги в [`from`, `to`).
    fn runs(&self, from: u32, to: u32) -> impl Iterator<Item = Extent> + '_ {
        let mut at = from;
        std::iter::from_fn(move || {
            let start = self.next(at, to, false)?;
            let end = self.next(start, to, true).unwrap_or(to);
            at = end;
            Some(Extent {
                start,
                len: end.saturating_sub(start),
            })
        })
    }

    /// Скільки вільних блоків підряд від `start`, не більше `max`.
    pub(super) fn free_after(&self, start: u32, max: u32) -> u32 {
        let to = start.saturating_add(max).min(self.blocks);
        self.next(start, to, true)
            .unwrap_or(to)
            .saturating_sub(start)
    }

    /// Займає `n` блоків: перший досить довгий пробіг від випадкового місця по колу, а немає
    /// такого — найдовші, не більше `max_extents`. Місце випадкове, щоб не було «звичайної»
    /// розкладки, від якої видно відхилення.
    pub(super) fn alloc(
        &mut self,
        n: u32,
        max_extents: usize,
        rng: &mut dyn Entropy,
    ) -> Result<Vec<Extent>, StoreError> {
        if n == 0 {
            return Ok(Vec::new());
        }
        if max_extents == 0 {
            return Err(ContainerError::ExtentLimit.into());
        }
        let from = random_below(self.blocks, rng)?;
        let found = self
            .runs(from, self.blocks)
            .chain(self.runs(0, self.blocks))
            .find(|run| run.len >= n)
            .map(|run| vec![Extent { len: n, ..run }]);
        let extents = match found {
            Some(extents) => extents,
            None => self.gather(n, max_extents)?,
        };
        self.take(&extents)?;
        Ok(extents)
    }

    fn gather(&self, n: u32, max_extents: usize) -> Result<Vec<Extent>, ContainerError> {
        let mut runs: Vec<Extent> = self.runs(0, self.blocks).collect();
        let free = runs.iter().map(|r| u64::from(r.len)).sum::<u64>();
        if free < u64::from(n) {
            return Err(ContainerError::NoSpace);
        }
        runs.sort_unstable_by_key(|r| std::cmp::Reverse(r.len));
        let mut left = n;
        let mut out = Vec::new();
        for run in runs.into_iter().take(max_extents) {
            let len = run.len.min(left);
            out.push(Extent { len, ..run });
            left = left.saturating_sub(len);
            if left == 0 {
                return Ok(out);
            }
        }
        Err(ContainerError::ExtentLimit)
    }
}

const fn mask(block: u32) -> u8 {
    match block & 7 {
        0 => 1,
        1 => 2,
        2 => 4,
        3 => 8,
        4 => 16,
        5 => 32,
        6 => 64,
        _ => 128,
    }
}

/// Рівномірне число менше за `n`: зайве — відкидається, а не береться за модулем.
fn random_below(n: u32, rng: &mut dyn Entropy) -> Result<u32, StoreError> {
    let bits = n
        .checked_next_power_of_two()
        .map_or(u32::MAX, |p| p.saturating_sub(1));
    loop {
        let mut bytes = [0u8; 4];
        rng.fill(&mut bytes).map_err(crypto)?;
        let x = u32::from_le_bytes(bytes) & bits;
        if x < n {
            return Ok(x);
        }
    }
}
