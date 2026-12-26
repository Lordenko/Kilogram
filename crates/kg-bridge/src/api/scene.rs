//! Вигляд чату, люди в мережі, згадки й рух (`ARCHITECTURE.md` §1.20).

use flutter_rust_bridge::frb;
use kg_ipc::{Motion, SceneAsk};

use super::send;

/// Новина про вигляд: заповнено рівно одне поле.
#[derive(Clone)]
pub struct SceneInfo {
    /// Біти `kg_ipc::motion_off`: що людина вимкнула.
    pub motion_off: Option<u8>,
    /// Чи просить система менше руху.
    pub calm: Option<bool>,
    /// Коли бачили цих людей.
    pub presence: Option<Vec<PresenceInfo>>,
    /// Скільки учасників групи в мережі.
    pub crowd: Option<CrowdInfo>,
    /// Вигляд чату.
    pub dress: Option<DressInfo>,
    /// З чого вибирати вигляд.
    pub outfits: Option<OutfitsInfo>,
    /// Хто ми в цьому акаунті.
    pub me: Option<MeInfo>,
    /// Фото шпалер.
    pub photo: Option<WallPhotoInfo>,
}

/// Коли бачили одну людину.
#[derive(Clone, Copy)]
pub struct PresenceInfo {
    /// Хто.
    pub user: i64,
    /// Що відомо.
    pub kind: PresenceKind,
    /// Для [`PresenceKind::Online`] — до якого часу, для [`PresenceKind::Offline`] — коли пішла,
    /// Unix; решті — 0.
    pub at: i32,
}

/// Те саме, що `kg_ipc::Presence`.
#[derive(Clone, Copy)]
pub enum PresenceKind {
    /// Невідомо чи дуже давно.
    Unknown,
    /// У мережі.
    Online,
    /// Пішла.
    Offline,
    /// Недавно.
    Recently,
    /// Цього тижня.
    Week,
    /// Цього місяця.
    Month,
}

/// Скільки учасників у мережі.
#[derive(Clone, Copy)]
pub struct CrowdInfo {
    /// Чат.
    pub chat: i64,
    /// Скільки; 0 — невідомо.
    pub online: u32,
}

/// Вигляд одного чату; без теми й шпалер — як у застосунку.
#[derive(Clone)]
pub struct DressInfo {
    /// Чат.
    pub chat: i64,
    /// Тема.
    pub theme: Option<ChatThemeInfo>,
    /// Шпалери: вони важливіші за шпалери теми.
    pub wall: Option<WallInfo>,
    /// Шпалери поставив співрозмовник для обох.
    pub theirs: bool,
}

/// Те саме, що `kg_ipc::ChatTheme`.
#[derive(Clone)]
pub struct ChatThemeInfo {
    /// Емодзі, за яким тему впізнають усі застосунки.
    pub emoji: String,
    /// На світлому.
    pub light: PaintInfo,
    /// На темному.
    pub dark: PaintInfo,
}

/// Те саме, що `kg_ipc::Paint`.
#[derive(Clone)]
pub struct PaintInfo {
    /// Акцент, RGB.
    pub accent: u32,
    /// Своя бульбашка, RGB: від жодного кольору до чотирьох.
    pub bubble: Vec<u32>,
    /// Шпалери.
    pub wall: WallInfo,
}

/// Те саме, що `kg_ipc::Wall`, а мініатюра — вже пікселями.
#[derive(Clone)]
pub struct WallInfo {
    /// Номер; 0 — лише кольори.
    pub id: i64,
    /// Кольори тла, RGB.
    pub colors: Vec<u32>,
    /// Куди йде перехід двох кольорів, градусів.
    pub turn: u16,
    /// Сила візерунка, від −100 до 100.
    pub depth: i32,
    /// Чи є візерунок.
    pub pattern: bool,
    /// Чи є фото: [`show_wall`].
    pub photo: bool,
    /// Для темної теми.
    pub dark: bool,
    /// Фото розмите.
    pub blur: bool,
    /// Ширина мініатюри; 0 — її немає.
    pub tiny_width: u32,
    /// Висота.
    pub tiny_height: u32,
    /// Пікселі RGBA.
    pub tiny: Vec<u8>,
}

/// З чого вибирати вигляд чату.
#[derive(Clone)]
pub struct OutfitsInfo {
    /// Ще завантажується.
    pub loading: bool,
    /// Не вийшло.
    pub failed: bool,
    /// Теми.
    pub themes: Vec<ChatThemeInfo>,
    /// Шпалери.
    pub walls: Vec<WallInfo>,
}

/// Хто ми в цьому акаунті.
#[derive(Clone, Copy)]
pub struct MeInfo {
    /// Номер: ним просять і фото.
    pub chat: i64,
    /// Номер фото; 0 — немає.
    pub photo: i64,
}

/// Фото шпалер.
#[derive(Clone)]
pub struct WallPhotoInfo {
    /// Номер шпалер.
    pub wall: i64,
    /// Ширина; 0 — фото не розібрати.
    pub width: u32,
    /// Висота.
    pub height: u32,
    /// Пікселі RGBA.
    pub rgba: Vec<u8>,
}

/// Змінити, що не рухається: біти `kg_ipc::motion_off`.
#[frb(sync)]
pub fn set_motion(off: u8) {
    if let Some(motion) = Motion::new(off) {
        send(&kg_ipc::ToCore::Scene(SceneAsk::Motion(motion)));
    }
}

/// Згадку чи реакцію в повідомленні видно людині.
#[frb(sync)]
pub fn saw_stir(chat: i64, id: i64) {
    send(&kg_ipc::ToCore::Scene(SceneAsk::Seen { chat, id }));
}

/// Назвати теми й шпалери.
#[frb(sync)]
pub fn ask_outfits() {
    send(&kg_ipc::ToCore::Scene(SceneAsk::Outfits));
}

/// Вдягнути чат у тему; порожня — зняти.
#[frb(sync)]
pub fn wear_theme(chat: i64, emoji: String) {
    let emoji = emoji.as_str();
    send(&kg_ipc::ToCore::Scene(SceneAsk::Wear { chat, emoji }));
}

/// Поставити чату шпалери; 0 — зняти.
#[frb(sync)]
pub fn hang_wall(chat: i64, wall: i64, both: bool) {
    send(&kg_ipc::ToCore::Scene(SceneAsk::Hang { chat, wall, both }));
}

/// Дати фото шпалер зі стороною до `side` пікселів.
#[frb(sync)]
pub fn show_wall(wall: i64, side: u32) {
    #[cfg(target_os = "linux")]
    crate::pictures::show_wall(wall, side);
    #[cfg(not(target_os = "linux"))]
    let _ = (wall, side);
}

/// Кольори однієї теми застосунку в чаті з темою чи шпалерами: чужі кольори — недовірені, тож усе,
/// що на них лежить, підсунуто до читного. `colors` — усі місця ролей (`Design.light`).
#[frb(sync)]
#[must_use]
pub fn dress_colors(
    colors: Vec<i32>,
    accent: Option<u32>,
    bubble: Vec<u32>,
    wall: Option<BackInfo>,
) -> Vec<i32> {
    let wall = wall.map(|wall| kg_theme::Back {
        colors: wall.colors,
        depth: wall.depth,
        photo: wall.photo,
    });
    kg_theme::dress(&colors, accent, &bubble, wall.as_ref()).unwrap_or(colors)
}

/// Тло чату для [`dress_colors`].
#[derive(Clone)]
pub struct BackInfo {
    /// Кольори, RGB.
    pub colors: Vec<u32>,
    /// Сила візерунка від −100 до 100; 0 — його немає.
    pub depth: i32,
    /// Поверх — фото.
    pub photo: bool,
}
