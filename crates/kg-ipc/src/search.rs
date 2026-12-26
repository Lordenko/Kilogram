//! Пошук чатів і повідомлень та те, про що людина просить перепитувати (`FEATURES.md` F66, F67).
//!
//! Пошук має номер, який дає UI: запізніла відповідь на попередній губиться сама.

use crate::chats::{
    ChatKind, ChatRefusal, Content, LINE_MAX, many, put_count, read_content, write_content,
};
use crate::duty::{Trust, read_trust, write_trust};
use crate::wire::{Reader, WireError, by_code, code, put_text};

/// Найдовший запит, байтів.
pub const QUERY_MAX: usize = 512;

/// Що шукати.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SearchFilter {
    /// Усе. Лише воно шукає й чати.
    #[default]
    All,
    /// Фото й відео.
    Media,
    /// Файли.
    Files,
    /// Повідомлення з посиланнями.
    Links,
    /// Голосові й кружечки.
    Voice,
    /// Музику.
    Music,
}

const FILTERS: [SearchFilter; 6] = [
    SearchFilter::All,
    SearchFilter::Media,
    SearchFilter::Files,
    SearchFilter::Links,
    SearchFilter::Voice,
    SearchFilter::Music,
];

impl SearchFilter {
    pub(crate) fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        by_code(&FILTERS, r.u8()?)
    }

    pub(crate) fn write(self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.push(code(&FILTERS, &self)?);
        Ok(())
    }
}

/// Прохання пошуку.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SearchAsk<'a> {
    /// Шукати спочатку; попередній пошук забути.
    Start {
        /// Номер пошуку.
        search: u32,
        /// Де; 0 — усюди.
        chat: i64,
        /// Тема; 0 — весь чат.
        topic: i32,
        /// Що.
        filter: SearchFilter,
        /// Слова. Порожні — усе за `filter`, і лише в одному чаті.
        query: &'a str,
    },
    /// Наступна частина знайденого.
    More(u32),
    /// Пошук закрито.
    Stop,
}

/// Знайдений чат.
#[derive(Clone, PartialEq, Eq)]
pub struct FoundChat {
    /// Номер.
    pub chat: i64,
    /// З ким.
    pub kind: ChatKind,
    /// Назва.
    pub title: String,
    /// Публічне ім'я без `@`; порожнє — немає чи невідоме.
    pub name: String,
    /// Зі списку чатів чи контактів, а не зі всього Telegram.
    pub known: bool,
    /// Що про нього каже Telegram.
    pub trust: Trust,
    /// Номер фото; 0 — немає чи нам його не дадуть.
    pub photo: i64,
}

/// Знайдене повідомлення.
#[derive(Clone, PartialEq, Eq)]
pub struct FoundMessage {
    /// Чат.
    pub chat: i64,
    /// Тема; 0 — без теми.
    pub topic: i32,
    /// Номер: біля нього й відкривати чат.
    pub id: i64,
    /// З ким чат.
    pub kind: ChatKind,
    /// Назва чату.
    pub title: String,
    /// Хто написав; порожнє — зрозуміло й так.
    pub author: String,
    /// Своє.
    pub out: bool,
    /// Що в ньому.
    pub content: Content,
    /// Уривок біля знайденого, без схованого.
    pub text: String,
    /// Час, Unix.
    pub date: i32,
}

/// Знайдене. Кожне наступне з тим самим номером пошуку додається до попереднього.
#[derive(Clone, PartialEq, Eq)]
pub struct Found {
    /// Номер пошуку.
    pub search: u32,
    /// Ще шукаємо: скоро буде більше.
    pub loading: bool,
    /// Є наступна частина: [`SearchAsk::More`].
    pub more: bool,
    /// Скільки повідомлень усього, зі слів сервера.
    pub total: u32,
    /// Чому далі не вийшло.
    pub trouble: Option<ChatRefusal>,
    /// Чати.
    pub chats: Vec<FoundChat>,
    /// Повідомлення.
    pub messages: Vec<FoundMessage>,
}

/// Про що перепитувати.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChatPrefs {
    /// Перед тим, як надіслати щось одним дотиком (F66).
    pub confirm: bool,
    /// «Видалити» — одразу в усіх, якщо можна (F67).
    pub for_all: bool,
    /// Просити сервер показати, що за посиланням (F28). Вимкнено — власник сайту не дізнається, що
    /// його посилання комусь шлють, а Telegram не ходить туди від нашого імені.
    pub previews: bool,
}

impl ChatPrefs {
    /// Одним числом.
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.confirm as u8 | (self.for_all as u8) << 1 | (self.previews as u8) << 2
    }

    /// Навпаки; `None` — такого числа немає.
    #[must_use]
    pub const fn from_bits(bits: u8) -> Option<Self> {
        if bits > 7 {
            return None;
        }
        Some(Self {
            confirm: bits & 1 != 0,
            for_all: bits & 2 != 0,
            previews: bits & 4 != 0,
        })
    }

    pub(crate) fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Self::from_bits(r.u8()?).ok_or(WireError::Value)
    }
}

impl<'a> SearchAsk<'a> {
    pub(crate) const MAX: usize = 1 + 4 + 8 + 4 + 1 + QUERY_MAX;

    pub(crate) fn read(r: &mut Reader<'a>) -> Result<Self, WireError> {
        Ok(match r.u8()? {
            0 => Self::Start {
                search: r.u32()?,
                chat: r.i64()?,
                topic: r.i32()?,
                filter: SearchFilter::read(r)?,
                query: r.text()?,
            },
            1 => Self::More(r.u32()?),
            2 => Self::Stop,
            _ => return Err(WireError::Value),
        })
    }

    pub(crate) fn write(self, body: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            Self::Start {
                search,
                chat,
                topic,
                filter,
                query,
            } => {
                if query.len() > QUERY_MAX {
                    return Err(WireError::Length);
                }
                body.push(0);
                body.extend(search.to_le_bytes());
                body.extend(chat.to_le_bytes());
                body.extend(topic.to_le_bytes());
                filter.write(body)?;
                body.extend(query.as_bytes());
            }
            Self::More(search) => {
                body.push(1);
                body.extend(search.to_le_bytes());
            }
            Self::Stop => body.push(2),
        }
        Ok(())
    }
}

impl FoundChat {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            chat: r.i64()?,
            kind: ChatKind::read(r)?,
            title: r.string(LINE_MAX)?,
            name: r.string(LINE_MAX)?,
            known: r.bool()?,
            trust: read_trust(r)?,
            photo: r.i64()?,
        })
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.extend(self.chat.to_le_bytes());
        body.push(self.kind.code());
        put_text(body, &self.title, LINE_MAX)?;
        put_text(body, &self.name, LINE_MAX)?;
        body.push(self.known.into());
        write_trust(body, self.trust)?;
        body.extend(self.photo.to_le_bytes());
        Ok(())
    }
}

impl FoundMessage {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            chat: r.i64()?,
            topic: r.i32()?,
            id: r.i64()?,
            kind: ChatKind::read(r)?,
            title: r.string(LINE_MAX)?,
            author: r.string(LINE_MAX)?,
            out: r.bool()?,
            content: read_content(r)?,
            text: r.string(LINE_MAX)?,
            date: r.i32()?,
        })
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.extend(self.chat.to_le_bytes());
        body.extend(self.topic.to_le_bytes());
        body.extend(self.id.to_le_bytes());
        body.push(self.kind.code());
        put_text(body, &self.title, LINE_MAX)?;
        put_text(body, &self.author, LINE_MAX)?;
        body.push(self.out.into());
        write_content(body, self.content)?;
        put_text(body, &self.text, LINE_MAX)?;
        body.extend(self.date.to_le_bytes());
        Ok(())
    }
}

impl Found {
    pub(crate) fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            search: r.u32()?,
            loading: r.bool()?,
            more: r.bool()?,
            total: r.u32()?,
            trouble: if r.bool()? {
                Some(ChatRefusal::read(r)?)
            } else {
                None
            },
            chats: many(r, FoundChat::read)?,
            messages: many(r, FoundMessage::read)?,
        })
    }

    pub(crate) fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.extend(self.search.to_le_bytes());
        body.extend([self.loading, self.more].map(u8::from));
        body.extend(self.total.to_le_bytes());
        body.push(self.trouble.is_some().into());
        if let Some(why) = self.trouble {
            why.write(body)?;
        }
        put_count(body, self.chats.len())?;
        self.chats.iter().try_for_each(|chat| chat.write(body))?;
        put_count(body, self.messages.len())?;
        self.messages.iter().try_for_each(|one| one.write(body))
    }
}

#[cfg(test)]
pub(crate) mod samples {
    use super::*;

    pub(crate) fn asks() -> Vec<SearchAsk<'static>> {
        let start = |filter| SearchAsk::Start {
            search: 5,
            chat: -6,
            topic: 7,
            filter,
            query: "запит",
        };
        let mut all: Vec<_> = FILTERS.into_iter().map(start).collect();
        all.extend([SearchAsk::More(5), SearchAsk::Stop]);
        all
    }

    pub(crate) fn found() -> Vec<Found> {
        let empty = Found {
            search: 5,
            loading: true,
            more: false,
            total: 0,
            trouble: None,
            chats: Vec::new(),
            messages: Vec::new(),
        };
        let chat = FoundChat {
            chat: 6,
            kind: ChatKind::Person,
            title: "Хтось".into(),
            name: "someone".into(),
            known: false,
            trust: Trust::Scam,
            photo: 5,
        };
        let message = FoundMessage {
            chat: -6,
            topic: 7,
            id: 8,
            kind: ChatKind::Group,
            title: "Група".into(),
            author: "Хтось".into(),
            out: true,
            content: Content::Photo,
            text: "…підпис".into(),
            date: 9,
        };
        vec![
            Found {
                loading: false,
                trouble: Some(ChatRefusal::TooMany),
                ..empty.clone()
            },
            Found {
                more: true,
                total: 10,
                chats: vec![chat],
                messages: vec![message.clone(), message],
                ..empty.clone()
            },
            empty,
        ]
    }

    pub(crate) fn prefs() -> [ChatPrefs; 5] {
        [0, 1, 2, 3, 4].map(|bits| ChatPrefs::from_bits(bits).unwrap())
    }
}
