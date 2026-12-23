//! Оформлення тексту: між типами `kg_ipc` і типами Dart.

use crate::api::talk::{MarkInfo, MarkKind as To};
use kg_ipc::MarkKind as From;

macro_rules! kinds {
    ($($kind:ident),+ $(,)?) => {
        const fn to_core(kind: To) -> From {
            match kind { $(To::$kind => From::$kind),+ }
        }

        #[cfg(target_os = "linux")]
        const fn to_dart(kind: From) -> To {
            match kind { $(From::$kind => To::$kind),+ }
        }
    };
}

kinds!(
    Bold,
    Italic,
    Underline,
    Strike,
    Spoiler,
    Code,
    Pre,
    Quote,
    FoldedQuote,
    Link,
    Person,
    Emoji,
    Mention,
    Hashtag,
    Command,
    Url,
    Email,
    Phone,
    Cashtag,
    Card,
);

/// Для ядра. Чого не вміщає межа, лишається без оформлення: текст важливіший.
pub(crate) fn pack(text: &str, marks: Vec<MarkInfo>) -> Vec<u8> {
    let marks = marks.into_iter().map(|mark| kg_ipc::Mark {
        kind: to_core(mark.kind),
        start: mark.start,
        len: mark.len,
        detail: mark.detail,
        number: mark.number,
    });
    kg_ipc::pack(text, marks.collect()).0
}

/// Для Dart.
#[cfg(target_os = "linux")]
pub(crate) fn shown(marks: Vec<kg_ipc::Mark>) -> Vec<MarkInfo> {
    let marks = marks.into_iter().map(|mark| MarkInfo {
        kind: to_dart(mark.kind),
        start: mark.start,
        len: mark.len,
        detail: mark.detail,
        number: mark.number,
    });
    marks.collect()
}
