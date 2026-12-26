//! Протокол між ядром і UI-процесом (`ARCHITECTURE.md` §1.6, §2; інваріанти 10 і 17).
//!
//! - [`Receiver`], [`Buffers`] — кадри: довжина `u32`, вид `u16`, тіло. Ліміт тіла залежить від
//!   виду й перевіряється до читання.
//! - [`ToCore`], [`ToUi`] — усе, що може перетнути межу. Кодек канонічний: одне повідомлення —
//!   рівно один запис.
//! - [`BUILD`] — збірка протоколу: обидва боки мусять бути зібрані з однієї схеми.
//!
//! Обидва боки не довіряють одне одному: ядро — бо UI розбирає недовірене, UI — бо так дешевше,
//! ніж доводити зворотне. Будь-яка помилка тут означає «вбити UI й заблокуватись».
#![forbid(unsafe_code)]
#![deny(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

mod actions;
mod calls;
mod chats;
mod duty;
mod extra;
mod files;
mod frame;
mod guard;
mod look;
mod marks;
mod panel;
mod play;
mod reach;
mod scene;
mod schema;
mod search;
mod spot;
mod studio;
mod system;
mod talk;
mod warm;
mod wire;

pub use actions::{
    ActAsk, ActNews, COMMENT_MAX, InviteAsk, InviteChat, InviteInfo, InviteList, Invited,
    MESSAGES_MAX, PICKED_MAX, ReplyTo, ReportInfo, ReportStep, RowAct, Seek, Someone, TAG_COLORS,
    TagAsk, TagList, WhoList, chat_acts,
};
pub use calls::{CallAsk, CallEnd, CallInfo, CallNews, CallStage, Covered, EMOJI, Gear};
pub use chats::{
    CHAT_ROWS_MAX, ChatInfo, ChatKind, ChatList, ChatRefusal, ChatRow, ChatView, Content, Delivery,
    History, LINE_MAX, MESSAGE_MAX, Media, Message, Once, Origin, PRINT_LEN, Part, ROW_TAGS_MAX,
    Reply, SHOWN_MESSAGE_MAX, SecretInfo, SecretStage, TINY_MAX,
};
pub use duty::{
    AboutAsk, AdAct, AdInfo, AdList, AdPlace, AdReport, AdStep, BOT_CHATS_MAX, BotBar, BotInfo,
    BotList, CHOICE_MAX, CardInfo, DutyAsk, DutyNews, FactsInfo, FoundBot, Guard, LaterAsk,
    LaterList, LinkAsk, LinkInfo, LinkStep, Named, NewPoll, PollAsk, Posted, ReactAct, Reacting,
    ReactionChoice, SPONSOR_MAX, Trust, WHEN_ONLINE, bot_chats, bot_rights,
};
pub use extra::{
    ANSWERS_MAX, AnswerInfo, MessageExtra, POLL_TEXT_MAX, PollInfo, REACTIONS_MAX, ReactionInfo,
    ReactionMark, SOLUTION_MAX, poll_bits,
};
pub use files::{
    CACHE_KINDS, COVER_MAX, COVER_SIDE, CacheKind, CacheLimit, CacheUse, FACE_MAX, FileAsk,
    FileNews, FileTrouble, Need, OnceFor, PART_MAX, PHOTO_MAX, PICKS_MAX, PICTURE_MAX, PictureOf,
    SHOWN_PIXELS_MAX, SHOWN_SIDE_MAX,
};
pub use frame::{Buffers, FrameError, HEADER_LEN, Heap, MAX_BODY, Receiver, Step};
pub use guard::{
    ACCOUNTS_MAX, AccountEvent, AccountRow, Accounts, DEVICE_TEXT_MAX, DEVICES_MAX, Device,
    DeviceRefusal, Entering, GuardAsk, GuardDone, GuardNews, GuardRefusal,
};
pub use look::{
    DESIGN_MAX, DesignState, LOCK_LOOK_LEN, LookAsk, LookNews, ThemeChoice, lock_ground,
};
pub use marks::{MARKS_BYTES_MAX, MARKS_MAX, Mark, MarkKind, URL_MAX, cover, pack, unpack};
pub use panel::{
    DOCS_MAX, DocInfo, DragStep, EMOJI_LEN, Glyph, Glyphs, Keep, LIBRARY, PanelAsk, PanelNews,
    Place, SETS_MAX, SetInfo, Tab, USED_MAX,
};
pub use play::{
    CLIP_FRAMES_MAX, CLIP_RATE, CLIP_SIDE_MAX, FILM_RATE, FILM_SIDE_MAX, FILMS, LEVEL_MAX,
    MediaKind, PlayAsk, PlayNews, PlayTrouble, Speed, WAVE_COLUMNS, WAVE_MAX, pack_wave,
    unpack_wave,
};
pub use reach::{
    BoardInfo, CARD_TEXT_MAX, COMMANDS_MAX, CommandInfo, CommandList, CommentsInfo, ContactInfo,
    DEED_NAMES_MAX, DeedInfo, DeedKind, FACES_MAX, FILL_MAX, ForumAct, Gift, HINTS_MAX, Hint,
    HintKind, HintList, INLINE_MAX, InlineAct, InlineItem, InlineList, InlineStep, JoinInfo,
    JoinStep, KEYS_MAX, KeyInfo, KeyKind, KeyLook, Keys, MenuKind, MessageReach, PeerWanted,
    PlaceInfo, PressStep, Pressed, Quest, ReachAsk, ReachNews, SAVED_MAX, Said, SavedChat,
    SavedList, SavedTag, TAGS_MAX, TOAST_MAX, TOPIC_PINS_MAX, Thing, WebCard, board_bits, consent,
    is_on_earth,
};
pub use scene::{
    COLORS_MAX, ChatTheme, Motion, OUTFITS_MAX, PRESENCE_MAX, Paint, Presence, SCENE_MAX, Scene,
    SceneAsk, SceneNews, THEME_NAME_MAX, WALL_PHOTO_MAX, Wall, Wearing, motion_off,
};
pub use schema::{
    CodeVia, Link, LockPrefs, LoginRefusal, LoginStep, PASSWORD_MAX, QR_SIDE_MAX, Refusal,
    SECRET_BODY_MAX, SHOWN_TEXT_MAX, Status, ToCore, ToUi,
};
pub use search::{ChatPrefs, Found, FoundChat, FoundMessage, QUERY_MAX, SearchAsk, SearchFilter};
pub use spot::read_spot;
pub use studio::{
    LoadLimit, LoadRules, Music, MusicAsk, MusicStage, PICKED, REPLAY, SONG_TITLE_MAX, SONGS_EACH,
    SONGS_MAX, Song, StudioAsk, StudioNews, Trimmed,
};
pub use system::{
    LastSeen, Notify, PROXY_LINK_MAX, Privacy, PrivacyRefusal, ProxyInfo, ProxyRefusal, SystemAsk,
    SystemNews,
};
pub use talk::{
    Bare, ChatAct, DraftInfo, FORWARD_MAX, FolderAsk, FolderBody, FolderChat, FolderInfo,
    FolderList, Many, Notice, Numbers, PLACES_MAX, PinAct, PinList, Places, TITLE_MAX,
    TOPIC_ROWS_MAX, TalkAsk, TalkNews, TopicAct, TopicInfo, TopicList, TopicRow, TypingAct,
    TypingInfo,
};
pub use warm::{Spot, WarmAsk, WarmNews};
pub use wire::WireError;

/// Прапорці папки: [`FolderBody::flags`]. Ті самі числа, що й у базі (`kg-store::folder_flags`);
/// що вони збігаються, перевіряє тест ядра.
pub mod folder_bits {
    /// Крім тих, що мовчать.
    pub const NO_MUTED: u32 = 1;
    /// Крім прочитаних.
    pub const NO_READ: u32 = 1 << 1;
    /// Крім архівних.
    pub const NO_ARCHIVED: u32 = 1 << 2;
    /// Нею поділились: видів і вилучених у такої немає.
    pub const SHARED: u32 = 1 << 3;
    /// Контакти.
    pub const CONTACTS: u32 = 1 << 16;
    /// Люди не з контактів.
    pub const STRANGERS: u32 = 1 << 17;
    /// Групи.
    pub const GROUPS: u32 = 1 << 18;
    /// Канали.
    pub const BROADCASTS: u32 = 1 << 19;
    /// Боти.
    pub const BOTS: u32 = 1 << 20;
}

/// Збірка протоколу: FNV-1a вихідного коду схеми й кадрів і версії пакета. Ядро й UI з різних
/// збірок не зрозуміли б одне одного мовчки, а номер версії протоколу забувають збільшити.
/// Не захист: підміну бінарника закриває інваріант 12.
pub const BUILD: u64 = {
    let mut hash = 0xcbf2_9ce4_8422_2325;
    hash = fnv(hash, include_bytes!("schema.rs"));
    hash = fnv(hash, include_bytes!("chats.rs"));
    hash = fnv(hash, include_bytes!("duty.rs"));
    hash = fnv(hash, include_bytes!("extra.rs"));
    hash = fnv(hash, include_bytes!("files.rs"));
    hash = fnv(hash, include_bytes!("calls.rs"));
    hash = fnv(hash, include_bytes!("marks.rs"));
    hash = fnv(hash, include_bytes!("talk.rs"));
    hash = fnv(hash, include_bytes!("search.rs"));
    hash = fnv(hash, include_bytes!("guard.rs"));
    hash = fnv(hash, include_bytes!("system.rs"));
    hash = fnv(hash, include_bytes!("play.rs"));
    hash = fnv(hash, include_bytes!("panel.rs"));
    hash = fnv(hash, include_bytes!("studio.rs"));
    hash = fnv(hash, include_bytes!("look.rs"));
    hash = fnv(hash, include_bytes!("warm.rs"));
    hash = fnv(hash, include_bytes!("actions.rs"));
    hash = fnv(hash, include_bytes!("scene.rs"));
    hash = fnv(hash, include_bytes!("reach.rs"));
    hash = fnv(hash, include_bytes!("wire.rs"));
    hash = fnv(hash, include_bytes!("frame.rs"));
    hash = fnv(hash, env!("CARGO_PKG_VERSION").as_bytes());
    fnv(hash, &[cfg!(feature = "dev") as u8])
};

const fn fnv(mut hash: u64, mut bytes: &[u8]) -> u64 {
    while let [first, rest @ ..] = bytes {
        hash = (hash ^ *first as u64).wrapping_mul(0x0000_0100_0000_01b3);
        bytes = rest;
    }
    hash
}
