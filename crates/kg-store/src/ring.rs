//! Кільце ключів, які вміють забутись (інваріант 16, `ARCHITECTURE.md` §5).
//!
//! `secure_delete` стирає рядок із бази, але не зі старих сторінок флешу: хто має їх і ключ бази,
//! прочитав би стерте. Тому вміст секретних чатів запечатано ще раз — ключем комірки кільця, а стерти
//! повідомлення означає замінити комірку. Кільце — одне на профіль і завжди однакове: ні чатів, ні
//! їхньої кількості воно не видає. Саме воно запечатане ключем, частина якого лежить у чипі
//! ([`kg_crypto::ring_kek`]): нова частина — і старого кільця вже не відкрити ніколи.
//!
//! Заміна — три кроки, і збій після будь-якого нічого не губить:
//!
//! 1. [`Database::prepare_burn`] — поруч зі старим кільцем лягає нове, під новим ключем;
//! 2. власник ключа (`kg-vault`) міняє його в чипі чи в keyring;
//! 3. [`Database::finish_burn`] — старе кільце прибрано.
//!
//! Які комірки стирати, стежать тригери бази: рядок зникає багатьма шляхами, і кожен мусив би
//! пам'ятати про ключ.

use kg_crypto::{CELL_EXTRA, CryptoError, Entropy, open_cell, ring_kek, seal_cell};
use kg_secmem::{Arena, SecretArray};
use rusqlite::{Connection, OptionalExtension, params};

use crate::chats::NO_FACE;
use crate::db::Database;
use crate::error::StoreError;

/// Комірок у кільці. Коли повідомленням із таймером своїх уже бракує, вони діляться: стерти одне тоді
/// означає перенести сусідів. Більше кільце — більше заблокованої пам'яті й записів на кожне
/// стирання: воно переписується цілком.
pub(crate) const CELLS: u16 = 512;
const KEY_LEN: usize = 32;
pub(crate) const NONCE_LEN: usize = 24;
const KEYS_LEN: usize = CELLS as usize * KEY_LEN;
const SEALED_LEN: usize = KEYS_LEN + CELL_EXTRA;
const AAD: &[u8] = b"ring";
/// Скільки комірок міняє одна заміна: менше, ніж їх у повідомлень.
const BURN_MAX: u16 = CELLS / 4;

/// Відкрите кільце. Займає 16 КіБ заблокованої пам'яті, тож відкривається на місці: другої копії
/// немає, а поруч із ключами лишаються nonce і тег.
pub struct Ring {
    own: SecretArray<SEALED_LEN>,
}

impl std::fmt::Debug for Ring {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Ring(..)")
    }
}

/// Чим відкривається кільце.
#[derive(Clone, Copy)]
pub struct RingKey<'a> {
    /// Корінь із keyring.
    pub root: &'a [u8; KEY_LEN],
    /// Частина з чипа, якщо він є.
    pub chip: Option<&'a [u8; KEY_LEN]>,
}

/// Що є в базі.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RingState {
    /// Чи бере участь чип: без нього кільця не відкрити.
    pub hard: bool,
    /// Чи обірвалась заміна.
    pub half: bool,
}

/// Що вийшло з відкриття.
#[derive(Debug)]
pub enum RingOpened {
    /// Кільце.
    Open(Ring),
    /// Ключ уже не той: чип стерто. Секретні чати втрачено.
    Lost,
    /// Без частини з чипа не відкрити, а її не дали.
    NoChip,
}

impl Ring {
    fn new(arena: &Arena) -> Result<Self, StoreError> {
        let own = arena.array()?;
        Ok(Self { own })
    }

    fn keys(&self) -> &[u8] {
        let own = self.own.expose().get(NONCE_LEN..);
        own.and_then(|own| own.get(..KEYS_LEN)).unwrap_or_default()
    }

    fn keys_mut(&mut self) -> &mut [u8] {
        let own = self.own.expose_mut().get_mut(NONCE_LEN..);
        own.and_then(|own| own.get_mut(..KEYS_LEN))
            .unwrap_or_default()
    }

    fn key(&self, cell: u16) -> Result<&[u8; KEY_LEN], StoreError> {
        let keys = self.keys().as_chunks::<KEY_LEN>().0;
        keys.get(usize::from(cell)).ok_or(StoreError::Corrupt)
    }

    fn seal(
        &self,
        key: RingKey<'_>,
        rng: &mut dyn Entropy,
        arena: &Arena,
    ) -> Result<Vec<u8>, StoreError> {
        let mut kek = arena.array::<KEY_LEN>()?;
        ring_kek(key.root, key.chip, kek.expose_mut())?;
        let mut sealed = vec![0; SEALED_LEN];
        seal_cell(kek.expose(), AAD, self.keys(), &mut sealed, rng)?;
        Ok(sealed)
    }

    fn unseal(sealed: &[u8], key: RingKey<'_>, arena: &Arena) -> Result<Option<Self>, StoreError> {
        if sealed.len() != SEALED_LEN {
            return Err(StoreError::Corrupt);
        }
        let mut ring = Self::new(arena)?;
        ring.own.expose_mut().copy_from_slice(sealed);
        let mut kek = arena.array::<KEY_LEN>()?;
        ring_kek(key.root, key.chip, kek.expose_mut())?;
        match open_cell(kek.expose(), AAD, ring.own.expose_mut()) {
            Ok(_) => Ok(Some(ring)),
            Err(CryptoError::Unauthentic) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }
}

/// Де лежить запечатане: воно не відкриється ні в іншому рядку, ні в іншій таблиці.
#[derive(Clone, Copy)]
pub(crate) struct Place {
    pub(crate) table: Table,
    pub(crate) space: i64,
    pub(crate) chat: i64,
    pub(crate) id: i64,
}

/// Таблиці із запечатаним. Число — частина формату.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Table {
    Message = 1,
    Packet = 2,
    Early = 3,
    Chat = 4,
    Inbox = 5,
}

impl Place {
    fn aad(self) -> [u8; 25] {
        let mut aad = [0; 25];
        let numbers = [self.space, self.chat, self.id];
        let (table, rest) = aad.split_at_mut(1);
        table.fill(self.table as u8);
        for (to, number) in rest.as_chunks_mut::<8>().0.iter_mut().zip(numbers) {
            *to = number.to_le_bytes();
        }
        aad
    }
}

impl Ring {
    pub(crate) fn seal_row(
        &self,
        cell: u16,
        place: Place,
        plain: &[u8],
        rng: &mut dyn Entropy,
    ) -> Result<Vec<u8>, StoreError> {
        let mut sealed = vec![0; plain.len().saturating_add(CELL_EXTRA)];
        seal_cell(self.key(cell)?, &place.aad(), plain, &mut sealed, rng)?;
        Ok(sealed)
    }

    /// Відкриває на місці.
    pub(crate) fn open_row<'a>(
        &self,
        cell: u16,
        place: Place,
        sealed: &'a mut [u8],
    ) -> Result<&'a [u8], StoreError> {
        Ok(open_cell(self.key(cell)?, &place.aad(), sealed)?)
    }
}

/// Перші комірки — чатам, решта — повідомленням. Комірку чату ділити не можна: стерти повідомлення
/// означало б забути й ключ чату.
const CHAT_CELLS: u16 = CELLS / 2;

/// Власна комірка чату чи скриньки: нічия й не мертва. `None` — таких немає: чатів забагато або стирання давно
/// не вдається.
pub(crate) fn take_chat_cell(
    conn: &Connection,
    rng: &mut dyn Entropy,
) -> Result<Option<u16>, StoreError> {
    let free = "SELECT cell FROM every WHERE cell NOT IN (SELECT cell FROM secret_dead)
        AND cell NOT IN (SELECT cell FROM tg_secret UNION ALL SELECT body FROM tg_secret
            UNION ALL SELECT cell FROM tg_inbox WHERE cell IS NOT NULL)";
    pick(conn, rng, (0, CHAT_CELLS), free)
}

/// Комірка повідомлення: вільна, а як таких уже немає — найменш зайнята. Мертва — лише коли інших
/// немає: заміна перенесе з неї живих.
pub(crate) fn take_cell(conn: &Connection, rng: &mut dyn Entropy) -> Result<u16, StoreError> {
    let free = "SELECT cell FROM ranked WHERE rank = (SELECT min(rank) FROM ranked)";
    let ranked = "users AS (SELECT cell FROM tg_message WHERE cell IS NOT NULL
             UNION ALL SELECT cell FROM tg_packet WHERE cell IS NOT NULL
             UNION ALL SELECT cell FROM tg_early),
         used AS (SELECT cell, count(*) AS n FROM users GROUP BY cell),
         ranked AS (SELECT every.cell AS cell,
                 iif(secret_dead.cell IS NULL, 0, 1 << 40) + coalesce(used.n, 0) AS rank
             FROM every LEFT JOIN used USING (cell) LEFT JOIN secret_dead USING (cell)
             WHERE coalesce(secret_dead.burning, 0) = 0)";
    let sql = format!("{ranked} {free}");
    pick(conn, rng, (CHAT_CELLS, CELLS), &sql)?.ok_or(StoreError::Unexpected)
}

/// Випадкова з тих, що назвав запит: порядок комірок не каже про порядок повідомлень.
fn pick(
    conn: &Connection,
    rng: &mut dyn Entropy,
    (first, end): (u16, u16),
    query: &str,
) -> Result<Option<u16>, StoreError> {
    let glue = if query.starts_with("SELECT") { "" } else { "," };
    let sql = format!(
        "WITH RECURSIVE every(cell) AS (SELECT {first} UNION ALL SELECT cell + 1 FROM every
             WHERE cell + 1 < {end}){glue} {query}"
    );
    let mut s = conn.prepare(&sql)?;
    let free: Vec<u16> = s.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
    let mut number = [0; 8];
    rng.fill(&mut number)?;
    let count = u64::try_from(free.len()).unwrap_or(0);
    let at = u64::from_le_bytes(number).checked_rem(count);
    let at = at.and_then(|at| usize::try_from(at).ok());
    Ok(at.and_then(|at| free.get(at).copied()))
}

impl Database {
    /// Чи є кільце.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn ring_state(&self) -> Result<Option<RingState>, StoreError> {
        let sql = "SELECT max(hard), count(*) FROM secret_ring";
        let (hard, count): (Option<bool>, u32) = self
            .conn
            .query_row(sql, [], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(hard.map(|hard| RingState {
            hard,
            half: count > 1,
        }))
    }

    /// Чи є секретні чати.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn has_secret_chats(&self) -> Result<bool, StoreError> {
        let sql = "SELECT EXISTS (SELECT 1 FROM tg_secret)";
        Ok(self.conn.query_row(sql, [], |r| r.get(0))?)
    }

    /// Нове кільце. Попереднє, якщо було, губиться разом з усім, що ним запечатано.
    ///
    /// # Errors
    /// Немає місця чи випадкових байтів; помилка SQLite.
    pub fn create_ring(
        &mut self,
        key: RingKey<'_>,
        rng: &mut dyn Entropy,
        arena: &Arena,
    ) -> Result<Ring, StoreError> {
        let mut ring = Ring::new(arena)?;
        rng.fill(ring.keys_mut())?;
        let sealed = ring.seal(key, rng, arena)?;
        let tx = self.conn.transaction()?;
        // Чати, яких уже не прочитати, лише плутали б: ні історії, ні ключа в них немає.
        tx.execute_batch(&format!(
            "DELETE FROM secret_ring;
             DELETE FROM tg_packet;
             DELETE FROM tg_early;
             DELETE FROM tg_message WHERE cell IS NOT NULL;
             DELETE FROM tg_dialog WHERE (space, chat) IN (SELECT space, chat FROM tg_secret);
             DELETE FROM tg_peer WHERE (space, id) IN (SELECT space, chat FROM tg_secret);
             DELETE FROM tg_folder_chat WHERE (space, chat) IN (SELECT space, chat FROM tg_secret);
             {NO_FACE} WHERE (space, peer) IN (SELECT space, user FROM tg_secret)
                 AND (space, peer) NOT IN (SELECT space, chat FROM tg_dialog);
             DELETE FROM tg_secret;
             UPDATE tg_inbox SET cell = NULL, sealed = NULL;
             DELETE FROM secret_dead;"
        ))?;
        put(&tx, 0, key, &sealed)?;
        tx.commit()?;
        Ok(ring)
    }

    /// Відкриває кільце й доводить до кінця обірвану заміну.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn open_ring(&mut self, key: RingKey<'_>, arena: &Arena) -> Result<RingOpened, StoreError> {
        let mut missing = false;
        for slot in [0, 1] {
            let sql = "SELECT hard, sealed FROM secret_ring WHERE slot = ?1";
            let row: Option<(bool, Vec<u8>)> = self
                .conn
                .query_row(sql, [slot], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?;
            let Some((hard, sealed)) = row else {
                continue;
            };
            if hard && key.chip.is_none() {
                missing = true;
                continue;
            }
            let chip = key.chip.filter(|_| hard);
            let Some(ring) = Ring::unseal(&sealed, RingKey { chip, ..key }, arena)? else {
                continue;
            };
            if slot == 1 {
                self.commit_burn()?;
                // Старе кільце в журналі ключем уже не відкрити, а журнал зіллє й закриття.
                let _ = self.truncate_wal();
            } else {
                self.cancel_burn()?;
            }
            return Ok(RingOpened::Open(ring));
        }
        Ok(if missing {
            RingOpened::NoChip
        } else {
            RingOpened::Lost
        })
    }

    /// Чи є що стирати.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn has_dead_cells(&self) -> Result<bool, StoreError> {
        let sql = "SELECT EXISTS (SELECT 1 FROM secret_dead)";
        Ok(self.conn.query_row(sql, [], |r| r.get(0))?)
    }

    /// Крок 1: нове кільце, у якому замість мертвих комірок — нові ключі, під ключем `key`. Доки
    /// ключ не змінено, діє старе.
    ///
    /// # Errors
    /// Помилка SQLite; немає місця чи випадкових байтів.
    pub fn prepare_burn(
        &mut self,
        ring: &Ring,
        key: RingKey<'_>,
        rng: &mut dyn Entropy,
        arena: &Arena,
    ) -> Result<Ring, StoreError> {
        let mut next = Ring::new(arena)?;
        next.keys_mut().copy_from_slice(ring.keys());
        let tx = self.conn.transaction()?;
        // Не всі разом: живим сусідам має бути куди переїхати. Решта — наступного разу.
        let dead: Vec<u16> = tx
            .prepare(
                "UPDATE secret_dead SET burning = 1 WHERE cell IN
                     (SELECT cell FROM secret_dead ORDER BY cell LIMIT ?1) RETURNING cell",
            )?
            .query_map([BURN_MAX], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        for cell in &dead {
            // Живі сусіди по комірці — під інший ключ, доки цей є.
            move_out(&tx, ring, *cell, rng)?;
            let all = next.keys_mut().as_chunks_mut::<KEY_LEN>().0;
            let own = all.get_mut(usize::from(*cell));
            rng.fill(own.ok_or(StoreError::Corrupt)?)?;
        }
        let sealed = next.seal(key, rng, arena)?;
        put(&tx, 1, key, &sealed)?;
        tx.commit()?;
        Ok(next)
    }

    /// Крок 3: ключ змінено, старе кільце вже не відкрити.
    ///
    /// # Errors
    /// Помилка SQLite; журнал не злився — [`StoreError::Unexpected`].
    pub fn finish_burn(&mut self) -> Result<(), StoreError> {
        self.commit_burn()?;
        self.truncate_wal()
    }

    fn commit_burn(&mut self) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        tx.execute_batch(
            "DELETE FROM secret_ring WHERE slot = 0 AND EXISTS
                 (SELECT 1 FROM secret_ring WHERE slot = 1);
             UPDATE secret_ring SET slot = 0;
             DELETE FROM secret_dead WHERE burning = 1;",
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Ключ лишився старим: нове кільце не потрібне, а комірки ще чекають.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn cancel_burn(&mut self) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        if tx.execute("DELETE FROM secret_ring WHERE slot = 1", [])? != 0 {
            tx.execute("UPDATE secret_dead SET burning = 0", [])?;
        }
        tx.commit()?;
        Ok(())
    }
}

fn put(conn: &Connection, slot: u8, key: RingKey<'_>, sealed: &[u8]) -> Result<(), StoreError> {
    conn.execute(
        "INSERT OR REPLACE INTO secret_ring VALUES (?1, ?2, ?3)",
        params![slot, key.chip.is_some(), sealed],
    )?;
    Ok(())
}

/// Переносить у вільні комірки все, що ще лежить у `cell`.
fn move_out(
    conn: &Connection,
    ring: &Ring,
    cell: u16,
    rng: &mut dyn Entropy,
) -> Result<(), StoreError> {
    let tables = [
        (Table::Message, "tg_message", "id"),
        (Table::Packet, "tg_packet", "number"),
        (Table::Early, "tg_early", "number"),
    ];
    for (table, name, id) in tables {
        let sql = format!("SELECT space, chat, {id}, sealed FROM {name} WHERE cell = ?1");
        let rows: Vec<(i64, i64, i64, Vec<u8>)> = conn
            .prepare(&sql)?
            .query_map([cell], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<Result<_, _>>()?;
        for (space, chat, id_, mut sealed) in rows {
            let place = Place {
                table,
                space,
                chat,
                id: id_,
            };
            let plain = ring.open_row(cell, place, &mut sealed)?;
            let to = take_cell(conn, rng)?;
            let sealed = ring.seal_row(to, place, plain, rng)?;
            let sql = format!(
                "UPDATE {name} SET cell = ?4, sealed = ?5
                 WHERE space = ?1 AND chat = ?2 AND {id} = ?3"
            );
            conn.execute(&sql, params![space, chat, id_, to, sealed])?;
        }
    }
    Ok(())
}
