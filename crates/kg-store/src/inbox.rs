//! Вхідна скринька секретних чатів: місце, куди пише заблоковане ядро (`SECURITY.md`, «Вхідні,
//! поки заблоковано»).
//!
//! Сервер видаляє підтверджене, а непідтверджене тримає лише 7 днів. Тож листи, які прийшли без
//! людини, кладуться сюди запечатаними на відкритий ключ: прочитає їх лише той, хто має `sk_inbox`.
//! Він лежить у базі під власною коміркою кільця, тож після імпорту його забуває й чип: інакше стерте
//! таймером повернула б стара копія диска (інваріант 16).
//!
//! Місце — [`INBOX_BLOCKS`] блоків, оголошених у базі так само, як медіа, тож у нього не потрапить
//! ніхто інший, а розмір не каже, скільки листів було. Лист чи кілька йдуть пакунком підряд: у
//! кожного блока — номер першого, довжина й випадкова мітка пакунка. Обірваний збоєм пакунок не
//! збирається, і про нього серверу ще не сказано.

use std::fmt;

use kg_crypto::{
    BLOCK_LEN, CELL_EXTRA, Entropy, Extent, INBOX_PLAIN_LEN, InboxSeal, inbox_keys, inbox_plain,
    open_inbox, seal_inbox,
};
use kg_secmem::{Arena, SecretArray, SecretBuf};
use rusqlite::{OptionalExtension, params};

use crate::chats::SecretNews;
use crate::container::{Device, to_usize};
use crate::db::Database;
use crate::media::{decode, encode};
use crate::ring::{Place, Ring, Table, take_chat_cell};
use crate::{ContainerError, StoreError};

/// Блоків у скриньці одного акаунта: 2 МіБ. Дрібний лист займає один.
pub const INBOX_BLOCKS: u32 = 512;
/// `sk_inbox` під коміркою кільця.
const SECRET_SEALED: usize = 32 + CELL_EXTRA;
/// Подрібнене місце — номери ті самі, лише рядок довший.
const MAX_EXTENTS: usize = 64;
/// Перший блок пакунка u32, довжина u32, мітка u64.
const HEAD: usize = 16;
const ROOM: usize = INBOX_PLAIN_LEN - HEAD;
/// Те саме число для довжин: у блоці його влізе завжди.
#[allow(clippy::cast_possible_truncation)]
const ROOM_LEN: u32 = ROOM as u32;

/// Версія схеми, з якої є таблиця `tg_inbox`.
pub(crate) const SINCE: usize = 5;

/// Лист: новина і номер, після якого сервер може її забути; 0 — номера в неї немає.
#[derive(Clone, PartialEq, Eq)]
pub struct Letter {
    /// `qts` цієї новини.
    pub qts: i32,
    /// Чат, лист чи «прочитано»: решта приходить лише відповіддю на наші запити.
    pub news: SecretNews,
}

// Хто й коли писав, у журнал не йде (інваріант 8).
impl fmt::Debug for Letter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Letter(..)")
    }
}

fn pack(letters: &[Letter]) -> Vec<u8> {
    let mut out = Vec::new();
    for Letter { qts, news } in letters {
        let read;
        let (kind, date, body): (u8, i32, &[u8]) = match news {
            SecretNews::Letter(tl) => (1, 0, tl),
            SecretNews::Chat { tl, date } => (2, *date, tl),
            SecretNews::Read { chat, upto, date } => {
                read = [chat.to_le_bytes().as_slice(), &upto.to_le_bytes()].concat();
                (3, *date, &read)
            }
            _ => continue,
        };
        out.push(kind);
        out.extend(qts.to_le_bytes());
        out.extend(date.to_le_bytes());
        out.extend(u32::try_from(body.len()).unwrap_or(u32::MAX).to_le_bytes());
        out.extend(body);
    }
    out
}

/// `None` — не наш запис: далі в ньому розбирати нічого.
fn unpack(mut bytes: &[u8], out: &mut Vec<Letter>) -> Option<()> {
    while let Some((kind, rest)) = bytes.split_first() {
        let (qts, rest) = rest.split_first_chunk()?;
        let (date, rest) = rest.split_first_chunk()?;
        let (len, rest) = rest.split_first_chunk()?;
        let (qts, date) = (i32::from_le_bytes(*qts), i32::from_le_bytes(*date));
        let (body, rest) = rest.split_at_checked(to_usize(u32::from_le_bytes(*len)))?;
        let news = match kind {
            1 => SecretNews::Letter(body.to_vec()),
            2 => {
                let tl = body.to_vec();
                SecretNews::Chat { tl, date }
            }
            3 => {
                let (chat, upto) = body.split_first_chunk()?;
                SecretNews::Read {
                    chat: i64::from_le_bytes(*chat),
                    upto: i32::from_le_bytes(upto.try_into().ok()?),
                    date,
                }
            }
            _ => return None,
        };
        out.push(Letter { qts, news });
        bytes = rest;
    }
    Some(())
}

/// Початок кожного блока пакунка.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Head {
    first: u32,
    len: u32,
    mark: [u8; 8],
}

impl Head {
    fn encode(self) -> [u8; HEAD] {
        let mut out = [0; HEAD];
        let numbers = self
            .first
            .to_le_bytes()
            .into_iter()
            .chain(self.len.to_le_bytes());
        let bytes = numbers.chain(self.mark);
        out.iter_mut().zip(bytes).for_each(|(to, b)| *to = b);
        out
    }

    fn decode(block: &[u8; INBOX_PLAIN_LEN]) -> Option<(Self, &[u8])> {
        let (first, rest) = block.split_first_chunk()?;
        let (len, rest) = rest.split_first_chunk()?;
        let (mark, body) = rest.split_first_chunk()?;
        let head = Self {
            first: u32::from_le_bytes(*first),
            len: u32::from_le_bytes(*len),
            mark: *mark,
        };
        Some((head, body))
    }

    fn blocks(self) -> u32 {
        self.len.div_ceil(ROOM_LEN)
    }
}

/// Щілина скриньки: усе, що заблоковане ядро знає про сховище. Покласти нею можна, прочитати — ні.
pub struct Slit<D> {
    dev: D,
    /// Номери блоків контейнера, u64 LE: вони кажуть, де в ньому живе основний профіль.
    places: SecretBuf,
    public: [u8; 32],
    outer: SecretArray<32>,
    /// Наступний вільний блок.
    at: u32,
    /// Запис не вдався: що лягло на диск, уже невідомо (правило 10).
    broken: bool,
}

impl<D> fmt::Debug for Slit<D> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Slit(..)")
    }
}

impl<D: Device> Slit<D> {
    /// Кладе листи й чекає, доки вони переживуть збій живлення: лише тоді серверу можна їх
    /// забути.
    ///
    /// # Errors
    /// [`ContainerError::NoSpace`] — не влізло, не покладено нічого; [`ContainerError::Poisoned`]
    /// — попередній запис не вдався; [`StoreError::Device`]; [`StoreError::Crypto`].
    pub fn put(&mut self, letters: &[Letter], rng: &mut dyn Entropy) -> Result<(), StoreError> {
        if self.broken {
            return Err(ContainerError::Poisoned.into());
        }
        let body = pack(letters);
        if body.is_empty() {
            return Ok(());
        }
        let len = u32::try_from(body.len()).map_err(|_| ContainerError::NoSpace)?;
        let mut mark = [0; 8];
        rng.fill(&mut mark)?;
        let first = self.at;
        let head = Head { first, len, mark };
        let end = first.saturating_add(head.blocks());
        let places = self.places.expose().as_chunks::<8>().0;
        let places = places.get(to_usize(first)..to_usize(end));
        let places = places.ok_or(ContainerError::NoSpace)?;
        let keys = InboxSeal {
            public: &self.public,
            outer: self.outer.expose(),
        };
        self.broken = true;
        let mut block = Box::new([0; BLOCK_LEN]);
        for (place, part) in places.iter().zip(body.chunks(ROOM)) {
            let number = u64::from_le_bytes(*place);
            let plain = inbox_plain(&mut block)?;
            plain.fill(0);
            let bytes = head.encode().into_iter().chain(part.iter().copied());
            plain.iter_mut().zip(bytes).for_each(|(to, b)| *to = b);
            seal_inbox(&keys, number, &mut block, rng)?;
            let at = number.checked_mul(BLOCK_LEN as u64);
            self.dev
                .write_at(at.ok_or(ContainerError::OutOfRange)?, &block[..])?;
        }
        self.dev.sync()?;
        self.broken = false;
        self.at = end;
        Ok(())
    }
}

impl Database {
    fn inbox_extents(&self, space: u32) -> Result<Vec<Extent>, StoreError> {
        let mut s = self
            .conn
            .prepare("SELECT extents FROM tg_inbox WHERE space = ?1")?;
        let row = s
            .query_row([space], |r| r.get::<_, Vec<u8>>(0))
            .optional()?;
        row.map_or_else(|| Ok(Vec::new()), |bytes| decode(&bytes))
    }

    /// Екстенти всіх скриньок: зайняте в смузі.
    pub(crate) fn all_inbox_extents(&self) -> Result<Vec<Extent>, StoreError> {
        let mut s = self.conn.prepare("SELECT extents FROM tg_inbox")?;
        let rows = s.query_map([], |r| r.get::<_, Vec<u8>>(0))?;
        let mut out = Vec::new();
        for row in rows {
            out.extend(decode(&row?)?);
        }
        Ok(out)
    }

    /// Займає місце під скриньку акаунта. Уже є — нічого не робить.
    ///
    /// # Errors
    /// [`ContainerError::NoSpace`]; помилка SQLite.
    pub fn make_inbox(&self, space: u32) -> Result<(), StoreError> {
        if !self.inbox_extents(space)?.is_empty() {
            return Ok(());
        }
        let room = self.space()?;
        let extents = room.alloc(INBOX_BLOCKS, MAX_EXTENTS)?;
        let saved = self
            .conn
            .prepare("INSERT INTO tg_inbox (space, extents) VALUES (?1, ?2)")
            .and_then(|mut s| s.execute(params![space, encode(&extents)]));
        if let Err(error) = saved {
            room.release(&extents)?;
            return Err(error.into());
        }
        Ok(())
    }

    /// `sk_inbox` скриньки; `None` — її ще немає або ключа в неї ще не було.
    ///
    /// # Errors
    /// Помилка SQLite; [`StoreError::SecMem`]; не відкрився — [`StoreError::Crypto`].
    pub fn inbox_secret(
        &self,
        ring: &Ring,
        space: u32,
        arena: &Arena,
    ) -> Result<Option<SecretArray<32>>, StoreError> {
        let sql = "SELECT cell, sealed FROM tg_inbox WHERE space = ?1 AND cell IS NOT NULL";
        let row: Option<(u16, Vec<u8>)> = self
            .conn
            .prepare(sql)?
            .query_row([space], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        let Some((cell, sealed)) = row else {
            return Ok(None);
        };
        let sealed: [u8; SECRET_SEALED] = sealed.try_into().map_err(|_| StoreError::Corrupt)?;
        let mut own = arena.array::<SECRET_SEALED>()?;
        own.expose_mut().copy_from_slice(&sealed);
        let plain = ring.open_row(cell, place(space), own.expose_mut())?;
        let plain: &[u8; 32] = plain.try_into().map_err(|_| StoreError::Corrupt)?;
        let mut secret = arena.array::<32>()?;
        secret.expose_mut().copy_from_slice(plain);
        Ok(Some(secret))
    }

    /// Новий `sk_inbox` у новій комірці кільця; комірка попереднього піде в стирання. Місце під
    /// скриньку вже мусить бути.
    ///
    /// # Errors
    /// [`ContainerError::NoSpace`] — вільних комірок немає: діє попередній; помилка SQLite.
    pub fn renew_inbox(
        &mut self,
        ring: &Ring,
        space: u32,
        rng: &mut dyn Entropy,
        arena: &Arena,
    ) -> Result<(), StoreError> {
        let mut secret = arena.array::<32>()?;
        rng.fill(secret.expose_mut())?;
        let tx = self.conn.transaction()?;
        let cell = take_chat_cell(&tx, rng)?.ok_or(ContainerError::NoSpace)?;
        let sealed = ring.seal_row(cell, place(space), secret.expose(), rng)?;
        let renewed = tx.execute(
            "UPDATE tg_inbox SET cell = ?2, sealed = ?3 WHERE space = ?1",
            params![space, cell, sealed],
        )?;
        if renewed != 1 {
            return Err(StoreError::Corrupt);
        }
        tx.commit()?;
        Ok(())
    }

    /// Листи зі скриньки і скільки блоків вона займає. Немає скриньки — немає й листів.
    ///
    /// # Errors
    /// Помилка SQLite чи пристрою; [`StoreError::SecMem`].
    pub fn letters(
        &self,
        space: u32,
        secret: &[u8; 32],
        arena: &Arena,
    ) -> Result<(Vec<Letter>, u32), StoreError> {
        let extents = self.inbox_extents(space)?;
        let mut letters = Vec::new();
        if extents.is_empty() {
            return Ok((letters, 0));
        }
        let mut outer = arena.array::<32>()?;
        inbox_keys(secret, &mut [0; 32], outer.expose_mut())?;
        let room = self.space()?;
        let mut block = Box::new([0; BLOCK_LEN]);
        let mut parcel: Option<(Head, Vec<u8>)> = None;
        let mut used = 0u32;
        while used < INBOX_BLOCKS {
            let number = room.read_sealed(&extents, used, &mut block)?;
            // Шум, чужий запис чи обірваний: далі листів немає.
            if open_inbox(secret, outer.expose(), number, &mut block).is_err() {
                break;
            }
            let Some((head, part)) = Head::decode(inbox_plain(&mut block)?) else {
                break;
            };
            let (own, body) = parcel.get_or_insert_with(|| (head, Vec::new()));
            // Слід обірваного запису, який лишився за новішим.
            if *own != head || (body.is_empty() && head.first != used) {
                break;
            }
            used = used.saturating_add(1);
            let left = to_usize(head.len).saturating_sub(body.len());
            body.extend(part.iter().take(left));
            if body.len() == to_usize(head.len) {
                let _ = unpack(body, &mut letters);
                parcel = None;
            }
        }
        Ok((letters, used))
    }

    /// Спорожнює скриньку: шум на місці перших `used` блоків. Далі — [`renew_inbox`](Self::renew_inbox).
    ///
    /// # Errors
    /// Помилка SQLite чи пристрою.
    pub fn clear_inbox(&self, space: u32, used: u32) -> Result<(), StoreError> {
        let extents = head_of(&self.inbox_extents(space)?, used);
        if extents.is_empty() {
            return Ok(());
        }
        self.space()?.erase(&extents)
    }

    /// Щілина скриньки, якою писатиме заблоковане ядро; `None` — скриньки немає. `dev` — окремий
    /// дескриптор того самого контейнера: цей закриється разом із базою. `used` — скільки блоків
    /// займає ще не прочитане: нове ляже за ним.
    ///
    /// # Errors
    /// Помилка SQLite; [`StoreError::SecMem`]; [`StoreError::Crypto`].
    pub fn slit<D: Device>(
        &self,
        space: u32,
        secret: &[u8; 32],
        dev: D,
        used: u32,
        arena: &Arena,
    ) -> Result<Option<Slit<D>>, StoreError> {
        let extents = self.inbox_extents(space)?;
        if extents.is_empty() {
            return Ok(None);
        }
        let numbers = self.space()?.numbers(&extents)?;
        let mut places = arena.buf(numbers.len().saturating_mul(8))?;
        for number in numbers {
            places.extend_from_slice(&number.to_le_bytes())?;
        }
        let mut public = [0; 32];
        let mut outer = arena.array::<32>()?;
        inbox_keys(secret, &mut public, outer.expose_mut())?;
        Ok(Some(Slit {
            dev,
            places,
            public,
            outer,
            at: used,
            broken: false,
        }))
    }

    /// Віддає місце скриньки. Рядок зникає раніше, ніж місце стає вільним (правило 10).
    pub(crate) fn drop_inbox(&self, space: u32) -> Result<(), StoreError> {
        let extents = self.inbox_extents(space)?;
        if extents.is_empty() {
            return Ok(());
        }
        let room = self.space()?;
        room.erase(&extents)?;
        self.conn
            .prepare("DELETE FROM tg_inbox WHERE space = ?1")?
            .execute([space])?;
        room.release(&extents)
    }
}

fn place(space: u32) -> Place {
    Place {
        table: Table::Inbox,
        space: space.into(),
        chat: 0,
        id: 0,
    }
}

/// Перші `n` сторінок.
fn head_of(extents: &[Extent], n: u32) -> Vec<Extent> {
    let mut left = n;
    let cut = extents.iter().map(|e| {
        let len = e.len.min(left);
        left = left.saturating_sub(len);
        Extent { len, ..*e }
    });
    cut.filter(|e| e.len > 0).collect()
}

#[cfg(test)]
#[cfg(unix)]
#[allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]
mod tests;
