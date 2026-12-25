//! Розбір того, що написав співрозмовник, і запис свого. Байти недовірені: співрозмовник може бути
//! ким завгодно, і сервер тут нічого не перевіряє.

use grammers_tl_types::deserialize::Cursor;

use super::file::FileKey;
use crate::enums::{
    DecryptedMessage as Tl, DecryptedMessageAction as TlAction, DecryptedMessageMedia as TlMedia,
    DocumentAttribute as Attribute, MessageEntity as TlEntity,
};
use crate::{Deserializable, Identifiable, Serializable, types};

/// Наш шар: останній, про який каже TDLib.
pub const LAYER: i32 = 144;
/// Менше випадкових байтів — повідомлення легше вгадати; так велить протокол.
const RANDOM_MIN: usize = 15;
const RANDOM_LEN: usize = 31;

/// Шар, з якого розмір файла — 64 біти; старіший застосунок такого запису не розбере.
const LAYER_LONG: i32 = 143;

/// Шар, з якого є підкреслене й закреслене.
const LAYER_STYLES: i32 = 101;
/// Шар, з якого є сховане й власні емодзі.
const LAYER_HIDDEN: i32 = 144;

/// Фото й відео з таймером до стількох секунд — одноразові.
pub const ONCE_MAX: i32 = 60;

/// Що за файл.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Стиснуте фото.
    Photo,
    /// Відео.
    Video,
    /// Кругле відео.
    Round,
    /// Голосове.
    Voice,
    /// Музика.
    Audio,
    /// Анімація без звуку.
    Animation,
    /// Стікер.
    Sticker,
    /// Решта.
    File,
}

impl Kind {
    /// Чи офіційні застосунки показують таке одноразовим: усе, що видно на екрані, з таймером до
    /// хвилини. Голосове, музика й документ під таймером лишаються звичайними.
    #[must_use]
    pub const fn is_once(self, ttl: i32) -> bool {
        let seen = matches!(
            self,
            Self::Photo | Self::Video | Self::Round | Self::Animation
        );
        seen && ttl >= 1 && ttl <= ONCE_MAX
    }
}

/// Опис файла з повідомлення.
#[derive(Clone, PartialEq, Eq)]
pub struct FileNote {
    /// Що за файл.
    pub kind: Kind,
    /// Справжній розмір, без доповнення.
    pub size: i64,
    /// Ключ.
    pub key: FileKey,
    /// Ім'я, як його назвав відправник; порожнє — не сказав.
    pub name: String,
    /// Тип, як його назвав відправник.
    pub mime: String,
    /// Сторони, якщо відправник їх сказав.
    pub sides: (i32, i32),
    /// Скільки триває, секунд; 0 — не триває чи не сказав.
    pub seconds: i32,
    /// Хвиля голосового.
    pub wave: Vec<u8>,
    /// Мініатюра: стиснутий JPEG.
    pub thumb: Vec<u8>,
}

impl FileNote {
    /// Те саме без усього, що вже й є вмістом чи чого наговорив відправник: імені, мініатюри, хвилі,
    /// незнайомого типу. Одноразове інакшим на диск не потрапляє (інваріант 15).
    #[must_use]
    pub fn bare(self) -> Self {
        let known = ["image/jpeg", "video/mp4", "video/quicktime"];
        let mime = known.into_iter().find(|known| *known == self.mime);
        Self {
            name: String::new(),
            mime: mime.unwrap_or_default().to_owned(),
            wave: Vec::new(),
            thumb: Vec::new(),
            ..self
        }
    }
}

/// Чим повідомлення є, крім тексту.
#[derive(Clone, PartialEq, Eq)]
pub enum Media {
    /// Лише текст.
    None,
    /// Файл; байти лежать на сервері.
    File(Box<FileNote>),
    /// Місце на мапі.
    Place,
    /// Контакт.
    Contact,
    /// Копія файла з хмарного чату: для неї сервер мусив би знати, що ми дивимось.
    Foreign,
    /// Того, що тут написано, цей застосунок не розуміє.
    Unknown,
}

/// Чим позначено шматок тексту.
#[derive(Clone, PartialEq, Eq)]
pub enum Style {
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
    /// Блок коду: мова.
    Pre(String),
    /// Цитата.
    Quote,
    /// Посилання під словами: адреса.
    Link(String),
    /// Власний емодзі: номер картинки.
    Emoji(i64),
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

/// Позначений шматок; одиниці — UTF-16. Чужі межі тут не перевірено.
#[derive(Clone, PartialEq, Eq)]
pub struct Span {
    /// Чим.
    pub style: Style,
    /// Де починається.
    pub start: i32,
    /// Скільки одиниць.
    pub len: i32,
}

impl Span {
    /// `None` — вид, якого не показуємо: названа за номером людина нам тут невідома.
    fn of(tl: TlEntity) -> Option<Self> {
        use TlEntity as E;
        let (style, start, len) = match tl {
            E::Bold(e) => (Style::Bold, e.offset, e.length),
            E::Italic(e) => (Style::Italic, e.offset, e.length),
            E::Underline(e) => (Style::Underline, e.offset, e.length),
            E::Strike(e) => (Style::Strike, e.offset, e.length),
            E::Spoiler(e) => (Style::Spoiler, e.offset, e.length),
            E::Code(e) => (Style::Code, e.offset, e.length),
            E::Pre(e) => (Style::Pre(e.language), e.offset, e.length),
            E::Blockquote(e) => (Style::Quote, e.offset, e.length),
            E::TextUrl(e) => (Style::Link(e.url), e.offset, e.length),
            E::CustomEmoji(e) => (Style::Emoji(e.document_id), e.offset, e.length),
            E::Mention(e) => (Style::Mention, e.offset, e.length),
            E::Hashtag(e) => (Style::Hashtag, e.offset, e.length),
            E::BotCommand(e) => (Style::Command, e.offset, e.length),
            E::Url(e) => (Style::Url, e.offset, e.length),
            E::Email(e) => (Style::Email, e.offset, e.length),
            E::Phone(e) => (Style::Phone, e.offset, e.length),
            E::Cashtag(e) => (Style::Cashtag, e.offset, e.length),
            E::BankCard(e) => (Style::Card, e.offset, e.length),
            E::Unknown(_) | E::MentionName(_) => return None,
        };
        Some(Self { style, start, len })
    }

    /// Лише те, що шле TDLib, і лише видами, які є в шарі `layer`: незнайомий конструктор зробив би
    /// незрозумілим усе повідомлення. Адреси й імена співрозмовник знаходить у тексті сам.
    fn into_tl(self, layer: i32) -> Option<TlEntity> {
        let (offset, length) = (self.start, self.len);
        Some(match self.style {
            Style::Bold => types::MessageEntityBold { offset, length }.into(),
            Style::Italic => types::MessageEntityItalic { offset, length }.into(),
            Style::Code => types::MessageEntityCode { offset, length }.into(),
            Style::Pre(language) => types::MessageEntityPre {
                offset,
                length,
                language,
            }
            .into(),
            Style::Link(url) => types::MessageEntityTextUrl {
                offset,
                length,
                url,
            }
            .into(),
            Style::Underline if layer >= LAYER_STYLES => {
                types::MessageEntityUnderline { offset, length }.into()
            }
            Style::Strike if layer >= LAYER_STYLES => {
                types::MessageEntityStrike { offset, length }.into()
            }
            Style::Spoiler if layer >= LAYER_HIDDEN => {
                types::MessageEntitySpoiler { offset, length }.into()
            }
            Style::Emoji(document_id) if layer >= LAYER_HIDDEN => types::MessageEntityCustomEmoji {
                offset,
                length,
                document_id,
            }
            .into(),
            _ => return None,
        })
    }
}

/// Повідомлення людини.
#[derive(Clone, PartialEq, Eq)]
pub struct Message {
    /// Номер, спільний для обох; за ним повідомлення видаляють.
    pub random_id: i64,
    /// Скільки секунд жити після прочитання; 0 — без таймера.
    pub ttl: i32,
    /// Текст або підпис.
    pub text: String,
    /// Оформлення тексту.
    pub spans: Vec<Span>,
    /// Що, крім тексту.
    pub media: Media,
    /// На що це відповідь.
    pub reply_to: Option<i64>,
}

impl Message {
    /// Чи дійде сховане схованим: старіший застосунок показав би його одразу.
    pub(super) fn hides(&self, layer: i32) -> bool {
        layer >= LAYER_HIDDEN || !self.spans.iter().any(|span| span.style == Style::Spoiler)
    }
}

/// Службове: про чат, а не для людини.
#[derive(Clone, PartialEq, Eq)]
pub enum Action {
    /// Таймер чату змінено.
    Timer(i32),
    /// Повідомлення прочитано: їхні таймери пішли.
    Read(Vec<i64>),
    /// Повідомлення видалено в обох.
    Delete(Vec<i64>),
    /// Співрозмовник сфотографував екран.
    Screenshot,
    /// Історію стерто в обох.
    Flush,
    /// Перешли ще раз усе з номера по номер.
    Resend(i32, i32),
    /// Шар співрозмовника.
    Layer(i32),
    /// Набирає текст.
    Typing,
    /// Хоче новий ключ: номер обміну й `g_a`.
    AskKey(i64, Vec<u8>),
    /// Згоден: `g_b` і відбиток.
    AcceptKey(i64, Vec<u8>, i64),
    /// Обмін скасовано.
    AbortKey(i64),
    /// Далі — новим ключем.
    CommitKey(i64, i64),
    /// Нічого: лише номер і ключ.
    Nothing,
}

/// Вміст одного пакета.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum Body {
    Message(Message),
    Action(i64, Action),
}

/// Пакет без шифру.
pub(super) struct Layer {
    pub layer: i32,
    /// Скільки наших повідомлень він бачив, з бітом сторони.
    pub seen: i32,
    /// Номер цього повідомлення, з бітом сторони.
    pub number: i32,
    pub body: Body,
}

impl Layer {
    /// `None` — це не повідомлення секретного чату. Якщо незрозумілий лише вміст, номери однаково
    /// рахуються: інакше одне повідомлення новішого застосунку обірвало б чат.
    pub fn read(bytes: &[u8]) -> Option<Self> {
        let mut buf = Cursor::from_slice(bytes);
        let id = u32::deserialize(&mut buf).ok()?;
        (id == types::DecryptedMessageLayer::CONSTRUCTOR_ID).then_some(())?;
        let random = Vec::<u8>::deserialize(&mut buf).ok()?;
        let mut int = || i32::deserialize(&mut buf).ok();
        let (layer, seen, number) = (int()?, int()?, int()?);
        let body = Tl::deserialize(&mut buf).ok();
        let body = body.filter(|_| buf.pos() == bytes.len());
        Some(Self {
            layer,
            seen,
            number,
            body: match body {
                Some(tl) if random.len() >= RANDOM_MIN => Body::of(tl),
                Some(tl) => Body::Action(tl.random_id(), Action::Nothing),
                // Свого номера не видно, а однакові в двох таких злились би в одне повідомлення.
                None => Body::Message(Message {
                    random_id: number.into(),
                    ttl: 0,
                    text: String::new(),
                    spans: Vec::new(),
                    media: Media::Unknown,
                    reply_to: None,
                }),
            },
        })
    }

    pub fn write(self, random: &[u8; RANDOM_LEN]) -> Vec<u8> {
        let layer = types::DecryptedMessageLayer {
            random_bytes: random.to_vec(),
            layer: self.layer,
            in_seq_no: self.seen,
            out_seq_no: self.number,
            message: self.body.into_tl(self.layer),
        };
        let mut bytes = types::DecryptedMessageLayer::CONSTRUCTOR_ID.to_bytes();
        layer.serialize(&mut |part: &[u8]| bytes.extend_from_slice(part));
        bytes
    }

    /// Одноразове, яке мусить чекати своєї черги на диску: без підпису, а файл — [`FileNote::bare`].
    /// `None` — не одноразове.
    pub fn bare_once(self) -> Option<Self> {
        let Body::Message(Message {
            random_id,
            ttl,
            media: Media::File(note),
            reply_to,
            ..
        }) = self.body
        else {
            return None;
        };
        note.kind.is_once(ttl).then_some(())?;
        let body = Body::Message(Message {
            random_id,
            ttl,
            text: String::new(),
            spans: Vec::new(),
            media: Media::File(Box::new(note.bare())),
            reply_to,
        });
        Some(Self { body, ..self })
    }

    pub const fn random() -> [u8; RANDOM_LEN] {
        [0; RANDOM_LEN]
    }
}

impl Body {
    fn of(tl: Tl) -> Self {
        match tl {
            Tl::Message8(m) => Self::text(m.random_id, 0, (m.message, None), Some(m.media), None),
            Tl::Message23(m) => {
                Self::text(m.random_id, m.ttl, (m.message, None), Some(m.media), None)
            }
            Tl::Message46(m) => {
                let text = (m.message, m.entities);
                Self::text(m.random_id, m.ttl, text, m.media, m.reply_to_random_id)
            }
            Tl::Message(m) => {
                let text = (m.message, m.entities);
                Self::text(m.random_id, m.ttl, text, m.media, m.reply_to_random_id)
            }
            Tl::Service8(m) => Self::Action(m.random_id, Action::of(m.action)),
            Tl::Service(m) => Self::Action(m.random_id, Action::of(m.action)),
        }
    }

    fn text(
        random_id: i64,
        ttl: i32,
        (mut text, entities): (String, Option<Vec<TlEntity>>),
        media: Option<TlMedia>,
        reply_to: Option<i64>,
    ) -> Self {
        let (media, caption) = media.map_or((Media::None, String::new()), Media::of);
        // Старі клієнти пишуть підпис у файлі, нові — у тексті.
        if text.is_empty() {
            text = caption;
        }
        Self::Message(Message {
            random_id,
            ttl: ttl.max(0),
            text,
            spans: entities
                .into_iter()
                .flatten()
                .filter_map(Span::of)
                .collect(),
            media,
            reply_to,
        })
    }

    fn into_tl(self, layer: i32) -> Tl {
        match self {
            Self::Message(m) => {
                let spans = m.spans.into_iter();
                let entities: Vec<_> = spans.filter_map(|span| span.into_tl(layer)).collect();
                types::DecryptedMessage {
                    silent: false,
                    random_id: m.random_id,
                    ttl: m.ttl,
                    message: m.text,
                    media: m.media.into_tl(layer),
                    entities: (!entities.is_empty()).then_some(entities),
                    via_bot_name: None,
                    reply_to_random_id: m.reply_to,
                    grouped_id: None,
                }
                .into()
            }
            Self::Action(random_id, action) => types::DecryptedMessageService {
                random_id,
                action: action.into_tl(),
            }
            .into(),
        }
    }
}

impl Action {
    fn of(tl: TlAction) -> Self {
        match tl {
            TlAction::SetMessageTtl(a) => Self::Timer(a.ttl_seconds.max(0)),
            TlAction::ReadMessages(a) => Self::Read(a.random_ids),
            TlAction::DeleteMessages(a) => Self::Delete(a.random_ids),
            TlAction::ScreenshotMessages(_) => Self::Screenshot,
            TlAction::FlushHistory => Self::Flush,
            TlAction::Resend(a) => Self::Resend(a.start_seq_no, a.end_seq_no),
            TlAction::NotifyLayer(a) => Self::Layer(a.layer),
            TlAction::Typing(_) => Self::Typing,
            TlAction::RequestKey(a) => Self::AskKey(a.exchange_id, a.g_a),
            TlAction::AcceptKey(a) => Self::AcceptKey(a.exchange_id, a.g_b, a.key_fingerprint),
            TlAction::AbortKey(a) => Self::AbortKey(a.exchange_id),
            TlAction::CommitKey(a) => Self::CommitKey(a.exchange_id, a.key_fingerprint),
            TlAction::Noop => Self::Nothing,
        }
    }

    fn into_tl(self) -> TlAction {
        match self {
            Self::Timer(ttl_seconds) => {
                types::DecryptedMessageActionSetMessageTtl { ttl_seconds }.into()
            }
            Self::Read(random_ids) => {
                types::DecryptedMessageActionReadMessages { random_ids }.into()
            }
            Self::Delete(random_ids) => {
                types::DecryptedMessageActionDeleteMessages { random_ids }.into()
            }
            Self::Screenshot => types::DecryptedMessageActionScreenshotMessages {
                random_ids: Vec::new(),
            }
            .into(),
            Self::Flush => TlAction::FlushHistory,
            Self::Resend(start_seq_no, end_seq_no) => types::DecryptedMessageActionResend {
                start_seq_no,
                end_seq_no,
            }
            .into(),
            Self::Layer(layer) => types::DecryptedMessageActionNotifyLayer { layer }.into(),
            Self::Typing => types::DecryptedMessageActionTyping {
                action: crate::enums::SendMessageAction::SendMessageTypingAction,
            }
            .into(),
            Self::AskKey(exchange_id, g_a) => {
                types::DecryptedMessageActionRequestKey { exchange_id, g_a }.into()
            }
            Self::AcceptKey(exchange_id, g_b, key_fingerprint) => {
                types::DecryptedMessageActionAcceptKey {
                    exchange_id,
                    g_b,
                    key_fingerprint,
                }
                .into()
            }
            Self::AbortKey(exchange_id) => {
                types::DecryptedMessageActionAbortKey { exchange_id }.into()
            }
            Self::CommitKey(exchange_id, key_fingerprint) => {
                types::DecryptedMessageActionCommitKey {
                    exchange_id,
                    key_fingerprint,
                }
                .into()
            }
            Self::Nothing => TlAction::Noop,
        }
    }
}

/// Файл, як його описують конструктори всіх шарів.
struct Raw {
    kind: Kind,
    size: i64,
    key: Vec<u8>,
    iv: Vec<u8>,
    mime: String,
    sides: (i32, i32),
    seconds: i32,
    thumb: Vec<u8>,
    attributes: Vec<Attribute>,
}

impl Media {
    /// Разом із підписом, якщо він у самому файлі.
    fn of(tl: TlMedia) -> (Self, String) {
        let raw = |kind, size, key, iv, mime: &str, sides, thumb| Raw {
            kind,
            size,
            key,
            iv,
            mime: mime.into(),
            sides,
            seconds: 0,
            thumb,
            attributes: Vec::new(),
        };
        let photo = "image/jpeg";
        let (raw, caption) = match tl {
            TlMedia::Empty => return (Self::None, String::new()),
            TlMedia::GeoPoint(_) | TlMedia::Venue(_) => return (Self::Place, String::new()),
            TlMedia::Contact(_) => return (Self::Contact, String::new()),
            TlMedia::ExternalDocument(_) => return (Self::Foreign, String::new()),
            // Посилання й так є в тексті, а перегляд сторінки питав би сервер.
            TlMedia::WebPage(_) => return (Self::None, String::new()),
            TlMedia::Photo8(m) => {
                let (size, sides) = (i64::from(m.size), (m.w, m.h));
                let raw = raw(Kind::Photo, size, m.key, m.iv, photo, sides, m.thumb);
                (raw, String::new())
            }
            TlMedia::Photo(m) => {
                let (size, sides) = (i64::from(m.size), (m.w, m.h));
                let raw = raw(Kind::Photo, size, m.key, m.iv, photo, sides, m.thumb);
                (raw, m.caption)
            }
            TlMedia::Video8(m) => {
                let (size, sides) = (i64::from(m.size), (m.w, m.h));
                let mut raw = raw(Kind::Video, size, m.key, m.iv, "video/mp4", sides, m.thumb);
                raw.seconds = m.duration;
                (raw, String::new())
            }
            TlMedia::Video23(m) => {
                let (size, sides) = (i64::from(m.size), (m.w, m.h));
                let mut raw = raw(Kind::Video, size, m.key, m.iv, &m.mime_type, sides, m.thumb);
                raw.seconds = m.duration;
                (raw, String::new())
            }
            TlMedia::Video(m) => {
                let (size, sides) = (i64::from(m.size), (m.w, m.h));
                let mut raw = raw(Kind::Video, size, m.key, m.iv, &m.mime_type, sides, m.thumb);
                raw.seconds = m.duration;
                (raw, m.caption)
            }
            TlMedia::Audio8(m) => {
                let size = i64::from(m.size);
                let mut raw = raw(Kind::Voice, size, m.key, m.iv, "audio/ogg", (0, 0), vec![]);
                raw.seconds = m.duration;
                (raw, String::new())
            }
            TlMedia::Audio(m) => {
                let size = i64::from(m.size);
                let mut raw = raw(Kind::Voice, size, m.key, m.iv, &m.mime_type, (0, 0), vec![]);
                raw.seconds = m.duration;
                (raw, String::new())
            }
            TlMedia::Document8(m) => {
                let size = i64::from(m.size);
                let mut raw = raw(Kind::File, size, m.key, m.iv, &m.mime_type, (0, 0), m.thumb);
                let file_name = m.file_name;
                raw.attributes
                    .push(types::DocumentAttributeFilename { file_name }.into());
                (raw, String::new())
            }
            TlMedia::Document46(m) => {
                let size = i64::from(m.size);
                let mut raw = raw(Kind::File, size, m.key, m.iv, &m.mime_type, (0, 0), m.thumb);
                raw.attributes = m.attributes;
                (raw, m.caption)
            }
            TlMedia::Document(m) => {
                let mut raw = raw(
                    Kind::File,
                    m.size,
                    m.key,
                    m.iv,
                    &m.mime_type,
                    (0, 0),
                    m.thumb,
                );
                raw.attributes = m.attributes;
                (raw, m.caption)
            }
        };
        (raw.note().map_or(Self::Unknown, Self::File), caption)
    }

    /// Чи є в шарі `layer` запис, у який це вміститься.
    pub(super) fn fits(&self, layer: i32) -> bool {
        match self {
            Self::File(note) => layer >= LAYER_LONG || i32::try_from(note.size).is_ok(),
            _ => true,
        }
    }

    fn into_tl(self, layer: i32) -> Option<TlMedia> {
        let Self::File(note) = self else {
            return None;
        };
        let (w, h) = note.sides;
        let attributes = note.attributes();
        let size = i32::try_from(note.size).ok();
        Some(match (note.kind, size) {
            (Kind::Photo, Some(size)) => types::DecryptedMessageMediaPhoto {
                thumb: note.thumb,
                thumb_w: 0,
                thumb_h: 0,
                w,
                h,
                size,
                key: note.key.key.to_vec(),
                iv: note.key.iv.to_vec(),
                caption: String::new(),
            }
            .into(),
            (_, Some(size)) if layer < LAYER_LONG => types::DecryptedMessageMediaDocument46 {
                thumb: note.thumb,
                thumb_w: 0,
                thumb_h: 0,
                mime_type: note.mime,
                size,
                key: note.key.key.to_vec(),
                iv: note.key.iv.to_vec(),
                attributes,
                caption: String::new(),
            }
            .into(),
            _ => types::DecryptedMessageMediaDocument {
                thumb: note.thumb,
                thumb_w: 0,
                thumb_h: 0,
                mime_type: note.mime,
                size: note.size,
                key: note.key.key.to_vec(),
                iv: note.key.iv.to_vec(),
                attributes,
                caption: String::new(),
            }
            .into(),
        })
    }
}

impl FileNote {
    /// Подробиці, з яких інші застосунки бачать, що це.
    fn attributes(&self) -> Vec<Attribute> {
        let ((w, h), duration) = (self.sides, self.seconds);
        let mut attributes = Vec::new();
        if !self.name.is_empty() {
            let file_name = self.name.clone();
            attributes.push(types::DocumentAttributeFilename { file_name }.into());
        }
        match self.kind {
            Kind::Voice | Kind::Audio => attributes.push(
                types::DocumentAttributeAudio {
                    voice: self.kind == Kind::Voice,
                    duration,
                    title: None,
                    performer: None,
                    waveform: (!self.wave.is_empty()).then(|| self.wave.clone()),
                }
                .into(),
            ),
            Kind::Video | Kind::Round | Kind::Animation => {
                let round_message = self.kind == Kind::Round;
                attributes.push(
                    types::DocumentAttributeVideo {
                        round_message,
                        duration,
                        w,
                        h,
                    }
                    .into(),
                );
                if self.kind == Kind::Animation {
                    attributes.push(Attribute::Animated);
                }
            }
            _ if w > 0 && h > 0 => {
                attributes.push(types::DocumentAttributeImageSize { w, h }.into());
            }
            _ => {}
        }
        attributes
    }
}

impl Raw {
    /// `None` — без ключа такої довжини файла не відкрити.
    fn note(self) -> Option<Box<FileNote>> {
        let mut note = FileNote {
            kind: self.kind,
            size: self.size,
            key: FileKey {
                key: self.key.try_into().ok()?,
                iv: self.iv.try_into().ok()?,
            },
            name: String::new(),
            mime: self.mime,
            sides: self.sides,
            seconds: self.seconds,
            wave: Vec::new(),
            thumb: self.thumb,
        };
        (note.size >= 0).then_some(())?;
        for attribute in self.attributes {
            match attribute {
                Attribute::Filename(a) => note.name = a.file_name,
                Attribute::ImageSize(a) => note.sides = (a.w, a.h),
                Attribute::Video(a) => {
                    note.sides = (a.w, a.h);
                    note.seconds = a.duration;
                    note.kind = if a.round_message {
                        Kind::Round
                    } else {
                        Kind::Video
                    };
                }
                Attribute::Video23(a) => {
                    note.sides = (a.w, a.h);
                    note.seconds = a.duration;
                    note.kind = Kind::Video;
                }
                Attribute::Audio(a) if a.voice => {
                    note.kind = Kind::Voice;
                    note.seconds = a.duration;
                    note.wave = a.waveform.unwrap_or_default();
                }
                Attribute::Audio(_) | Attribute::Audio45(_) | Attribute::Audio23(_) => {
                    note.kind = Kind::Audio;
                }
                Attribute::Animated => note.kind = Kind::Animation,
                Attribute::Sticker(_) | Attribute::Sticker23 => note.kind = Kind::Sticker,
            }
        }
        Some(Box::new(note))
    }
}
