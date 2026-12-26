//! Медіа понад перегляд: автозавантаження за видом чату, обрізання відео, кружечок і музика
//! (`ARCHITECTURE.md` §1.19).

use flutter_rust_bridge::frb;
use kg_ipc::{LoadLimit, LoadRules, MusicAsk, StudioAsk};

use super::{PlayTroubleWhy, send};

/// Новина: заповнено рівно одне поле.
#[derive(Clone)]
pub struct StudioInfo {
    /// Що забирається без натиску.
    pub loads: Option<LoadsInfo>,
    /// Відповідь на `trim_picked`.
    pub trimmed: Option<TrimmedInfo>,
    /// Камера кружечка дала перший кадр: його малює `Texture` каналу `kilogram/round`.
    pub lens: Option<LensInfo>,
    /// Що з музикою.
    pub music: Option<MusicInfo>,
    /// Черга музики.
    pub songs: Option<SongsInfo>,
}

/// Музика; `now` немає — її закрито.
#[derive(Clone, Copy)]
pub struct MusicInfo {
    /// Пісня, яка грає чи стоїть на паузі.
    pub now: Option<SongNow>,
}

/// Пісня, яка грає чи стоїть на паузі.
#[derive(Clone, Copy)]
pub struct SongNow {
    /// Чат.
    pub chat: i64,
    /// Номер повідомлення.
    pub id: i64,
    /// На якому місці, мілісекунд; далі час рахує Dart.
    pub at: u32,
    /// Що з нею.
    pub stage: SongStage,
    /// Чому замовкла, якщо не сама й не за проханням.
    pub trouble: Option<PlayTroubleWhy>,
}

/// Те саме, що `kg_ipc::MusicStage`.
#[derive(Clone, Copy)]
pub enum SongStage {
    /// Файл ще в дорозі, або декодер шукає місце.
    Loading,
    /// Звучить.
    Playing,
    /// Мовчить.
    Paused,
}

/// Черга: музика чату довкола пісні, від давнішої.
#[derive(Clone)]
pub struct SongsInfo {
    /// Чат.
    pub chat: i64,
    /// Самі пісні.
    pub songs: Vec<SongInfo>,
}

/// Пісня черги.
#[derive(Clone)]
pub struct SongInfo {
    /// Номер повідомлення.
    pub id: i64,
    /// Скільки триває, секунд; 0 — невідомо.
    pub seconds: u32,
    /// Виконавець і назва або ім'я файла.
    pub title: String,
}

/// Кадр камери, пікселів.
#[derive(Clone, Copy)]
pub struct LensInfo {
    /// Ширина.
    pub width: u32,
    /// Висота.
    pub height: u32,
}

/// Що від вибраного відео піде далі.
#[derive(Clone, Copy)]
pub struct TrimmedInfo {
    /// Котрий із вибраних.
    pub place: u8,
    /// `None` — не вийшло, і відео лишилось попереднім.
    pub kept: Option<PartInfo>,
}

/// Відрізок відео.
#[derive(Clone, Copy)]
pub struct PartInfo {
    /// Від якої мілісекунди.
    pub from: u32,
    /// До якої.
    pub to: u32,
    /// Скільки це байтів.
    pub size: i64,
    /// Це все відео: відрізаного немає.
    pub whole: bool,
}

/// Те саме, що `kg_ipc::LoadRules`.
#[derive(Clone, Copy)]
pub struct LoadsInfo {
    /// Люди, боти, секретні чати й «Збережене».
    pub people: LoadsUpTo,
    /// Групи.
    pub groups: LoadsUpTo,
    /// Канали.
    pub channels: LoadsUpTo,
}

/// Який файл забирати без натиску.
#[derive(Clone, Copy)]
pub enum LoadsUpTo {
    /// Жодного.
    Nothing,
    /// До 1 МіБ.
    Mib1,
    /// До 5 МіБ.
    Mib5,
    /// До 20 МіБ.
    Mib20,
    /// Будь-який.
    Any,
}

impl LoadsUpTo {
    const fn limit(self) -> LoadLimit {
        match self {
            Self::Nothing => LoadLimit::Nothing,
            Self::Mib1 => LoadLimit::Mib1,
            Self::Mib5 => LoadLimit::Mib5,
            Self::Mib20 => LoadLimit::Mib20,
            Self::Any => LoadLimit::Any,
        }
    }
}

/// Що забирати без натиску в чатах кожного виду. Вимикач `set_autoload` сильніший. Відповідь —
/// `loads`.
#[frb(sync)]
pub fn set_loads(rules: LoadsInfo) {
    studio(StudioAsk::Loads(LoadRules {
        people: rules.people.limit(),
        groups: rules.groups.limit(),
        channels: rules.channels.limit(),
    }));
}

/// Що зробила з вибраним фото людина. Міряється в пікселях того, що дало [`show_origin`], уже
/// віддзеркаленого й повернутого — саме в такому порядку.
#[derive(Clone)]
pub struct PhotoEdit {
    /// Віддзеркалити зліва направо.
    pub flip: bool,
    /// Повернути за стрілкою, чвертей.
    pub quarters: u8,
    /// Що лишити.
    pub frame: FrameInfo,
    /// Намальоване поверх: RGBA, помножене на прозорість, завбільшки з рамку. Текст малює UI, бо
    /// шрифти — в нього.
    pub ink: Option<Vec<u8>>,
}

/// Рамка на картинці, пікселів.
#[derive(Clone, Copy)]
pub struct FrameInfo {
    /// Від лівого краю.
    pub left: u32,
    /// Від верхнього.
    pub top: u32,
    /// Завширшки.
    pub width: u32,
    /// Заввишки.
    pub height: u32,
}

/// Дати вибране фото `place` таким, яким його взяли, і великим. Відповідь — `picture` виду
/// `Origin`; вибраного вже немає — нічого.
#[frb(sync)]
pub fn show_origin(place: u8) {
    #[cfg(target_os = "linux")]
    crate::pictures::show_origin(place);
    #[cfg(not(target_os = "linux"))]
    let _ = place;
}

/// Змінити вибране фото `place`; без `edit` — повернути, яким було. На диск нічого не йде:
/// правлене чекає в пам'яті, доки його надішлють. Відповідь — `picture` виду `Picked`, а з
/// `trouble` — не вийшло, і фото лишилось попереднім.
#[frb(sync)]
pub fn edit_picked(place: u8, edit: Option<PhotoEdit>) {
    #[cfg(target_os = "linux")]
    crate::pictures::edit(place, edit);
    #[cfg(not(target_os = "linux"))]
    let _ = (place, edit);
}

/// Лишити від вибраного відео `place` мілісекунди від `from` до `to`; від 0 до кінця — усе. Файла
/// людини це не міняє. Відповідь — `trimmed`, а за нею нова обкладинка: `picture` виду `Picked`.
#[frb(sync)]
pub fn trim_picked(place: u8, from: u32, to: u32) {
    studio(StudioAsk::Trim { place, from, to });
}

/// Писати кружечок: камера й мікрофон. Далі — те саме, що й про голосове: `record`, `send_voice` і
/// `drop_voice`, а кадри камери — `lens`.
#[frb(sync)]
pub fn record_round() {
    studio(StudioAsk::Round);
}

/// Грати музику повідомлення `id` чату `chat` від місця `from` мілісекунд, а далі — чергою, пісні
/// того самого чату. Відповіді — `music` і `songs`.
#[frb(sync)]
pub fn play_song(chat: i64, id: i64, from: u32) {
    music(MusicAsk::Play { chat, id, from });
}

/// Спинити музику на її місці.
#[frb(sync)]
pub fn pause_music() {
    music(MusicAsk::Pause);
}

/// Грати далі.
#[frb(sync)]
pub fn resume_music() {
    music(MusicAsk::Resume);
}

/// Наступна пісня черги.
#[frb(sync)]
pub fn next_song() {
    music(MusicAsk::Next);
}

/// Попередня пісня; далеко від початку — та сама спочатку.
#[frb(sync)]
pub fn previous_song() {
    music(MusicAsk::Previous);
}

/// На місце `at` мілісекунд. На паузі музика й далі мовчить.
#[frb(sync)]
pub fn seek_music(at: u32) {
    music(MusicAsk::Seek(at));
}

/// Музики більше не треба.
#[frb(sync)]
pub fn close_music() {
    music(MusicAsk::Close);
}

fn music(ask: MusicAsk) {
    studio(StudioAsk::Music(ask));
}

fn studio(ask: StudioAsk) {
    send(&kg_ipc::ToCore::Studio(ask));
}
