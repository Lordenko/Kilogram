//! Оформлення тексту: об'єкти Telegram ↔ мітки, які лежать у базі й ідуть в UI. Чого не розуміємо,
//! про те кажемо: правка такого тексту стерла б його оформлення.

use grammers_tl_types::{enums, types};
use kg_e2e::chat::{Span, Style};
use kg_ipc::{Mark, MarkKind, pack, unpack};
use kg_store::chats::Quote;

/// Чи можна показати адресу так, як вона є: знаками напрямку письма одну видають за іншу.
fn is_plain(url: &str) -> bool {
    let turns = |c| matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    !url.chars().any(|c| c.is_control() || turns(c))
}

/// Мітки від сервера для цього тексту. `false` — щось не збережено.
pub(super) fn heard(text: &str, entities: Option<&[enums::MessageEntity]>) -> (Vec<u8>, bool) {
    let given = entities.unwrap_or_default();
    let marks: Vec<Mark> = given.iter().filter_map(mark).collect();
    let known = marks.len() == given.len();
    let (bytes, whole) = pack(text, marks);
    (bytes, known && whole)
}

fn mark(entity: &enums::MessageEntity) -> Option<Mark> {
    use enums::MessageEntity as E;
    let (kind, start, len) = match entity {
        E::Bold(e) => (MarkKind::Bold, e.offset, e.length),
        E::Italic(e) => (MarkKind::Italic, e.offset, e.length),
        E::Underline(e) => (MarkKind::Underline, e.offset, e.length),
        E::Strike(e) => (MarkKind::Strike, e.offset, e.length),
        E::Spoiler(e) => (MarkKind::Spoiler, e.offset, e.length),
        E::Code(e) => (MarkKind::Code, e.offset, e.length),
        E::Pre(e) => (MarkKind::Pre, e.offset, e.length),
        E::Blockquote(e) if e.collapsed => (MarkKind::FoldedQuote, e.offset, e.length),
        E::Blockquote(e) => (MarkKind::Quote, e.offset, e.length),
        E::TextUrl(e) if is_plain(&e.url) => (MarkKind::Link, e.offset, e.length),
        E::MentionName(e) => (MarkKind::Person, e.offset, e.length),
        E::CustomEmoji(e) => (MarkKind::Emoji, e.offset, e.length),
        E::Mention(e) => (MarkKind::Mention, e.offset, e.length),
        E::Hashtag(e) => (MarkKind::Hashtag, e.offset, e.length),
        E::BotCommand(e) => (MarkKind::Command, e.offset, e.length),
        E::Url(e) => (MarkKind::Url, e.offset, e.length),
        E::Email(e) => (MarkKind::Email, e.offset, e.length),
        E::Phone(e) => (MarkKind::Phone, e.offset, e.length),
        E::Cashtag(e) => (MarkKind::Cashtag, e.offset, e.length),
        E::BankCard(e) => (MarkKind::Card, e.offset, e.length),
        _ => return None,
    };
    let (start, len) = (u16::try_from(start).ok()?, u16::try_from(len).ok()?);
    let mut mark = Mark::plain(kind, start, len);
    match entity {
        E::TextUrl(e) => mark.detail.clone_from(&e.url),
        E::Pre(e) => mark.detail.clone_from(&e.language),
        E::MentionName(e) => mark.number = e.user_id,
        E::CustomEmoji(e) => mark.number = e.document_id,
        _ => {}
    }
    Some(mark)
}

/// Оформлення, яке набрала людина: лише те, чого сервер не знайде сам. `user` — право звертатись до
/// названої людини; немає його — її ім'я лишається просто текстом.
pub(super) fn said(
    text: &str,
    marks: &[u8],
    user: impl Fn(i64) -> Option<enums::InputUser>,
) -> Option<Vec<enums::MessageEntity>> {
    let marks = unpack(text, marks).unwrap_or_default();
    let all: Vec<_> = marks
        .into_iter()
        .filter_map(|mark| entity(mark, &user))
        .collect();
    (!all.is_empty()).then_some(all)
}

/// Оформлення фрагмента, на який відповідають: решти видів сервер у цитаті не бере.
pub(super) fn quoted(quote: &Quote) -> Option<Vec<enums::MessageEntity>> {
    let kept = |mark: &Mark| {
        matches!(
            mark.kind,
            MarkKind::Bold
                | MarkKind::Italic
                | MarkKind::Underline
                | MarkKind::Strike
                | MarkKind::Spoiler
                | MarkKind::Emoji
        )
    };
    let marks = unpack(&quote.text, &quote.marks).unwrap_or_default();
    let marks = marks.into_iter().filter(kept);
    let all: Vec<_> = marks.filter_map(|mark| entity(mark, &|_| None)).collect();
    (!all.is_empty()).then_some(all)
}

/// Мітки тексту, який написав співрозмовник секретного чату: чужі межі й адреси — ті самі правила,
/// що й для хмарного.
pub(crate) fn overheard(text: &str, spans: Vec<Span>) -> Vec<u8> {
    let marks = spans.into_iter().filter_map(|span| {
        let mut mark = Mark::plain(
            MarkKind::Bold,
            u16::try_from(span.start).ok()?,
            u16::try_from(span.len).ok()?,
        );
        mark.kind = match span.style {
            Style::Bold => MarkKind::Bold,
            Style::Italic => MarkKind::Italic,
            Style::Underline => MarkKind::Underline,
            Style::Strike => MarkKind::Strike,
            Style::Spoiler => MarkKind::Spoiler,
            Style::Code => MarkKind::Code,
            Style::Pre(language) => {
                mark.detail = language;
                MarkKind::Pre
            }
            Style::Quote => MarkKind::Quote,
            Style::Link(url) if is_plain(&url) => {
                mark.detail = url;
                MarkKind::Link
            }
            Style::Link(_) => return None,
            Style::Emoji(number) => {
                mark.number = number;
                MarkKind::Emoji
            }
            Style::Mention => MarkKind::Mention,
            Style::Hashtag => MarkKind::Hashtag,
            Style::Command => MarkKind::Command,
            Style::Url => MarkKind::Url,
            Style::Email => MarkKind::Email,
            Style::Phone => MarkKind::Phone,
            Style::Cashtag => MarkKind::Cashtag,
            Style::Card => MarkKind::Card,
        };
        Some(mark)
    });
    pack(text, marks.collect()).0
}

/// Навпаки: оформлення свого тексту для секретного чату. Людини й цитати його протокол не несе.
pub(crate) fn whispered(text: &str, marks: &[u8]) -> Vec<Span> {
    let marks = unpack(text, marks).unwrap_or_default().into_iter();
    let span = |mark: Mark| {
        let style = match mark.kind {
            MarkKind::Bold => Style::Bold,
            MarkKind::Italic => Style::Italic,
            MarkKind::Underline => Style::Underline,
            MarkKind::Strike => Style::Strike,
            MarkKind::Spoiler => Style::Spoiler,
            MarkKind::Code => Style::Code,
            MarkKind::Pre => Style::Pre(mark.detail),
            MarkKind::Link => Style::Link(mark.detail),
            MarkKind::Emoji => Style::Emoji(mark.number),
            _ => return None,
        };
        Some(Span {
            style,
            start: mark.start.into(),
            len: mark.len.into(),
        })
    };
    marks.filter_map(span).collect()
}

fn entity(
    mark: Mark,
    user: &impl Fn(i64) -> Option<enums::InputUser>,
) -> Option<enums::MessageEntity> {
    let (offset, length) = (i32::from(mark.start), i32::from(mark.len));
    Some(match mark.kind {
        MarkKind::Bold => types::MessageEntityBold { offset, length }.into(),
        MarkKind::Italic => types::MessageEntityItalic { offset, length }.into(),
        MarkKind::Underline => types::MessageEntityUnderline { offset, length }.into(),
        MarkKind::Strike => types::MessageEntityStrike { offset, length }.into(),
        MarkKind::Spoiler => types::MessageEntitySpoiler { offset, length }.into(),
        MarkKind::Code => types::MessageEntityCode { offset, length }.into(),
        MarkKind::Pre => types::MessageEntityPre {
            offset,
            length,
            language: mark.detail,
        }
        .into(),
        MarkKind::Quote | MarkKind::FoldedQuote => types::MessageEntityBlockquote {
            collapsed: mark.kind == MarkKind::FoldedQuote,
            offset,
            length,
        }
        .into(),
        MarkKind::Link => types::MessageEntityTextUrl {
            offset,
            length,
            url: mark.detail,
        }
        .into(),
        MarkKind::Person => types::InputMessageEntityMentionName {
            offset,
            length,
            user_id: user(mark.number)?,
        }
        .into(),
        MarkKind::Emoji => types::MessageEntityCustomEmoji {
            offset,
            length,
            document_id: mark.number,
        }
        .into(),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "0123456789012345678901234567890123456789";

    #[test]
    fn what_a_person_marked_comes_back_from_the_server() {
        let kinds = [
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
            MarkKind::Emoji,
        ];
        let marks = (0..).zip(kinds).map(|(start, kind)| {
            let mut mark = Mark::plain(kind, start, 3);
            match kind {
                MarkKind::Pre => mark.detail = "rust".into(),
                MarkKind::Link => mark.detail = "https://example.org".into(),
                MarkKind::Emoji => mark.number = 9,
                _ => {}
            }
            mark
        });
        let (bytes, _) = pack(TEXT, marks.collect());
        let sent = said(TEXT, &bytes, |_| None).unwrap();
        assert_eq!(sent.len(), kinds.len());
        assert_eq!(heard(TEXT, Some(&sent)), (bytes, true));
    }

    #[test]
    fn a_person_without_a_way_to_reach_them_is_plain_text() {
        let mark = Mark {
            number: 5,
            ..Mark::plain(MarkKind::Person, 0, 4)
        };
        let (bytes, _) = pack(TEXT, vec![mark, Mark::plain(MarkKind::Url, 5, 4)]);
        assert!(said(TEXT, &bytes, |_| None).is_none());
        let known = |user_id| {
            Some(
                types::InputUser {
                    user_id,
                    access_hash: 1,
                }
                .into(),
            )
        };
        // Адресу сервер знайде сам.
        assert_eq!(said(TEXT, &bytes, known).unwrap().len(), 1);
    }

    #[test]
    fn what_we_cannot_keep_is_named() {
        let bold = |offset, length| types::MessageEntityBold { offset, length }.into();
        let date = types::MessageEntityFormattedDate {
            relative: true,
            short_time: false,
            long_time: false,
            short_date: false,
            long_date: false,
            day_of_week: false,
            offset: 0,
            length: 2,
            date: 1,
        };
        let turned = types::MessageEntityTextUrl {
            offset: 0,
            length: 2,
            url: "https://a\u{202e}gro.b".into(),
        };
        for strange in [date.into(), turned.into(), bold(-1, 2), bold(39, 2)] {
            let (bytes, whole) = heard(TEXT, Some(&[bold(1, 2), strange]));
            assert!(!whole);
            assert_eq!(unpack(TEXT, &bytes).unwrap().len(), 1);
        }
        assert_eq!(heard(TEXT, None), (Vec::new(), true));
    }
}
