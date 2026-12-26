//! Медіа понад перегляд: автозавантаження за видом чату, обрізання відео, кружечок і музика
//! (`ARCHITECTURE.md` §1.19).

use flutter_rust_bridge::frb;
use kg_ipc::{LoadLimit, LoadRules, StudioAsk};

use super::send;

/// Новина: заповнено рівно одне поле.
#[derive(Clone)]
pub struct StudioInfo {
    /// Що забирається без натиску.
    pub loads: Option<LoadsInfo>,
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

fn studio(ask: StudioAsk) {
    send(&kg_ipc::ToCore::Studio(ask));
}
