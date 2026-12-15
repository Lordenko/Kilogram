//! Диск у пам'яті з журналом записів: збій живлення на будь-якому місці відтворюється без
//! повтору криптографії.
//!
//! Модель збою: усе до останнього `sync` стійке. Кожен пізніший запис незалежно дійшов, не
//! дійшов чи обірвався по секторах 512 Б, де кожен сектор — старий, новий або сміття.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use kg_crypto::{CryptoError, Entropy};

use super::super::*;

pub(crate) type Block = [u8; BLOCK_LEN];
pub(crate) const LEN: u64 = BLOCK_LEN as u64;

/// Відтворюване джерело (splitmix64): той самий seed — та сама розкладка й ті самі збої.
#[derive(Clone)]
pub(crate) struct Rng(pub(crate) u64);

impl Rng {
    pub(crate) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    pub(crate) fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

impl Entropy for Rng {
    fn fill(&mut self, out: &mut [u8]) -> Result<(), CryptoError> {
        for chunk in out.chunks_mut(8) {
            let bytes = self.next().to_le_bytes();
            chunk.copy_from_slice(&bytes[..chunk.len()]);
        }
        Ok(())
    }
}

#[derive(Clone)]
pub(crate) enum Step {
    Write(u64, Arc<Block>),
    Sync,
}

/// Вміст: блоки, яких не писали, — шум, що залежить лише від номера.
#[derive(Clone, Default)]
pub(crate) struct Image {
    pub(crate) blocks: HashMap<u64, Arc<Block>>,
    pub(crate) len: u64,
}

impl Image {
    pub(crate) fn block(&self, number: u64) -> Arc<Block> {
        self.blocks.get(&number).cloned().unwrap_or_else(|| {
            let mut block = [0; BLOCK_LEN];
            Rng(!number).fill(&mut block).unwrap();
            Arc::new(block)
        })
    }
}

#[derive(Default)]
pub(crate) struct State {
    pub(crate) now: Image,
    pub(crate) log: Vec<Step>,
    /// Номер операції (запис чи `sync`), на якій пристрій відмовить.
    pub(crate) fail_at: Option<usize>,
    pub(crate) steps: usize,
    /// Більше за стільки байтів диск не вміщує.
    pub(crate) quota: Option<u64>,
    /// Наповнення не зберігається: воно — гігабайти.
    pub(crate) discard: bool,
}

#[derive(Clone, Default)]
pub(crate) struct Disk(pub(crate) Arc<Mutex<State>>);

impl Disk {
    pub(crate) fn new(groups: u32) -> Self {
        Self::of(Image {
            blocks: HashMap::new(),
            len: container_len(groups).unwrap(),
        })
    }

    pub(crate) fn of(now: Image) -> Self {
        Self(Arc::new(Mutex::new(State {
            now,
            ..State::default()
        })))
    }

    pub(crate) fn writes(&self) -> usize {
        let state = self.0.lock().unwrap();
        let all = state.log.iter();
        all.filter(|s| matches!(s, Step::Write(..))).count()
    }

    pub(crate) fn image(&self) -> Image {
        self.0.lock().unwrap().now.clone()
    }
}

impl State {
    fn tick(&mut self, op: DeviceOp) -> Result<(), DeviceError> {
        let step = self.steps;
        self.steps += 1;
        if self.fail_at == Some(step) {
            return Err(DeviceError { op, code: 5 });
        }
        Ok(())
    }
}

impl Device for Disk {
    fn size(&self) -> Result<u64, DeviceError> {
        Ok(self.0.lock().unwrap().now.len)
    }

    fn read_at(&self, offset: u64, out: &mut [u8]) -> Result<(), DeviceError> {
        let state = self.0.lock().unwrap();
        assert!(offset.is_multiple_of(LEN) && out.len() == BLOCK_LEN);
        if offset + LEN > state.now.len {
            return Err(DeviceError {
                op: DeviceOp::Read,
                code: 0,
            });
        }
        out.copy_from_slice(&*state.now.block(offset / LEN));
        Ok(())
    }

    fn write_at(&mut self, offset: u64, data: &[u8]) -> Result<(), DeviceError> {
        let mut state = self.0.lock().unwrap();
        let op = DeviceOp::Write;
        state.tick(op)?;
        let end = offset + data.len() as u64;
        if state.quota.is_some_and(|q| end > q) {
            return Err(DeviceError { op, code: 28 });
        }
        state.now.len = state.now.len.max(end);
        if state.discard {
            return Ok(());
        }
        assert!(offset.is_multiple_of(LEN));
        let (blocks, rest) = data.as_chunks::<BLOCK_LEN>();
        assert!(rest.is_empty());
        for (number, block) in (offset / LEN..).zip(blocks) {
            let block = Arc::new(*block);
            state.now.blocks.insert(number, Arc::clone(&block));
            state.log.push(Step::Write(number, block));
        }
        Ok(())
    }

    fn sync(&mut self) -> Result<(), DeviceError> {
        let mut state = self.0.lock().unwrap();
        state.tick(DeviceOp::Sync)?;
        state.log.push(Step::Sync);
        Ok(())
    }

    fn set_len(&mut self, len: u64) -> Result<(), DeviceError> {
        self.0.lock().unwrap().now.len = len;
        Ok(())
    }
}

/// Як зірвались записи після останнього `sync`.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Fate {
    All,
    None,
    /// Усі, крім останнього: він обірваний.
    LastTorn,
    /// Дійшов лише останній.
    OnlyLast,
    Mix(u64),
}

/// Усі місця збою по черзі: стійкий вміст і записи, чия доля не визначена.
pub(crate) struct Crashes {
    durable: Image,
    pending: Vec<(u64, Arc<Block>)>,
    log: std::vec::IntoIter<Step>,
}

impl Crashes {
    pub(crate) fn new(durable: Image, log: Vec<Step>) -> Self {
        Self {
            durable,
            pending: Vec::new(),
            log: log.into_iter(),
        }
    }

    /// Наступний крок журналу; `false` — скінчився.
    pub(crate) fn advance(&mut self) -> bool {
        match self.log.next() {
            Some(Step::Write(number, block)) => self.pending.push((number, block)),
            Some(Step::Sync) => self.durable.blocks.extend(self.pending.drain(..)),
            None => return false,
        }
        true
    }

    pub(crate) fn crash(&self, fate: Fate) -> Image {
        let mut image = self.durable.clone();
        let mut rng = Rng(match fate {
            Fate::Mix(seed) => seed,
            _ => 1,
        });
        let last = self.pending.len().saturating_sub(1);
        for (n, (number, block)) in self.pending.iter().enumerate() {
            let outcome = match fate {
                Fate::All => 0,
                Fate::None => 1,
                Fate::LastTorn => 2 * u64::from(n == last),
                Fate::OnlyLast => u64::from(n != last),
                Fate::Mix(_) => rng.below(3),
            };
            let block = match outcome {
                0 => Arc::clone(block),
                1 => continue,
                _ => {
                    let mut torn = *image.block(*number);
                    for (sector, new) in torn.chunks_mut(512).zip(block.chunks(512)) {
                        match rng.below(5) {
                            0 | 1 => sector.copy_from_slice(new),
                            2 => rng.fill(sector).unwrap(),
                            _ => {}
                        }
                    }
                    Arc::new(torn)
                }
            };
            image.blocks.insert(*number, block);
        }
        image
    }
}
