//! Чати очима UI: рядки списку, шапка, вікно історії. Лише показуване: ні `access_hash`, ні
//! сирих об'єктів Telegram, ні шляхів тут немає (інваріант 17). Обсяг — вікно навколо видимого, а
//! не вся історія.

use crate::play::{MediaKind, WAVE_MAX};
use crate::wire::{Reader, WireError, by_code, code, put_bytes, put_text};

/// Найбільше повідомлення, яке можна надіслати: 4096 символів UTF-16, до 3 байтів UTF-8 кожен.
pub const MESSAGE_MAX: usize = 3 * 4096;
/// Найдовший текст, який показуємо. Довший обрізає ядро.
pub const SHOWN_MESSAGE_MAX: usize = 32 * 1024;
/// Назва, ім'я, уривок чи подробиця. Довші обрізає ядро.
pub const LINE_MAX: usize = 256;
/// Мініатюра фото: JPEG без заголовків.
pub const TINY_MAX: usize = 2048;
/// Номер чату й номер повідомлення.
pub(crate) const MESSAGE_PLACE: usize = 16;
/// Рядків списку чатів в одному вікні.
pub const CHAT_ROWS_MAX: u16 = 200;

/// З ким чат.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatKind {
    /// Людина.
    Person,
    /// Бот.
    Bot,
    /// Збережене: сам із собою.
    Saved,
    /// Група, зокрема велика.
    Group,
    /// Канал.
    Channel,
    /// Секретний чат: його повідомлень сервер прочитати не може.
    Secret,
}

const CHAT_KINDS: [ChatKind; 6] = [
    ChatKind::Person,
    ChatKind::Bot,
    ChatKind::Saved,
    ChatKind::Group,
    ChatKind::Channel,
    ChatKind::Secret,
];

impl ChatKind {
    /// Код для бази: порядок у переліку не змінюється, нове — в кінець.
    #[must_use]
    pub fn code(self) -> u8 {
        code(&CHAT_KINDS, &self).unwrap_or(0)
    }

    /// За кодом із бази.
    #[must_use]
    pub fn from_code(code: u8) -> Option<Self> {
        by_code(&CHAT_KINDS, code).ok()
    }
}

/// Що в повідомленні. Показуємо поки лише фото, решту медіа — зберігаємо у файл.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Content {
    /// Текст.
    Text,
    /// Фото.
    Photo,
    /// Відео.
    Video,
    /// Кружечок.
    VideoNote,
    /// Голосове.
    Voice,
    /// Музика; подробиця — назва.
    Audio,
    /// Анімація.
    Animation,
    /// Стікер; подробиця — емодзі.
    Sticker,
    /// Файл; подробиця — ім'я.
    File,
    /// Контакт; подробиця — ім'я.
    Contact,
    /// Місце.
    Location,
    /// Опитування; подробиця — питання.
    Poll,
    /// Сторіз.
    Story,
    /// Медіа, що зникає після перегляду: ні вмісту, ні збереження (інваріант 15). Подробиця —
    /// коли його відкрив співрозмовник, Unix; порожня — невідомо. Стан — [`Once`].
    OneTime,
    /// Те, чого ця версія не показує.
    Unsupported,
    /// Служебне: хтось приєднався.
    Joined,
    /// Служебне: хтось вийшов чи вилучений.
    Left,
    /// Служебне: чат створено; подробиця — назва.
    Created,
    /// Служебне: назву змінено; подробиця — нова.
    Renamed,
    /// Служебне: фото чату змінено.
    PhotoChanged,
    /// Служебне: повідомлення закріплено.
    Pinned,
    /// Служебне: дзвінок.
    Call,
    /// Служебне: змінено автовидалення; подробиця в секретному чаті — секунди, 0 — вимкнено.
    TimerChanged,
    /// Служебне: решта.
    Service,
    /// Служебне: запрошення в секретний чат.
    SecretInvite,
    /// Служебне: у секретному чаті зробили знімок екрана.
    Screenshot,
}

const CONTENTS: [Content; 26] = [
    Content::Text,
    Content::Photo,
    Content::Video,
    Content::VideoNote,
    Content::Voice,
    Content::Audio,
    Content::Animation,
    Content::Sticker,
    Content::File,
    Content::Contact,
    Content::Location,
    Content::Poll,
    Content::Story,
    Content::OneTime,
    Content::Unsupported,
    Content::Joined,
    Content::Left,
    Content::Created,
    Content::Renamed,
    Content::PhotoChanged,
    Content::Pinned,
    Content::Call,
    Content::TimerChanged,
    Content::Service,
    Content::SecretInvite,
    Content::Screenshot,
];

/// Чи відкривали одноразове.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Once {
    /// Не одноразове або невідомо: казати нічого.
    No,
    /// Чуже фото, яке можна відкрити тут.
    Fresh,
    /// Чуже, вже відкрите — тут чи на іншому пристрої.
    Viewed,
    /// Чуже, ще не відкрите, але ця версія його не показує.
    Foreign,
    /// Своє; сервер ще не казав, що його відкрили.
    Waiting,
    /// Своє, і співрозмовник його відкрив.
    Seen,
}

const ONCES: [Once; 6] = [
    Once::No,
    Once::Fresh,
    Once::Viewed,
    Once::Foreign,
    Once::Waiting,
    Once::Seen,
];

impl Content {
    /// Код для бази: порядок у переліку не змінюється, нове — в кінець.
    #[must_use]
    pub fn code(self) -> u8 {
        code(&CONTENTS, &self).unwrap_or(0)
    }

    /// За кодом із бази.
    #[must_use]
    pub fn from_code(code: u8) -> Option<Self> {
        by_code(&CONTENTS, code).ok()
    }
}

/// Чи дійшло своє повідомлення до сервера.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    /// На сервері; і всі чужі — теж.
    Sent,
    /// Чекає на зв'язок. Блокування й перезапуск переживе.
    Pending,
    /// Сервер відмовив: надіслати ще раз чи прибрати.
    Failed,
}

const DELIVERIES: [Delivery; 3] = [Delivery::Sent, Delivery::Pending, Delivery::Failed];

/// Рядок списку чатів.
#[derive(Clone, PartialEq, Eq)]
pub struct ChatRow {
    /// Номер чату: людина — додатний, група й канал — від'ємний.
    pub chat: i64,
    /// З ким.
    pub kind: ChatKind,
    /// Назва; порожня — акаунт видалено.
    pub title: String,
    /// Хто написав останнє повідомлення групи; порожнє — не показувати.
    pub author: String,
    /// Чи своє останнє повідомлення.
    pub out: bool,
    /// Чи прочитала його інша сторона.
    pub read: bool,
    /// Чи дійшло.
    pub delivery: Delivery,
    /// Що в ньому.
    pub content: Content,
    /// Уривок тексту без переносів чи подробиця.
    pub text: String,
    /// Час останнього повідомлення, Unix; 0 — повідомлень немає.
    pub date: i32,
    /// Скільки непрочитаних.
    pub unread: u32,
    /// Позначено непрочитаним руками.
    pub marked: bool,
    /// Закріплено.
    pub pinned: bool,
    /// В архіві. Такі йдуть після решти.
    pub archived: bool,
}

/// Вікно списку чатів: рядки від `first` з `total`.
#[derive(Clone, PartialEq, Eq)]
pub struct ChatList {
    /// Номер першого рядка.
    pub first: u32,
    /// Усього чатів.
    pub total: u32,
    /// Чи ще завантажується: чатів буде більше.
    pub loading: bool,
    /// Рядки.
    pub rows: Vec<ChatRow>,
}

/// Байтів у відбитку ключа секретного чату: з них малюють картинку для звірки.
pub const PRINT_LEN: usize = 36;

/// На якому кроці секретний чат.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecretStage {
    /// Ми запросили й чекаємо на згоду.
    Waiting,
    /// Запросили нас: прийняти чи відхилити.
    Invited,
    /// Ми згодились, а сервер ще не підтвердив.
    Joining,
    /// Можна писати.
    Open,
    /// Закрито назавжди: лишилась історія.
    Closed,
}

const SECRET_STAGES: [SecretStage; 5] = [
    SecretStage::Waiting,
    SecretStage::Invited,
    SecretStage::Joining,
    SecretStage::Open,
    SecretStage::Closed,
];

/// Секретний чат.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretInfo {
    /// Крок.
    pub stage: SecretStage,
    /// Скільки секунд живуть нові повідомлення після прочитання; 0 — завжди.
    pub timer: u32,
    /// Відбиток ключа, [`PRINT_LEN`] байтів; порожній — ключа ще немає. Це не ключ: за ним двоє
    /// лише звіряють, що посередині нікого.
    pub print: Vec<u8>,
}

/// Шапка відкритого чату.
#[derive(Clone, PartialEq, Eq)]
pub struct ChatInfo {
    /// Номер.
    pub chat: i64,
    /// З ким.
    pub kind: ChatKind,
    /// Назва; порожня — акаунт видалено.
    pub title: String,
    /// Чи можна сюди писати.
    pub can_write: bool,
    /// Копіювати звідси заборонено (`noforwards`).
    pub protected: bool,
    /// До якого повідомлення прочитала інша сторона.
    pub read_out: i64,
    /// До якого прочитали ми.
    pub read_in: i64,
    /// Скільки непрочитаних.
    pub unread: u32,
    /// Лише в секретного чату.
    pub secret: Option<SecretInfo>,
}

/// Повідомлення.
#[derive(Clone, PartialEq, Eq)]
pub struct Message {
    /// Номер: додатний — від сервера; від'ємний — ще не надіслане, що менший, то новіше.
    pub id: i64,
    /// Номер, який це повідомлення мало, доки не дійшло; 0 — не мало.
    pub was: i64,
    /// Час, Unix.
    pub date: i32,
    /// Чи редаговане.
    pub edited: bool,
    /// Чи своє.
    pub out: bool,
    /// Чи дійшло.
    pub delivery: Delivery,
    /// Хто написав; порожнє — зрозуміло й так.
    pub author: String,
    /// Число автора: однакове в одного автора.
    pub author_id: i64,
    /// Що в ньому.
    pub content: Content,
    /// Текст чи підпис.
    pub text: String,
    /// Подробиця вмісту.
    pub detail: String,
    /// Фото чи файл, який можна отримати.
    pub media: Option<Media>,
    /// Альбом: сусідні повідомлення з тим самим числом показують разом; 0 — саме.
    pub album: i64,
    /// Чи відкривали одноразове.
    pub once: Once,
    /// На що це відповідь.
    pub reply: Option<Reply>,
    /// Чи можна редагувати.
    pub can_edit: bool,
    /// Чи можна видалити в усіх.
    pub can_revoke: bool,
    /// Чи можна видалити хоч у себе: у каналі й великій групі «лише в себе» немає.
    pub can_delete: bool,
    /// Копіювати заборонено.
    pub protected: bool,
}

/// Фото чи файл повідомлення. Розміри — слова відправника, а не міра картинки.
#[derive(Clone, PartialEq, Eq)]
pub struct Media {
    /// Ширина; 0 — невідома.
    pub width: u32,
    /// Висота; 0 — невідома.
    pub height: u32,
    /// Довжина, байтів.
    pub size: u64,
    /// Чим він є для екрана.
    pub kind: MediaKind,
    /// Скільки триває, секунд; 0 — невідомо або не триває.
    pub seconds: u32,
    /// Хвиля голосового: по 5 біт на стовпчик, молодшими вперед; порожня — немає.
    pub wave: Vec<u8>,
    /// Голосового ще не слухали: чужого — ви, свого — співрозмовник.
    pub unheard: bool,
    /// Файл можна зберегти: чат не захищено.
    pub save: bool,
    /// Мініатюра; порожня — немає.
    pub tiny: Vec<u8>,
}

/// Повідомлення, на яке відповідають.
#[derive(Clone, PartialEq, Eq)]
pub struct Reply {
    /// Номер у цьому ж чаті; 0 — перейти нема куди.
    pub id: i64,
    /// Хто його написав; порожнє — невідомо.
    pub author: String,
    /// Що в ньому; `None` — самого повідомлення тут немає.
    pub content: Option<Content>,
    /// Уривок; порожній — тексту в ньому немає.
    pub text: String,
}

/// Яка це частина історії.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Чат відкрито: попереднє вікно забути.
    Opened,
    /// Старіші за найстаріше у вікні.
    Older,
    /// Новіші за найновіше у вікні.
    Newer,
}

const PARTS: [Part; 3] = [Part::Opened, Part::Older, Part::Newer];

/// Частина історії відкритого чату, від старіших до новіших, без пропусків.
#[derive(Clone, PartialEq, Eq)]
pub struct History {
    /// Чат.
    pub chat: i64,
    /// Куди це.
    pub part: Part,
    /// Старіших немає.
    pub start: bool,
    /// Новіших немає: наступні прийдуть самі.
    pub end: bool,
    /// До якого повідомлення прокрутити; 0 — до кінця.
    pub at: i64,
    /// Повідомлення.
    pub messages: Vec<Message>,
}

/// Чому дія в чаті не вдалась.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatRefusal {
    /// Зв'язку немає.
    Offline,
    /// Прав на це немає.
    Forbidden,
    /// Повідомлення задовге.
    TooLong,
    /// Чату чи повідомлення вже немає.
    Gone,
    /// Забагато дій: зачекати.
    TooMany,
    /// Файл треба вкласти знову: тут його вже немає, або він лежав без таймера, який відтоді
    /// ввімкнено.
    Attach,
    /// Інше.
    Failed,
}

const CHAT_REFUSALS: [ChatRefusal; 7] = [
    ChatRefusal::Offline,
    ChatRefusal::Forbidden,
    ChatRefusal::TooLong,
    ChatRefusal::Gone,
    ChatRefusal::TooMany,
    ChatRefusal::Attach,
    ChatRefusal::Failed,
];

impl ChatRefusal {
    pub(crate) fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        by_code(&CHAT_REFUSALS, r.u8()?)
    }

    pub(crate) fn write(self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.push(code(&CHAT_REFUSALS, &self)?);
        Ok(())
    }
}

fn many<T>(
    r: &mut Reader<'_>,
    one: impl Fn(&mut Reader<'_>) -> Result<T, WireError>,
) -> Result<Vec<T>, WireError> {
    // Без місця наперед: кількість каже інший бік.
    let count = r.u16()?;
    (0..count).map(|_| one(r)).collect()
}

fn put_count(body: &mut Vec<u8>, count: usize) -> Result<(), WireError> {
    let count = u16::try_from(count).map_err(|_| WireError::Length)?;
    body.extend(count.to_le_bytes());
    Ok(())
}

impl ChatRow {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            chat: r.i64()?,
            kind: by_code(&CHAT_KINDS, r.u8()?)?,
            title: r.string(LINE_MAX)?,
            author: r.string(LINE_MAX)?,
            out: r.bool()?,
            read: r.bool()?,
            delivery: by_code(&DELIVERIES, r.u8()?)?,
            content: by_code(&CONTENTS, r.u8()?)?,
            text: r.string(LINE_MAX)?,
            date: r.i32()?,
            unread: r.u32()?,
            marked: r.bool()?,
            pinned: r.bool()?,
            archived: r.bool()?,
        })
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.extend(self.chat.to_le_bytes());
        body.push(code(&CHAT_KINDS, &self.kind)?);
        put_text(body, &self.title, LINE_MAX)?;
        put_text(body, &self.author, LINE_MAX)?;
        body.extend([self.out, self.read].map(u8::from));
        body.push(code(&DELIVERIES, &self.delivery)?);
        body.push(code(&CONTENTS, &self.content)?);
        put_text(body, &self.text, LINE_MAX)?;
        body.extend(self.date.to_le_bytes());
        body.extend(self.unread.to_le_bytes());
        body.extend([self.marked, self.pinned, self.archived].map(u8::from));
        Ok(())
    }
}

impl ChatList {
    pub(crate) fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            first: r.u32()?,
            total: r.u32()?,
            loading: r.bool()?,
            rows: many(r, ChatRow::read)?,
        })
    }

    pub(crate) fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.extend(self.first.to_le_bytes());
        body.extend(self.total.to_le_bytes());
        body.push(self.loading.into());
        put_count(body, self.rows.len())?;
        self.rows.iter().try_for_each(|row| row.write(body))
    }
}

impl ChatInfo {
    pub(crate) const MAX: usize = 8 + 1 + 2 + LINE_MAX + 2 + 8 + 8 + 4 + 1 + SecretInfo::MAX;

    pub(crate) fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            chat: r.i64()?,
            kind: by_code(&CHAT_KINDS, r.u8()?)?,
            title: r.string(LINE_MAX)?,
            can_write: r.bool()?,
            protected: r.bool()?,
            read_out: r.i64()?,
            read_in: r.i64()?,
            unread: r.u32()?,
            secret: if r.bool()? {
                Some(SecretInfo::read(r)?)
            } else {
                None
            },
        })
    }

    pub(crate) fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.extend(self.chat.to_le_bytes());
        body.push(code(&CHAT_KINDS, &self.kind)?);
        put_text(body, &self.title, LINE_MAX)?;
        body.extend([self.can_write, self.protected].map(u8::from));
        body.extend(self.read_out.to_le_bytes());
        body.extend(self.read_in.to_le_bytes());
        body.extend(self.unread.to_le_bytes());
        body.push(self.secret.is_some().into());
        self.secret
            .as_ref()
            .map_or(Ok(()), |secret| secret.write(body))
    }
}

impl SecretInfo {
    const MAX: usize = 1 + 4 + 2 + PRINT_LEN;

    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        let read = Self {
            stage: by_code(&SECRET_STAGES, r.u8()?)?,
            timer: r.u32()?,
            print: r.bytes(PRINT_LEN)?,
        };
        if matches!(read.print.len(), 0 | PRINT_LEN) {
            Ok(read)
        } else {
            Err(WireError::Value)
        }
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.push(code(&SECRET_STAGES, &self.stage)?);
        body.extend(self.timer.to_le_bytes());
        put_bytes(body, &self.print, PRINT_LEN)
    }
}

impl Reply {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            id: r.i64()?,
            author: r.string(LINE_MAX)?,
            content: if r.bool()? {
                Some(by_code(&CONTENTS, r.u8()?)?)
            } else {
                None
            },
            text: r.string(LINE_MAX)?,
        })
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.extend(self.id.to_le_bytes());
        put_text(body, &self.author, LINE_MAX)?;
        body.push(self.content.is_some().into());
        if let Some(content) = &self.content {
            body.push(code(&CONTENTS, content)?);
        }
        put_text(body, &self.text, LINE_MAX)
    }
}

impl Media {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            width: r.u32()?,
            height: r.u32()?,
            size: r.u64()?,
            kind: MediaKind::from_code(r.u8()?).ok_or(WireError::Value)?,
            save: r.bool()?,
            unheard: r.bool()?,
            seconds: r.u32()?,
            wave: r.bytes(WAVE_MAX)?,
            tiny: r.bytes(TINY_MAX)?,
        })
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.extend(self.width.to_le_bytes());
        body.extend(self.height.to_le_bytes());
        body.extend(self.size.to_le_bytes());
        body.push(self.kind.code());
        body.extend([self.save, self.unheard].map(u8::from));
        body.extend(self.seconds.to_le_bytes());
        put_bytes(body, &self.wave, WAVE_MAX)?;
        put_bytes(body, &self.tiny, TINY_MAX)
    }
}

impl Message {
    /// Скільки байтів займе в кадрі: ядро складає частину історії, доки влазить.
    #[must_use]
    pub fn wire_len(&self) -> usize {
        let reply = self.reply.as_ref();
        let texts = [&self.author, &self.text, &self.detail]
            .into_iter()
            .chain(reply.into_iter().flat_map(|r| [&r.author, &r.text]));
        let tiny = self.media.as_ref().map_or(0, |media| media.tiny.len());
        let base = tiny.saturating_add(104 + WAVE_MAX);
        texts.map(String::len).fold(base, usize::saturating_add)
    }

    pub(crate) fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            id: r.i64()?,
            was: r.i64()?,
            date: r.i32()?,
            edited: r.bool()?,
            out: r.bool()?,
            delivery: by_code(&DELIVERIES, r.u8()?)?,
            author: r.string(LINE_MAX)?,
            author_id: r.i64()?,
            content: by_code(&CONTENTS, r.u8()?)?,
            text: r.string(SHOWN_MESSAGE_MAX)?,
            detail: r.string(LINE_MAX)?,
            media: if r.bool()? {
                Some(Media::read(r)?)
            } else {
                None
            },
            album: r.i64()?,
            once: by_code(&ONCES, r.u8()?)?,
            reply: if r.bool()? {
                Some(Reply::read(r)?)
            } else {
                None
            },
            can_edit: r.bool()?,
            can_revoke: r.bool()?,
            can_delete: r.bool()?,
            protected: r.bool()?,
        })
    }

    pub(crate) fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.extend(self.id.to_le_bytes());
        body.extend(self.was.to_le_bytes());
        body.extend(self.date.to_le_bytes());
        body.extend([self.edited, self.out].map(u8::from));
        body.push(code(&DELIVERIES, &self.delivery)?);
        put_text(body, &self.author, LINE_MAX)?;
        body.extend(self.author_id.to_le_bytes());
        body.push(code(&CONTENTS, &self.content)?);
        put_text(body, &self.text, SHOWN_MESSAGE_MAX)?;
        put_text(body, &self.detail, LINE_MAX)?;
        body.push(self.media.is_some().into());
        if let Some(media) = &self.media {
            media.write(body)?;
        }
        body.extend(self.album.to_le_bytes());
        body.push(code(&ONCES, &self.once)?);
        body.push(self.reply.is_some().into());
        if let Some(reply) = &self.reply {
            reply.write(body)?;
        }
        let can = [self.can_edit, self.can_revoke, self.can_delete];
        body.extend(can.map(u8::from));
        body.push(self.protected.into());
        Ok(())
    }
}

/// Повідомлення одного чату.
pub(crate) fn read_messages(r: &mut Reader<'_>) -> Result<Vec<Message>, WireError> {
    many(r, Message::read)
}

pub(crate) fn write_messages(body: &mut Vec<u8>, messages: &[Message]) -> Result<(), WireError> {
    put_count(body, messages.len())?;
    messages.iter().try_for_each(|message| message.write(body))
}

pub(crate) fn read_numbers(r: &mut Reader<'_>) -> Result<Vec<i64>, WireError> {
    many(r, |r| r.i64())
}

pub(crate) fn write_numbers(body: &mut Vec<u8>, numbers: &[i64]) -> Result<(), WireError> {
    put_count(body, numbers.len())?;
    body.extend(numbers.iter().flat_map(|n| n.to_le_bytes()));
    Ok(())
}

impl History {
    pub(crate) fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            chat: r.i64()?,
            part: by_code(&PARTS, r.u8()?)?,
            start: r.bool()?,
            end: r.bool()?,
            at: r.i64()?,
            messages: read_messages(r)?,
        })
    }

    pub(crate) fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.extend(self.chat.to_le_bytes());
        body.push(code(&PARTS, &self.part)?);
        body.extend([self.start, self.end].map(u8::from));
        body.extend(self.at.to_le_bytes());
        write_messages(body, &self.messages)
    }
}

/// Приклади для тестів схеми: сусідні поля різні, тож переставлені місцями вони не зійшлися б.
#[cfg(test)]
pub(crate) mod samples {
    use super::*;

    pub(crate) fn row(kind: ChatKind) -> ChatRow {
        ChatRow {
            chat: -1_001_234_567_890,
            kind,
            title: "Назва".into(),
            author: "Хтось".into(),
            out: true,
            read: false,
            delivery: Delivery::Pending,
            content: Content::File,
            text: "звіт.pdf".into(),
            date: 1_766_400_000,
            unread: 7,
            marked: true,
            pinned: false,
            archived: true,
        }
    }

    pub(crate) fn lists() -> Vec<ChatList> {
        let rows = CHAT_KINDS.map(row).into();
        let empty = ChatList {
            first: 0,
            total: 0,
            loading: true,
            rows: Vec::new(),
        };
        let list = ChatList {
            first: 100,
            total: 105,
            loading: false,
            rows,
        };
        vec![empty, list]
    }

    pub(crate) fn info() -> ChatInfo {
        ChatInfo {
            chat: 42,
            kind: ChatKind::Person,
            title: "Ім'я".into(),
            can_write: true,
            protected: false,
            read_out: 11,
            read_in: 12,
            unread: 13,
            secret: None,
        }
    }

    pub(crate) fn secrets() -> [ChatInfo; 5] {
        SECRET_STAGES.map(|stage| ChatInfo {
            kind: ChatKind::Secret,
            secret: Some(SecretInfo {
                stage,
                timer: 60,
                print: if stage == SecretStage::Open {
                    vec![7; PRINT_LEN]
                } else {
                    Vec::new()
                },
            }),
            ..info()
        })
    }

    pub(crate) fn message(content: Content, delivery: Delivery) -> Message {
        Message {
            id: -5,
            was: 17,
            date: 1_766_400_001,
            edited: true,
            out: false,
            delivery,
            author: "Автор".into(),
            author_id: 99,
            content,
            text: "багато\nрядків".into(),
            detail: "подробиця".into(),
            media: matches!(content, Content::Photo | Content::File).then(|| Media {
                width: 640,
                height: 480,
                size: 1 << 33,
                kind: if content == Content::Photo {
                    MediaKind::Picture
                } else {
                    MediaKind::Voice
                },
                seconds: 61,
                wave: vec![9; WAVE_MAX],
                unheard: content == Content::File,
                save: content == Content::File,
                tiny: vec![1, 30, 40, 5],
            }),
            album: i64::from(content == Content::Photo).saturating_neg(),
            once: Once::No,
            reply: (content == Content::Text).then(|| Reply {
                id: 3,
                author: "Інший".into(),
                content: (delivery != Delivery::Failed).then_some(Content::Photo),
                text: "на що".into(),
            }),
            can_edit: true,
            can_revoke: false,
            can_delete: true,
            protected: false,
        }
    }

    pub(crate) fn messages() -> Vec<Message> {
        let contents = CONTENTS.map(|content| message(content, Delivery::Sent));
        let deliveries = DELIVERIES.map(|delivery| message(Content::Text, delivery));
        let onces = ONCES.map(|once| Message {
            once,
            ..message(Content::OneTime, Delivery::Sent)
        });
        let all = contents.into_iter().chain(deliveries).chain(onces);
        all.collect()
    }

    pub(crate) fn histories() -> Vec<History> {
        let one = |part| History {
            chat: 42,
            part,
            start: true,
            end: false,
            at: 8,
            messages: messages(),
        };
        PARTS.map(one).into()
    }

    pub(crate) fn refusals() -> [ChatRefusal; 7] {
        CHAT_REFUSALS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Коди лежать у базі: переставити перелік — перейменувати чужі повідомлення.
    #[test]
    fn stored_codes_are_frozen() {
        assert_eq!(Content::Text.code(), 0);
        assert_eq!(Content::OneTime.code(), 13);
        assert_eq!(Content::Unsupported.code(), 14);
        assert_eq!(Content::Service.code(), 23);
        assert_eq!(Content::Screenshot.code(), 25);
        for code in 0..26 {
            assert_eq!(Content::from_code(code).map(Content::code), Some(code));
        }
        assert_eq!(Content::from_code(26), None);
        let kinds = [
            ChatKind::Person,
            ChatKind::Bot,
            ChatKind::Saved,
            ChatKind::Group,
            ChatKind::Channel,
            ChatKind::Secret,
        ];
        assert_eq!(kinds.map(ChatKind::code), [0, 1, 2, 3, 4, 5]);
        assert_eq!(
            kinds.map(|kind| ChatKind::from_code(kind.code())),
            kinds.map(Some)
        );
        assert_eq!(ChatKind::from_code(6), None);
    }

    #[test]
    fn wire_len_is_never_too_small() {
        for message in samples::messages() {
            let mut body = Vec::new();
            message.write(&mut body).unwrap();
            assert!(message.wire_len() >= body.len());
        }
    }

    #[test]
    fn long_lines_are_refused() {
        let mut row = samples::row(ChatKind::Group);
        row.title = "x".repeat(LINE_MAX + 1);
        assert_eq!(row.write(&mut Vec::new()), Err(WireError::Length));
        let mut body = Vec::new();
        put_text(&mut body, &row.title, usize::MAX).unwrap();
        assert_eq!(Reader::new(&body).string(LINE_MAX), Err(WireError::Length));
    }

    /// Кількість каже інший бік: велика без самих повідомлень — помилка, а не місце в пам'яті.
    #[test]
    fn a_count_without_content_is_refused() {
        assert!(read_messages(&mut Reader::new(&[0xff, 0xff])).is_err());
    }
}
