//! Диск у пам'яті з журналом записів: збій живлення на будь-якому місці відтворюється без
//! повтору криптографії.
//!
//! Модель збою: усе до останнього `sync` стійке. Кожен пізніший запис незалежно дійшов, не
//! дійшов чи обірвався по секторах 512 Б, де кожен сектор — старий, новий або сміття.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use kg_crypto::{CryptoError, Entropy};

use super::super::*;

pub(super) type Block = [u8; BLOCK_LEN];
pub(super) const LEN: u64 = BLOCK_LEN as u64;

/// Відтворюване джерело (splitmix64): той самий seed — та сама розкладка й ті самі збої.
#[derive(Clone)]
pub(super) struct Rng(pub(super) u64);

impl Rng {
    pub(super) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    pub(super) fn below(&mut self, n: u64) -> u64 {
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
pub(super) enum Step {
    Write(u64, Rc<Block>),
    Sync,
}

/// Вміст: блоки, яких не писали, — шум, що залежить лише від номера.
#[derive(Clone, Default)]
pub(super) struct Image {
    pub(super) blocks: HashMap<u64, Rc<Block>>,
    pub(super) len: u64,
}

impl Image {
    pub(super) fn block(&self, number: u64) -> Rc<Block> {
        self.blocks.get(&number).cloned().unwrap_or_else(|| {
            let mut block = [0; BLOCK_LEN];
            Rng(!number).fill(&mut block).unwrap();
            Rc::new(block)
        })
    }
}

#[derive(Default)]
pub(super) struct State {
    pub(super) now: Image,
    pub(super) log: Vec<Step>,
    /// Номер операції (запис чи `sync`), на якій пристрій відмовить.
    pub(super) fail_at: Option<usize>,
    pub(super) steps: usize,
    /// Більше за стільки байтів диск не вміщує.
    pub(super) quota: Option<u64>,
    /// Наповнення не зберігається: воно — гігабайти.
    pub(super) discard: bool,
}

#[derive(Clone, Default)]
pub(super) struct Disk(pub(super) Rc<RefCell<State>>);

impl Disk {
    pub(super) fn new(groups: u32) -> Self {
        Self::of(Image {
            blocks: HashMap::new(),
            len: container_len(groups).unwrap(),
        })
    }

    pub(super) fn of(now: Image) -> Self {
        Self(Rc::new(RefCell::new(State {
            now,
            ..State::default()
        })))
    }

    pub(super) fn writes(&self) -> usize {
        let state = self.0.borrow();
        let all = state.log.iter();
        all.filter(|s| matches!(s, Step::Write(..))).count()
    }

    pub(super) fn image(&self) -> Image {
        self.0.borrow().now.clone()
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
        Ok(self.0.borrow().now.len)
    }

    fn read_at(&self, offset: u64, out: &mut [u8]) -> Result<(), DeviceError> {
        let state = self.0.borrow();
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
        let mut state = self.0.borrow_mut();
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
            let block = Rc::new(*block);
            state.now.blocks.insert(number, Rc::clone(&block));
            state.log.push(Step::Write(number, block));
        }
        Ok(())
    }

    fn sync(&mut self) -> Result<(), DeviceError> {
        let mut state = self.0.borrow_mut();
        state.tick(DeviceOp::Sync)?;
        state.log.push(Step::Sync);
        Ok(())
    }

    fn set_len(&mut self, len: u64) -> Result<(), DeviceError> {
        self.0.borrow_mut().now.len = len;
        Ok(())
    }
}

/// Як зірвались записи після останнього `sync`.
#[derive(Clone, Copy, Debug)]
pub(super) enum Fate {
    All,
    None,
    /// Усі, крім останнього: він обірваний.
    LastTorn,
    /// Дійшов лише останній.
    OnlyLast,
    Mix(u64),
}

/// Усі місця збою по черзі: стійкий вміст і записи, чия доля не визначена.
pub(super) struct Crashes {
    durable: Image,
    pending: Vec<(u64, Rc<Block>)>,
    log: std::vec::IntoIter<Step>,
}

impl Crashes {
    pub(super) fn new(durable: Image, log: Vec<Step>) -> Self {
        Self {
            durable,
            pending: Vec::new(),
            log: log.into_iter(),
        }
    }

    /// Наступний крок журналу; `false` — скінчився.
    pub(super) fn advance(&mut self) -> bool {
        match self.log.next() {
            Some(Step::Write(number, block)) => self.pending.push((number, block)),
            Some(Step::Sync) => self.durable.blocks.extend(self.pending.drain(..)),
            None => return false,
        }
        true
    }

    pub(super) fn crash(&self, fate: Fate) -> Image {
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
                0 => Rc::clone(block),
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
                    Rc::new(torn)
                }
            };
            image.blocks.insert(*number, block);
        }
        image
    }
}
