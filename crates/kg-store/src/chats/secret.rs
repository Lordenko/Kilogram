//! Секретні чати: ті самі список, історія й лічильники, що й у звичайних, але вміст — під ключем
//! комірки кільця ([`crate::ring`]), а не лише під ключем бази.
//!
//! Повідомлення з таймером має свою комірку, решта ділять комірку чату. У відкритих колонках (для
//! того, хто має ключ бази) — час, номер, чиє і чи з таймером; тексту, імен файлів і цитат там немає.
//! Стан протоколу теж має свою комірку й переїжджає, щойно старий ключ чату забуто.
//!
//! Що означають стан, пакети й види, знає ядро: тут лише рядки.

use kg_crypto::{Entropy, padme};
use kg_secmem::{Arena, SecretArray};

use super::write::Writer;
use super::{
    Change, Chats, File, MediaId, NO_FACE, OptionalExtension, SqlRow, StoreError, Stored, Touched,
    message_flags, params, peer_flags,
};
use crate::ring::{NONCE_LEN, Place, Ring, Table, take_cell, take_chat_cell};

/// Міграція 5: кільце ключів ([`crate::ring`]), секретні чати й місце вхідної скриньки.
///
/// - `secret_dead.burning` — комірка, якої в наступному кільці вже немає.
/// - `tg_packet` без `sealed` — повідомлення вже стерто: повторити можна лише «видали його», а яким
///   ключем — каже `print`.
/// - Тригери кажуть, які комірки стерти. Спільну комірку чату вони не чіпають, доки чат є.
pub(crate) const MIGRATION_5: &str = "\
CREATE TABLE secret_ring (
    slot INTEGER PRIMARY KEY CHECK (slot IN (0, 1)),
    hard INTEGER NOT NULL CHECK (hard IN (0, 1)),
    sealed BLOB NOT NULL
) STRICT;
CREATE TABLE secret_dead (
    cell INTEGER PRIMARY KEY CHECK (cell BETWEEN 0 AND 511),
    burning INTEGER NOT NULL CHECK (burning IN (0, 1))
) STRICT;
CREATE TABLE tg_inbox (
    space INTEGER PRIMARY KEY,
    extents BLOB NOT NULL,
    cell INTEGER,
    sealed BLOB
) STRICT;
ALTER TABLE tg_message ADD COLUMN random INTEGER;
ALTER TABLE tg_message ADD COLUMN timer INTEGER;
ALTER TABLE tg_message ADD COLUMN cell INTEGER;
ALTER TABLE tg_message ADD COLUMN sealed BLOB;
CREATE INDEX tg_message_random ON tg_message (space, chat, random) WHERE random IS NOT NULL;
CREATE INDEX tg_message_cell ON tg_message (cell) WHERE cell IS NOT NULL;
CREATE TABLE tg_secret (
    space INTEGER NOT NULL,
    chat INTEGER NOT NULL,
    hash INTEGER NOT NULL,
    user INTEGER NOT NULL,
    own INTEGER NOT NULL CHECK (own IN (0, 1)),
    stage INTEGER NOT NULL,
    timer INTEGER NOT NULL,
    date INTEGER NOT NULL,
    next INTEGER NOT NULL,
    print BLOB NOT NULL,
    body INTEGER NOT NULL,
    cell INTEGER NOT NULL,
    sealed BLOB NOT NULL,
    read_upto INTEGER NOT NULL,
    read_at INTEGER NOT NULL,
    PRIMARY KEY (space, chat)
) STRICT, WITHOUT ROWID;
CREATE TABLE tg_goodbye (
    space INTEGER NOT NULL,
    chat INTEGER NOT NULL,
    for_all INTEGER NOT NULL CHECK (for_all IN (0, 1)),
    PRIMARY KEY (space, chat)
) STRICT, WITHOUT ROWID;
CREATE TABLE tg_packet (
    space INTEGER NOT NULL,
    chat INTEGER NOT NULL,
    number INTEGER NOT NULL,
    seen INTEGER NOT NULL,
    random INTEGER NOT NULL,
    service INTEGER NOT NULL CHECK (service IN (0, 1)),
    message INTEGER,
    sent INTEGER NOT NULL CHECK (sent IN (0, 1)),
    print INTEGER NOT NULL,
    cell INTEGER,
    sealed BLOB,
    PRIMARY KEY (space, chat, number)
) STRICT, WITHOUT ROWID;
CREATE INDEX tg_packet_cell ON tg_packet (cell) WHERE cell IS NOT NULL;
CREATE INDEX tg_packet_message ON tg_packet (space, chat, message) WHERE message IS NOT NULL;
CREATE TABLE tg_early (
    space INTEGER NOT NULL,
    chat INTEGER NOT NULL,
    number INTEGER NOT NULL,
    date INTEGER NOT NULL,
    cell INTEGER NOT NULL,
    sealed BLOB NOT NULL,
    PRIMARY KEY (space, chat, number)
) STRICT, WITHOUT ROWID;
CREATE TABLE tg_group (
    space INTEGER NOT NULL,
    version INTEGER NOT NULL,
    g INTEGER NOT NULL,
    p BLOB NOT NULL,
    PRIMARY KEY (space, version)
) STRICT, WITHOUT ROWID;
CREATE TRIGGER tg_message_gone AFTER DELETE ON tg_message WHEN OLD.cell IS NOT NULL BEGIN
    UPDATE tg_packet SET cell = NULL, sealed = NULL
        WHERE space = OLD.space AND chat = OLD.chat AND message = OLD.id;
    INSERT OR IGNORE INTO secret_dead SELECT OLD.cell, 0
        WHERE NOT EXISTS (SELECT 1 FROM tg_secret WHERE body = OLD.cell);
END;
CREATE TRIGGER tg_packet_gone AFTER DELETE ON tg_packet WHEN OLD.cell IS NOT NULL BEGIN
    INSERT OR IGNORE INTO secret_dead SELECT OLD.cell, 0
        WHERE NOT EXISTS (SELECT 1 FROM tg_secret WHERE body = OLD.cell)
            AND NOT EXISTS (SELECT 1 FROM tg_message WHERE cell = OLD.cell);
END;
CREATE TRIGGER tg_early_gone AFTER DELETE ON tg_early BEGIN
    INSERT OR IGNORE INTO secret_dead VALUES (OLD.cell, 0);
END;
CREATE TRIGGER tg_secret_gone AFTER DELETE ON tg_secret BEGIN
    INSERT OR IGNORE INTO secret_dead VALUES (OLD.cell, 0), (OLD.body, 0);
END;
CREATE TRIGGER tg_secret_moved AFTER UPDATE OF cell ON tg_secret WHEN OLD.cell <> NEW.cell BEGIN
    INSERT OR IGNORE INTO secret_dead VALUES (OLD.cell, 0);
END;
CREATE TRIGGER tg_inbox_moved AFTER UPDATE OF cell ON tg_inbox WHEN OLD.cell IS NOT NULL BEGIN
    INSERT OR IGNORE INTO secret_dead VALUES (OLD.cell, 0);
END;
CREATE TRIGGER tg_inbox_gone AFTER DELETE ON tg_inbox WHEN OLD.cell IS NOT NULL BEGIN
    INSERT OR IGNORE INTO secret_dead VALUES (OLD.cell, 0);
END;";

/// Міграція 10: файли секретних чатів. `carries` — разом із пакетом запечатано й файл, який їде з
/// ним: на що він посилається на сервері (сирий `InputEncryptedFile`), а в того, що прийшло зарано, —
/// сирий `EncryptedFile`. У відкритій колонці ці номери пережили б стерте повідомлення.
/// `tg_file.held` — файла на сервері ще немає.
pub(crate) const MIGRATION_10: &str = "\
ALTER TABLE tg_file ADD COLUMN held INTEGER NOT NULL DEFAULT 0 CHECK (held IN (0, 1));
ALTER TABLE tg_packet ADD COLUMN carries INTEGER NOT NULL DEFAULT 0 CHECK (carries IN (0, 1));
ALTER TABLE tg_early ADD COLUMN carries INTEGER NOT NULL DEFAULT 0 CHECK (carries IN (0, 1));";

/// Номери секретних чатів: сервер дає їм свої, у межах i32. Проміжок між каналами й тим, що
/// нижче за них, Telegram лишив саме для них.
const FIRST: i64 = -2_000_000_000_000;

/// Найбільший стан протоколу.
const STATE_MAX: usize = 1024;
const STATE_SEALED: usize = STATE_MAX + kg_crypto::CELL_EXTRA;
/// Коротше повідомлення доповнюється до стількох байтів.
const BODY_MIN: u64 = 128;

/// Номер чату за номером, який йому дав сервер.
#[must_use]
pub fn secret_number(id: i32) -> i64 {
    FIRST.saturating_add(id.into())
}

/// Номер від сервера; `None` — чат не секретний.
#[must_use]
pub fn secret_id(chat: i64) -> Option<i32> {
    i32::try_from(chat.checked_sub(FIRST)?).ok()
}

/// Секретний чат.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretChat {
    /// Номер.
    pub chat: i64,
    /// Право звертатись.
    pub hash: i64,
    /// Співрозмовник.
    pub user: i64,
    /// Чи створили його ми.
    pub own: bool,
    /// На якому він кроці; що це значить, знає ядро.
    pub stage: u8,
    /// Таймер нових повідомлень, секунди; 0 — немає.
    pub timer: i32,
    /// Коли з'явився.
    pub date: i32,
    /// Відбиток ключа для звірки; порожній — ключа ще немає.
    pub print: Vec<u8>,
}

/// Повідомлення секретного чату.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretMessage {
    /// Чат.
    pub chat: i64,
    /// Число, спільне для обох.
    pub random: i64,
    /// Час, Unix.
    pub date: i32,
    /// Чи своє.
    pub out: bool,
    /// Скільки секунд жити після прочитання; 0 — без таймера.
    pub timer: i32,
    /// Вид вмісту.
    pub content: u8,
    /// Текст.
    pub text: String,
    /// Його оформлення, як його записав `kg-ipc`.
    pub marks: Vec<u8>,
    /// Подробиця.
    pub detail: String,
    /// Число повідомлення, на яке це відповідь.
    pub reply: Option<i64>,
    /// [`message_flags`]. Ті, з яких видно вид, лежать разом із вмістом.
    pub flags: u32,
    /// Файл: свій номер, від'ємний, і все, що треба, щоб його прочитати. В одноразового — доки його
    /// не відкрили, а самого файла в сховищі не буває (інваріант 15).
    pub file: Option<File>,
}

/// Своє повідомлення, чий файл сервер ще не має.
#[derive(Clone, PartialEq, Eq)]
pub struct Unsent {
    /// Номер.
    pub id: i32,
    /// Число, спільне для обох.
    pub random: i64,
    /// Де файл.
    pub media: MediaId,
}

/// Надісланий пакет, якого співрозмовник ще не підтвердив.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretPacket {
    /// Чат.
    pub chat: i64,
    /// Номер у ньому.
    pub number: u32,
    /// Скільки чужих було прийнято, коли його писали.
    pub seen: u32,
    /// Число для сервера.
    pub random: i64,
    /// Чи службовий.
    pub service: bool,
    /// Відбиток ключа, яким зашифровано.
    pub print: i64,
    /// Шифротекст; `None` — повідомлення вже стерто.
    pub bytes: Option<Vec<u8>>,
    /// Файл на сервері, на який він посилається: сирий `InputEncryptedFile`.
    pub file: Option<Vec<u8>>,
}

/// Те, що прийшло зарано.
#[derive(Clone, PartialEq, Eq)]
pub struct Early {
    /// Час від сервера.
    pub date: i32,
    /// Вміст.
    pub bytes: Vec<u8>,
    /// Файл, який приїхав із ним: сирий `EncryptedFile`.
    pub file: Option<Vec<u8>>,
}

/// Чому почався відлік таймера.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Timers<'a> {
    /// Ми прочитали все до цього номера.
    ReadHere(i32),
    /// Співрозмовник прочитав усе, написане до цього часу.
    ReadThere(i32),
    /// Він назвав прочитані з наших поодинці.
    Named(&'a [i64]),
}

/// Транзакція над секретними чатами.
pub struct Secrets<'w, 't> {
    pub(super) w: &'w mut Writer<'t>,
    pub(super) ring: &'w Ring,
    pub(super) rng: &'w mut dyn Entropy,
}

/// Хто розбирає зміни секретних чатів посеред спільної транзакції.
pub type Hand<'h> = &'h mut dyn FnMut(&mut Secrets<'_, '_>, &SecretNews) -> Result<(), StoreError>;

/// Новина про секретні чати: база її не розбирає, а лише передає тому, хто знає протокол.
#[derive(Clone, PartialEq, Eq)]
pub enum SecretNews {
    /// Чат, як його бачить сервер: сирий `EncryptedChat`.
    Chat {
        /// Сирий об'єкт.
        tl: Vec<u8>,
        /// Коли.
        date: i32,
    },
    /// Прийшло повідомлення: сирий `EncryptedMessage`.
    Letter(Vec<u8>),
    /// Співрозмовник прочитав усе, написане до `upto`.
    Read {
        /// Чат.
        chat: i64,
        /// До якого часу.
        upto: i32,
        /// Коли прочитав.
        date: i32,
    },
    /// Сервер прийняв пакет.
    Sent {
        /// Чат.
        chat: i64,
        /// Номер пакета.
        number: u32,
        /// Час сервера.
        date: i32,
        /// Файл, яким він його записав: сирий `EncryptedFile`.
        file: Option<Vec<u8>>,
    },
    /// Сервер не взяв пакета й не візьме.
    Refused {
        /// Чат.
        chat: i64,
        /// Номер пакета.
        number: u32,
    },
    /// Сервер загубив вивантажений файл, перш ніж узяти пакет із ним.
    Lost {
        /// Чат.
        chat: i64,
        /// Номер пакета.
        number: u32,
    },
    /// Нашу згоду на чат сервер уже має.
    Accepted(i64),
    /// Сервер каже, що чату немає.
    Gone(i64),
    /// Група для обміну ключами: на ній створюють нові чати.
    Group {
        /// Її версія.
        version: i32,
        /// Основа.
        g: i32,
        /// Просте; порожнє — група та сама, що в базі.
        p: Vec<u8>,
        /// Випадкові байти від сервера.
        random: Vec<u8>,
    },
    /// Сервер знає, що чату більше немає: прощатись удруге не треба.
    Left(i64),
}

/// Вміст повідомлення: те, що запечатано.
#[derive(Default)]
pub(super) struct Body {
    pub(super) content: u8,
    pub(super) text: String,
    pub(super) marks: Vec<u8>,
    pub(super) detail: String,
    pub(super) reply: Option<i32>,
    pub(super) file: Option<File>,
    /// Що з одноразовим: прапорці з [`message_flags::KIND`]. У відкритій колонці вони видали б вид.
    pub(super) kind: u32,
}

const BODY_VERSION: u8 = 1;

/// Чим [`Body::kind`] позначено в запечатаному: біт поруч із тим, що каже про файл.
const KINDS: [(u8, u32); 3] = [
    (1 << 1, message_flags::ONE_TIME),
    (1 << 2, message_flags::OPENABLE),
    (1 << 3, message_flags::SPENT),
];
const HAS_FILE: u8 = 1;
/// Текст оформлено: мітки лежать останніми.
const HAS_MARKS: u8 = 1 << 4;

impl Body {
    /// Довжина видавала б, що саме стерто, тож вона округлена: Padmé, але не менше за коротку
    /// фразу.
    fn encode(&self) -> Vec<u8> {
        let mut out = vec![BODY_VERSION, self.content];
        out.extend(self.reply.unwrap_or(0).to_le_bytes());
        for text in [&self.text, &self.detail] {
            put(&mut out, text.as_bytes());
        }
        let kinds = KINDS.iter().filter(|(_, flag)| self.kind & flag != 0);
        let kinds = kinds.fold(0, |all, (bit, _)| all | bit);
        let file = if self.file.is_some() { HAS_FILE } else { 0 };
        let marks = if self.marks.is_empty() { 0 } else { HAS_MARKS };
        out.push(kinds | file | marks);
        if let Some(file) = &self.file {
            out.extend(file.id.to_le_bytes());
            put(&mut out, &file.place);
        }
        if !self.marks.is_empty() {
            put(&mut out, &self.marks);
        }
        let len = u64::try_from(out.len()).unwrap_or(u64::MAX).max(BODY_MIN);
        let len = padme(len).and_then(|len| usize::try_from(len).ok());
        out.resize(len.unwrap_or(out.len()), 0);
        out
    }

    const fn is_openable(&self) -> bool {
        self.kind & message_flags::OPENABLE != 0
    }

    /// Прапорці, про які відкрита колонка мовчить. Одноразове захищене завжди.
    pub(super) const fn flags(&self) -> u32 {
        if self.kind & message_flags::ONE_TIME == 0 {
            self.kind
        } else {
            self.kind | message_flags::PROTECTED
        }
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        let mut r = Reader(bytes);
        if r.byte()? != BODY_VERSION {
            return None;
        }
        let content = r.byte()?;
        let reply = i32::from_le_bytes(r.array()?);
        let text = String::from_utf8(r.sized()?.to_vec()).ok()?;
        let detail = String::from_utf8(r.sized()?.to_vec()).ok()?;
        let mut has = r.byte()?;
        let file = if has & HAS_FILE == 0 {
            None
        } else {
            Some(File {
                id: i64::from_le_bytes(r.array()?),
                place: r.sized()?.to_vec(),
            })
        };
        let marks = if has & HAS_MARKS == 0 {
            Vec::new()
        } else {
            Some(r.sized()?.to_vec()).filter(|marks| !marks.is_empty())?
        };
        has &= !(HAS_FILE | HAS_MARKS);
        let mut kind = 0;
        for (bit, flag) in KINDS {
            if has & bit != 0 {
                (has, kind) = (has & !bit, kind | flag);
            }
        }
        (has == 0).then_some(())?;
        r.0.iter().all(|b| *b == 0).then_some(Self {
            content,
            text,
            marks,
            detail,
            reply: (reply != 0).then_some(reply),
            file,
            kind,
        })
    }
}

fn put(out: &mut Vec<u8>, bytes: &[u8]) {
    // Текст повідомлення обрізає ядро; завеликого тут не буває.
    let bytes = bytes.get(..bytes.len().min(1 << 20)).unwrap_or_default();
    out.extend(u32::try_from(bytes.len()).unwrap_or(0).to_le_bytes());
    out.extend_from_slice(bytes);
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(head)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    fn byte(&mut self) -> Option<u8> {
        self.array::<1>().map(|[byte]| byte)
    }

    fn sized(&mut self) -> Option<&'a [u8]> {
        let len = u32::from_le_bytes(self.array()?);
        self.take(usize::try_from(len).ok()?)
    }
}

/// Свої повідомлення, чиїх файлів сервер ще не має: ?1 — простір, ?2 — [`message_flags::PENDING`].
const UNLOADED: &str = "FROM tg_file f CROSS JOIN tg_message m
        ON m.space = f.space AND m.file = f.file AND m.file IS NOT NULL
    WHERE f.space = ?1 AND f.held = 1 AND m.flags & ?2 != 0 AND NOT EXISTS (
        SELECT 1 FROM tg_packet p
        WHERE p.space = m.space AND p.chat = m.chat AND p.message = m.id)";

/// Пакет разом із файлом, який їде з ним: `довжина файла u32 ‖ файл ‖ пакет`. Без файла — сам пакет.
fn joined(file: Option<&[u8]>, bytes: &[u8]) -> Result<Vec<u8>, StoreError> {
    let Some(file) = file else {
        return Ok(bytes.to_vec());
    };
    let len = u32::try_from(file.len()).map_err(|_| StoreError::Corrupt)?;
    Ok([&len.to_le_bytes()[..], file, bytes].concat())
}

/// Навпаки: файл і пакет.
fn parted(carries: bool, plain: &[u8]) -> Result<(Option<Vec<u8>>, Vec<u8>), StoreError> {
    if !carries {
        return Ok((None, plain.to_vec()));
    }
    let parts = plain.split_first_chunk().and_then(|(len, rest)| {
        let len = usize::try_from(u32::from_le_bytes(*len)).ok()?;
        rest.split_at_checked(len)
    });
    let (file, bytes) = parts.ok_or(StoreError::Corrupt)?;
    Ok((Some(file.to_vec()), bytes.to_vec()))
}

/// Запечатаний вміст рядка.
pub(super) struct SealedBody {
    pub(super) cell: u16,
    pub(super) bytes: Vec<u8>,
}

/// Відкриває вміст повідомлення.
pub(super) fn open_body(
    ring: &Ring,
    (space, chat, id): (i64, i64, i64),
    mut sealed: SealedBody,
) -> Result<Body, StoreError> {
    let place = Place {
        table: Table::Message,
        space,
        chat,
        id,
    };
    let plain = ring.open_row(sealed.cell, place, &mut sealed.bytes)?;
    Body::decode(plain).ok_or(StoreError::Corrupt)
}

const CHAT: &str = "SELECT chat, hash, user, own, stage, timer, date, print FROM tg_secret
    WHERE space = ?1";

fn chat(r: &SqlRow<'_>) -> rusqlite::Result<SecretChat> {
    Ok(SecretChat {
        chat: r.get(0)?,
        hash: r.get(1)?,
        user: r.get(2)?,
        own: r.get(3)?,
        stage: r.get(4)?,
        timer: r.get(5)?,
        date: r.get(6)?,
        print: r.get(7)?,
    })
}

const PACKET: &str = "SELECT chat, number, seen, random, service, print, cell, sealed, carries
    FROM tg_packet WHERE space = ?1";

/// Рядок пакета: чим він запечатаний і чи їде з ним файл.
struct PacketRow {
    /// `bytes` — ще запечатане.
    packet: SecretPacket,
    cell: Option<u16>,
    carries: bool,
}

fn packet(r: &SqlRow<'_>) -> rusqlite::Result<PacketRow> {
    let packet = SecretPacket {
        chat: r.get(0)?,
        number: r.get(1)?,
        seen: r.get(2)?,
        random: r.get(3)?,
        service: r.get(4)?,
        print: r.get(5)?,
        bytes: r.get(7)?,
        file: None,
    };
    Ok(PacketRow {
        packet,
        cell: r.get(6)?,
        carries: r.get(8)?,
    })
}

impl Chats<'_> {
    /// Секретні чати акаунта.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn secrets(&self) -> Result<Vec<SecretChat>, StoreError> {
        let mut s = self.conn.prepare_cached(CHAT)?;
        let rows = s.query_map([self.space], chat)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Секретний чат; `None` — такого немає.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn secret(&self, number: i64) -> Result<Option<SecretChat>, StoreError> {
        let mut s = self.conn.prepare_cached(&format!("{CHAT} AND chat = ?2"))?;
        Ok(s.query_row([self.space, number], chat).optional()?)
    }

    /// Чи відкрито кільце: без нього секретних чатів ні прочитати, ні створити.
    #[must_use]
    pub const fn has_ring(&self) -> bool {
        self.ring.is_some()
    }

    /// Виконує `work` над секретними чатами однією транзакцією.
    ///
    /// # Errors
    /// [`StoreError::NoRing`]; помилка SQLite чи самого `work` — не записано нічого.
    pub fn with_secrets<T>(
        &mut self,
        rng: &mut dyn Entropy,
        work: impl FnOnce(&mut Secrets<'_, '_>) -> Result<T, StoreError>,
    ) -> Result<(Touched, T), StoreError> {
        let ring = self.ring.ok_or(StoreError::NoRing)?;
        let mut done = None;
        let touched = self.write(0, |w| {
            done = Some(work(&mut Secrets { w, ring, rng })?);
            Ok(())
        })?;
        Ok((touched, done.ok_or(StoreError::Unexpected)?))
    }

    /// Як [`Chats::apply`], а новини секретних чатів віддає `hand` — у тій самій транзакції: номер
    /// `qts` і те, що він приніс, інакше розійшлись би. Кільця немає — новини нікуди класти, тож
    /// `qts` і час лишаються як були: наступна синхронізація спитає про них знову.
    ///
    /// # Errors
    /// Помилка SQLite чи `hand`: не записано нічого.
    pub fn apply_with(
        &mut self,
        layer: i32,
        changes: &[Change],
        rng: &mut dyn Entropy,
        hand: Hand<'_>,
    ) -> Result<Touched, StoreError> {
        let ring = self.ring;
        self.write(layer, |w| {
            for change in super::write::in_turn(changes) {
                match (change, ring) {
                    (Change::Secret(news), Some(ring)) => {
                        hand(&mut Secrets { w, ring, rng }, news)?;
                    }
                    (Change::Secret(_), None) => {}
                    (Change::State(state), None) => w.state_but_secrets(*state)?,
                    (change, _) => w.one(change)?,
                }
            }
            Ok(())
        })
    }
}

impl Secrets<'_, '_> {
    const fn space(&self) -> i64 {
        self.w.space
    }

    const fn place(&self, table: Table, chat: i64, id: i64) -> Place {
        Place {
            table,
            space: self.space(),
            chat,
            id,
        }
    }

    fn take_cell(&mut self) -> Result<u16, StoreError> {
        take_cell(self.w.tx, self.rng)
    }

    /// Дві різні комірки нового чату: вмісту й стану. `None` — двох вільних немає.
    fn take_chat_cells(&mut self) -> Result<Option<(u16, u16)>, StoreError> {
        let Some(body) = take_chat_cell(self.w.tx, self.rng)? else {
            return Ok(None);
        };
        // Перша ще нічия, тож може випасти знову.
        for _ in 0..64 {
            let cell = take_chat_cell(self.w.tx, self.rng)?;
            if let Some(cell) = cell.filter(|cell| *cell != body) {
                return Ok(Some((body, cell)));
            }
        }
        Ok(None)
    }

    /// Усі секретні чати акаунта.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn all(&self) -> Result<Vec<SecretChat>, StoreError> {
        let mut s = self.w.tx.prepare_cached(CHAT)?;
        let rows = s.query_map([self.space()], chat)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Чат.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn find(&self, number: i64) -> Result<Option<SecretChat>, StoreError> {
        let mut s = self.w.tx.prepare_cached(&format!("{CHAT} AND chat = ?2"))?;
        Ok(s.query_row([self.space(), number], chat).optional()?)
    }

    /// Додає чат із його станом. `kind` — вид для списку. Назва — ім'я співрозмовника. `false` —
    /// чатів забагато, не додано.
    ///
    /// # Errors
    /// Помилка SQLite: зокрема такий чат уже є.
    pub fn create(&mut self, new: &SecretChat, kind: u8, state: &[u8]) -> Result<bool, StoreError> {
        let Some((body, cell)) = self.take_chat_cells()? else {
            return Ok(false);
        };
        let place = self.place(Table::Chat, new.chat, 0);
        let sealed = self.ring.seal_row(cell, place, state, self.rng)?;
        let tx = self.w.tx;
        tx.prepare_cached(
            "INSERT INTO tg_secret VALUES
             (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1, ?9, ?10, ?11, ?12, 0, 0)",
        )?
        .execute(params![
            self.space(),
            new.chat,
            new.hash,
            new.user,
            new.own,
            new.stage,
            new.timer,
            new.date,
            new.print,
            body,
            cell,
            sealed,
        ])?;
        tx.prepare_cached(
            "INSERT OR REPLACE INTO tg_peer VALUES (?1, ?2, nullif(?5, 0), ?3, coalesce(
                 (SELECT title FROM tg_peer WHERE space = ?1 AND id = ?4), ''), 0, 0, x'')",
        )?
        .execute(params![self.space(), new.chat, kind, new.user, new.hash])?;
        self.w.new_dialog(new.chat)?;
        self.changed(new.chat);
        Ok(true)
    }

    /// Рядок чату в списку чи шапка застаріли.
    fn changed(&mut self, chat: i64) {
        self.w.show_room(chat.into());
        self.w.settling.insert(chat.into());
    }

    /// Стан протоколу, як його записано.
    ///
    /// # Errors
    /// [`StoreError::Corrupt`] — чату немає; помилка SQLite; не відкрився — [`StoreError::Crypto`].
    pub fn state(&self, chat: i64, arena: &Arena) -> Result<SecretState, StoreError> {
        let sql = "SELECT cell, sealed FROM tg_secret WHERE space = ?1 AND chat = ?2";
        let row: Option<(u16, Vec<u8>)> = self
            .w
            .tx
            .prepare_cached(sql)?
            .query_row([self.space(), chat], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        let (cell, sealed) = row.ok_or(StoreError::Corrupt)?;
        let mut bytes = arena.array::<STATE_SEALED>()?;
        let own = bytes.expose_mut().get_mut(..sealed.len());
        let own = own.ok_or(StoreError::Corrupt)?;
        own.copy_from_slice(&sealed);
        let place = self.place(Table::Chat, chat, 0);
        let len = self.ring.open_row(cell, place, own)?.len();
        Ok(SecretState { bytes, len })
    }

    /// Записує новий стан. `forget` — у старому був ключ, якого більше немає: стан переїжджає в іншу
    /// комірку, а ця піде в стирання.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn save(&mut self, chat: i64, state: &[u8], forget: bool) -> Result<(), StoreError> {
        let sql = "SELECT cell FROM tg_secret WHERE space = ?1 AND chat = ?2";
        let cell: u16 = self
            .w
            .tx
            .prepare_cached(sql)?
            .query_row([self.space(), chat], |r| r.get(0))?;
        // Вільних немає, лише коли заміна кільця давно не вдається. Обірвати чат було б гірше.
        let next = if forget {
            take_chat_cell(self.w.tx, self.rng)?
        } else {
            None
        };
        let cell = next.unwrap_or(cell);
        let place = self.place(Table::Chat, chat, 0);
        let sealed = self.ring.seal_row(cell, place, state, self.rng)?;
        self.w
            .tx
            .prepare_cached(
                "UPDATE tg_secret SET cell = ?3, sealed = ?4 WHERE space = ?1 AND chat = ?2",
            )?
            .execute(params![self.space(), chat, cell, sealed])?;
        Ok(())
    }

    /// Міняє те, що видно без ключа чату. Писати можна, лише якщо `open`.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn update(&mut self, new: &SecretChat, open: bool) -> Result<(), StoreError> {
        self.w
            .tx
            .prepare_cached(
                "UPDATE tg_secret SET hash = ?3, stage = ?4, timer = ?5, print = ?6
                 WHERE space = ?1 AND chat = ?2",
            )?
            .execute(params![
                self.space(),
                new.chat,
                new.hash,
                new.stage,
                new.timer,
                new.print
            ])?;
        let flags = if open { peer_flags::WRITE } else { 0 };
        self.w
            .tx
            .prepare_cached(
                "UPDATE tg_peer SET flags = ?3, hash = nullif(?4, 0) WHERE space = ?1 AND id = ?2",
            )?
            .execute(params![self.space(), new.chat, flags, new.hash])?;
        self.changed(new.chat);
        Ok(())
    }

    /// Писати вже нікуди: пакети й стан стерто, історія лишається, ненадіслане — невдале.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn close(&mut self, closed: &SecretChat) -> Result<(), StoreError> {
        let chat = closed.chat;
        for sql in [
            "DELETE FROM tg_packet WHERE space = ?1 AND chat = ?2",
            "DELETE FROM tg_early WHERE space = ?1 AND chat = ?2",
        ] {
            self.w.tx.execute(sql, [self.space(), chat])?;
        }
        self.save(chat, &[], true)?;
        self.update(closed, false)?;
        let (from, to) = (message_flags::PENDING, message_flags::FAILED);
        self.mark(chat, "flags & ?3 != 0", from, from, to)
    }

    /// Прибирає чат разом з історією.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn forget(&mut self, chat: i64) -> Result<(), StoreError> {
        // Картинка людини, з якою більше немає жодного чату, казала б, що він був.
        let face = format!(
            "{NO_FACE} WHERE space = ?1
                 AND peer = (SELECT user FROM tg_secret WHERE space = ?1 AND chat = ?2)
                 AND NOT EXISTS (SELECT 1 FROM tg_dialog d
                     WHERE d.space = ?1 AND d.chat = tg_face.peer)
                 AND NOT EXISTS (SELECT 1 FROM tg_secret s
                     WHERE s.space = ?1 AND s.user = tg_face.peer AND s.chat != ?2)"
        );
        for sql in [
            face.as_str(),
            "DELETE FROM tg_packet WHERE space = ?1 AND chat = ?2",
            "DELETE FROM tg_early WHERE space = ?1 AND chat = ?2",
            "DELETE FROM tg_message WHERE space = ?1 AND chat = ?2",
            "DELETE FROM tg_secret WHERE space = ?1 AND chat = ?2",
            "DELETE FROM tg_dialog WHERE space = ?1 AND chat = ?2",
            "DELETE FROM tg_folder_chat WHERE space = ?1 AND chat = ?2",
            "DELETE FROM tg_peer WHERE space = ?1 AND id = ?2",
        ] {
            self.w.tx.execute(sql, [self.space(), chat])?;
        }
        self.w.touched.forgotten.insert(Some(chat));
        self.w.touched.list = true;
        Ok(())
    }

    /// Додає повідомлення в кінець чату. Повертає його номер.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn add(&mut self, m: &SecretMessage) -> Result<i32, StoreError> {
        let sql = "UPDATE tg_secret SET next = next + 1 WHERE space = ?1 AND chat = ?2
                   RETURNING next - 1, body";
        let (id, body): (i32, u16) = self
            .w
            .tx
            .prepare_cached(sql)?
            .query_row([self.space(), m.chat], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let cell = if m.timer > 0 { self.take_cell()? } else { body };
        let reply = match m.reply {
            Some(random) => self.by_random(m.chat, random)?,
            None => None,
        };
        let plain = Body {
            content: m.content,
            text: m.text.clone(),
            marks: m.marks.clone(),
            detail: m.detail.clone(),
            reply,
            file: m.file.clone(),
            kind: m.flags & message_flags::KIND,
        };
        let place = self.place(Table::Message, m.chat, id.into());
        let sealed = self.ring.seal_row(cell, place, &plain.encode(), self.rng)?;
        // Захищеним без файла буває лише одноразове: разом вони видали б його (`AUDIT.md` S83).
        let open = m.flags & !(message_flags::KIND | plain.flags());
        let sender = "(SELECT iif(?6, 0, user) FROM tg_secret WHERE space = ?1 AND chat = ?2)";
        let sql = format!(
            "INSERT INTO tg_message (space, chat, id, date, sender, out, content, text, detail,
                 quote, edited, flags, joined, layer, tl, random, timer, cell, sealed, file)
             VALUES (?1, ?2, ?3, ?4, {sender}, ?6, 0, '', '', '', 0, ?7, 1, 0, x'', ?5, ?8, ?9,
                 ?10, ?11)"
        );
        self.w.tx.prepare_cached(&sql)?.execute(params![
            self.space(),
            m.chat,
            id,
            m.date,
            m.random,
            m.out,
            open,
            (m.timer > 0).then_some(m.timer),
            cell,
            sealed,
            // Файла одноразового в сховищі не буває, а порожня колонка не каже й про нього.
            m.file
                .as_ref()
                .filter(|_| m.flags & message_flags::ONE_TIME == 0)
                .map(|file| file.id),
        ])?;
        self.w.touch(m.chat, id);
        self.w.update("top = ?3", m.chat, id)?;
        if !m.out {
            let unread = self.w.known(m.chat)?.map_or(0, |known| known.unread);
            self.w.set_unread(m.chat, unread.saturating_add(1))?;
            let ring = self.w.touched.rings.entry(m.chat.into()).or_default();
            ring.loud = true;
        }
        Ok(id)
    }

    fn body(&self, chat: i64, id: i32) -> Result<Option<(u16, Body)>, StoreError> {
        let sql = "SELECT cell, sealed FROM tg_message
                   WHERE space = ?1 AND chat = ?2 AND id = ?3 AND cell IS NOT NULL";
        let mut s = self.w.tx.prepare_cached(sql)?;
        let row = s.query_row(params![self.space(), chat, id], |r| {
            Ok(SealedBody {
                cell: r.get(0)?,
                bytes: r.get(1)?,
            })
        });
        let Some(sealed) = row.optional()? else {
            return Ok(None);
        };
        let cell = sealed.cell;
        let body = open_body(self.ring, (self.space(), chat, id.into()), sealed)?;
        Ok(Some((cell, body)))
    }

    /// Повідомлення цілком: щоб надіслати його файл чи надіслати ще раз.
    ///
    /// # Errors
    /// Помилка SQLite; не відкрилось — [`StoreError::Crypto`].
    pub fn message(&self, chat: i64, id: i32) -> Result<Option<SecretMessage>, StoreError> {
        let Some((_, body)) = self.body(chat, id)? else {
            return Ok(None);
        };
        let reply = match body.reply {
            Some(id) => self.random(chat, id)?,
            None => None,
        };
        let flags = body.flags();
        let sql = "SELECT random, date, out, timer, flags FROM tg_message
                   WHERE space = ?1 AND chat = ?2 AND id = ?3";
        let mut s = self.w.tx.prepare_cached(sql)?;
        let message = s.query_row(params![self.space(), chat, id], |r| {
            Ok(SecretMessage {
                chat,
                random: r.get(0)?,
                date: r.get(1)?,
                out: r.get(2)?,
                timer: r.get::<_, Option<i32>>(3)?.unwrap_or(0),
                content: body.content,
                text: body.text,
                marks: body.marks,
                detail: body.detail,
                reply,
                flags: r.get::<_, u32>(4)? | flags,
                file: body.file,
            })
        })?;
        Ok(Some(message))
    }

    /// Записує, де файл повідомлення тепер. Комірка лишається та сама.
    ///
    /// # Errors
    /// Помилка SQLite; повідомлення з файлом немає — [`StoreError::Corrupt`].
    pub fn set_place(&mut self, chat: i64, id: i32, place: Vec<u8>) -> Result<(), StoreError> {
        let (cell, mut body) = self.body(chat, id)?.ok_or(StoreError::Corrupt)?;
        body.file.as_mut().ok_or(StoreError::Corrupt)?.place = place;
        let at = self.place(Table::Message, chat, id.into());
        let sealed = self.ring.seal_row(cell, at, &body.encode(), self.rng)?;
        let sql = "UPDATE tg_message SET sealed = ?4 WHERE space = ?1 AND chat = ?2 AND id = ?3";
        let mut s = self.w.tx.prepare_cached(sql)?;
        s.execute(params![self.space(), chat, id, sealed])?;
        self.w.touch(chat, id);
        Ok(())
    }

    /// Одноразове зараз покажуть. Ключ до нього зникає разом зі своєю коміркою, а таймер іде від
    /// `seen` — миті, коли його побачать усе: відео ще мусить дограти. Повертає число, спільне для
    /// обох; `None` — відкривати нічого.
    ///
    /// # Errors
    /// Помилка SQLite; не відкрилось — [`StoreError::Crypto`].
    pub fn open_once(&mut self, chat: i64, id: i32, seen: i32) -> Result<Option<i64>, StoreError> {
        let opened = self.body(chat, id)?;
        let Some((old, body)) = opened.filter(|(_, body)| body.is_openable()) else {
            return Ok(None);
        };
        // Стара комірка — у смертники, ще до того, як брати нову: тригери бачать лише зниклі рядки.
        let sql = "INSERT OR IGNORE INTO secret_dead SELECT ?1, 0
                   WHERE NOT EXISTS (SELECT 1 FROM tg_secret WHERE body = ?1)";
        self.w.tx.execute(sql, [old])?;
        let cell = self.take_cell()?;
        let spent = Body {
            kind: message_flags::ONE_TIME | message_flags::SPENT,
            file: None,
            ..body
        };
        let at = self.place(Table::Message, chat, id.into());
        let sealed = self.ring.seal_row(cell, at, &spent.encode(), self.rng)?;
        let sql = "UPDATE tg_message SET cell = ?4, sealed = ?5,
                 expires = min(2147483647, ?6 + timer)
             WHERE space = ?1 AND chat = ?2 AND id = ?3 RETURNING random";
        let mut s = self.w.tx.prepare_cached(sql)?;
        let row = params![self.space(), chat, id, cell, sealed, seen];
        let random = s.query_row(row, |r| r.get(0))?;
        self.w.touch(chat, id);
        Ok(Some(random))
    }

    /// Чужі повідомлення до `upto`, прочитати які досить, щоб почався відлік. Одноразове, якого ще
    /// не відкрили, чекає: інакше воно зникло б непобаченим.
    fn read_by(&self, chat: i64, upto: i32) -> Result<Vec<i64>, StoreError> {
        let sql = "SELECT id FROM tg_message
                   WHERE space = ?1 AND chat = ?2 AND out = 0 AND id <= ?3
                       AND timer IS NOT NULL AND expires IS NULL";
        let mut s = self.w.tx.prepare_cached(sql)?;
        let rows = s.query_map(params![self.space(), chat, upto], |r| r.get(0))?;
        let mut read = Vec::new();
        for id in rows {
            let id: i32 = id?;
            let waits = match self.body(chat, id) {
                Ok(body) => body.is_some_and(|(_, body)| body.is_openable()),
                // Зіпсованого не відкриє ніхто: хай іде за таймером.
                Err(StoreError::Crypto(_) | StoreError::Corrupt) => false,
                Err(error) => return Err(error),
            };
            if !waits {
                read.push(id.into());
            }
        }
        Ok(read)
    }

    /// Файл `file` — це `stored`, і на сервері його ще немає.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn hold_file(&mut self, file: i64, stored: Stored, now: i32) -> Result<(), StoreError> {
        let size = i64::try_from(stored.size).unwrap_or(i64::MAX);
        let sql = "INSERT INTO tg_file (space, file, media, size, used, held)
                   VALUES (?1, ?2, ?3, ?4, ?5, 1)";
        let mut s = self.w.tx.prepare_cached(sql)?;
        s.execute(params![
            self.space(),
            file,
            stored.media.get(),
            size,
            super::files::day(now)
        ])?;
        Ok(())
    }

    /// Файл доведеться вивантажити знову: доти його не забути. `false` — тут його вже немає.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn hold_again(&mut self, file: i64) -> Result<bool, StoreError> {
        let sql = "UPDATE tg_file SET held = 1 WHERE space = ?1 AND file = ?2";
        Ok(self.w.tx.execute(sql, [self.space(), file])? != 0)
    }

    /// Повідомлення чату, чиї файли ще не вивантажено: пакета в них немає, бо в ньому мусить бути
    /// файл на сервері. Від найстарішого.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn unloaded(&self, chat: i64) -> Result<Vec<Unsent>, StoreError> {
        let sql =
            format!("SELECT m.id, m.random, f.media {UNLOADED} AND m.chat = ?3 ORDER BY m.id");
        let mut s = self.w.tx.prepare_cached(&sql)?;
        let rows = s.query_map(params![self.space(), message_flags::PENDING, chat], |r| {
            Ok(Unsent {
                id: r.get(0)?,
                random: r.get(1)?,
                media: MediaId::from_raw(r.get(2)?),
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Файл повідомлення не вивантажився і вже не вивантажиться.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn not_loaded(&mut self, chat: i64, id: i32) -> Result<(), StoreError> {
        let (from, to) = (message_flags::PENDING, message_flags::FAILED);
        self.mark(
            chat,
            "id = ?3 AND flags & ?4 != 0",
            id.unsigned_abs(),
            from,
            to,
        )
    }

    /// Номер повідомлення за числом, спільним для обох.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn by_random(&self, chat: i64, random: i64) -> Result<Option<i32>, StoreError> {
        let sql = "SELECT id FROM tg_message WHERE space = ?1 AND chat = ?2 AND random = ?3";
        let mut s = self.w.tx.prepare_cached(sql)?;
        let row = s.query_row([self.space(), chat, random], |r| r.get(0));
        Ok(row.optional()?)
    }

    /// Числа повідомлень за номерами: співрозмовник знає лише їх.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn random(&self, chat: i64, id: i32) -> Result<Option<i64>, StoreError> {
        let sql = "SELECT random FROM tg_message WHERE space = ?1 AND chat = ?2 AND id = ?3";
        let mut s = self.w.tx.prepare_cached(sql)?;
        let row = s.query_row(params![self.space(), chat, id], |r| r.get(0));
        Ok(row.optional()?.flatten())
    }

    /// Ми прочитали все до `upto`: відлік таймерів — у тій самій транзакції, інакше після збою
    /// прочитане лишилось би без нього назавжди. Повертає час, до якого прочитано, — сервер рахує
    /// ним; `None` — нового немає.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn read(&mut self, chat: i64, upto: i32, now: i32) -> Result<Option<i32>, StoreError> {
        let fresh = self.w.read_here(chat.into(), upto)?;
        self.start_timers(chat, Timers::ReadHere(upto), now)?;
        if fresh {
            self.date(chat, upto)
        } else {
            Ok(None)
        }
    }

    /// Час останнього чужого повідомлення з номером не більше за `upto`.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn date(&self, chat: i64, upto: i32) -> Result<Option<i32>, StoreError> {
        let sql = "SELECT max(date) FROM tg_message
                   WHERE space = ?1 AND chat = ?2 AND id <= ?3 AND out = 0";
        let mut s = self.w.tx.prepare_cached(sql)?;
        Ok(s.query_row(params![self.space(), chat, upto], |r| r.get(0))?)
    }

    /// Видаляє повідомлення.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn delete(&mut self, chat: i64, randoms: &[i64]) -> Result<(), StoreError> {
        for random in randoms {
            if let Some(id) = self.by_random(chat, *random)? {
                self.w.remove(chat, id)?;
            }
        }
        Ok(())
    }

    /// Видаляє всю історію, а чат лишає.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn clear(&mut self, chat: i64) -> Result<(), StoreError> {
        self.w.forget(Some(chat))?;
        self.w
            .tx
            .prepare_cached(
                "UPDATE tg_dialog SET top = 0, unread = 0, marked = 0
                 WHERE space = ?1 AND chat = ?2",
            )?
            .execute([self.space(), chat])?;
        self.changed(chat);
        Ok(())
    }

    /// Кладе пакет: він чекає, доки співрозмовник його підтвердить. `message` — номер повідомлення,
    /// яке в ньому; комірка в них спільна. Службовий має свою: він називає повідомлення, які
    /// відкрили чи стерли, а комірка чату живе, доки живе чат.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn keep_packet(
        &mut self,
        packet: &SecretPacket,
        message: Option<i32>,
    ) -> Result<(), StoreError> {
        let sql = "SELECT cell FROM tg_message
                   WHERE space = ?1 AND chat = ?2 AND id = ?3 AND cell IS NOT NULL";
        let row = params![self.space(), packet.chat, message];
        let own = self.w.tx.prepare_cached(sql)?.query_row(row, |r| r.get(0));
        let cell: u16 = match own.optional()? {
            Some(cell) => cell,
            None => self.take_cell()?,
        };
        let place = self.place(Table::Packet, packet.chat, packet.number.into());
        let file = packet.file.as_deref();
        let plain = packet.bytes.as_deref().map(|bytes| joined(file, bytes));
        let plain = plain.transpose()?;
        let sealed = plain.map(|plain| self.ring.seal_row(cell, place, &plain, self.rng));
        let sealed = sealed.transpose()?;
        self.w
            .tx
            .prepare_cached(
                "INSERT INTO tg_packet
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, ?8, ?9, ?10, ?11)",
            )?
            .execute(params![
                self.space(),
                packet.chat,
                packet.number,
                packet.seen,
                packet.random,
                packet.service,
                message,
                packet.print,
                sealed.is_some().then_some(cell),
                sealed,
                file.is_some(),
            ])?;
        Ok(())
    }

    fn open_packet(&self, row: PacketRow) -> Result<SecretPacket, StoreError> {
        let PacketRow {
            mut packet,
            cell,
            carries,
        } = row;
        if let (Some(cell), Some(mut sealed)) = (cell, packet.bytes.take()) {
            let place = self.place(Table::Packet, packet.chat, packet.number.into());
            let plain = self.ring.open_row(cell, place, &mut sealed)?;
            let (file, bytes) = parted(carries, plain)?;
            (packet.file, packet.bytes) = (file, Some(bytes));
        }
        Ok(packet)
    }

    /// Файл пакета вже на сервері: далі пакет посилається на нього.
    fn move_file(&mut self, chat: i64, number: u32, file: &[u8]) -> Result<(), StoreError> {
        let sql = format!("{PACKET} AND chat = ?2 AND number = ?3 AND carries = 1");
        let row = {
            let mut s = self.w.tx.prepare_cached(&sql)?;
            s.query_row(params![self.space(), chat, number], packet)
                .optional()?
        };
        let Some((row, cell)) = row.and_then(|row| row.cell.map(|cell| (row, cell))) else {
            return Ok(());
        };
        let bytes = self.open_packet(row)?.bytes.ok_or(StoreError::Corrupt)?;
        let place = self.place(Table::Packet, chat, number.into());
        let plain = joined(Some(file), &bytes)?;
        let sealed = self.ring.seal_row(cell, place, &plain, self.rng)?;
        let sql = "UPDATE tg_packet SET sealed = ?4 WHERE space = ?1 AND chat = ?2 AND number = ?3";
        let mut s = self.w.tx.prepare_cached(sql)?;
        s.execute(params![self.space(), chat, number, sealed])?;
        Ok(())
    }

    /// Пакети з номера по номер, обидва включно, від меншого.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn packets(&self, chat: i64, from: u32, to: u32) -> Result<Vec<SecretPacket>, StoreError> {
        let sql = format!("{PACKET} AND chat = ?2 AND number BETWEEN ?3 AND ?4 ORDER BY number");
        let mut s = self.w.tx.prepare_cached(&sql)?;
        let rows = s.query_map(params![self.space(), chat, from, to], packet)?;
        rows.map(|row| self.open_packet(row?)).collect()
    }

    /// Те саме, а надіслане знову стає ненадісланим: інакше про повтор, обірваний блокуванням,
    /// ніхто б не згадав.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn resend(
        &mut self,
        chat: i64,
        from: u32,
        to: u32,
    ) -> Result<Vec<SecretPacket>, StoreError> {
        let sql = "UPDATE tg_packet SET sent = 0
                   WHERE space = ?1 AND chat = ?2 AND number BETWEEN ?3 AND ?4";
        let mut s = self.w.tx.prepare_cached(sql)?;
        s.execute(params![self.space(), chat, from, to])?;
        self.packets(chat, from, to)
    }

    /// Усе, чого сервер ще не прийняв, — у порядку номерів.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn unsent(&self, chat: i64) -> Result<Vec<SecretPacket>, StoreError> {
        let sql = format!("{PACKET} AND chat = ?2 AND sent = 0 ORDER BY number");
        let mut s = self.w.tx.prepare_cached(&sql)?;
        let rows = s.query_map([self.space(), chat], packet)?;
        rows.map(|row| self.open_packet(row?)).collect()
    }

    /// Сервер прийняв пакет: повідомлення в ньому надіслано, і час у нього — серверний. `None` —
    /// сервер узяв його ще минулого разу й часу не назвав: лишається той, коли написали. `file` — чим
    /// файл став на сервері: повтор пакета посилається вже на нього. Повертає номер повідомлення.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn sent(
        &mut self,
        chat: i64,
        number: u32,
        date: Option<i32>,
        file: Option<&[u8]>,
    ) -> Result<Option<i32>, StoreError> {
        let sql = "UPDATE tg_packet SET sent = 1
                   WHERE space = ?1 AND chat = ?2 AND number = ?3 RETURNING message";
        let mut s = self.w.tx.prepare_cached(sql)?;
        let row = s.query_row(params![self.space(), chat, number], |r| {
            r.get::<_, Option<i32>>(0)
        });
        let Some(message) = row.optional()?.flatten() else {
            return Ok(None);
        };
        if let Some(file) = file {
            self.move_file(chat, number, file)?;
        }
        // Навіть коли сервер не сказав, де файл: вивантажувати його вже не доведеться, а лежати поза
        // межею кешу довіку він не може.
        let sql = "UPDATE tg_file SET held = 0 WHERE space = ?1 AND file = (
                       SELECT file FROM tg_message WHERE space = ?1 AND chat = ?2 AND id = ?3)";
        let mut s = self.w.tx.prepare_cached(sql)?;
        s.execute(params![self.space(), chat, message])?;
        let sql = "UPDATE tg_message SET date = coalesce(?4, date), flags = flags & ~?5
                   WHERE space = ?1 AND chat = ?2 AND id = ?3 AND flags & ?5 != 0";
        let pending = message_flags::PENDING;
        let done = self.w.tx.prepare_cached(sql)?.execute(params![
            self.space(),
            chat,
            message,
            date,
            pending
        ])?;
        if done != 0 {
            self.w.touch(chat, message);
            self.read_again(chat)?;
        }
        Ok(Some(message))
    }

    /// Співрозмовник прочитав усе, написане до `upto`; `at` — коли. Про своє повідомлення, на яке
    /// сервер ще не відповів, це теж може бути, тож межа лишається в чаті: таймер піде, щойно
    /// з'ясується, що воно дійшло.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn read_there(&mut self, chat: i64, upto: i32, at: i32) -> Result<(), StoreError> {
        let sql = "UPDATE tg_secret SET read_upto = ?3, read_at = ?4
                   WHERE space = ?1 AND chat = ?2 AND read_upto < ?3";
        let mut s = self.w.tx.prepare_cached(sql)?;
        s.execute(params![self.space(), chat, upto, at])?;
        self.read_again(chat)
    }

    /// Те саме — від збереженої межі.
    fn read_again(&mut self, chat: i64) -> Result<(), StoreError> {
        let sql = "SELECT read_upto, read_at FROM tg_secret
                   WHERE space = ?1 AND chat = ?2 AND read_upto > 0";
        let mut s = self.w.tx.prepare_cached(sql)?;
        let read = s.query_row([self.space(), chat], |r| Ok((r.get(0)?, r.get(1)?)));
        let Some((upto, at)) = read.optional()? else {
            return Ok(());
        };
        let last = self.last_before(chat, upto)?;
        if last > 0 {
            self.change(&Change::ReadOut { chat, upto: last })?;
        }
        self.start_timers(chat, Timers::ReadThere(upto), at)?;
        Ok(())
    }

    /// Сказати серверу, що чату більше немає, — і не забути, доки він не відповість: чату в базі
    /// вже може й не бути. `for_all` — прибрати історію й у співрозмовника.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn say_goodbye(&mut self, chat: i64, for_all: bool) -> Result<(), StoreError> {
        let sql = "INSERT INTO tg_goodbye VALUES (?1, ?2, ?3)
                   ON CONFLICT DO UPDATE SET for_all = max(for_all, excluded.for_all)";
        let mut s = self.w.tx.prepare_cached(sql)?;
        s.execute(params![self.space(), chat, for_all])?;
        Ok(())
    }

    /// Сервер знає.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn goodbye_said(&mut self, chat: i64) -> Result<(), StoreError> {
        let sql = "DELETE FROM tg_goodbye WHERE space = ?1 AND chat = ?2";
        self.w.tx.execute(sql, [self.space(), chat])?;
        Ok(())
    }

    /// З ким сервер ще не попрощався: чат і чи прибрати історію в обох.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn goodbyes(&self) -> Result<Vec<(i64, bool)>, StoreError> {
        let sql = "SELECT chat, for_all FROM tg_goodbye WHERE space = ?1";
        let mut s = self.w.tx.prepare_cached(sql)?;
        let rows = s.query_map([self.space()], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Сервер пакета не взяв: повідомлення в ньому невдале, а сам він лишається порожнім — під цим
    /// номером має піти хоч щось. `again` — повідомлення ще чекає й колись піде іншим пакетом, уже
    /// з цим числом: старе лишилось за порожнім. `None` — повідомлення в пакеті немає.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn refused(
        &mut self,
        chat: i64,
        number: u32,
        again: Option<i64>,
    ) -> Result<Option<SecretPacket>, StoreError> {
        let Some(message) = self.carried(chat, number)? else {
            return Ok(None);
        };
        let sql = format!("{PACKET} AND chat = ?2 AND number = ?3");
        let mut packet = {
            let mut s = self.w.tx.prepare_cached(&sql)?;
            s.query_row(params![self.space(), chat, number], packet)?
                .packet
        };
        packet.bytes = None;
        let (mut from, mut to) = (message_flags::PENDING, message_flags::FAILED);
        if let Some(random) = again {
            (from, to) = (to, from);
            let sql = "UPDATE tg_message SET random = ?4
                       WHERE space = ?1 AND chat = ?2 AND id = ?3";
            let mut s = self.w.tx.prepare_cached(sql)?;
            s.execute(params![self.space(), chat, message, random])?;
        }
        self.mark(chat, "id = ?3", message.unsigned_abs(), from, to)?;
        let sql = "UPDATE tg_packet SET cell = NULL, sealed = NULL, message = NULL
                   WHERE space = ?1 AND chat = ?2 AND number = ?3";
        let mut s = self.w.tx.prepare_cached(sql)?;
        s.execute(params![self.space(), chat, number])?;
        Ok(Some(packet))
    }

    /// Яке повідомлення несе пакет.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn carried(&self, chat: i64, number: u32) -> Result<Option<i32>, StoreError> {
        let sql = "SELECT message FROM tg_packet
                   WHERE space = ?1 AND chat = ?2 AND number = ?3 AND message IS NOT NULL";
        let mut s = self.w.tx.prepare_cached(sql)?;
        let row = s.query_row(params![self.space(), chat, number], |r| r.get(0));
        Ok(row.optional()?)
    }

    /// Пакет повідомлення `id`, якого сервер ще не взяв, — без вмісту.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn waiting(&self, chat: i64, id: i32) -> Result<Option<SecretPacket>, StoreError> {
        let sql = format!("{PACKET} AND chat = ?2 AND message = ?3 AND sent = 0");
        let mut s = self.w.tx.prepare_cached(&sql)?;
        let row = s.query_row(params![self.space(), chat, id], packet);
        Ok(row.optional()?.map(|row| SecretPacket {
            bytes: None,
            ..row.packet
        }))
    }

    /// Повідомлення, чиїх пакетів сервер ще не взяв.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn all_waiting(&self, chat: i64) -> Result<Vec<i32>, StoreError> {
        let sql = "SELECT message FROM tg_packet WHERE space = ?1 AND chat = ?2 AND sent = 0
                       AND message IS NOT NULL ORDER BY number";
        let mut s = self.w.tx.prepare_cached(sql)?;
        let rows = s.query_map([self.space(), chat], |r| r.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Чи це службовий рядок: співрозмовник про нього не знає.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn is_own_note(&self, chat: i64, id: i32) -> Result<bool, StoreError> {
        let sql = "SELECT EXISTS (SELECT 1 FROM tg_message
                       WHERE space = ?1 AND chat = ?2 AND id = ?3 AND flags & ?4 != 0)";
        let mut s = self.w.tx.prepare_cached(sql)?;
        let service = message_flags::SERVICE;
        Ok(s.query_row(params![self.space(), chat, id, service], |r| r.get(0))?)
    }

    /// Скільки своїх повідомлень сервер ще не взяв, у всіх чатах разом.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn count_waiting(&self) -> Result<u32, StoreError> {
        let sql = format!(
            "SELECT (SELECT count(*) {UNLOADED}) + (SELECT count(*) FROM tg_packet
                 WHERE space = ?1 AND sent = 0 AND message IS NOT NULL)"
        );
        let mut s = self.w.tx.prepare_cached(&sql)?;
        let pending = message_flags::PENDING;
        Ok(s.query_row(params![self.space(), pending], |r| r.get(0))?)
    }

    /// Співрозмовник бачив усе до `count`-го: повторювати це вже не доведеться. Отже, воно й
    /// надіслане, навіть якщо відповідь сервера загубилась.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn seen(&mut self, chat: i64, count: u32) -> Result<(), StoreError> {
        let delivered = "flags & ?4 != 0 AND id IN (SELECT message FROM tg_packet
             WHERE space = ?1 AND chat = ?2 AND number < ?3 AND message IS NOT NULL)";
        self.mark(chat, delivered, count, message_flags::PENDING, 0)?;
        self.read_again(chat)?;
        // Пакетів не стане, тож відповідь сервера про ці файли вже нічого не скаже.
        let sql = "UPDATE tg_file SET held = 0 WHERE space = ?1 AND held = 1 AND file IN (
                       SELECT m.file FROM tg_packet p JOIN tg_message m
                           ON m.space = p.space AND m.chat = p.chat AND m.id = p.message
                       WHERE p.space = ?1 AND p.chat = ?2 AND p.number < ?3)";
        let mut s = self.w.tx.prepare_cached(sql)?;
        s.execute(params![self.space(), chat, count])?;
        let sql = "DELETE FROM tg_packet WHERE space = ?1 AND chat = ?2 AND number < ?3";
        let mut s = self.w.tx.prepare_cached(sql)?;
        s.execute(params![self.space(), chat, count])?;
        Ok(())
    }

    /// Прийшло зарано: чекає своєї черги. Перше під цим номером лишається.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn keep_early(&mut self, chat: i64, number: u32, early: &Early) -> Result<(), StoreError> {
        let sql = "SELECT EXISTS (SELECT 1 FROM tg_early
                       WHERE space = ?1 AND chat = ?2 AND number = ?3)";
        let place = params![self.space(), chat, number];
        let mut s = self.w.tx.prepare_cached(sql)?;
        if s.query_row(place, |r| r.get::<_, bool>(0))? {
            return Ok(());
        }
        // Своя комірка: чи з таймером воно, поки не видно.
        let cell = self.take_cell()?;
        let place = self.place(Table::Early, chat, number.into());
        let file = early.file.as_deref();
        let plain = joined(file, &early.bytes)?;
        let sealed = self.ring.seal_row(cell, place, &plain, self.rng)?;
        let sql = "INSERT INTO tg_early VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)";
        let mut s = self.w.tx.prepare_cached(sql)?;
        s.execute(params![
            self.space(),
            chat,
            number,
            early.date,
            cell,
            sealed,
            file.is_some(),
        ])?;
        Ok(())
    }

    /// Забирає те, що чекало під цим номером: коли прийшло й саме воно. Старіше вже не потрібне:
    /// його дослали ще раз.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn take_early(&mut self, chat: i64, number: u32) -> Result<Option<Early>, StoreError> {
        let sql = "DELETE FROM tg_early WHERE space = ?1 AND chat = ?2 AND number < ?3";
        let mut s = self.w.tx.prepare_cached(sql)?;
        s.execute(params![self.space(), chat, number])?;
        let sql = "DELETE FROM tg_early WHERE space = ?1 AND chat = ?2 AND number = ?3
                   RETURNING date, cell, sealed, carries";
        let mut s = self.w.tx.prepare_cached(sql)?;
        let row = s.query_row(params![self.space(), chat, number], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get::<_, Vec<u8>>(2)?, r.get(3)?))
        });
        let Some((date, cell, mut sealed, carries)) = row.optional()? else {
            return Ok(None);
        };
        let place = self.place(Table::Early, chat, number.into());
        let (file, bytes) = parted(carries, self.ring.open_row(cell, place, &mut sealed)?)?;
        Ok(Some(Early { date, bytes, file }))
    }

    /// Починає відлік: з `date` кожному з таймером лишилось жити стільки, скільки в ньому.
    /// Повертає числа тих, чий відлік почався саме зараз.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn start_timers(
        &mut self,
        chat: i64,
        which: Timers<'_>,
        date: i32,
    ) -> Result<Vec<i64>, StoreError> {
        let mut started = Vec::new();
        let (filter, values): (&str, Vec<i64>) = match which {
            Timers::ReadHere(upto) => ("out = 0 AND id = ?4", self.read_by(chat, upto)?),
            Timers::ReadThere(upto) => ("out = 1 AND date <= ?4", vec![upto.into()]),
            Timers::Named(randoms) => ("out = 1 AND random = ?4", randoms.to_vec()),
        };
        let sql = format!(
            "UPDATE tg_message SET expires = min(2147483647, ?3 + timer)
             WHERE space = ?1 AND chat = ?2 AND timer IS NOT NULL AND expires IS NULL
                 AND flags & {pending} = 0 AND {filter}
             RETURNING id, random",
            pending = message_flags::PENDING | message_flags::FAILED,
        );
        for value in values {
            let mut s = self.w.tx.prepare_cached(&sql)?;
            let rows = s.query_map(params![self.space(), chat, date, value], |r| {
                Ok((r.get::<_, i32>(0)?, r.get(1)?))
            })?;
            for row in rows {
                started.push(row?);
            }
        }
        for (id, _) in &started {
            self.w.touch(chat, *id);
        }
        Ok(started.into_iter().map(|(_, random)| random).collect())
    }

    /// Останнє своє, до якого все написано не пізніше за `date`. Файл дістає час, лише коли
    /// вивантажиться, — пізніший за написане після нього: межа, що перескочила б через нього,
    /// показала б його прочитаним раніше, ніж він дійшов.
    fn last_before(&self, chat: i64, date: i32) -> Result<i32, StoreError> {
        // Межа лише росте, тож прочитаного раніше не переглядаємо.
        let sql = "WITH own AS (
                SELECT id, date, flags FROM tg_message
                WHERE space = ?1 AND chat = ?2 AND out = 1 AND id > (
                    SELECT read_out FROM tg_dialog WHERE space = ?1 AND chat = ?2))
            SELECT coalesce(max(id), 0) FROM own
            WHERE date <= ?3 AND flags & ?4 = 0 AND id < coalesce(
                (SELECT min(id) FROM own
                 WHERE flags & ?4 != 0 OR date > ?3 AND flags & ?5 = 0), 2147483647)";
        let mut s = self.w.tx.prepare_cached(sql)?;
        let pending = message_flags::PENDING;
        // Невдале ніхто не прочитає, а час службового — від нашого годинника.
        let aside = message_flags::FAILED | message_flags::SERVICE;
        let row = params![self.space(), chat, date, pending, aside];
        Ok(s.query_row(row, |r| r.get(0))?)
    }

    /// Звичайна зміна посеред цієї ж транзакції.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn change(&mut self, change: &Change) -> Result<(), StoreError> {
        self.w.one(change)
    }

    fn mark(
        &mut self,
        chat: i64,
        filter: &str,
        value: u32,
        clear: u32,
        set: u32,
    ) -> Result<(), StoreError> {
        let sql = format!(
            "UPDATE tg_message SET flags = (flags & ~?4) | ?5
             WHERE space = ?1 AND chat = ?2 AND {filter} RETURNING id"
        );
        let tx = self.w.tx;
        let mut s = tx.prepare_cached(&sql)?;
        let rows = s.query_map(params![self.space(), chat, value, clear, set], |r| r.get(0))?;
        let ids: Vec<i32> = rows.collect::<Result<_, _>>()?;
        for id in ids {
            self.w.touch(chat, id);
        }
        Ok(())
    }

    /// Група для обміну ключами: версія, основа, просте. `version` — потрібна саме ця: чат міняє
    /// ключі на тій, на якій почався. `None` — найновіша.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn group(&self, version: Option<i32>) -> Result<Option<(i32, i32, Vec<u8>)>, StoreError> {
        let sql = "SELECT version, g, p FROM tg_group
                   WHERE space = ?1 AND version = coalesce(?2, version)
                   ORDER BY version DESC LIMIT 1";
        let mut s = self.w.tx.prepare_cached(sql)?;
        let row = s.query_row(params![self.space(), version], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        });
        Ok(row.optional()?)
    }

    /// Запам'ятовує групу.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn set_group(&mut self, version: i32, g: i32, p: &[u8]) -> Result<(), StoreError> {
        let sql = "INSERT OR REPLACE INTO tg_group VALUES (?1, ?2, ?3, ?4)";
        let mut s = self.w.tx.prepare_cached(sql)?;
        s.execute(params![self.space(), version, g, p])?;
        Ok(())
    }
}

/// Відкритий стан протоколу: у заблокованій пам'яті, стирається, коли не потрібен.
pub struct SecretState {
    bytes: SecretArray<STATE_SEALED>,
    len: usize,
}

impl std::fmt::Debug for SecretState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretState(..)")
    }
}

impl SecretState {
    /// Байти.
    #[must_use]
    pub fn expose(&self) -> &[u8] {
        let bytes = self.bytes.expose();
        let text = bytes.get(NONCE_LEN..).unwrap_or_default();
        text.get(..self.len).unwrap_or_default()
    }
}

#[cfg(test)]
#[cfg(unix)]
#[allow(clippy::indexing_slicing, clippy::arithmetic_side_effects)]
mod tests;
