//! Оформлення тексту: де жирне, де посилання, де спойлер.
//!
//! Місця рахуються одиницями UTF-16, як у Telegram і в Dart. Запис один на дріт і на базу, і він
//! канонічний: мітки впорядковано, жодна не ріже символ навпіл і не виходить за текст. Тож той, хто
//! малює, меж уже не перевіряє.

use crate::wire::{Reader, WireError, by_code, code, put_bytes, put_text};

/// Найбільше міток в одному тексті: стільки сервер береже в надісланих, а решту прибирає.
pub const MARKS_MAX: usize = 200;
/// Найдовша адреса посилання.
pub const URL_MAX: usize = 2048;
/// Найдовша назва мови в блоці коду.
const LANGUAGE_MAX: usize = 64;
/// Увесь запис: довші адреси останніх міток викидає [`pack`].
pub const MARKS_BYTES_MAX: usize = 16 * 1024;

/// Чим позначено.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum MarkKind {
    /// Жирне.
    Bold,
    /// Курсив.
    Italic,
    /// Підкреслене.
    Underline,
    /// Закреслене.
    Strike,
    /// Сховане, доки не торкнутись.
    Spoiler,
    /// Моноширинне в рядку.
    Code,
    /// Блок коду; подробиця — мова.
    Pre,
    /// Цитата.
    Quote,
    /// Згорнута цитата.
    FoldedQuote,
    /// Посилання, текст якого — не адреса; подробиця — адреса.
    Link,
    /// Людина без @імені; число — її номер.
    Person,
    /// Власний емодзі; число — номер картинки.
    Emoji,
    /// @ім'я.
    Mention,
    /// #тег.
    Hashtag,
    /// /команда.
    Command,
    /// Адреса, видна в самому тексті.
    Url,
    /// Пошта.
    Email,
    /// Телефон.
    Phone,
    /// $тег.
    Cashtag,
    /// Картка.
    Card,
}

const KINDS: [MarkKind; 20] = [
    MarkKind::Bold,
    MarkKind::Italic,
    MarkKind::Underline,
    MarkKind::Strike,
    MarkKind::Spoiler,
    MarkKind::Code,
    MarkKind::Pre,
    MarkKind::Quote,
    MarkKind::FoldedQuote,
    MarkKind::Link,
    MarkKind::Person,
    MarkKind::Emoji,
    MarkKind::Mention,
    MarkKind::Hashtag,
    MarkKind::Command,
    MarkKind::Url,
    MarkKind::Email,
    MarkKind::Phone,
    MarkKind::Cashtag,
    MarkKind::Card,
];

impl MarkKind {
    /// Чи знаходить його сам сервер: такого не надсилають і не втрачають під час правки.
    #[must_use]
    pub const fn is_found(self) -> bool {
        matches!(
            self,
            Self::Mention
                | Self::Hashtag
                | Self::Command
                | Self::Url
                | Self::Email
                | Self::Phone
                | Self::Cashtag
                | Self::Card
        )
    }

    const fn detail_max(self) -> Option<usize> {
        match self {
            Self::Pre => Some(LANGUAGE_MAX),
            Self::Link => Some(URL_MAX),
            _ => None,
        }
    }

    const fn has_number(self) -> bool {
        matches!(self, Self::Person | Self::Emoji)
    }
}

/// Мітка на шматку тексту.
#[derive(Clone, PartialEq, Eq)]
pub struct Mark {
    /// Чим.
    pub kind: MarkKind,
    /// Де починається, одиниць UTF-16.
    pub start: u16,
    /// Скільки одиниць.
    pub len: u16,
    /// Адреса чи мова; у решти порожня.
    pub detail: String,
    /// Номер людини чи емодзі; у решти 0.
    pub number: i64,
}

impl Mark {
    /// Мітка без подробиць.
    #[must_use]
    pub const fn plain(kind: MarkKind, start: u16, len: u16) -> Self {
        Self {
            kind,
            start,
            len,
            detail: String::new(),
            number: 0,
        }
    }

    const fn end(&self) -> u32 {
        (self.start as u32).saturating_add(self.len as u32)
    }

    /// Ширша — перша: так вкладені малюють за один прохід.
    fn order(&self) -> (u16, u16, MarkKind) {
        (self.start, u16::MAX.saturating_sub(self.len), self.kind)
    }

    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        let kind = by_code(&KINDS, r.u8()?)?;
        Ok(Self {
            kind,
            start: r.u16()?,
            len: r.u16()?,
            detail: match kind.detail_max() {
                Some(max) => r.string(max)?,
                None => String::new(),
            },
            number: if kind.has_number() { r.i64()? } else { 0 },
        })
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.push(code(&KINDS, &self.kind)?);
        body.extend(self.start.to_le_bytes());
        body.extend(self.len.to_le_bytes());
        if let Some(max) = self.kind.detail_max() {
            put_text(body, &self.detail, max)?;
        }
        if self.kind.has_number() {
            body.extend(self.number.to_le_bytes());
        }
        Ok(())
    }
}

/// Де в тексті можна різати: межі символів в одиницях UTF-16.
fn borders(text: &str) -> Vec<u32> {
    let mut at = 0_u32;
    let mut all = vec![0];
    for c in text.chars() {
        at = at.saturating_add(if c.len_utf16() == 2 { 2 } else { 1 });
        all.push(at);
    }
    all
}

/// Записує мітки тексту. Зайві, задовгі й ті, що ріжуть символ, викидає: `true` — нічого не
/// викинуто.
#[must_use]
pub fn pack(text: &str, mut marks: Vec<Mark>) -> (Vec<u8>, bool) {
    if marks.is_empty() {
        return (Vec::new(), true);
    }
    let borders = borders(text);
    let given = marks.len();
    let on_border = |at: u32| borders.binary_search(&at).is_ok();
    marks.retain(|m| m.len > 0 && on_border(m.start.into()) && on_border(m.end()));
    marks.sort_by_key(Mark::order);
    marks.dedup_by_key(|m| m.order());
    marks.truncate(MARKS_MAX);
    let (mut body, mut kept) = (Vec::new(), 0_usize);
    for mark in &marks {
        let mut one = Vec::new();
        let fits =
            mark.write(&mut one).is_ok() && body.len().saturating_add(one.len()) <= MARKS_BYTES_MAX;
        if fits {
            body.append(&mut one);
            kept = kept.saturating_add(1);
        }
    }
    (body, kept == given)
}

/// Читає записане [`pack`] для цього самого тексту.
///
/// # Errors
/// [`WireError`]: запис чужий, пошкоджений або не від цього тексту.
pub fn unpack(text: &str, bytes: &[u8]) -> Result<Vec<Mark>, WireError> {
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    if bytes.len() > MARKS_BYTES_MAX {
        return Err(WireError::Length);
    }
    let borders = borders(text);
    let on_border = |at: u32| borders.binary_search(&at).is_ok();
    let mut r = Reader::new(bytes);
    let mut marks: Vec<Mark> = Vec::new();
    while r.end().is_err() {
        let mark = Mark::read(&mut r)?;
        let next = marks.last().is_none_or(|old| old.order() < mark.order());
        let inside = mark.len > 0 && on_border(mark.start.into()) && on_border(mark.end());
        if !next || !inside || marks.len() >= MARKS_MAX {
            return Err(WireError::Value);
        }
        marks.push(mark);
    }
    Ok(marks)
}

/// Текст без схованого: у списку чатів, у цитаті й у сповіщенні спойлер не відкривають. Тексту може
/// бути лише початок, а міток — від усього.
#[must_use]
pub fn cover(text: &str, bytes: &[u8]) -> String {
    let mut r = Reader::new(bytes);
    let mut hidden = Vec::new();
    while let (Err(_), Ok(mark)) = (r.end(), Mark::read(&mut r)) {
        if mark.kind == MarkKind::Spoiler {
            hidden.push(u32::from(mark.start)..mark.end());
        }
    }
    if hidden.is_empty() {
        return text.to_owned();
    }
    let mut at = 0_u32;
    let one = |c: char| {
        let here = at;
        at = at.saturating_add(if c.len_utf16() == 2 { 2 } else { 1 });
        let covered = !c.is_whitespace() && hidden.iter().any(|range| range.contains(&here));
        if covered { '▒' } else { c }
    };
    text.chars().map(one).collect()
}

/// Мітки посеред повідомлення: довжина `u16`, самі вони.
pub(crate) fn put_marks(body: &mut Vec<u8>, text: &str, marks: &[Mark]) -> Result<(), WireError> {
    let (bytes, whole) = pack(text, marks.to_vec());
    if !whole {
        return Err(WireError::Value);
    }
    put_bytes(body, &bytes, MARKS_BYTES_MAX)
}

pub(crate) fn read_marks(r: &mut Reader<'_>, text: &str) -> Result<Vec<Mark>, WireError> {
    unpack(text, &r.bytes(MARKS_BYTES_MAX)?)
}

/// Байтів, які займуть мітки.
pub(crate) fn marks_len(marks: &[Mark]) -> usize {
    let one = |mark: &Mark| mark.detail.len().saturating_add(15);
    marks.iter().map(one).fold(2, usize::saturating_add)
}

#[cfg(test)]
pub(crate) mod samples {
    use super::*;

    /// Кожен вид по разу; текст — не коротший за 40 одиниць.
    pub(crate) fn every() -> Vec<Mark> {
        (0..)
            .zip(KINDS)
            .map(|(start, kind)| one(kind, start))
            .collect()
    }

    fn one(kind: MarkKind, start: u16) -> Mark {
        Mark {
            detail: match kind {
                MarkKind::Link => "https://example.org/?q=1".into(),
                MarkKind::Pre => "rust".into(),
                _ => String::new(),
            },
            number: if kind.has_number() { -7 } else { 0 },
            ..Mark::plain(kind, start, 3)
        }
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod tests {
    use super::*;

    const TEXT: &str = "0123456789012345678901234567890123456789";

    #[test]
    fn marks_come_back_as_they_were() {
        let marks = samples::every();
        let (bytes, whole) = pack(TEXT, marks.clone());
        assert!(whole);
        assert!(unpack(TEXT, &bytes).unwrap() == marks);
        assert!(bytes.len() <= marks_len(&marks));
        assert_eq!(pack(TEXT, Vec::new()), (Vec::new(), true));
        // Коди лежать у базі: порядок переліку не міняється.
        assert_eq!(bytes[0], 0);
        assert_eq!(KINDS.map(|kind| code(&KINDS, &kind).unwrap())[19], 19);
        assert!(KINDS[9] == MarkKind::Link && KINDS[12] == MarkKind::Mention);
    }

    /// Чужі межі: за кінцем, порожні, посеред емодзі, двічі ті самі й невпорядковані.
    #[test]
    fn what_does_not_fit_the_text_is_dropped() {
        let text = "a😀b";
        let bold = |start, len| Mark::plain(MarkKind::Bold, start, len);
        let given = vec![
            bold(3, 1),
            bold(0, 5),
            bold(1, 1),
            bold(2, 2),
            bold(0, 0),
            bold(1, 2),
            bold(1, 2),
            bold(u16::MAX, u16::MAX),
        ];
        let (bytes, whole) = pack(text, given);
        assert!(!whole);
        assert!(unpack(text, &bytes).unwrap() == [bold(1, 2), bold(3, 1)]);
        // Те саме, записане силоміць, не читається.
        for bad in [bold(1, 1), bold(3, 2), bold(0, 0)] {
            let mut body = Vec::new();
            bad.write(&mut body).unwrap();
            assert_eq!(unpack(text, &body).err(), Some(WireError::Value));
        }
        let (mut bytes, _) = pack(text, vec![bold(1, 2)]);
        bytes.extend(bytes.clone());
        assert_eq!(unpack(text, &bytes).err(), Some(WireError::Value));
        assert_eq!(unpack(text, &[0, 1]).err(), Some(WireError::Length));
        assert_eq!(unpack(text, &[99; 5]).err(), Some(WireError::Value));
    }

    #[test]
    fn a_wider_mark_comes_before_the_ones_inside() {
        let (inner, outer) = (
            Mark::plain(MarkKind::Bold, 0, 2),
            Mark::plain(MarkKind::Quote, 0, 9),
        );
        let (bytes, _) = pack(TEXT, vec![inner.clone(), outer.clone()]);
        assert!(unpack(TEXT, &bytes).unwrap() == [outer, inner]);
    }

    #[test]
    fn long_records_are_cut_at_a_mark() {
        let link = |start| Mark {
            detail: "x".repeat(URL_MAX),
            ..Mark::plain(MarkKind::Link, start, 1)
        };
        let (bytes, whole) = pack(TEXT, (0..20).map(link).collect());
        assert!(!whole && bytes.len() <= MARKS_BYTES_MAX);
        assert_eq!(unpack(TEXT, &bytes).unwrap().len(), 7);
        let long = Mark {
            detail: "x".repeat(URL_MAX + 1),
            ..link(0)
        };
        assert_eq!(pack(TEXT, vec![long]), (Vec::new(), false));
        let text = "x".repeat(1000);
        let many = (0..500).map(|n| Mark::plain(MarkKind::Bold, n, 1));
        let (bytes, whole) = pack(&text, many.collect());
        assert!(!whole);
        assert_eq!(unpack(&text, &bytes).unwrap().len(), MARKS_MAX);
    }

    #[test]
    fn a_spoiler_stays_covered_in_an_excerpt() {
        let text = "ім'я: 😀 Оля!";
        let (bytes, _) = pack(text, vec![Mark::plain(MarkKind::Spoiler, 6, 6)]);
        assert_eq!(cover(text, &bytes), "ім'я: ▒ ▒▒▒!");
        // Уривок коротший за мітку.
        assert_eq!(cover("ім'я: 😀 О", &bytes), "ім'я: ▒ ▒");
        assert_eq!(cover(text, &[]), text);
    }
}
