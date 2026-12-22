//! Що бачить Dart. Правила — як у `kg-bridge`: лише `#[frb(sync)]`, DTO без enum із даними й без
//! `derive(Default)`, один потік для вхідних. Інакше замір показав би не той міст.

use std::thread;
use std::time::{Duration, Instant};

use flutter_rust_bridge::frb;

use crate::frb_generated::StreamSink;
use crate::history;

/// Повідомлення, готове до показу.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    /// Номер від найстарішого.
    pub id: u32,
    /// Своє — праворуч.
    pub mine: bool,
    /// Хвилина доби.
    pub minute: u32,
    /// Текст; порожній у фото без підпису.
    pub text: String,
    /// Сутності за зростанням, без перетину.
    pub entities: Vec<Entity>,
    /// Цитата над текстом.
    pub quote: Option<String>,
    /// Блок коду під текстом.
    pub code: Option<String>,
    /// Розмір фото; пікселі — [`photo`].
    pub photo: Option<PhotoSize>,
    /// Замість тексту — анімована заглушка стікера.
    pub animated: bool,
}

/// Відрізок тексту зі стилем. Межі — в UTF-16, як у Telegram і в рядках Dart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entity {
    /// Стиль.
    pub kind: EntityKind,
    /// Початок.
    pub start: u32,
    /// Кінець, не включно.
    pub end: u32,
}

/// Стиль відрізка.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntityKind {
    /// Жирне.
    Bold,
    /// Посилання.
    Link,
    /// Спойлер.
    Spoiler,
}

/// Розмір фото в пікселях.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhotoSize {
    /// Ширина.
    pub width: u32,
    /// Висота.
    pub height: u32,
}

/// Скільки повідомлень в історії до першого вхідного.
#[frb(sync)]
pub fn history_len() -> u32 {
    history::LEN
}

/// Повідомлення `from..from + count`.
#[frb(sync)]
pub fn page(from: u32, count: u32) -> Vec<Message> {
    (from..from.saturating_add(count))
        .map(history::message)
        .collect()
}

/// Пікселі фото, RGBA. Порожньо — у повідомлення фото немає.
#[frb(sync)]
pub fn photo(id: u32) -> Vec<u8> {
    history::pixels(id)
}

/// Надсилає `count` повідомлень після історії рівномірно, `per_second` на секунду. Потік у Dart
/// закінчується разом із ними.
#[frb(sync)]
pub fn incoming(from: u32, count: u32, per_second: u32, sink: StreamSink<Message>) {
    let step = Duration::from_secs(1) / per_second.max(1);
    // Не запустився — `sink` зникає разом із замиканням, і потік у Dart закінчується порожнім.
    let _ = thread::Builder::new()
        .name("incoming".into())
        .spawn(move || {
            let started = Instant::now();
            for n in 0..count {
                // Від початку, а не від попереднього: інакше похибка сну накопичується, і темп падає.
                thread::sleep((step * n).saturating_sub(started.elapsed()));
                if sink.add(history::message(from.saturating_add(n))).is_err() {
                    return;
                }
            }
        });
}
