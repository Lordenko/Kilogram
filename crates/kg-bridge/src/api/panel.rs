//! Панель емодзі, стікерів і GIF, власні емодзі, перетягнуте й вставлене: типи й команди для Dart.
//!
//! Файл документа просять так само, як і файл повідомлення, але з чату `kg_ipc::LIBRARY`:
//! `show_picture` — картинка чи мініатюра, `play_sticker` — рухомий стікер, `play_film` — GIF.

use flutter_rust_bridge::frb;

use super::{ChatRefusedWhy, MediaKind, send};

/// Новина панелі: заповнено рівно одне поле.
#[derive(Clone)]
pub struct PanelInfo {
    /// Набори сторінки: свої чи знайдені, усі нараз.
    pub sets: Option<SetListInfo>,
    /// Документи.
    pub docs: Option<DocListInfo>,
    /// Не вийшло.
    pub failed: Option<PanelFailedInfo>,
    /// Над вікном щось тримають.
    pub drag: Option<DragStep>,
    /// Емодзі, якими людина користувалась.
    pub used: Option<UsedEmojiInfo>,
    /// Набір, про який спитав [`show_set_of`].
    pub met: Option<SetInfo>,
}

/// Сторінка панелі.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelTab {
    /// Емодзі: звичайні й власні.
    Emoji,
    /// Стікери.
    Stickers,
    /// GIF.
    Gifs,
}

/// Звідки документи.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PanelPlace {
    /// Вид.
    pub kind: PanelPlaceKind,
    /// Для знайденого — на якій сторінці.
    pub tab: PanelTab,
    /// Номер набору; у решти 0.
    pub set: i64,
}

/// Вид [`PanelPlace`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelPlaceKind {
    /// Нещодавні стікери.
    Recent,
    /// Улюблені стікери.
    Faved,
    /// Збережені GIF.
    Gifs,
    /// Знайдене.
    Found,
    /// Набір.
    Set,
    /// Власні емодзі, про які спитав [`ask_emoji`].
    Emoji,
}

/// Набір.
#[derive(Clone)]
pub struct SetInfo {
    /// Номер.
    pub id: i64,
    /// Назва.
    pub title: String,
    /// Скільки в ньому.
    pub count: u32,
    /// Чи він уже серед своїх.
    pub added: bool,
    /// Набір власних емодзі.
    pub emoji: bool,
    /// Документ, яким його позначити; 0 — ще невідомо.
    pub cover: i64,
}

/// Набори.
#[derive(Clone)]
pub struct SetListInfo {
    /// Чиї.
    pub tab: PanelTab,
    /// Це знайдене, а не свої.
    pub found: bool,
    /// Самі вони.
    pub sets: Vec<SetInfo>,
}

/// Стікер, GIF чи власне емодзі.
#[derive(Clone)]
pub struct DocInfo {
    /// Номер.
    pub id: i64,
    /// Ширина; 0 — невідома.
    pub width: u32,
    /// Висота; 0 — невідома.
    pub height: u32,
    /// Довжина, байтів.
    pub size: i64,
    /// Чим він є для екрана.
    pub kind: MediaKind,
    /// Емодзі, якому відповідає.
    pub emoji: String,
    /// Одноколірне: його фарбують у колір тексту.
    pub tint: bool,
    /// Надіслати його може лише Premium.
    pub premium: bool,
    /// Серед улюблених чи збережених.
    pub kept: bool,
    /// Мініатюра: ширина; 0 — її немає.
    pub tiny_width: u32,
    /// Мініатюра: висота.
    pub tiny_height: u32,
    /// Мініатюра: пікселі RGBA.
    pub tiny: Vec<u8>,
}

/// Документи.
#[derive(Clone)]
pub struct DocListInfo {
    /// Звідки.
    pub place: PanelPlace,
    /// Перша частина: те, що було, забути. Для [`PanelPlaceKind::Emoji`] — завжди додати.
    pub start: bool,
    /// Остання частина. Для пошуку — чи більше немає взагалі.
    pub end: bool,
    /// Самі вони.
    pub docs: Vec<DocInfo>,
}

/// Не вийшло.
#[derive(Clone, Copy)]
pub struct PanelFailedInfo {
    /// З чим.
    pub place: PanelPlace,
    /// Чому.
    pub why: ChatRefusedWhy,
    /// Скільки секунд сервер просить зачекати; 0 — не сказав.
    pub wait: u32,
}

/// Що тримають над вікном.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragStep {
    /// Файли: їх можна кинути сюди.
    Over,
    /// Уже нічого.
    Away,
    /// Кинули: далі — як після вибору в діалозі.
    Dropped,
}

/// Емодзі, яким людина користувалась.
#[derive(Clone)]
pub struct GlyphInfo {
    /// Звичайне; у власного — порожнє.
    pub text: String,
    /// Власне: номер документа; 0 — звичайне.
    pub custom: i64,
}

/// Останні емодзі.
#[derive(Clone)]
pub struct UsedEmojiInfo {
    /// Чи є Premium: без нього чужі власні емодзі не надіслати.
    pub premium: bool,
    /// Від останнього.
    pub glyphs: Vec<GlyphInfo>,
}

/// Що лишити собі.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeepWhat {
    /// Стікер — в улюблені.
    Sticker,
    /// Анімацію — у збережені GIF.
    Gif,
    /// Набір — у свої.
    Set,
}

/// Відкрито сторінку панелі. Відповідь — `panel.sets` і `panel.docs`.
#[frb(sync)]
pub fn show_panel(tab: PanelTab) {
    panel(kg_ipc::PanelAsk::Show(to_core(tab)));
}

/// Показати набір. Відповідь — `panel.docs`.
#[frb(sync)]
pub fn show_set(id: i64) {
    panel(kg_ipc::PanelAsk::Set(id));
}

/// Показати набір, із якого стікер цього повідомлення. Відповідь — `panel.met`, а тоді документи.
#[frb(sync)]
pub fn show_set_of(chat: i64, id: i64) {
    panel(kg_ipc::PanelAsk::SetOf { chat, id });
}

/// Шукати; порожнє — більше не шукати, `more` — наступну частину знайденого. `false` — задовге.
#[frb(sync)]
pub fn find_docs(tab: PanelTab, more: bool, text: String) -> bool {
    let tab = to_core(tab);
    let text = &text;
    panel(kg_ipc::PanelAsk::Find { tab, more, text })
}

/// Лишити собі чи забрати. `chat` — чат повідомлення зі стікером чи GIF, або `kg_ipc::LIBRARY`: тоді
/// `id` — номер документа чи набору.
#[frb(sync)]
pub fn keep_doc(what: KeepWhat, chat: i64, id: i64, on: bool) {
    let what = match what {
        KeepWhat::Sticker => kg_ipc::Keep::Sticker,
        KeepWhat::Gif => kg_ipc::Keep::Gif,
        KeepWhat::Set => kg_ipc::Keep::Set,
    };
    panel(kg_ipc::PanelAsk::Keep { what, chat, id, on });
}

/// Надіслати документ; `reply` — 0 чи номер повідомлення, `quiet` — без звуку в тих, хто одержить.
#[frb(sync)]
pub fn send_doc(chat: i64, topic: i32, reply: i64, doc: i64, quiet: bool) {
    panel(kg_ipc::PanelAsk::Post {
        chat,
        topic,
        reply,
        doc,
        quiet,
    });
}

/// Дізнатись про власні емодзі: не більше за двісті разом. Відповідь — `panel.docs`.
#[frb(sync)]
pub fn ask_emoji(ids: Vec<i64>) -> bool {
    let ids = kg_ipc::Numbers::pack(&ids);
    match kg_ipc::Numbers::new(&ids) {
        Ok(ids) => panel(kg_ipc::PanelAsk::Emoji(ids)),
        Err(_) => false,
    }
}

/// Узяти картинку з буфера обміну. Відповідь — `picked`, як після вибору в діалозі, чи `not_picked`.
#[frb(sync)]
pub fn paste_picture() {
    panel(kg_ipc::PanelAsk::Paste);
}

/// Якими емодзі людина користувалась, від останнього. Раз — коли панель закрито.
#[frb(sync)]
pub fn used_emoji(glyphs: Vec<GlyphInfo>) -> bool {
    let glyphs = glyphs.into_iter().map(|glyph| match glyph.custom {
        0 => kg_ipc::Glyph::Text(glyph.text),
        id => kg_ipc::Glyph::Custom(id),
    });
    let Ok(bytes) = kg_ipc::Glyphs::pack(&glyphs.collect::<Vec<_>>()) else {
        return false;
    };
    match kg_ipc::Glyphs::new(&bytes) {
        Ok(glyphs) => panel(kg_ipc::PanelAsk::Used(glyphs)),
        Err(_) => false,
    }
}

const fn to_core(tab: PanelTab) -> kg_ipc::Tab {
    match tab {
        PanelTab::Emoji => kg_ipc::Tab::Emoji,
        PanelTab::Stickers => kg_ipc::Tab::Stickers,
        PanelTab::Gifs => kg_ipc::Tab::Gifs,
    }
}

fn panel(ask: kg_ipc::PanelAsk<'_>) -> bool {
    send(&kg_ipc::ToCore::Panel(ask))
}
