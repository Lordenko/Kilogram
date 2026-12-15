//! Де на пристрої лежить блок смуги. Перестановка групи називає, чий кожен блок, — секрет рівня
//! `cont_seed`, тож місця живуть в арені. Повна таблиця туди не влазить (4 МіБ для смуги 0 на
//! рівні 32 ГіБ), тому це кеш рядками по 256 індексів із прямим відбором.

use kg_crypto::{GROUP_BLOCKS, Lane, block_number, lane_locate, lane_permutations};
use kg_secmem::{Arena, SecretArray};

use super::{crypto, to_usize};
use crate::{ContainerError, StoreError};

/// Груп за один виклик перестановок: стирання стека — раз на виклик.
const BATCH: usize = 16;
const BATCH_BYTES: usize = BATCH * GROUP_BLOCKS;
const LINE: u32 = 256;

pub(super) struct Places {
    seed: SecretArray<32>,
    lane: Lane,
    /// Який рядок лежить у гнізді.
    tags: Vec<Option<u32>>,
    lines: Vec<SecretArray<GROUP_BLOCKS>>,
    permutations: SecretArray<BATCH_BYTES>,
}

impl Places {
    pub(super) fn new(
        seed: &[u8; 32],
        lane: Lane,
        arena: &Arena,
        lines: usize,
    ) -> Result<Self, StoreError> {
        let lines = lines.max(1);
        let mut own = arena.array::<32>()?;
        own.expose_mut().copy_from_slice(seed);
        Ok(Self {
            seed: own,
            lane,
            tags: vec![None; lines],
            lines: (0..lines)
                .map(|_| arena.array())
                .collect::<Result<_, _>>()?,
            permutations: arena.array()?,
        })
    }

    /// Номер блока з індексом `index` у смузі.
    pub(super) fn number(&mut self, index: u32) -> Result<u64, StoreError> {
        let damaged = StoreError::Container(ContainerError::Damaged);
        let (group, _) = lane_locate(self.lane, index).map_err(crypto)?;
        let line = index.checked_div(LINE).ok_or(damaged)?;
        let slot = to_usize(line).checked_rem(self.tags.len()).ok_or(damaged)?;
        if self.tags.get(slot).copied().flatten() != Some(line) {
            self.fill(line, slot)?;
        }
        let at = index.checked_rem(LINE).map(to_usize).ok_or(damaged)?;
        let position = self
            .lines
            .get(slot)
            .and_then(|l| l.expose().get(at))
            .ok_or(damaged)?;
        Ok(block_number(group, *position))
    }

    fn fill(&mut self, line: u32, slot: usize) -> Result<(), StoreError> {
        let damaged = StoreError::Container(ContainerError::Damaged);
        // Невдале заповнення не лишає гнізда зі старою міткою й новими байтами.
        *self.tags.get_mut(slot).ok_or(damaged)? = None;
        let out = self.lines.get_mut(slot).ok_or(damaged)?.expose_mut();
        let per_group = to_usize(self.lane.per_group());
        let mut first = line.checked_mul(LINE).ok_or(damaged)?;
        let batch_places = per_group.checked_mul(BATCH).ok_or(damaged)?;
        for places in out.chunks_mut(batch_places) {
            let (group, rank) = lane_locate(self.lane, first).map_err(crypto)?;
            let groups = places.len().checked_div(per_group).ok_or(damaged)?;
            let all = self
                .permutations
                .expose_mut()
                .as_chunks_mut::<GROUP_BLOCKS>()
                .0;
            let permutations = all.get_mut(..groups).ok_or(damaged)?;
            lane_permutations(self.seed.expose(), group, permutations).map_err(crypto)?;
            for (own, permutation) in places.chunks_mut(per_group).zip(permutations.iter()) {
                let ranks = permutation.iter().skip(usize::from(rank));
                own.iter_mut().zip(ranks).for_each(|(p, r)| *p = *r);
            }
            first = u32::try_from(places.len())
                .ok()
                .and_then(|n| first.checked_add(n))
                .ok_or(damaged)?;
        }
        *self.tags.get_mut(slot).ok_or(damaged)? = Some(line);
        Ok(())
    }
}
