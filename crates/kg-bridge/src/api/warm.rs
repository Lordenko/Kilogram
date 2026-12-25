//! Повернення в чат: де людина спинилась, що відкрити після пароля і яких закритих чатів у пам'яті
//! більше не тримати.

use flutter_rust_bridge::frb;
use kg_ipc::{Spot, WarmAsk};

use super::send;

/// Новина про повернення: заповнено рівно одне поле.
#[derive(Clone, Copy)]
pub struct WarmInfo {
    /// Розмова, яка була на екрані до блокування: відкрити її.
    pub resume: Option<RoomInfo>,
    /// Розмова, яку саме відкривають, стояла тут.
    pub stood: Option<SpotInfo>,
    /// Закриту розмову в пам'яті більше не тримати.
    pub forget: Option<RoomInfo>,
}

/// Чат або одна його тема.
#[derive(Clone, Copy)]
pub struct RoomInfo {
    /// Чат.
    pub chat: i64,
    /// Тема; 0 — чат увесь.
    pub topic: i32,
}

/// Те саме, що `kg_ipc::Spot`.
#[derive(Clone, Copy)]
pub struct SpotInfo {
    /// Чат.
    pub chat: i64,
    /// Тема; 0 — чат увесь.
    pub topic: i32,
    /// Перше видиме повідомлення.
    pub id: i32,
    /// Наскільки верх екрана нижчий за його верх, логічні пікселі.
    pub shift: i32,
}

/// Відкрита розмова тепер стоїть тут; `id` 0 — на кінці.
#[frb(sync)]
pub fn stand_at(chat: i64, topic: i32, id: i32, shift: i32) {
    let shift = if id == 0 { 0 } else { shift };
    send(&kg_ipc::ToCore::Warm(WarmAsk::Place(Spot {
        chat,
        topic,
        id,
        shift,
    })));
}
