//! Чати акаунтів Telegram (`ARCHITECTURE.md` §5, §7): список, історія, співрозмовники, черга
//! надсилання і стан оновлень (`pts`). Простір — номер простору акаунта в keyring.
//!
//! **Стан і повідомлення — однією транзакцією.** `pts` каже серверу, що ми вже маємо; записаний
//! окремо, він або загубив би повідомлення, або повторив. Тому все, що прийшло, — список
//! [`Change`], і [`Chats::apply`] кладе його весь чи нічого. Те саме може прийти двічі, тож кожна
//! зміна ідемпотентна.
//!
//! **Історія має діри.** Повідомлення, між якими щось є на сервері, а тут немає, показати
//! підряд — збрехати. Прапорець `joined` рядка каже: між ним і попереднім збереженим пропуску
//! немає; у найстаршого — що старіших немає взагалі. Читання ніколи не переступає діру, а
//! закриває її лише сторінка від сервера ([`Change::Page`]).
//!
//! **Група з темами — кілька розмов в одному чаті** ([`Room`]). Кожна має свої діри, межі
//! прочитаного й лічильник: сторінка однієї теми нічого не каже про решту чату, тож поруч із
//! `joined` рядок несе ще й `threaded` — те саме, але в межах своєї теми.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, OptionalExtension, Params, Row as SqlRow, Transaction, params};

use crate::db::Database;
use crate::error::StoreError;
use crate::media::MediaId;
use crate::ring::Ring;

mod acts;
mod extra;
mod files;
mod folders;
mod library;
mod mute;
mod places;
mod reach;
mod read;
pub(crate) mod secret;
mod songs;
mod stirs;
mod topics;
mod write;

pub(crate) use acts::MIGRATION_17;
pub use acts::{Quote, Unseen};
pub(crate) use extra::MIGRATION as MIGRATION_9;
pub use extra::{Answer, Extra, Mark, Poll, Reaction, Votes, answer_flags, poll_flags};
pub use files::{Face, Kept, SMALL_MAX, Stored};
pub(crate) use files::{MIGRATION as MIGRATION_12, MIGRATION_14, NO_FACE, Views};
pub use folders::{Folder, FolderRow, Shelf, folder_flags};
pub(crate) use library::MIGRATION_16;
pub use library::{Doc, List, Listed, Pack, Stock, doc_flags, set_flags};
pub(crate) use mute::MIGRATION_7;
pub use mute::{Hush, Rings};
pub(crate) use places::MIGRATION_13;
pub use places::{PLACES_MAX, Place, Places};
pub(crate) use reach::MIGRATION_19;
pub use reach::{Board, Reach, Talk, Who};
pub use read::{Attached, ChatRow, Header, Named, Quoted, Shown, Stretch, Unread};
pub use secret::{
    Early, Hand, SecretChat, SecretMessage, SecretNews, SecretPacket, SecretState, Secrets, Timers,
    Unsent, secret_id, secret_number,
};
pub(crate) use secret::{MIGRATION_5, MIGRATION_10};
pub use songs::Song;
pub(crate) use stirs::MIGRATION as MIGRATION_15;
pub use stirs::Stirs;
pub use topics::{Topic, TopicRow, topic_flags};

/// Міграція 18: коли надіслати (0 — щойно файл буде на сервері) і музика чату: чергу програвач питає
/// на кожну пісню, а її в чаті — рядок на тисячі.
pub(crate) const MIGRATION_18: &str = "\
ALTER TABLE tg_outbox ADD COLUMN later INTEGER NOT NULL DEFAULT 0;
CREATE INDEX tg_message_music ON tg_message (space, chat, id) WHERE content = 5;
";

/// Міграція 3: чати. `tl` — сирий об'єкт і його шар: новий шар чи нова функція не змусять
/// завантажувати історію знову. Меж на довжину тексту тут немає: провал перевірки на даних
/// сервера зупинив би оновлення назавжди, тож обрізає той, хто розбирає.
pub(crate) const MIGRATION_3: &str = "\
CREATE TABLE tg_sync (
    space INTEGER PRIMARY KEY CHECK (space BETWEEN 0 AND 4294967295),
    pts INTEGER NOT NULL,
    qts INTEGER NOT NULL,
    date INTEGER NOT NULL,
    seq INTEGER NOT NULL,
    listed INTEGER NOT NULL CHECK (listed IN (0, 1))
) STRICT;
CREATE TABLE tg_channel (
    space INTEGER NOT NULL,
    id INTEGER NOT NULL,
    pts INTEGER NOT NULL,
    behind INTEGER NOT NULL CHECK (behind IN (0, 1)),
    PRIMARY KEY (space, id)
) STRICT, WITHOUT ROWID;
CREATE TABLE tg_peer (
    space INTEGER NOT NULL,
    id INTEGER NOT NULL,
    hash INTEGER,
    kind INTEGER NOT NULL,
    title TEXT NOT NULL,
    flags INTEGER NOT NULL,
    layer INTEGER NOT NULL,
    tl BLOB NOT NULL,
    PRIMARY KEY (space, id)
) STRICT;
CREATE TABLE tg_dialog (
    space INTEGER NOT NULL,
    chat INTEGER NOT NULL,
    top INTEGER NOT NULL,
    counted INTEGER NOT NULL,
    read_in INTEGER NOT NULL,
    read_out INTEGER NOT NULL,
    told INTEGER NOT NULL,
    unread INTEGER NOT NULL CHECK (unread >= 0),
    marked INTEGER NOT NULL CHECK (marked IN (0, 1)),
    pinned INTEGER NOT NULL,
    archived INTEGER NOT NULL CHECK (archived IN (0, 1)),
    date INTEGER NOT NULL,
    PRIMARY KEY (space, chat)
) STRICT, WITHOUT ROWID;
CREATE INDEX tg_dialog_order ON tg_dialog (space, archived, pinned DESC, date DESC, chat);
CREATE TABLE tg_message (
    space INTEGER NOT NULL,
    chat INTEGER NOT NULL,
    id INTEGER NOT NULL CHECK (id > 0),
    date INTEGER NOT NULL,
    sender INTEGER NOT NULL,
    out INTEGER NOT NULL CHECK (out IN (0, 1)),
    content INTEGER NOT NULL,
    text TEXT NOT NULL,
    detail TEXT NOT NULL,
    reply INTEGER,
    quote TEXT NOT NULL,
    edited INTEGER NOT NULL CHECK (edited IN (0, 1)),
    expires INTEGER,
    flags INTEGER NOT NULL,
    joined INTEGER NOT NULL CHECK (joined IN (0, 1)),
    layer INTEGER NOT NULL,
    tl BLOB NOT NULL,
    PRIMARY KEY (space, chat, id)
) STRICT;
CREATE INDEX tg_message_common ON tg_message (space, id) WHERE chat > -1000000000000;
CREATE INDEX tg_message_expires ON tg_message (expires) WHERE expires IS NOT NULL;
CREATE TABLE tg_outbox (
    num INTEGER PRIMARY KEY AUTOINCREMENT,
    space INTEGER NOT NULL,
    random INTEGER NOT NULL,
    chat INTEGER NOT NULL,
    text TEXT NOT NULL,
    reply INTEGER NOT NULL,
    date INTEGER NOT NULL,
    failed INTEGER NOT NULL CHECK (failed IN (0, 1)),
    UNIQUE (space, random)
) STRICT;
CREATE INDEX tg_outbox_chat ON tg_outbox (space, chat, num);";

/// Міграція 4: файли повідомлень. Сам файл — медіа в контейнері, а рядок `tg_file` каже, з якого
/// він повідомлення: видалили повідомлення — [`Database::delete_lost_files`] видаляє і файл.
/// `used` — якого дня його востаннє відкривали: бракує місця — першим іде найдавніший. `place` —
/// звідки файл брати: сирого об'єкта для цього мало, бо старий шар TL нова версія вже не
/// прочитає. `tg_opened` — одноразові, які вже бачили, а сервер про це ще не знає: для нього вони
/// й досі нові (`AUDIT.md` S74).
pub(crate) const MIGRATION_4: &str = "\
ALTER TABLE tg_message ADD COLUMN file INTEGER;
ALTER TABLE tg_message ADD COLUMN place BLOB;
CREATE INDEX tg_message_file ON tg_message (space, file) WHERE file IS NOT NULL;
ALTER TABLE tg_outbox ADD COLUMN content INTEGER NOT NULL DEFAULT 0;
ALTER TABLE tg_outbox ADD COLUMN detail TEXT NOT NULL DEFAULT '';
ALTER TABLE tg_outbox ADD COLUMN media INTEGER;
ALTER TABLE tg_outbox ADD COLUMN size INTEGER NOT NULL DEFAULT 0;
ALTER TABLE tg_outbox ADD COLUMN width INTEGER NOT NULL DEFAULT 0;
ALTER TABLE tg_outbox ADD COLUMN height INTEGER NOT NULL DEFAULT 0;
CREATE TABLE tg_file (
    space INTEGER NOT NULL,
    file INTEGER NOT NULL,
    media INTEGER NOT NULL UNIQUE,
    size INTEGER NOT NULL CHECK (size >= 0),
    used INTEGER NOT NULL,
    PRIMARY KEY (space, file)
) STRICT, WITHOUT ROWID;
CREATE TABLE tg_opened (
    space INTEGER NOT NULL,
    id INTEGER NOT NULL,
    PRIMARY KEY (space, id)
) STRICT, WITHOUT ROWID;";

/// Міграція 6: альбоми й строк одноразового. `album` повідомлення — номер, який дав альбому
/// сервер, а в черзі — свій: усі його частини стають у неї однією транзакцією. `seconds` — скільки
/// показувати одноразове; самого його в базі немає (інваріант 15). `length` і `wave` — довжина й
/// хвиля голосового. `tg_heard` — голосові, які вже прослухали, а сервер про це ще не знає; чат тут
/// потрібен, бо в каналів своя нумерація.
pub(crate) const MIGRATION_6: &str = "\
ALTER TABLE tg_message ADD COLUMN album INTEGER;
ALTER TABLE tg_outbox ADD COLUMN album INTEGER;
ALTER TABLE tg_outbox ADD COLUMN seconds INTEGER NOT NULL DEFAULT 0;
ALTER TABLE tg_outbox ADD COLUMN length INTEGER NOT NULL DEFAULT 0;
ALTER TABLE tg_outbox ADD COLUMN wave BLOB NOT NULL DEFAULT x'';
CREATE TABLE tg_heard (
    space INTEGER NOT NULL,
    chat INTEGER NOT NULL,
    id INTEGER NOT NULL,
    PRIMARY KEY (space, chat, id)
) STRICT, WITHOUT ROWID;";

/// Міграція 8: теми, папки, чернетки, оформлення тексту й «переслано від».
///
/// `threaded` — як `joined`, але в межах теми. `marks` — оформлення, як його пише ядро. `origin` і
/// `origin_name` — від кого переслано: ім'я буває й без номера, якщо людина його сховала. `source`
/// у черзі — чат, із якого пересилаємо: самого повідомлення тут може вже й не бути. `muted` —
/// до якого часу мовчить тема; `NULL` — як уся група (`tg_mute`). `tg_folder` з номером 0 —
/// місце «усіх чатів» серед папок, від'ємний — папка лише цього пристрою. `guest` — чат відкрили з
/// пошуку, а в списку його немає: зникає, щойно так само відкриють інший. `blank` — сервер сказав,
/// що в ньому ще ні слова: інакше порожнє означає лише «ще не питали».
///
/// Збережене до неї цих подробиць не має, тож усе перепитується: список чатів — одразу, а історія —
/// частинами, коли її відкриють (`joined = 0` — «тут може бути пропуск»). Секретних чатів сервер не
/// знає, їхні рядки лишаються як є.
pub(crate) const MIGRATION_8: &str = "\
ALTER TABLE tg_dialog ADD COLUMN topics INTEGER NOT NULL DEFAULT 0 CHECK (topics IN (0, 1));
ALTER TABLE tg_dialog ADD COLUMN pins INTEGER NOT NULL DEFAULT 0 CHECK (pins IN (0, 1));
ALTER TABLE tg_dialog ADD COLUMN guest INTEGER NOT NULL DEFAULT 0 CHECK (guest IN (0, 1));
ALTER TABLE tg_dialog ADD COLUMN blank INTEGER NOT NULL DEFAULT 0 CHECK (blank IN (0, 1));
ALTER TABLE tg_message ADD COLUMN topic INTEGER NOT NULL DEFAULT 0;
ALTER TABLE tg_message ADD COLUMN threaded INTEGER NOT NULL DEFAULT 0 CHECK (threaded IN (0, 1));
ALTER TABLE tg_message ADD COLUMN marks BLOB NOT NULL DEFAULT x'';
ALTER TABLE tg_message ADD COLUMN origin INTEGER;
ALTER TABLE tg_message ADD COLUMN origin_name TEXT NOT NULL DEFAULT '';
CREATE INDEX tg_message_topic ON tg_message (space, chat, topic, id) WHERE topic <> 0;
CREATE INDEX tg_message_pinned ON tg_message (space, chat, id) WHERE flags & 4096 <> 0;
ALTER TABLE tg_outbox ADD COLUMN topic INTEGER NOT NULL DEFAULT 0;
ALTER TABLE tg_outbox ADD COLUMN marks BLOB NOT NULL DEFAULT x'';
ALTER TABLE tg_outbox ADD COLUMN source INTEGER NOT NULL DEFAULT 0;
ALTER TABLE tg_outbox ADD COLUMN source_id INTEGER NOT NULL DEFAULT 0;
ALTER TABLE tg_outbox ADD COLUMN bare INTEGER NOT NULL DEFAULT 0 CHECK (bare BETWEEN 0 AND 2);
CREATE TABLE tg_topic (
    space INTEGER NOT NULL,
    chat INTEGER NOT NULL,
    id INTEGER NOT NULL CHECK (id > 0),
    title TEXT NOT NULL,
    color INTEGER NOT NULL,
    icon INTEGER NOT NULL,
    flags INTEGER NOT NULL,
    top INTEGER NOT NULL,
    counted INTEGER NOT NULL,
    read_in INTEGER NOT NULL,
    read_out INTEGER NOT NULL,
    told INTEGER NOT NULL,
    unread INTEGER NOT NULL CHECK (unread >= 0),
    pinned INTEGER NOT NULL,
    muted INTEGER,
    date INTEGER NOT NULL,
    PRIMARY KEY (space, chat, id)
) STRICT, WITHOUT ROWID;
CREATE TABLE tg_draft (
    space INTEGER NOT NULL,
    chat INTEGER NOT NULL,
    topic INTEGER NOT NULL,
    text TEXT NOT NULL,
    marks BLOB NOT NULL,
    reply INTEGER NOT NULL,
    date INTEGER NOT NULL,
    told INTEGER NOT NULL CHECK (told IN (0, 1)),
    PRIMARY KEY (space, chat, topic)
) STRICT, WITHOUT ROWID;
CREATE TABLE tg_folder (
    space INTEGER NOT NULL,
    id INTEGER NOT NULL,
    place INTEGER NOT NULL,
    title TEXT NOT NULL,
    emoticon TEXT NOT NULL,
    flags INTEGER NOT NULL,
    layer INTEGER NOT NULL,
    tl BLOB NOT NULL,
    PRIMARY KEY (space, id)
) STRICT, WITHOUT ROWID;
CREATE TABLE tg_folder_chat (
    space INTEGER NOT NULL,
    folder INTEGER NOT NULL,
    chat INTEGER NOT NULL,
    how INTEGER NOT NULL CHECK (how >= -1),
    PRIMARY KEY (space, folder, chat)
) STRICT, WITHOUT ROWID;
UPDATE tg_message SET joined = 0 WHERE cell IS NULL;
UPDATE tg_sync SET listed = 0;";

/// Міграція 11: обкладинка відео, яке чекає на надсилання. Робиться вона, коли файл вибирають, а
/// піти відео може й після перезапуску.
pub(crate) const MIGRATION_11: &str =
    "ALTER TABLE tg_outbox ADD COLUMN cover BLOB NOT NULL DEFAULT x'';";

/// Канали й супергрупи мають номери, менші за цей; повідомлення решти чатів ділять одну
/// нумерацію, і видалення називає лише номер.
const CHANNELS_BELOW: i64 = -1_000_000_000_000;

/// Скільки ненадісланих повідомлень тримає черга акаунта.
pub const OUTBOX_MAX: u32 = 500;

/// Що можна в чаті: [`Peer::flags`].
pub mod peer_flags {
    /// Писати.
    pub const WRITE: u32 = 1;
    /// Копіювати заборонено.
    pub const PROTECTED: u32 = 1 << 1;
    /// Видаляти чуже.
    pub const DELETE: u32 = 1 << 2;
    /// Редагувати чуже.
    pub const EDIT: u32 = 1 << 3;
    /// Не показувати: ми вийшли, або група стала супергрупою.
    pub const HIDDEN: u32 = 1 << 4;
    /// Група з темами.
    pub const FORUM: u32 = 1 << 5;
    /// Закріплювати повідомлення.
    pub const PIN: u32 = 1 << 6;
    /// Створювати теми.
    pub const TOPICS: u32 = 1 << 7;
    /// Керувати чужими темами.
    pub const ALL_TOPICS: u32 = 1 << 8;
    /// Telegram позначив шахраєм.
    pub const SCAM: u32 = 1 << 9;
    /// Видає себе за іншого.
    pub const FAKE: u32 = 1 << 10;
    /// Telegram підтвердив, хто це.
    pub const VERIFIED: u32 = 1 << 11;
    /// Створили ми.
    pub const OWNER: u32 = 1 << 12;
    /// Копіювати й пересилати заборонив хтось із двох (F301). Про це каже не сам об'єкт людини, а
    /// окрема відповідь, тож новий об'єкт прапорця не знімає. Читається разом із [`PROTECTED`].
    pub const GUARDED: u32 = 1 << 13;
    /// Має @ім'я: таку групу знайде й той, хто не в ній.
    pub const PUBLIC: u32 = 1 << 14;
    /// Міняти відомості про чат, зокрема автовидалення.
    pub const INFO: u32 = 1 << 15;
    /// Групу з темами показують одним чатом. Стоїть у списку чатів, а не в об'єкті, тож у [`Peer`]
    /// його не буває: дописує читання.
    pub const FLAT: u32 = 1 << 22;
    /// Контакт. Цей і наступні чотири кажуть, у які папки чат потрапляє сам, і стоять на тих самих
    /// місцях, що й у [`folder_flags`](super::folder_flags).
    pub const CONTACT: u32 = 1 << 16;
    /// Людина не з контактів.
    pub const STRANGER: u32 = 1 << 17;
    /// Група.
    pub const GROUP: u32 = 1 << 18;
    /// Канал.
    pub const BROADCAST: u32 = 1 << 19;
    /// Бот.
    pub const BOT: u32 = 1 << 20;
    /// Створювати посилання-запрошення.
    pub const INVITE: u32 = 1 << 21;
}

/// Властивості повідомлення: [`Message::flags`].
pub mod message_flags {
    /// Копіювати заборонено.
    pub const PROTECTED: u32 = 1;
    /// Переслане: такого не редагують.
    pub const FORWARDED: u32 = 1 << 1;
    /// Служебне.
    pub const SERVICE: u32 = 1 << 2;
    /// Є оформлення, якого ми не розуміємо: правка стерла б його.
    pub const FORMATTED: u32 = 1 << 3;
    /// Одноразове: тексту з нього немає ніде, і в чужій цитаті теж (інваріант 15).
    pub const ONE_TIME: u32 = 1 << 4;
    /// Одноразове, якого ще не відкривали.
    pub const OPENABLE: u32 = 1 << 5;
    /// Своє, ще не прийняте сервером. Лише в секретних чатах: решта чекає в черзі.
    pub const PENDING: u32 = 1 << 6;
    /// Уже не дійде: чат закрито раніше.
    pub const FAILED: u32 = 1 << 7;
    /// Вміст запечатано, а кільця не відкрито. У базу не пишеться.
    pub const SEALED: u32 = 1 << 8;
    /// Одноразове відкрито: своє — співрозмовником (`detail` — коли, Unix, якщо сервер сказав),
    /// чуже — тут чи на іншому пристрої. Про своє — лише за словом сервера: здогад видав би за
    /// перегляд те, чого не було (`AUDIT.md` U28).
    pub const SPENT: u32 = 1 << 9;
    /// Одноразове ще не відкрито, але тут його й не відкрити: своє або те, чого ця версія не
    /// показує. Немає жодної з трьох позначок — невідомо, і екран мовчить.
    pub const WHOLE: u32 = 1 << 10;
    /// Голосове, якого ще не слухали: чуже — ми, своє — співрозмовник.
    pub const UNHEARD: u32 = 1 << 11;
    /// Закріплене. Число — ще й у частковому індексі `tg_message_pinned` і його запитах.
    pub const PINNED: u32 = 1 << 12;
    /// Чуже, у якому згадано нас, і ми його ще не бачили.
    pub const MENTION: u32 = 1 << 13;
    /// Своє з реакцією, якої ми ще не бачили.
    pub const STIRRED: u32 = 1 << 14;
    /// Фото чи відео сховано під спойлером.
    pub const SPOILER: u32 = 1 << 15;
    /// Усе, з чого видно вид вмісту. У рядку секретного чату прапорці — відкрита колонка, тож туди
    /// вони не пишуться: вид знає лише запечатане (інваріант 16, `AUDIT.md` S83).
    pub(super) const KIND: u32 = ONE_TIME | OPENABLE | SPENT | WHOLE;
}

/// Де ми в потоці оновлень скриньки акаунта.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SyncState {
    /// Повідомлення, крім каналів.
    pub pts: i32,
    /// Секретні чати й боти.
    pub qts: i32,
    /// Час останнього оновлення.
    pub date: i32,
    /// Пакети оновлень.
    pub seq: i32,
}

/// Де ми в потоці оновлень каналу.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChannelState {
    /// Номер чату.
    pub chat: i64,
    /// Останнє, що маємо.
    pub pts: i32,
    /// Чи є на сервері те, чого ми ще не забрали.
    pub behind: bool,
}

/// Людина, група чи канал.
#[derive(Clone, PartialEq, Eq)]
pub struct Peer {
    /// Номер чату: людина — додатний.
    pub id: i64,
    /// Право звертатись; `None` — неповний об'єкт, і повного він не заступає.
    pub hash: Option<i64>,
    /// Вид; що він значить, знає ядро.
    pub kind: u8,
    /// Назва.
    pub title: String,
    /// [`peer_flags`].
    pub flags: u32,
    /// Сирий об'єкт.
    pub tl: Vec<u8>,
    /// Фото; `None` — цей об'єкт про нього не каже, і відоме лишається.
    pub face: Option<Photo>,
}

/// Де на сервері фото співрозмовника.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Photo {
    /// Номер; 0 — фото немає.
    pub id: i64,
    /// Датацентр.
    pub dc: i32,
    /// Право звертатись до співрозмовника: для фото годиться й неповне. `None` — сервер не сказав:
    /// діє те, що було.
    pub hash: Option<i64>,
    /// Чи це справді його фото зараз. Неповний об'єкт про знайомого може казати й застаріле.
    pub sure: bool,
}

/// Розмова: чат увесь або одна тема групи.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Room {
    /// Чат.
    pub chat: i64,
    /// Тема; 0 — чат увесь.
    pub topic: i32,
}

impl From<i64> for Room {
    fn from(chat: i64) -> Self {
        Self { chat, topic: 0 }
    }
}

/// Тема, куди потрапляє сказане без теми. Її не видалити, лише сховати.
pub const GENERAL: i32 = 1;

impl Room {
    /// Чи це та сама розмова: групу з темами можна відкрити й без теми, і це буде «General».
    #[must_use]
    pub const fn is_same(self, other: Self) -> bool {
        let common = self.topic <= GENERAL && other.topic <= GENERAL;
        self.chat == other.chat && (common || self.topic == other.topic)
    }

    /// Умова на рядок `tg_message` і `tg_outbox`. Тема — параметр `?n` в обох випадках: текст
    /// запиту мусить бути сталий, бо готовий запит живе до закриття бази.
    fn only(self, n: u8) -> String {
        self.is("topic", n)
    }

    fn is(self, column: &str, n: u8) -> String {
        match self.topic {
            0 => format!(" AND ?{n} = 0"),
            _ => format!(" AND {column} = ?{n}"),
        }
    }

    /// Стовпець, який каже, що пропуску перед рядком немає.
    const fn joined(self) -> &'static str {
        if self.topic == 0 {
            "joined"
        } else {
            "threaded"
        }
    }

    /// Де лежать межі прочитаного й лічильник розмови; тема — параметр `?n`.
    fn bounds(self, n: u8) -> (&'static str, String) {
        let table = match self.topic {
            0 => "tg_dialog",
            _ => "tg_topic",
        };
        (table, self.is("id", n))
    }
}

/// Чат у списку, як його бачить сервер.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dialog {
    /// Номер чату.
    pub chat: i64,
    /// Останнє повідомлення; 0 — чату в списку немає.
    pub top: i32,
    /// До якого прочитали ми.
    pub read_in: i32,
    /// До якого прочитали нас.
    pub read_out: i32,
    /// Скільки непрочитаних.
    pub unread: u32,
    /// Згадки й реакції, яких не бачили.
    pub stirs: Stirs,
    /// Позначено непрочитаним руками.
    pub marked: bool,
    /// Закріплено.
    pub pinned: bool,
    /// В архіві.
    pub archived: bool,
    /// Скільки живуть нові повідомлення, секунд; 0 — завжди.
    pub lives: i32,
}

/// Набране й не надіслане.
#[derive(Clone, PartialEq, Eq)]
pub struct Draft {
    /// Де.
    pub room: Room,
    /// Текст; порожній — чернетки немає.
    pub text: String,
    /// Його оформлення.
    pub marks: Vec<u8>,
    /// На яке повідомлення відповідь; 0 — ні на яке.
    pub reply: i32,
    /// На який його фрагмент.
    pub quote: Option<Quote>,
    /// Коли набрано, Unix.
    pub date: i32,
}

/// Повідомлення.
#[derive(Clone, PartialEq, Eq)]
pub struct Message {
    /// Чат.
    pub chat: i64,
    /// Номер.
    pub id: i32,
    /// Тема; 0 — не сказано: у групі з темами це «General».
    pub topic: i32,
    /// Час, Unix.
    pub date: i32,
    /// Хто написав; 0 — невідомо чи сам чат.
    pub sender: i64,
    /// Чи своє.
    pub out: bool,
    /// Вид вмісту; що він значить, знає ядро.
    pub content: u8,
    /// Текст чи підпис.
    pub text: String,
    /// Оформлення тексту.
    pub marks: Vec<u8>,
    /// Подробиця вмісту.
    pub detail: String,
    /// Від кого переслано.
    pub origin: Option<Origin>,
    /// На яке повідомлення відповідь; 0 — з іншого чату.
    pub reply: Option<i32>,
    /// Цитата з нього, яку вибрав автор.
    pub quote: String,
    /// Чи редаговане.
    pub edited: bool,
    /// Коли зникне, Unix.
    pub expires: Option<i32>,
    /// [`message_flags`].
    pub flags: u32,
    /// Фото чи документ, який можна забрати.
    pub file: Option<File>,
    /// Реакції, опитування, звання автора.
    pub extra: Extra,
    /// Альбом, частиною якого воно є: у всіх його повідомлень номер той самий.
    pub album: Option<i64>,
    /// Сирий об'єкт.
    pub tl: Vec<u8>,
}

/// Від кого переслано.
#[derive(Clone, PartialEq, Eq)]
pub struct Origin {
    /// Людина, група чи канал; 0 — номера сервер не сказав.
    pub peer: i64,
    /// Ім'я, якщо номера немає.
    pub name: String,
}

/// Фото чи документ на сервері.
#[derive(Clone, PartialEq, Eq)]
pub struct File {
    /// Номер.
    pub id: i64,
    /// Звідки його брати й що про нього показати; що там, знає ядро.
    pub place: Vec<u8>,
}

/// Те, що чекає на надсилання.
#[derive(Clone, PartialEq, Eq)]
pub struct Outgoing {
    /// Номер у черзі: повідомлення показано під ним, але від'ємним. У нового — 0.
    pub num: i64,
    /// Число, за яким сервер впізнає повтор.
    pub random: i64,
    /// Чат.
    pub chat: i64,
    /// Тема; 0 — не група з темами.
    pub topic: i32,
    /// Текст.
    pub text: String,
    /// Його оформлення.
    pub marks: Vec<u8>,
    /// На яке повідомлення відповідь; 0 — ні на яке.
    pub reply: i32,
    /// На який його фрагмент. Осторонь, бо буває рідко, а чергу запитів тримає вся пам'ять.
    pub quote: Option<Box<Quote>>,
    /// Той самий фрагмент для показу: одним рядком і зі схованим.
    pub excerpt: String,
    /// Повідомлення, у якому це замінить файл; 0 — це нове повідомлення.
    pub edit: i32,
    /// Що надсилається разом із текстом.
    pub load: Option<Load>,
    /// Альбом: його частини йдуть на сервер одним запитом.
    pub album: Option<i64>,
    /// Це пересилання, і що саме.
    pub forward: Option<Forward>,
    /// Без звуку в тих, хто одержить.
    pub quiet: bool,
    /// Коли надіслати, Unix; 0 — одразу. Відкладене в історії не стоїть: у нього свій список
    /// ([`Chats::outbox_later`]), а далі його тримає сервер.
    pub later: i32,
}

/// Повідомлення, яке пересилається. Текст і вид вмісту в черзі — лише щоб показати, що чекає.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Forward {
    /// Чат, із якого.
    pub chat: i64,
    /// Номер у ньому.
    pub id: i32,
    /// Вид вмісту.
    pub content: u8,
    /// 0 — як є, 1 — без автора, 2 — ще й без підпису.
    pub bare: u8,
}

impl Draft {
    /// Чи там те саме, що й у `new`: час і місце не важать.
    pub(super) fn says(&self, new: &Self) -> bool {
        (&self.text, &self.marks, self.reply, &self.quote)
            == (&new.text, &new.marks, new.reply, &new.quote)
    }

    /// Чи в ній нічого немає.
    pub(super) const fn is_empty(&self) -> bool {
        self.text.is_empty() && self.reply == 0
    }
}

impl Outgoing {
    /// Чи чернетка розмови вже зайва: це набрано в полі вводу. Файл без підпису й переслане йдуть
    /// повз поле. Одноразове стирає її, хоч його підпису тут уже й не видно: у чернетці він
    /// лишитись не мусить (інваріант 15, `AUDIT.md` S124).
    #[must_use]
    pub fn is_typed(&self) -> bool {
        // Одноразове голосове теж іде повз поле: тривалість є, а сторін немає.
        let spoken = |load: &Load| load.length > 0 && load.sides == (0, 0);
        // А стікер — із панелі.
        let once = |load: &Load| load.media.is_none() && load.doc.is_none() && !spoken(load);
        let once = self.load.as_ref().is_some_and(once);
        self.edit == 0
            && self.forward.is_none()
            && (self.load.is_none() || once || !self.text.is_empty())
    }
}

/// Поставлене в чергу.
pub struct Waiting {
    /// Що показати наново.
    pub touched: Touched,
    /// Повідомлення з номерами в черзі.
    pub all: Vec<Outgoing>,
    /// Порожня чернетка розмови, якщо сказати про неї серверу треба окремо.
    pub draft: Option<Draft>,
}

/// Файл, що чекає на надсилання.
#[derive(Clone, PartialEq, Eq)]
pub struct Load {
    /// Вид вмісту.
    pub content: u8,
    /// Ім'я файла.
    pub name: String,
    /// Сам файл; `None` — одноразове, якого на диску немає ніколи (інваріант 15), або [`Self::doc`].
    pub media: Option<MediaId>,
    /// Документ, який на сервері вже є: стікер чи GIF. Де він, черга не пише: каже `tg_doc`, і
    /// порожнє місце — його там уже немає.
    pub doc: Option<File>,
    /// Сховати під спойлером.
    pub spoiler: bool,
    /// Довжина.
    pub size: u64,
    /// Ширина й висота фото чи відео; 0 — ні те, ні те.
    pub sides: (u32, u32),
    /// Скільки секунд показувати одноразове; 0 — не одноразове.
    pub seconds: u32,
    /// Скільки секунд триває голосове чи відео; 0 — ні те, ні те.
    pub length: u32,
    /// Хвиля голосового, як її бере сервер.
    pub wave: Vec<u8>,
    /// Обкладинка відео: JPEG, який побачать раніше за саме відео.
    pub cover: Vec<u8>,
}

/// Одна зміна від сервера.
#[derive(Clone, PartialEq, Eq)]
pub enum Change {
    /// Стан скриньки.
    State(SyncState),
    /// Стан каналу.
    Channel(ChannelState),
    /// Стан каналу вже не дійсний: забути.
    ChannelGone(i64),
    /// З чату вийшли: ні його, ні історії, ні ненадісланого.
    Left(i64),
    /// Список чатів завантажено: ось він увесь, тож решти вже немає. `None` — ще ні.
    Listed(Option<Vec<i64>>),
    /// Співрозмовник.
    Peer(Peer),
    /// Чат, як його щойно назвав сервер.
    Dialog(Dialog),
    /// Останнє повідомлення з відповіді про чати: що між ним і збереженим — невідомо.
    Top(Message),
    /// Нове повідомлення з потоку оновлень: між ним і попереднім пропусків немає.
    New(Message),
    /// Нове повідомлення `id`, уже записане, — не наше, і про нього варто сказати людині.
    Ring {
        /// Чат.
        chat: i64,
        /// Номер.
        id: i32,
        /// Як саме.
        how: Rings,
    },
    /// До якого часу мовчать сповіщення, Unix; `None` — свого налаштування немає, діє спільне.
    Hush {
        /// Чиї.
        whom: Hush,
        /// До якого.
        until: Option<i32>,
    },
    /// Повідомлення змінено.
    Edited(Message),
    /// Видалено. `channel` — чат, якщо це канал: у решти номери спільні.
    Deleted {
        /// Канал.
        channel: Option<i64>,
        /// Номери.
        ids: Vec<i32>,
    },
    /// Ми прочитали до `upto`; `unread` — скільки лишилось за словами сервера.
    ReadIn {
        /// Чат.
        chat: i64,
        /// До якого.
        upto: i32,
        /// Скільки лишилось.
        unread: u32,
    },
    /// Сервер прийняв наше «прочитано».
    ReadTold {
        /// Чат.
        chat: i64,
        /// До якого.
        upto: i32,
    },
    /// Інша сторона прочитала до `upto`.
    ReadOut {
        /// Чат.
        chat: i64,
        /// До якого.
        upto: i32,
    },
    /// Вміст відкрито: свій — співрозмовником, чужий — на іншому пристрої. Номери — не з каналів,
    /// і серед них бувають не лише одноразові: голосові сервер називає так само.
    Opened {
        /// Номери.
        ids: Vec<i32>,
        /// Коли, Unix.
        date: Option<i32>,
    },
    /// Одноразове відкрито тут, і сервер про це ще не знає.
    OpenedHere(i32),
    /// Сервер прийняв наше «відкрито».
    OpenedTold(i32),
    /// Те саме, що [`Self::Opened`], але про канал: там своя нумерація.
    Heard {
        /// Чат.
        chat: i64,
        /// Номери.
        ids: Vec<i32>,
    },
    /// Згадку чи реакцію в повідомленні людина побачила тут, і сервер про це ще не знає.
    SeenHere {
        /// Чат.
        chat: i64,
        /// Номер.
        id: i32,
    },
    /// Чуже голосове прослухано тут, і сервер про це ще не знає.
    HeardHere {
        /// Чат.
        chat: i64,
        /// Номер.
        id: i32,
    },
    /// Сервер прийняв наше «прослухано» чи «побачено» або відмовив назавжди.
    HeardTold {
        /// Чат.
        chat: i64,
        /// Номер.
        id: i32,
    },
    /// Позначку «непрочитано» змінено.
    Marked {
        /// Чат.
        chat: i64,
        /// Чи є.
        on: bool,
    },
    /// Чат перенесено в архів чи з нього.
    Archived {
        /// Чат.
        chat: i64,
        /// Чи в архіві.
        on: bool,
    },
    /// Чат закріплено чи відкріплено.
    Pinned {
        /// Чат.
        chat: i64,
        /// Чи закріплено.
        on: bool,
    },
    /// Усі закріплені, від верхнього.
    Pins {
        /// Чи це архів.
        archived: bool,
        /// Чати.
        order: Vec<i64>,
    },
    /// Усе, що є на сервері в цій розмові з `lo` включно до `next` не включно.
    Page {
        /// Розмова.
        room: Room,
        /// Найменший номер; 0 — від початку чату.
        lo: i32,
        /// Перший номер за сторінкою. «До кінця чату» тут немає: поки сервер відповідав, могло
        /// прийти нове, і таке воно б стерло.
        next: i32,
        /// Повідомлення.
        messages: Vec<Message>,
    },
    /// Пропущено забагато: збережена історія чату (`None` — усіх, крім каналів) вже не та.
    Forget(Option<i64>),
    /// Повідомлення з черги дійшло й отримало номер.
    Sent {
        /// Його число.
        random: i64,
        /// Номер.
        id: i32,
    },
    /// Сервер відмовився його прийняти.
    SendFailed {
        /// Його число.
        random: i64,
    },
    /// Новина секретних чатів: [`Chats::apply_with`].
    Secret(SecretNews),
    /// Людина змінила ім'я.
    Renamed {
        /// Хто.
        id: i64,
        /// Нове ім'я.
        title: String,
    },
    /// Тема, як її щойно назвав сервер.
    Topic(Topic),
    /// Список тем завантажено: ось він увесь.
    Topics {
        /// Група.
        chat: i64,
        /// Номери тем.
        all: Vec<i32>,
    },
    /// Теми більше немає.
    TopicGone(Room),
    /// Тему змінено, а як саме — знає лише сервер.
    TopicStale(Room),
    /// Тему закріплено чи відкріплено.
    TopicPinned {
        /// Тема.
        room: Room,
        /// Чи закріплено.
        on: bool,
    },
    /// Усі закріплені теми, від верхньої.
    TopicPins {
        /// Група.
        chat: i64,
        /// Теми.
        order: Vec<i32>,
    },
    /// На іншому пристрої прочитали тему до `upto`: скільки лишилось, сервер не каже.
    TopicRead {
        /// Тема.
        room: Room,
        /// До якого.
        upto: i32,
    },
    /// Сервер прийняв наше «прочитано» в темі.
    TopicReadTold {
        /// Тема.
        room: Room,
        /// До якого.
        upto: i32,
    },
    /// Наше в темі прочитали до `upto`.
    TopicReadOut {
        /// Тема.
        room: Room,
        /// До якого.
        upto: i32,
    },
    /// Реакції на повідомлення змінились.
    Reactions {
        /// Чат.
        chat: i64,
        /// Повідомлення.
        id: i32,
        /// Котрі з них наші, сервер не сказав.
        min: bool,
        /// Усі.
        all: Vec<Reaction>,
        /// Чи є серед них така, якої ми ще не бачили; `None` — сервер не сказав.
        fresh: Option<bool>,
    },
    /// Копіювати й пересилати з приватного чату заборонено чи знову можна.
    Guarded {
        /// Чат.
        chat: i64,
        /// Заборонено.
        on: bool,
    },
    /// У службового повідомлення нова подробиця.
    Detail {
        /// Чат.
        chat: i64,
        /// Повідомлення.
        id: i32,
        /// Вид, який воно мусить мати.
        content: u8,
        /// Подробиця.
        detail: String,
    },
    /// Новина про опитування.
    Poll {
        /// Номер.
        id: i64,
        /// Воно саме, якщо сервер його назвав.
        poll: Option<Poll>,
        /// Голоси.
        votes: Votes,
    },
    /// Чернетка від сервера; порожня — її там немає.
    Draft(Draft),
    /// Сервер прийняв нашу чернетку, набрану о `date`.
    DraftTold {
        /// Де.
        room: Room,
        /// Коли набрано.
        date: i32,
    },
    /// Повідомлення закріплено чи відкріплено.
    PinnedMessages {
        /// Чат.
        chat: i64,
        /// Номери.
        ids: Vec<i32>,
        /// Чи закріплено.
        on: bool,
    },
    /// Усі закріплені повідомлення чату.
    AllPinned {
        /// Чат.
        chat: i64,
        /// Вони самі.
        messages: Vec<Message>,
    },
    /// Те саме, що `Hush`, але для теми.
    TopicHush {
        /// Тема.
        room: Room,
        /// До якого часу мовчить; `None` — як уся група.
        until: Option<i32>,
    },
    /// Усі папки з сервера, за порядком.
    Folders(Vec<Folder>),
    /// Папку створено чи змінено.
    Folder(Folder),
    /// Папки більше немає.
    FolderGone(i32),
    /// Порядок папок.
    FolderOrder(Vec<i32>),
    /// Чи показувати теги папок.
    Tags(bool),
    /// Усі згадки чи реакції розмови людина побачила.
    AllLooked {
        /// Розмова.
        room: Room,
        /// Згадки, а не реакції.
        mentions: bool,
    },
    /// Скільки живуть нові повідомлення чату.
    Lives {
        /// Чат.
        chat: i64,
        /// Секунд; 0 — завжди.
        seconds: i32,
    },
    /// Історію чату стерто, а сам він лишається.
    Cleared(i64),
    /// Сервер замінив файл (`kept`) чи відмовився.
    Replaced {
        /// Число рядка черги.
        random: i64,
        /// Чи замінив.
        kept: bool,
    },
    /// Стікери, GIF, власні емодзі й переліки їх.
    Stock(Box<Stock>),
    /// Сервер дочитав сторінку за посиланням.
    Paged {
        /// Її номер.
        page: i64,
        /// Картка — запис ядра; порожній — її не буде.
        card: Vec<u8>,
        /// Картинка на ній.
        file: Option<File>,
    },
    /// Новини про коментарі до допису.
    Talked {
        /// Канал.
        chat: i64,
        /// Допис.
        id: i32,
        /// Скільки їх; `None` — не сказано.
        count: Option<u32>,
        /// Найновіший; 0 — не сказано.
        top: i32,
        /// До якого прочитали; 0 — не сказано.
        seen: i32,
    },
    /// Чи показувати групу з темами одним чатом.
    Flat {
        /// Група.
        chat: i64,
        /// Чи одним.
        on: bool,
    },
    /// Усі розмови «Збереженого», від найновіших: чиє, останнє повідомлення й чи закріплено.
    Saved {
        /// Чат із собою.
        chat: i64,
        /// Вони.
        all: Vec<(i64, i32, bool)>,
        /// Це вони всі: чого тут немає, того вже немає.
        whole: bool,
    },
}

/// Що змінилось: за цим ядро оновлює показане.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Touched {
    /// Чи змінився список чатів.
    pub list: bool,
    /// Чати, у яких змінилась шапка.
    pub headers: BTreeSet<i64>,
    /// Нові й змінені: (чат, номер) → номер, який було, чи 0. Ненадіслані — від'ємні.
    pub messages: BTreeMap<(i64, i64), i64>,
    /// Яких більше немає.
    pub gone: BTreeSet<(i64, i64)>,
    /// Чати, про які треба перепитати сервер.
    pub unsure: BTreeSet<i64>,
    /// Чати, у яких змінилось відкладене, що ще в черзі.
    pub later: BTreeSet<i64>,
    /// Чати, чию історію забуто; `None` — усі, крім каналів.
    pub forgotten: BTreeSet<Option<i64>>,
    /// Групи, у яких змінився список тем.
    pub topics: BTreeSet<i64>,
    /// Теми, про які треба перепитати сервер.
    pub unsure_topics: BTreeSet<Room>,
    /// Чати, у яких змінились закріплені повідомлення.
    pub pins: BTreeSet<i64>,
    /// Чати, чиї закріплені треба спитати: котресь із них тут немає.
    pub unsure_pins: BTreeSet<i64>,
    /// Розмови, чию чернетку змінив сервер.
    pub drafts: BTreeSet<Room>,
    /// Чи змінились самі папки.
    pub folders: bool,
    /// Розмови, у яких є нове для людини.
    pub rings: BTreeMap<Room, Rings>,
    /// Документи, про які сервер щойно розповів.
    pub docs: BTreeSet<i64>,
    /// Набори.
    pub packs: BTreeSet<i64>,
    /// Переліки.
    pub lists: BTreeSet<List>,
    /// Розмови, де змінилась клавіатура бота.
    pub boards: BTreeSet<Room>,
}

/// З чого мережі починати.
#[derive(Clone, Default)]
pub struct Snapshot {
    /// Стан скриньки; `None` — акаунт щойно увійшов.
    pub state: Option<SyncState>,
    /// Чи завантажено весь список чатів.
    pub listed: bool,
    /// Стани каналів.
    pub channels: Vec<ChannelState>,
    /// (чат, право звертатись).
    pub hashes: Vec<(i64, i64)>,
    /// Черга надсилання, від найстарішого.
    pub outbox: Vec<Outgoing>,
    /// (чат, номер): прочитане, про яке сервер ще не знає.
    pub reads: Vec<(i64, i32)>,
    /// Відкриті одноразові, про які сервер ще не знає.
    pub opened: Vec<i32>,
    /// Те саме, що `reads`, але по темах.
    pub topic_reads: Vec<(Room, i32)>,
    /// Чернетки, про які сервер ще не знає; порожня — її стерто.
    pub drafts: Vec<Draft>,
    /// Чиї спільні налаштування сповіщень треба спитати.
    pub unhushed: Vec<Hush>,
    /// Те саме про голосові: чат і номер.
    pub heard: Vec<(i64, i32)>,
}

/// Чати одного акаунта у відкритій базі.
pub struct Chats<'a> {
    conn: &'a mut Connection,
    space: i64,
    ring: Option<&'a Ring>,
}

impl std::fmt::Debug for Chats<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Chats(..)")
    }
}

const TABLES: [&str; 33] = [
    "tg_reach",
    "tg_board",
    "tg_inline",
    "tg_doc",
    "tg_set",
    "tg_shelf",
    "tg_place",
    "tg_mute",
    "tg_inbox",
    "tg_packet",
    "tg_early",
    "tg_secret",
    "tg_goodbye",
    "tg_group",
    "tg_opened",
    "tg_heard",
    "tg_file",
    "tg_small",
    "tg_face",
    "tg_sync",
    "tg_channel",
    "tg_peer",
    "tg_dialog",
    "tg_message",
    "tg_outbox",
    "tg_topic",
    "tg_draft",
    "tg_folder_chat",
    "tg_folder",
    "tg_extra",
    "tg_reaction",
    "tg_poll",
    "tg_answer",
];

impl Database {
    /// Чати акаунта з простором `space`. `ring` — кільце ключів секретних чатів: без нього вони є в
    /// списку, але прочитати їх не можна.
    pub fn chats<'a>(&'a mut self, space: u32, ring: Option<&'a Ring>) -> Chats<'a> {
        Chats {
            conn: &mut self.conn,
            space: space.into(),
            ring,
        }
    }

    /// Простори, для яких є чати: зіставлення з keyring знаходить сиріт після обірваного виходу.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn chat_spaces(&self) -> Result<Vec<u32>, StoreError> {
        let mut found = BTreeSet::new();
        for table in TABLES {
            let mut s = self
                .conn
                .prepare(&format!("SELECT DISTINCT space FROM {table}"))?;
            for space in s.query_map([], |r| r.get::<_, u32>(0))? {
                found.insert(space?);
            }
        }
        Ok(found.into_iter().collect())
    }

    /// Стирає чати акаунта: рядки й журнал.
    ///
    /// # Errors
    /// Помилка SQLite; журнал не злився — [`StoreError::Unexpected`].
    pub fn erase_chats(&mut self, space: u32) -> Result<(), StoreError> {
        self.drop_inbox(space)?;
        let tx = self.conn.transaction()?;
        for table in TABLES {
            tx.execute(&format!("DELETE FROM {table} WHERE space = ?1"), [space])?;
        }
        tx.commit()?;
        self.truncate_wal()
    }
}

#[cfg(test)]
#[cfg(unix)]
#[allow(clippy::indexing_slicing, clippy::arithmetic_side_effects)]
mod tests;
