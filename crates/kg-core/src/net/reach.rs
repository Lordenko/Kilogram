//! Кнопки ботів, картки посилань, місця, контакти й події (`ARCHITECTURE.md` §1.18): об'єкти
//! Telegram → запис для бази → те, з чим працює ядро.
//!
//! Усе тут написали чужі люди й боти (інваріант 10): кожен рядок і кожна кількість мають межу. Чого
//! не можна обрізати, не змінивши змісту (дані кнопки, адреса), те або вміщається цілим, або кнопка
//! вимкнена. Модуль не знає ні сховища, ні платформи: його бере й фазинг.

use grammers_tl_types::{enums, types};
use kg_ipc::{
    CARD_TEXT_MAX, DEED_NAMES_MAX, DeedKind, FACES_MAX, FILL_MAX, KEYS_MAX, KeyKind, KeyLook,
    LINE_MAX, PeerWanted, URL_MAX, board_bits, is_on_earth,
};

use super::basics::{channel_number, cut, line, number, one_line, user_number};

/// Дані кнопки: Telegram дає ботам 64 байти, запас — на зміни в ньому.
const DATA_MAX: usize = 1024;
/// Скільки байтів важать усі кнопки повідомлення разом: далі решти немає.
const KEYS_BYTES: usize = 48 * 1024;
/// Редакція запису: невідому прочитати не можна, і повідомлення лишається без кнопок.
const VERSION: u8 = 1;
/// «Доки не вимкну» замість строку: `messageMediaGeoLive.period`.
const FOREVER: i32 = i32::MAX;

/// Що робить кнопка.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Act {
    /// Надсилає напис.
    Text,
    /// `password` — бот просить ще й хмарний пароль.
    Data {
        data: Vec<u8>,
        password: bool,
    },
    Url(String),
    /// Вхід на сайт: кнопку сервер упізнає за номером.
    Login {
        url: String,
        button: i32,
    },
    /// Набрати запит до бота: у цьому чаті чи в іншому.
    Inline {
        query: String,
        here: bool,
    },
    Phone,
    Place,
    Poll(Option<bool>),
    Peer {
        button: i32,
        whom: PeerWanted,
    },
    Copy(String),
    Person(i64),
    App,
    Pay,
    Game,
    Off,
}

/// Кнопка.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Key {
    pub(crate) text: String,
    pub(crate) look: KeyLook,
    pub(crate) act: Act,
}

/// Кнопки рядами; порожніх рядів немає.
pub(crate) type Rows = Vec<Vec<Key>>;

/// Місце.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Spot {
    /// Мільйонні частки градуса.
    pub(crate) lat: i32,
    pub(crate) long: i32,
    pub(crate) title: String,
    pub(crate) address: String,
    pub(crate) until: i32,
}

/// Контакт.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Person {
    pub(crate) name: String,
    pub(crate) phone: String,
    /// 0 — у Telegram такого немає.
    pub(crate) user: i64,
}

/// Подія.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Deed {
    pub(crate) kind: DeedKind,
    pub(crate) number: i64,
    pub(crate) text: String,
    pub(crate) who: Vec<i64>,
}

/// Те, що є лише в декотрих повідомлень.
#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct Body {
    pub(crate) keys: Rows,
    pub(crate) spot: Option<Spot>,
    pub(crate) person: Option<Person>,
    pub(crate) deed: Option<Deed>,
    /// Бот, через якого надіслано; 0 — сам.
    pub(crate) via: i64,
}

/// Картка посилання.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Card {
    pub(crate) site: String,
    pub(crate) title: String,
    pub(crate) text: String,
    /// Що показати й що відкрити.
    pub(crate) shown: String,
    pub(crate) url: String,
    pub(crate) large: bool,
    pub(crate) seconds: u32,
}

/// Клавіатура бота.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Board {
    /// [`board_bits`].
    pub(crate) flags: u8,
    pub(crate) hint: String,
    pub(crate) keys: Rows,
}

impl Act {
    pub(crate) const fn kind(&self) -> KeyKind {
        match self {
            Self::Text => KeyKind::Text,
            Self::Data { .. } => KeyKind::Data,
            Self::Url(_) => KeyKind::Url,
            Self::Login { .. } => KeyKind::Login,
            Self::Inline { .. } => KeyKind::Inline,
            Self::Phone => KeyKind::Phone,
            Self::Place => KeyKind::Place,
            Self::Poll(_) => KeyKind::Poll,
            Self::Peer { .. } => KeyKind::Peer,
            Self::Copy(_) => KeyKind::Copy,
            Self::Person(_) => KeyKind::Person,
            Self::App => KeyKind::App,
            Self::Pay => KeyKind::Pay,
            Self::Game => KeyKind::Game,
            Self::Off => KeyKind::Off,
        }
    }

    const fn weight(&self) -> usize {
        match self {
            Self::Data { data, .. } => data.len(),
            Self::Url(text) | Self::Copy(text) => text.len(),
            Self::Login { url, .. } => url.len(),
            Self::Inline { query, .. } => query.len(),
            _ => 0,
        }
    }
}

/// Ціле або ніяке: обрізана адреса веде деінде.
fn whole(text: &str, max: usize) -> Option<String> {
    (!text.is_empty() && text.len() <= max).then(|| text.to_owned())
}

fn look(style: Option<&enums::KeyboardButtonStyle>) -> KeyLook {
    let Some(enums::KeyboardButtonStyle::Style(style)) = style else {
        return KeyLook::Plain;
    };
    if style.bg_danger {
        KeyLook::Danger
    } else if style.bg_success {
        KeyLook::Success
    } else if style.bg_primary {
        KeyLook::Primary
    } else {
        KeyLook::Plain
    }
}

fn typed(act: &enums::ButtonType, text: &str) -> Act {
    use enums::ButtonType as T;
    match act {
        // Напис і є повідомленням: обрізаний сказав би боту інше.
        T::Default if whole(text, LINE_MAX).is_some() => Act::Text,
        T::RequestPhone => Act::Phone,
        T::RequestGeoLocation => Act::Place,
        T::RequestPoll(poll) => Act::Poll(poll.quiz),
        T::RequestPeer(peer) => {
            let whom = match peer.peer_type {
                enums::RequestPeerType::User(_) => PeerWanted::Person,
                enums::RequestPeerType::Chat(_) => PeerWanted::Group,
                enums::RequestPeerType::Broadcast(_) => PeerWanted::Channel,
                enums::RequestPeerType::CreateBot(_) => return Act::Off,
            };
            let button = peer.button_id;
            Act::Peer { button, whom }
        }
        T::SimpleWebView(_) => Act::App,
        T::Default | T::InputButtonTypeRequestPeer(_) => Act::Off,
    }
}

fn inline(act: &enums::InlineButtonType) -> Act {
    use enums::InlineButtonType as T;
    let found = match act {
        T::Url(a) => whole(&a.url, URL_MAX).map(Act::Url),
        T::UrlAuth(a) => whole(&a.url, URL_MAX).map(|url| Act::Login {
            url,
            button: a.button_id,
        }),
        T::Callback(a) => (a.data.len() <= DATA_MAX).then(|| Act::Data {
            data: a.data.clone(),
            password: a.requires_password,
        }),
        T::SwitchInline(a) => (a.query.len() <= LINE_MAX).then(|| Act::Inline {
            query: a.query.clone(),
            here: a.same_peer,
        }),
        T::Copy(a) => whole(&a.copy_text, FILL_MAX).map(Act::Copy),
        T::UserProfile(a) => user_number(a.user_id).map(Act::Person),
        T::WebView(_) => Some(Act::App),
        T::Buy => Some(Act::Pay),
        T::Game => Some(Act::Game),
        _ => None,
    };
    found.unwrap_or(Act::Off)
}

/// Ряди з межами: стільки кнопок і байтів, скільки вміщається, решти немає.
fn rows(all: impl Iterator<Item = Vec<Key>>) -> Rows {
    let (mut left, mut bytes) = (KEYS_MAX, KEYS_BYTES);
    let mut rows = Rows::new();
    for row in all {
        let mut kept = Vec::new();
        for key in row {
            let weight = key.text.len().saturating_add(key.act.weight());
            let fits = bytes.checked_sub(weight.saturating_add(16));
            let (Some(rest), Some(fewer)) = (fits, left.checked_sub(1)) else {
                break;
            };
            (bytes, left) = (rest, fewer);
            kept.push(key);
        }
        if !kept.is_empty() {
            rows.push(kept);
        }
    }
    rows
}

/// Кнопки під повідомленням.
pub(crate) fn keys(markup: &enums::ReplyMarkup) -> Rows {
    let enums::ReplyMarkup::ReplyInlineMarkup(markup) = markup else {
        return Rows::new();
    };
    rows(markup.rows.iter().map(|row| {
        let enums::KeyboardInlineButtonRow::Row(row) = row;
        let keys = row.buttons.iter().map(|key| {
            let enums::KeyboardInlineButton::Button(key) = key;
            Key {
                text: line(&key.text),
                look: look(key.style.as_ref()),
                act: inline(&key.r#type),
            }
        });
        keys.collect()
    }))
}

/// Що повідомлення робить із клавіатурою: `None` — нічого, порожнє — ховає. `ours` — воно до нас: бот
/// просить показати клавіатуру лише тим, кого назвав.
pub(crate) fn board(markup: &enums::ReplyMarkup, ours: bool) -> Option<Vec<u8>> {
    use enums::ReplyMarkup as M;
    let bit = |on, bit| if on { bit } else { 0 };
    let board = match markup {
        M::ReplyInlineMarkup(_) => return None,
        M::ReplyKeyboardHide(m) => return (!m.selective || ours).then(Vec::new),
        M::ReplyKeyboardForceReply(m) => {
            if m.selective && !ours {
                return None;
            }
            Board {
                flags: board_bits::REPLY | bit(m.single_use, board_bits::ONCE),
                hint: m.placeholder.as_deref().map(line).unwrap_or_default(),
                keys: Rows::new(),
            }
        }
        M::ReplyKeyboardMarkup(m) => {
            if m.selective && !ours {
                return None;
            }
            let keys = rows(m.rows.iter().map(|row| {
                let enums::KeyboardButtonRow::Row(row) = row;
                let keys = row.buttons.iter().map(|key| {
                    let enums::KeyboardButton::Button(key) = key;
                    // Напис надсилають таким, яким його дав бот: порівнює він саме його.
                    Key {
                        text: cut(key.text.clone(), LINE_MAX),
                        look: look(key.style.as_ref()),
                        act: typed(&key.r#type, &key.text),
                    }
                });
                keys.collect()
            }));
            if keys.is_empty() {
                return Some(Vec::new());
            }
            Board {
                flags: bit(m.single_use, board_bits::ONCE)
                    | bit(m.persistent, board_bits::FIXED)
                    | bit(m.resize, board_bits::SMALL)
                    | bit(m.force_reply, board_bits::REPLY),
                hint: m.placeholder.as_deref().map(line).unwrap_or_default(),
                keys,
            }
        }
    };
    board.encode()
}

/// Градуси → мільйонні частки. `None` — такої точки немає.
#[expect(
    clippy::cast_possible_truncation,
    reason = "межі перевірено рядком вище"
)]
pub(super) fn micro(lat: f64, long: f64) -> Option<(i32, i32)> {
    // NaN жодної з умов не виконує.
    if !(lat.abs() <= 90.0 && long.abs() <= 180.0) {
        return None;
    }
    let (lat, long) = ((lat * 1e6) as i32, (long * 1e6) as i32);
    is_on_earth(lat, long).then_some((lat, long))
}

/// Точка для сервера.
pub(super) fn point(lat: i32, long: i32) -> enums::InputGeoPoint {
    types::InputGeoPoint {
        lat: f64::from(lat) / 1e6,
        long: f64::from(long) / 1e6,
        accuracy_radius: None,
    }
    .into()
}

fn placed(geo: &enums::GeoPoint) -> Option<(i32, i32)> {
    match geo {
        enums::GeoPoint::Point(p) => micro(p.lat, p.long),
        enums::GeoPoint::Empty => None,
    }
}

/// Місце з повідомлення; `date` — коли його надіслано.
pub(crate) fn spot(media: &enums::MessageMedia, date: i32) -> Option<Spot> {
    use enums::MessageMedia as M;
    let (geo, title, address, until) = match media {
        M::Geo(m) => (&m.geo, String::new(), String::new(), 0),
        M::Venue(m) => (&m.geo, line(&m.title), line(&m.address), 0),
        M::GeoLive(m) => {
            let until = if m.period == FOREVER {
                FOREVER
            } else {
                date.saturating_add(m.period.max(0))
            };
            (&m.geo, String::new(), String::new(), until)
        }
        _ => return None,
    };
    let (lat, long) = placed(geo)?;
    Some(Spot {
        lat,
        long,
        title,
        address,
        until,
    })
}

/// Телефон — цифри, пробіли й дужки: решта в ньому лише для обману. Самі цифри — це міжнародний
/// номер: так його каже сервер, а набрати його можна лише з плюсом.
pub(crate) fn phone(text: &str) -> String {
    let known = |c: &char| c.is_ascii_digit() || "+-() ".contains(*c);
    let phone: String = text.chars().filter(known).collect();
    let bare = phone.len() > 6 && phone.chars().all(|c| c.is_ascii_digit());
    one_line(&format!("{}{phone}", if bare { "+" } else { "" }), 32)
}

pub(crate) fn person(media: &enums::MessageMedia) -> Option<Person> {
    let enums::MessageMedia::Contact(m) = media else {
        return None;
    };
    Some(Person {
        name: line(&format!("{} {}", m.first_name, m.last_name)),
        phone: phone(&m.phone_number),
        user: if m.user_id == 0 {
            0
        } else {
            user_number(m.user_id).unwrap_or(0)
        },
    })
}

/// Картка й сторінка, яку сервер ще складає.
pub(crate) fn card(media: &enums::MessageMedia) -> (Option<Card>, i64) {
    let enums::MessageMedia::WebPage(m) = media else {
        return (None, 0);
    };
    match &m.webpage {
        enums::WebPage::Pending(page) => (None, page.id),
        page => (page_card(page, m.force_large_media, m.force_small_media), 0),
    }
}

/// Картка з самої сторінки.
pub(crate) fn page_card(page: &enums::WebPage, large: bool, small: bool) -> Option<Card> {
    let enums::WebPage::Page(page) = page else {
        return None;
    };
    let words = |text: &Option<String>| text.as_deref().map(line).unwrap_or_default();
    let title = words(&page.title);
    let card = Card {
        site: words(&page.site_name),
        title: if title.is_empty() {
            words(&page.author)
        } else {
            title
        },
        text: cut(page.description.clone().unwrap_or_default(), CARD_TEXT_MAX),
        shown: one_line(&page.display_url, LINE_MAX),
        url: whole(&page.url, URL_MAX)?,
        large: large || (page.has_large_media && !small),
        seconds: page.duration.unwrap_or(0).max(0).unsigned_abs(),
    };
    // Сама адреса вже є в тексті.
    let bare = card.title.is_empty() && card.text.is_empty();
    (!bare || page.photo.is_some() || page.document.is_some()).then_some(card)
}

/// Валюти без дробової частини: решта рахує в сотих.
const WHOLE_MONEY: [&str; 17] = [
    "BIF", "CLP", "DJF", "GNF", "ISK", "JPY", "KMF", "KRW", "MGA", "PYG", "RWF", "UGX", "VND",
    "VUV", "XAF", "XOF", "XPF",
];

/// Сума словами. Зірки — без назви валюти.
fn money(amount: i64, currency: &str) -> String {
    let currency = line(currency);
    if currency == "XTR" {
        return format!("⭐ {amount}");
    }
    if WHOLE_MONEY.contains(&currency.as_str()) {
        return format!("{amount} {currency}");
    }
    let sign = if amount < 0 { "-" } else { "" };
    let amount = amount.unsigned_abs();
    let (whole, rest) = (amount / 100, amount % 100);
    format!("{sign}{whole}.{rest:02} {currency}")
}

/// Подія, про яку вид вмісту каже не все. `from` — хто це зробив.
#[expect(clippy::too_many_lines, reason = "перелік: по рядку на подію")]
pub(crate) fn deed(action: &enums::MessageAction, from: i64) -> Option<Deed> {
    use DeedKind as D;
    use enums::MessageAction as A;
    let deed = |kind, number: i64, text: String, who: Vec<i64>| {
        Some(Deed {
            kind,
            number,
            text,
            who,
        })
    };
    let bare = |kind| deed(kind, 0, String::new(), Vec::new());
    let many = |kind, number: i64| deed(kind, number, String::new(), Vec::new());
    let says = |kind, text: &str| deed(kind, 0, line(text), Vec::new());
    let of = |kind, who: Vec<i64>| deed(kind, 0, String::new(), who);
    let peers = |all: &[enums::Peer]| -> Vec<i64> {
        all.iter().filter_map(number).take(DEED_NAMES_MAX).collect()
    };
    let users = |all: &[i64]| -> Vec<i64> {
        let known = all.iter().filter_map(|id| user_number(*id));
        known.take(DEED_NAMES_MAX).collect()
    };
    let count = |n: usize| i64::try_from(n).unwrap_or(i64::MAX);
    match action {
        A::ChatAddUser(a) => {
            let who = users(&a.users);
            // Додав сам себе — це «приєднався», і про це каже вид.
            if who == [from] {
                None
            } else {
                of(D::Added, who)
            }
        }
        A::ChatDeleteUser(a) => {
            let who = users(&[a.user_id]);
            if who == [from] {
                None
            } else {
                of(D::Removed, who)
            }
        }
        A::ChatJoinedByLink(_) => bare(D::ByLink),
        A::ChatJoinedByRequest => bare(D::ByRequest),
        A::ChatMigrateTo(_) | A::ChannelMigrateFrom(_) => bare(D::Grown),
        A::ChatDeletePhoto => bare(D::PhotoGone),
        A::HistoryClear => bare(D::Cleared),
        A::GameScore(a) => many(D::Score, a.score.into()),
        A::PaymentSent(a) => says(D::Paid, &money(a.total_amount, &a.currency)),
        A::PaymentSentMe(a) => says(D::Paid, &money(a.total_amount, &a.currency)),
        A::PaymentRefunded(a) => says(D::Refunded, &money(a.total_amount, &a.currency)),
        A::PhoneCall(a) => match a.reason {
            Some(enums::PhoneCallDiscardReason::Missed) => bare(D::CallMissed),
            Some(enums::PhoneCallDiscardReason::Busy) => bare(D::CallRefused),
            _ => many(D::Call, a.duration.unwrap_or(0).into()),
        },
        A::ConferenceCall(a) if a.missed => bare(D::CallMissed),
        A::ConferenceCall(a) => many(D::Call, a.duration.unwrap_or(0).into()),
        A::GroupCall(a) => match a.duration {
            Some(seconds) => many(D::TalkEnded, seconds.into()),
            None => bare(D::TalkBegan),
        },
        A::InviteToGroupCall(a) => of(D::TalkInvite, users(&a.users)),
        A::GroupCallScheduled(a) => many(D::TalkPlanned, a.schedule_date.into()),
        A::ScreenshotTaken => bare(D::Screenshot),
        A::CustomAction(a) => says(D::Said, &a.message),
        A::BotAllowed(a) => {
            let app = match &a.app {
                Some(enums::BotApp::App(app)) => Some(app.title.as_str()),
                _ => None,
            };
            let what = a.domain.as_deref().or(app).unwrap_or_default();
            says(D::BotAllowed, what)
        }
        A::SecureValuesSent(_) | A::SecureValuesSentMe(_) => bare(D::Documents),
        A::ContactSignUp => bare(D::SignedUp),
        A::GeoProximityReached(a) => deed(
            D::Near,
            a.distance.into(),
            String::new(),
            peers(&[a.from_id.clone(), a.to_id.clone()]),
        ),
        A::SetMessagesTtl(a) => many(D::Timer, a.period.into()),
        A::SetChatTheme(a) => match &a.theme {
            enums::ChatTheme::Theme(theme) if theme.emoticon.is_empty() => bare(D::ThemeGone),
            enums::ChatTheme::Theme(theme) => says(D::Theme, &theme.emoticon),
            enums::ChatTheme::UniqueGift(_) => bare(D::Theme),
        },
        A::WebViewDataSent(a) => says(D::AppData, &a.text),
        A::WebViewDataSentMe(a) => says(D::AppData, &a.text),
        A::GiftPremium(a) => many(D::Premium, a.days.into()),
        A::GiftCode(a) => many(D::Premium, a.days.into()),
        A::TopicCreate(a) => says(D::TopicMade, &a.title),
        A::TopicEdit(a) => {
            if let Some(title) = &a.title {
                says(D::TopicNamed, title)
            } else if let Some(closed) = a.closed {
                bare(if closed {
                    D::TopicClosed
                } else {
                    D::TopicOpened
                })
            } else if let Some(hidden) = a.hidden {
                bare(if hidden {
                    D::TopicHidden
                } else {
                    D::TopicShown
                })
            } else {
                bare(D::TopicIcon)
            }
        }
        A::SuggestProfilePhoto(_) => bare(D::PhotoOffer),
        A::RequestedPeer(a) => deed(
            D::Shared,
            count(a.peers.len()),
            String::new(),
            peers(&a.peers),
        ),
        A::RequestedPeerSentMe(a) => many(D::Shared, count(a.peers.len())),
        A::SetChatWallPaper(_) => bare(D::Wall),
        A::GiveawayLaunch(_) => bare(D::Giveaway),
        A::GiveawayResults(a) => many(D::Winners, a.winners_count.into()),
        A::BoostApply(a) => many(D::Boost, a.boosts.into()),
        A::GiftStars(a) => many(D::Stars, a.stars),
        A::PrizeStars(a) => many(D::Stars, a.stars),
        A::StarGift(_) | A::StarGiftUnique(_) | A::GiftTon(_) => bare(D::Gift),
        A::PaidMessagesRefunded(a) => says(D::Refunded, &money(a.stars, "XTR")),
        A::PaidMessagesPrice(a) => many(D::Price, a.stars),
        A::TodoCompletions(a) if a.completed.is_empty() => {
            many(D::TodoUndone, count(a.incompleted.len()))
        }
        A::TodoCompletions(a) => many(D::TodoDone, count(a.completed.len())),
        A::TodoAppendTasks(a) => many(D::TodoMore, count(a.list.len())),
        A::SuggestedPostApproval(a) if a.rejected || a.balance_too_low => {
            says(D::PostRefused, a.reject_comment.as_deref().unwrap_or(""))
        }
        A::SuggestedPostApproval(_) | A::SuggestedPostSuccess(_) => bare(D::PostTaken),
        A::SuggestedPostRefund(_) => bare(D::Refunded),
        A::SuggestBirthday(_) => bare(D::Birthday),
        A::StarGiftPurchaseOffer(_)
        | A::StarGiftPurchaseOfferDeclined(_)
        | A::StarGiftOnchainOffer(_) => bare(D::GiftOffer),
        A::GramTransfer(_) | A::WalletTonConnectRequest(_) => bare(D::Wallet),
        A::NewCreatorPending(a) => of(D::OwnerSoon, users(&[a.new_creator_id])),
        A::ChangeCreator(a) => of(D::Owner, users(&[a.new_creator_id])),
        A::PollAppendAnswer(a) => says(D::AnswerMore, answer(&a.answer)),
        A::PollDeleteAnswer(a) => says(D::AnswerGone, answer(&a.answer)),
        A::ManagedBotCreated(a) => of(D::BotMade, users(&[a.bot_id])),
        A::BotInvite(a) => of(D::BotAdded, users(&[a.inviter_id])),
        A::ChangeCommunity(_) => bare(D::Community),
        A::ChatJoinedViaCommunity(_) => bare(D::ViaCommunity),
        A::NoPaidMessagesTokenUsed => bare(D::Free),
        // Про ці вид каже все.
        A::Empty
        | A::ChatCreate(_)
        | A::ChannelCreate(_)
        | A::ChatEditTitle(_)
        | A::ChatEditPhoto(_)
        | A::PinMessage
        | A::NoForwardsToggle(_)
        | A::NoForwardsRequest(_) => None,
    }
}

const fn answer(answer: &enums::PollAnswer) -> &str {
    match answer {
        enums::PollAnswer::Answer(a) => {
            let enums::TextWithEntities::Entities(text) = &a.text;
            text.text.as_str()
        }
        enums::PollAnswer::InputPollAnswer(_) => "",
    }
}

/// Коментарі до допису: де вони, скільки, найновіший і до якого прочитали.
pub(crate) fn comments(replies: &enums::MessageReplies) -> Option<(i64, u32, i32, i32)> {
    let enums::MessageReplies::Replies(r) = replies;
    let chat = r
        .channel_id
        .filter(|_| r.comments)
        .and_then(channel_number)?;
    let count = r.replies.max(0).unsigned_abs();
    let (top, seen) = (r.max_id.unwrap_or(0), r.read_max_id.unwrap_or(0));
    Some((chat, count, top.max(0), seen.max(0)))
}

/// Запис: числа підряд, рядки — з довжиною.
#[derive(Default)]
struct Pen {
    bytes: Vec<u8>,
    /// Рядок, якого довжина не вміщає.
    broken: bool,
}

impl Pen {
    fn new() -> Self {
        Self {
            bytes: vec![VERSION],
            broken: false,
        }
    }

    fn put(&mut self, bytes: &[u8]) {
        match u16::try_from(bytes.len()) {
            Ok(len) => {
                self.bytes.extend(len.to_le_bytes());
                self.bytes.extend(bytes);
            }
            Err(_) => self.broken = true,
        }
    }

    fn text(&mut self, text: &str) {
        self.put(text.as_bytes());
    }

    fn byte(&mut self, byte: u8) {
        self.bytes.push(byte);
    }

    fn number(&mut self, number: i64) {
        self.bytes.extend(number.to_le_bytes());
    }

    fn done(self) -> Option<Vec<u8>> {
        (!self.broken).then_some(self.bytes)
    }
}

/// Навпаки. Запис наш, але файл бази міг зіпсуватись: будь-яка невідповідність — `None`.
struct Eye<'a>(&'a [u8]);

impl<'a> Eye<'a> {
    fn new(bytes: &'a [u8]) -> Option<Self> {
        match bytes.split_first()? {
            (&VERSION, rest) => Some(Self(rest)),
            _ => None,
        }
    }

    fn byte(&mut self) -> Option<u8> {
        let (byte, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(*byte)
    }

    fn bool(&mut self) -> Option<bool> {
        match self.byte()? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }

    fn part(&mut self) -> Option<&'a [u8]> {
        let (len, rest) = self.0.split_first_chunk()?;
        let (part, rest) = rest.split_at_checked(u16::from_le_bytes(*len).into())?;
        self.0 = rest;
        Some(part)
    }

    fn text(&mut self) -> Option<String> {
        String::from_utf8(self.part()?.to_vec()).ok()
    }

    fn number(&mut self) -> Option<i64> {
        let (bytes, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(i64::from_le_bytes(*bytes))
    }

    fn small(&mut self) -> Option<i32> {
        i32::try_from(self.number()?).ok()
    }

    fn end(&self) -> Option<()> {
        self.0.is_empty().then_some(())
    }
}

const LOOKS: [KeyLook; 4] = [
    KeyLook::Plain,
    KeyLook::Primary,
    KeyLook::Danger,
    KeyLook::Success,
];
const WANTED: [PeerWanted; 3] = [PeerWanted::Person, PeerWanted::Group, PeerWanted::Channel];

/// Місце в сталому переліку: перелік короткий, тож не знайтись чи не вміститись воно не може.
fn place<T: PartialEq>(all: &[T], one: &T) -> u8 {
    let at = all.iter().position(|known| known == one);
    at.and_then(|at| u8::try_from(at).ok()).unwrap_or(0)
}

fn write_act(act: &Act, pen: &mut Pen) {
    match act {
        Act::Text => pen.byte(0),
        Act::Data { data, password } => {
            pen.byte(1);
            pen.put(data);
            pen.byte((*password).into());
        }
        Act::Url(url) => {
            pen.byte(2);
            pen.text(url);
        }
        Act::Login { url, button } => {
            pen.byte(3);
            pen.text(url);
            pen.number((*button).into());
        }
        Act::Inline { query, here } => {
            pen.byte(4);
            pen.text(query);
            pen.byte((*here).into());
        }
        Act::Phone => pen.byte(5),
        Act::Place => pen.byte(6),
        Act::Poll(quiz) => {
            pen.byte(7);
            pen.byte(quiz.map_or(2, u8::from));
        }
        Act::Peer { button, whom } => {
            pen.byte(8);
            pen.number((*button).into());
            pen.byte(place(&WANTED, whom));
        }
        Act::Copy(text) => {
            pen.byte(9);
            pen.text(text);
        }
        Act::Person(id) => {
            pen.byte(10);
            pen.number(*id);
        }
        Act::App => pen.byte(11),
        Act::Pay => pen.byte(12),
        Act::Game => pen.byte(13),
        Act::Off => pen.byte(14),
    }
}

fn read_act(eye: &mut Eye<'_>) -> Option<Act> {
    Some(match eye.byte()? {
        0 => Act::Text,
        1 => Act::Data {
            data: eye.part()?.to_vec(),
            password: eye.bool()?,
        },
        2 => Act::Url(eye.text()?),
        3 => Act::Login {
            url: eye.text()?,
            button: eye.small()?,
        },
        4 => Act::Inline {
            query: eye.text()?,
            here: eye.bool()?,
        },
        5 => Act::Phone,
        6 => Act::Place,
        7 => Act::Poll(match eye.byte()? {
            0 => Some(false),
            1 => Some(true),
            2 => None,
            _ => return None,
        }),
        8 => Act::Peer {
            button: eye.small()?,
            whom: *WANTED.get(usize::from(eye.byte()?))?,
        },
        9 => Act::Copy(eye.text()?),
        10 => Act::Person(eye.number()?),
        11 => Act::App,
        12 => Act::Pay,
        13 => Act::Game,
        14 => Act::Off,
        _ => return None,
    })
}

fn write_rows(rows: &Rows, pen: &mut Pen) {
    let short = |len: usize| u8::try_from(len).unwrap_or(u8::MAX);
    pen.byte(short(rows.len()));
    for row in rows {
        pen.byte(short(row.len()));
        for key in row {
            pen.text(&key.text);
            pen.byte(place(&LOOKS, &key.look));
            write_act(&key.act, pen);
        }
    }
}

fn read_rows(eye: &mut Eye<'_>) -> Option<Rows> {
    let count = eye.byte()?;
    let mut rows = Rows::new();
    for _ in 0..count {
        let len = eye.byte()?;
        let keys = (0..len).map(|_| {
            Some(Key {
                text: eye.text()?,
                look: *LOOKS.get(usize::from(eye.byte()?))?,
                act: read_act(eye)?,
            })
        });
        rows.push(keys.collect::<Option<Vec<Key>>>()?);
    }
    Some(rows)
}

impl Body {
    /// Запис для бази; порожній — писати нема чого.
    pub(crate) fn encode(&self) -> Vec<u8> {
        if *self == Self::default() {
            return Vec::new();
        }
        let mut pen = Pen::new();
        write_rows(&self.keys, &mut pen);
        pen.number(self.via);
        pen.byte(self.spot.is_some().into());
        if let Some(spot) = &self.spot {
            for number in [spot.lat, spot.long, spot.until] {
                pen.number(number.into());
            }
            pen.text(&spot.title);
            pen.text(&spot.address);
        }
        pen.byte(self.person.is_some().into());
        if let Some(person) = &self.person {
            pen.text(&person.name);
            pen.text(&person.phone);
            pen.number(person.user);
        }
        pen.byte(self.deed.is_some().into());
        if let Some(deed) = &self.deed {
            pen.byte(deed.kind.code());
            pen.number(deed.number);
            pen.text(&deed.text);
            pen.byte(u8::try_from(deed.who.len()).unwrap_or(0));
            deed.who.iter().for_each(|who| pen.number(*who));
        }
        pen.done().unwrap_or_default()
    }

    /// Запис із бази; зіпсований чи невідомий — порожньо.
    pub(crate) fn decode(bytes: &[u8]) -> Self {
        Self::read(bytes).unwrap_or_default()
    }

    fn read(bytes: &[u8]) -> Option<Self> {
        let mut eye = Eye::new(bytes)?;
        let (keys, via) = (read_rows(&mut eye)?, eye.number()?);
        let spot = if eye.bool()? {
            Some(Spot {
                lat: eye.small()?,
                long: eye.small()?,
                until: eye.small()?,
                title: eye.text()?,
                address: eye.text()?,
            })
        } else {
            None
        };
        let person = if eye.bool()? {
            Some(Person {
                name: eye.text()?,
                phone: eye.text()?,
                user: eye.number()?,
            })
        } else {
            None
        };
        let deed = if eye.bool()? {
            Some(Deed {
                kind: DeedKind::from_code(eye.byte()?)?,
                number: eye.number()?,
                text: eye.text()?,
                who: {
                    let count = eye.byte()?;
                    let who = (0..count).map(|_| eye.number());
                    who.collect::<Option<_>>()?
                },
            })
        } else {
            None
        };
        eye.end()?;
        Some(Self {
            keys,
            spot,
            person,
            deed,
            via,
        })
    }

    /// Кнопка за номером, рахуючи підряд.
    pub(crate) fn key(&self, number: u16) -> Option<&Key> {
        self.keys.iter().flatten().nth(number.into())
    }

    /// Чиї імена знадобляться, щоб це показати.
    pub(crate) fn who(&self) -> Vec<i64> {
        let deed = self.deed.iter().flat_map(|deed| deed.who.iter().copied());
        let person = self.person.iter().map(|person| person.user);
        let all = deed.chain(person).chain([self.via]);
        all.filter(|id| *id != 0).collect()
    }
}

impl Card {
    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut pen = Pen::new();
        for text in [&self.site, &self.title, &self.text, &self.shown, &self.url] {
            pen.text(text);
        }
        pen.byte(self.large.into());
        pen.number(self.seconds.into());
        pen.done().unwrap_or_default()
    }

    pub(crate) fn decode(bytes: &[u8]) -> Option<Self> {
        let mut eye = Eye::new(bytes)?;
        let card = Self {
            site: eye.text()?,
            title: eye.text()?,
            text: eye.text()?,
            shown: eye.text()?,
            url: eye.text()?,
            large: eye.bool()?,
            seconds: u32::try_from(eye.number()?).ok()?,
        };
        eye.end()?;
        Some(card)
    }
}

impl Board {
    pub(crate) fn encode(&self) -> Option<Vec<u8>> {
        let mut pen = Pen::new();
        pen.byte(self.flags);
        pen.text(&self.hint);
        write_rows(&self.keys, &mut pen);
        pen.done()
    }

    pub(crate) fn decode(bytes: &[u8]) -> Option<Self> {
        let mut eye = Eye::new(bytes)?;
        let board = Self {
            flags: eye.byte()?,
            hint: eye.text()?,
            keys: read_rows(&mut eye)?,
        };
        eye.end()?;
        Some(board)
    }

    pub(crate) fn key(&self, number: u16) -> Option<&Key> {
        self.keys.iter().flatten().nth(number.into())
    }
}

/// Команда бота.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Command {
    pub(crate) name: String,
    pub(crate) about: String,
}

/// Команди одного бота. Назву пишуть у повідомлення, тож інших літер у ній не буває.
pub(crate) fn commands(raw: &[enums::BotCommand]) -> Vec<Command> {
    let all = raw.iter().map(|one| {
        let enums::BotCommand::Command(one) = one;
        Command {
            name: one.command.clone(),
            about: line(&one.description),
        }
    });
    let known = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_';
    let fits = |one: &Command| (1..=32).contains(&one.name.len()) && one.name.chars().all(known);
    all.filter(fits).take(100).collect()
}

/// Чат за запрошенням, доки в нього не вступили.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Invite {
    pub(crate) title: String,
    pub(crate) about: String,
    pub(crate) members: u32,
    pub(crate) channel: bool,
    /// Пускають після схвалення.
    pub(crate) request: bool,
    /// Ознака, з якої видно обман чи галочку.
    pub(crate) scam: bool,
    pub(crate) fake: bool,
    pub(crate) verified: bool,
    /// Вхід платний: цього не вміємо.
    pub(crate) paid: bool,
    /// Кого звідти людина знає.
    pub(crate) names: Vec<String>,
}

pub(super) fn title(u: &types::User) -> String {
    let part = |part: &Option<String>| part.clone().unwrap_or_default();
    line(&format!("{} {}", part(&u.first_name), part(&u.last_name)))
}

/// Чат, про який розповів сервер.
pub(crate) fn invite(raw: &types::ChatInvite) -> Invite {
    Invite {
        title: line(&raw.title),
        about: cut(raw.about.clone().unwrap_or_default(), CARD_TEXT_MAX),
        members: raw.participants_count.max(0).unsigned_abs(),
        channel: raw.channel && !raw.megagroup,
        request: raw.request_needed,
        scam: raw.scam,
        fake: raw.fake,
        verified: raw.verified,
        paid: raw.subscription_pricing.is_some(),
        names: raw
            .participants
            .iter()
            .flatten()
            .filter_map(|user| match user {
                enums::User::User(u) => Some(title(u)).filter(|name| !name.is_empty()),
                enums::User::Empty(_) => None,
            })
            .take(FACES_MAX)
            .collect(),
    }
}

/// Те саме про чат, у який дозволено зазирнути без вступу.
pub(crate) fn peek(raw: &enums::Chat) -> Option<Invite> {
    let (title, channel) = match raw {
        enums::Chat::Chat(chat) => (&chat.title, None),
        enums::Chat::Channel(chat) => (&chat.title, Some(chat)),
        _ => return None,
    };
    let members = match raw {
        enums::Chat::Chat(chat) => Some(chat.participants_count),
        _ => channel.and_then(|chat| chat.participants_count),
    };
    Some(Invite {
        title: line(title),
        about: String::new(),
        members: members.unwrap_or(0).max(0).unsigned_abs(),
        channel: channel.is_some_and(|chat| !chat.megagroup),
        request: channel.is_some_and(|chat| chat.join_request),
        scam: channel.is_some_and(|chat| chat.scam),
        fake: channel.is_some_and(|chat| chat.fake),
        verified: channel.is_some_and(|chat| chat.verified),
        paid: false,
        names: Vec::new(),
    })
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn under(types: Vec<enums::InlineButtonType>) -> enums::ReplyMarkup {
        let row = |r#type| {
            let key = types::KeyboardInlineButton {
                style: None,
                text: "Кнопка".into(),
                r#type,
            };
            types::KeyboardInlineButtonRow {
                buttons: vec![key.into()],
            }
            .into()
        };
        let rows = types.into_iter().map(row).collect();
        types::ReplyInlineMarkup {
            force_reply: false,
            rows,
        }
        .into()
    }

    fn url(url: String) -> enums::InlineButtonType {
        types::InlineButtonTypeUrl { url }.into()
    }

    fn data(data: Vec<u8>) -> enums::InlineButtonType {
        types::InlineButtonTypeCallback {
            requires_password: false,
            data,
        }
        .into()
    }

    #[test]
    fn a_button_that_does_not_fit_whole_does_nothing() {
        let long = format!("https://a.b/{}", "x".repeat(URL_MAX));
        let keys = keys(&under(vec![
            url("https://a.b".into()),
            url(long),
            url(String::new()),
            data(vec![7; DATA_MAX]),
            data(vec![7; DATA_MAX + 1]),
        ]));
        let kinds: Vec<KeyKind> = keys.iter().flatten().map(|key| key.act.kind()).collect();
        assert_eq!(
            kinds,
            [
                KeyKind::Url,
                KeyKind::Off,
                KeyKind::Off,
                KeyKind::Data,
                KeyKind::Off
            ]
        );
    }

    #[test]
    fn no_bot_can_send_more_buttons_than_fit() {
        let many = keys(&under(vec![data(vec![1]); KEYS_MAX * 2]));
        assert_eq!(many.iter().flatten().count(), KEYS_MAX);
        let heavy = keys(&under(vec![data(vec![1; DATA_MAX]); KEYS_MAX]));
        let body = Body {
            keys: heavy,
            ..Body::default()
        };
        let bytes = body.encode();
        assert!(!bytes.is_empty() && bytes.len() < KEYS_BYTES + 4096);
        assert!(Body::decode(&bytes) == body);
    }

    fn filled() -> Body {
        let key = |act| {
            vec![Key {
                text: "Так".into(),
                look: KeyLook::Danger,
                act,
            }]
        };
        let acts = [
            Act::Text,
            Act::Data {
                data: vec![0, 255],
                password: true,
            },
            Act::Url("https://a.b".into()),
            Act::Login {
                url: "https://a.b".into(),
                button: -3,
            },
            Act::Inline {
                query: "кіт".into(),
                here: true,
            },
            Act::Phone,
            Act::Place,
            Act::Poll(None),
            Act::Poll(Some(true)),
            Act::Peer {
                button: 5,
                whom: PeerWanted::Channel,
            },
            Act::Copy("код".into()),
            Act::Person(55),
            Act::App,
            Act::Pay,
            Act::Game,
            Act::Off,
        ];
        Body {
            keys: acts.map(key).into(),
            spot: Some(Spot {
                lat: -1,
                long: 2,
                title: "Дім".into(),
                address: "Вулиця".into(),
                until: FOREVER,
            }),
            person: Some(Person {
                name: "Іван".into(),
                phone: "+380".into(),
                user: 55,
            }),
            deed: Some(Deed {
                kind: DeedKind::Free,
                number: i64::MIN,
                text: "слова".into(),
                who: vec![1, -2],
            }),
            via: 9,
        }
    }

    #[test]
    fn a_record_survives_and_a_damaged_one_is_not_half_read() {
        let body = filled();
        let bytes = body.encode();
        assert!(Body::decode(&bytes) == body);
        for end in 0..bytes.len() {
            assert!(Body::read(&bytes[..end]).is_none(), "{end}");
        }
        let mut more = bytes.clone();
        more.push(0);
        assert!(Body::read(&more).is_none());
        let mut newer = bytes;
        newer[0] = VERSION + 1;
        assert!(Body::decode(&newer) == Body::default());

        let card = Card {
            site: "Сайт".into(),
            title: "Назва".into(),
            text: "Опис".into(),
            shown: "a.b".into(),
            url: "https://a.b".into(),
            large: true,
            seconds: u32::MAX,
        };
        let bytes = card.encode();
        assert!(Card::decode(&bytes).is_some_and(|read| read == card));
        assert!((0..bytes.len()).all(|end| Card::decode(&bytes[..end]).is_none()));
        let board = Board {
            flags: 5,
            hint: "Оберіть".into(),
            keys: body.keys,
        };
        let bytes = board.encode().unwrap();
        assert!(Board::decode(&bytes).is_some_and(|read| read == board));
        assert!((0..bytes.len()).all(|end| Board::decode(&bytes[..end]).is_none()));
    }

    #[test]
    fn a_keyboard_meant_for_someone_else_is_not_shown() {
        let hide = |selective| types::ReplyKeyboardHide { selective }.into();
        assert_eq!(board(&hide(false), false), Some(Vec::new()));
        assert_eq!(board(&hide(true), true), Some(Vec::new()));
        assert_eq!(board(&hide(true), false), None);
        let force = types::ReplyKeyboardForceReply {
            single_use: true,
            selective: true,
            placeholder: Some("Ваше\nім'я".into()),
        };
        assert_eq!(board(&force.clone().into(), false), None);
        let shown = Board::decode(&board(&force.into(), true).unwrap()).unwrap();
        assert_eq!(shown.flags, board_bits::REPLY | board_bits::ONCE);
        assert_eq!(shown.hint, "Ваше ім'я");
    }

    #[test]
    fn a_point_outside_the_earth_is_not_a_place() {
        assert_eq!(micro(50.45, -30.5), Some((50_450_000, -30_500_000)));
        assert_eq!(micro(-90.0, 180.0), Some((-90_000_000, 180_000_000)));
        for (lat, long) in [
            (f64::NAN, 0.0),
            (0.0, f64::INFINITY),
            (90.1, 0.0),
            (0.0, -180.1),
            (1e300, 0.0),
        ] {
            assert_eq!(micro(lat, long), None);
        }
        let geo: enums::GeoPoint = types::GeoPoint {
            long: 30.5,
            lat: 50.4,
            access_hash: 1,
            accuracy_radius: None,
        }
        .into();
        let live = |period| {
            let media = types::MessageMediaGeoLive {
                geo: geo.clone(),
                heading: None,
                period,
                proximity_notification_radius: None,
            };
            spot(&media.into(), 1000).unwrap().until
        };
        assert_eq!((live(60), live(FOREVER), live(-5)), (1060, FOREVER, 1000));
    }

    #[test]
    fn a_phone_is_only_digits() {
        assert_eq!(phone("+380 (50) 1-2\u{202e}<b>3"), "+380 (50) 1-23");
        assert_eq!(phone("380501112233"), "+380501112233");
        assert_eq!(phone("112"), "112");
        assert!(phone(&"1".repeat(500)).len() <= 32);
    }

    #[test]
    fn money_is_said_in_its_own_units() {
        assert_eq!(money(12_345, "UAH"), "123.45 UAH");
        assert_eq!(money(-5, "USD"), "-0.05 USD");
        assert_eq!(money(500, "JPY"), "500 JPY");
        assert_eq!(money(12_345, "UYU"), "123.45 UYU");
        assert_eq!(money(7, "XTR"), "⭐ 7");
        assert_eq!(money(i64::MIN, "USD"), "-92233720368547758.08 USD");
    }

    #[test]
    fn commands_are_only_what_can_be_typed() {
        let raw = |command: &str| {
            types::BotCommand {
                ephemeral: false,
                command: command.into(),
                description: "Опис\n".into(),
            }
            .into()
        };
        let long = "a".repeat(33);
        let all = commands(&[raw("start"), raw("Старт"), raw("a b"), raw(""), raw(&long)]);
        let [only] = &all[..] else {
            panic!("{}", all.len());
        };
        assert_eq!((&*only.name, &*only.about), ("start", "Опис"));
        assert_eq!(commands(&vec![raw("a"); 500]).len(), 100);
    }
}
