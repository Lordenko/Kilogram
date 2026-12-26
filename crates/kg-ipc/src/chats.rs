//! Чати очима UI: рядки списку, шапка, вікно історії. Лише показуване: ні `access_hash`, ні
//! сирих об'єктів Telegram, ні шляхів тут немає (інваріант 17). Обсяг — вікно навколо видимого, а
//! не вся історія.

use crate::actions::chat_acts;
use crate::duty::{Trust, read_trust, write_trust};
use crate::extra::MessageExtra;
use crate::marks::{Mark, marks_len, put_marks, read_marks};
use crate::play::{MediaKind, WAVE_MAX};
use crate::reach::{DeedInfo, maybe, put_maybe};
use crate::talk::TopicInfo;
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
/// Найбільше тегів папок у рядку чату: більше в ньому й не вмістити.
pub const ROW_TAGS_MAX: usize = 8;

/// Яку частину списку чатів показати.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChatView {
    /// Усе: архівні — після решти.
    #[default]
    All,
    /// Без архіву.
    Main,
    /// Лише архів.
    Archive,
    /// Папку.
    Folder(i32),
}

impl ChatView {
    pub(crate) const LEN: usize = 5;

    pub(crate) fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        match (r.u8()?, r.i32()?) {
            (0, 0) => Ok(Self::All),
            (1, 0) => Ok(Self::Main),
            (2, 0) => Ok(Self::Archive),
            (3, id) => Ok(Self::Folder(id)),
            _ => Err(WireError::Value),
        }
    }

    pub(crate) fn write(self, body: &mut Vec<u8>) {
        let (kind, id) = match self {
            Self::All => (0, 0),
            Self::Main => (1, 0),
            Self::Archive => (2, 0),
            Self::Folder(id) => (3, id),
        };
        body.push(kind);
        body.extend(id.to_le_bytes());
    }
}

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

    pub(crate) fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        by_code(&CHAT_KINDS, r.u8()?)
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
    /// Служебне: копіювати й пересилати заборонено чи знову можна; подробиця — `1` чи `0`.
    Guarded,
    /// Служебне: просять знову дозволити копіювати; подробиця `1` — відповіді вже не треба.
    GuardAsked,
    /// Служебне: історію очищено. Сервер лишає його замість останнього стертого.
    Cleared,
}

const CONTENTS: [Content; 29] = [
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
    Content::Guarded,
    Content::GuardAsked,
    Content::Cleared,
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
    /// Скільки згадок нас ще не бачили.
    pub mentions: u32,
    /// Скільки реакцій на своє ще не бачили.
    pub reactions: u32,
    /// Позначено непрочитаним руками.
    pub marked: bool,
    /// Закріплено.
    pub pinned: bool,
    /// В архіві. Такі йдуть після решти.
    pub archived: bool,
    /// Група з темами: відкривати список тем, а не історію.
    pub forum: bool,
    /// Мовчить.
    pub muted: bool,
    /// Уривок чернетки; порожній — її немає.
    pub draft: String,
    /// Що про чат каже Telegram: шахрайство й підробку показуємо завжди (F304).
    pub trust: Trust,
    /// Номер фото; 0 — немає.
    pub photo: i64,
    /// Що з ним можна зробити: [`chat_acts`].
    pub acts: u16,
    /// Папки, чиї теги на ньому показати: до [`ROW_TAGS_MAX`].
    pub tags: Vec<i32>,
    /// Що сталось, якщо останнє — подія.
    pub deed: Option<DeedInfo>,
}

/// Вікно списку чатів: рядки від `first` з `total`.
#[derive(Clone, PartialEq, Eq)]
pub struct ChatList {
    /// Чого саме це список: вікно могли вже перемкнути.
    pub view: ChatView,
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
    /// Група з темами.
    pub forum: bool,
    /// Її показують одним чатом.
    pub flat: bool,
    /// Відкрита тема: межі прочитаного й право писати — її.
    pub topic: Option<TopicInfo>,
    /// Можна закріплювати повідомлення.
    pub can_pin: bool,
    /// Мовчить.
    pub muted: bool,
    /// Канал чи група, де нас іще немає: лише читати, доки не приєднатись.
    pub can_join: bool,
    /// З цього чату можна вийти.
    pub can_leave: bool,
    /// Що про чат каже Telegram (F304).
    pub trust: Trust,
    /// Номер фото; 0 — немає.
    pub photo: i64,
    /// Що з ним можна зробити: [`chat_acts`].
    pub acts: u16,
    /// Скільки згадок, яких ще не бачили.
    pub mentions: u32,
    /// Скільки реакцій на свої повідомлення, яких ще не бачили.
    pub reactions: u32,
    /// Скільки живуть нові повідомлення, секунд; 0 — завжди.
    pub lives: u32,
}

/// Від кого переслано.
#[derive(Clone, PartialEq, Eq)]
pub struct Origin {
    /// Ім'я; порожнє — невідоме.
    pub name: String,
    /// Чат, куди можна перейти; 0 — нікуди.
    pub chat: i64,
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
    /// Номер фото автора; 0 — немає.
    pub author_photo: i64,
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
    /// Тема; 0 — без теми.
    pub topic: i32,
    /// Оформлення тексту.
    pub marks: Vec<Mark>,
    /// Від кого переслано; `None` — не переслане.
    pub origin: Option<Origin>,
    /// Закріплене.
    pub pinned: bool,
    /// Можна переслати.
    pub can_forward: bool,
    /// Можна закріпити чи відкріпити.
    pub can_pin: bool,
    /// Є згадка нас чи реакція на своє, якої людина ще не бачила. Побачила — [`SceneAsk::Seen`].
    ///
    /// [`SceneAsk::Seen`]: crate::SceneAsk::Seen
    pub stirs: bool,
    /// Реакції, опитування, звання автора.
    pub extra: MessageExtra,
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
    /// Сховане під спойлером, доки людина не торкнеться.
    pub spoiler: bool,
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
    /// Тема; 0 — без теми.
    pub topic: i32,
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
    /// Приєднатись дозволяє адміністратор: заявку надіслано.
    Requested,
    /// Інше.
    Failed,
}

const CHAT_REFUSALS: [ChatRefusal; 8] = [
    ChatRefusal::Offline,
    ChatRefusal::Forbidden,
    ChatRefusal::TooLong,
    ChatRefusal::Gone,
    ChatRefusal::TooMany,
    ChatRefusal::Attach,
    ChatRefusal::Requested,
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

pub(crate) fn many<T>(
    r: &mut Reader<'_>,
    one: impl Fn(&mut Reader<'_>) -> Result<T, WireError>,
) -> Result<Vec<T>, WireError> {
    // Без місця наперед: кількість каже інший бік.
    let count = r.u16()?;
    (0..count).map(|_| one(r)).collect()
}

pub(crate) fn put_count(body: &mut Vec<u8>, count: usize) -> Result<(), WireError> {
    let count = u16::try_from(count).map_err(|_| WireError::Length)?;
    body.extend(count.to_le_bytes());
    Ok(())
}

pub(crate) fn read_content(r: &mut Reader<'_>) -> Result<Content, WireError> {
    by_code(&CONTENTS, r.u8()?)
}

pub(crate) fn write_content(body: &mut Vec<u8>, content: Content) -> Result<(), WireError> {
    body.push(code(&CONTENTS, &content)?);
    Ok(())
}

pub(crate) fn read_delivery(r: &mut Reader<'_>) -> Result<Delivery, WireError> {
    by_code(&DELIVERIES, r.u8()?)
}

pub(crate) fn write_delivery(body: &mut Vec<u8>, delivery: Delivery) -> Result<(), WireError> {
    body.push(code(&DELIVERIES, &delivery)?);
    Ok(())
}

fn read_acts(r: &mut Reader<'_>) -> Result<u16, WireError> {
    let acts = r.u16()?;
    if acts & !chat_acts::ALL == 0 {
        Ok(acts)
    } else {
        Err(WireError::Value)
    }
}

impl ChatRow {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            chat: r.i64()?,
            kind: ChatKind::read(r)?,
            title: r.string(LINE_MAX)?,
            author: r.string(LINE_MAX)?,
            out: r.bool()?,
            read: r.bool()?,
            delivery: by_code(&DELIVERIES, r.u8()?)?,
            content: by_code(&CONTENTS, r.u8()?)?,
            text: r.string(LINE_MAX)?,
            date: r.i32()?,
            unread: r.u32()?,
            mentions: r.u32()?,
            reactions: r.u32()?,
            marked: r.bool()?,
            pinned: r.bool()?,
            archived: r.bool()?,
            forum: r.bool()?,
            muted: r.bool()?,
            draft: r.string(LINE_MAX)?,
            trust: read_trust(r)?,
            photo: r.i64()?,
            acts: read_acts(r)?,
            tags: {
                let count = usize::from(r.u8()?);
                if count > ROW_TAGS_MAX {
                    return Err(WireError::Length);
                }
                (0..count).map(|_| r.i32()).collect::<Result<_, _>>()?
            },
            deed: maybe(r, DeedInfo::read)?,
        })
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.extend(self.chat.to_le_bytes());
        body.push(self.kind.code());
        put_text(body, &self.title, LINE_MAX)?;
        put_text(body, &self.author, LINE_MAX)?;
        body.extend([self.out, self.read].map(u8::from));
        body.push(code(&DELIVERIES, &self.delivery)?);
        body.push(code(&CONTENTS, &self.content)?);
        put_text(body, &self.text, LINE_MAX)?;
        body.extend(self.date.to_le_bytes());
        for count in [self.unread, self.mentions, self.reactions] {
            body.extend(count.to_le_bytes());
        }
        let flags = [
            self.marked,
            self.pinned,
            self.archived,
            self.forum,
            self.muted,
        ];
        body.extend(flags.map(u8::from));
        put_text(body, &self.draft, LINE_MAX)?;
        write_trust(body, self.trust)?;
        body.extend(self.photo.to_le_bytes());
        body.extend(self.acts.to_le_bytes());
        if self.tags.len() > ROW_TAGS_MAX {
            return Err(WireError::Length);
        }
        body.push(u8::try_from(self.tags.len()).unwrap_or(u8::MAX));
        body.extend(self.tags.iter().flat_map(|tag| tag.to_le_bytes()));
        put_maybe(body, self.deed.as_ref(), DeedInfo::write)
    }
}

impl ChatList {
    pub(crate) fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            view: ChatView::read(r)?,
            first: r.u32()?,
            total: r.u32()?,
            loading: r.bool()?,
            rows: many(r, ChatRow::read)?,
        })
    }

    pub(crate) fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        self.view.write(body);
        body.extend(self.first.to_le_bytes());
        body.extend(self.total.to_le_bytes());
        body.push(self.loading.into());
        put_count(body, self.rows.len())?;
        self.rows.iter().try_for_each(|row| row.write(body))
    }
}

impl ChatInfo {
    pub(crate) const MAX: usize =
        8 + 1 + 2 + LINE_MAX + 2 + 8 + 8 + 4 + 1 + SecretInfo::MAX + 8 + TopicInfo::MAX + 8 + 14;

    pub(crate) fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            chat: r.i64()?,
            kind: ChatKind::read(r)?,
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
            forum: r.bool()?,
            flat: r.bool()?,
            topic: if r.bool()? {
                Some(TopicInfo::read(r)?)
            } else {
                None
            },
            can_pin: r.bool()?,
            muted: r.bool()?,
            can_join: r.bool()?,
            can_leave: r.bool()?,
            trust: read_trust(r)?,
            photo: r.i64()?,
            acts: read_acts(r)?,
            mentions: r.u32()?,
            reactions: r.u32()?,
            lives: r.u32()?,
        })
    }

    pub(crate) fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.extend(self.chat.to_le_bytes());
        body.push(self.kind.code());
        put_text(body, &self.title, LINE_MAX)?;
        body.extend([self.can_write, self.protected].map(u8::from));
        body.extend(self.read_out.to_le_bytes());
        body.extend(self.read_in.to_le_bytes());
        body.extend(self.unread.to_le_bytes());
        body.push(self.secret.is_some().into());
        if let Some(secret) = &self.secret {
            secret.write(body)?;
        }
        body.extend([self.forum, self.flat, self.topic.is_some()].map(u8::from));
        if let Some(topic) = &self.topic {
            topic.write(body)?;
        }
        let flags = [self.can_pin, self.muted, self.can_join, self.can_leave];
        body.extend(flags.map(u8::from));
        write_trust(body, self.trust)?;
        body.extend(self.photo.to_le_bytes());
        body.extend(self.acts.to_le_bytes());
        for number in [self.mentions, self.reactions, self.lives] {
            body.extend(number.to_le_bytes());
        }
        Ok(())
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
            spoiler: r.bool()?,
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
        body.extend([self.save, self.unheard, self.spoiler].map(u8::from));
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
        let origin = self.origin.as_ref().map_or(0, |origin| origin.name.len());
        let base = marks_len(&self.marks)
            .saturating_add(tiny)
            .saturating_add(origin)
            .saturating_add(self.extra.wire_len())
            .saturating_add(125 + WAVE_MAX);
        texts.map(String::len).fold(base, usize::saturating_add)
    }

    pub(crate) fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        let mut message = Self {
            id: r.i64()?,
            was: r.i64()?,
            date: r.i32()?,
            edited: r.bool()?,
            out: r.bool()?,
            delivery: by_code(&DELIVERIES, r.u8()?)?,
            author: r.string(LINE_MAX)?,
            author_id: r.i64()?,
            author_photo: r.i64()?,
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
            topic: r.i32()?,
            marks: Vec::new(),
            origin: if r.bool()? {
                Some(Origin {
                    name: r.string(LINE_MAX)?,
                    chat: r.i64()?,
                })
            } else {
                None
            },
            pinned: r.bool()?,
            can_forward: r.bool()?,
            can_pin: r.bool()?,
            stirs: r.bool()?,
            extra: MessageExtra::read(r)?,
        };
        message.marks = read_marks(r, &message.text)?;
        Ok(message)
    }

    pub(crate) fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.extend(self.id.to_le_bytes());
        body.extend(self.was.to_le_bytes());
        body.extend(self.date.to_le_bytes());
        body.extend([self.edited, self.out].map(u8::from));
        body.push(code(&DELIVERIES, &self.delivery)?);
        put_text(body, &self.author, LINE_MAX)?;
        body.extend(self.author_id.to_le_bytes());
        body.extend(self.author_photo.to_le_bytes());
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
        body.extend(self.topic.to_le_bytes());
        body.push(self.origin.is_some().into());
        if let Some(origin) = &self.origin {
            put_text(body, &origin.name, LINE_MAX)?;
            body.extend(origin.chat.to_le_bytes());
        }
        body.extend([self.pinned, self.can_forward, self.can_pin, self.stirs].map(u8::from));
        self.extra.write(body)?;
        put_marks(body, &self.text, &self.marks)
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
            topic: r.i32()?,
            part: by_code(&PARTS, r.u8()?)?,
            start: r.bool()?,
            end: r.bool()?,
            at: r.i64()?,
            messages: read_messages(r)?,
        })
    }

    pub(crate) fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.extend(self.chat.to_le_bytes());
        body.extend(self.topic.to_le_bytes());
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
    use crate::reach::DeedKind;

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
            mentions: 2,
            reactions: 3,
            marked: true,
            pinned: false,
            archived: true,
            forum: false,
            muted: true,
            draft: "недописане".into(),
            trust: Trust::Fake,
            photo: -8,
            acts: chat_acts::CLEAR | chat_acts::MARK,
            tags: vec![3, -2],
            deed: Some(DeedInfo {
                kind: DeedKind::Added,
                number: 4,
                text: "подія".into(),
                names: vec!["Оля".into()],
            }),
        }
    }

    pub(crate) fn lists() -> Vec<ChatList> {
        let rows = CHAT_KINDS.map(row).into();
        let empty = ChatList {
            view: ChatView::Folder(-2),
            first: 0,
            total: 0,
            loading: true,
            rows: Vec::new(),
        };
        let list = ChatList {
            view: ChatView::Archive,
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
            forum: true,
            flat: true,
            topic: Some(crate::talk::samples::topic()),
            can_pin: false,
            muted: true,
            can_join: false,
            can_leave: true,
            trust: Trust::Scam,
            photo: 9,
            acts: chat_acts::ALL,
            mentions: 14,
            reactions: 15,
            lives: 86_400,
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
            author_photo: 98,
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
                spoiler: content != Content::File,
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
            topic: 77,
            marks: vec![Mark::plain(crate::marks::MarkKind::Bold, 1, 4)],
            origin: (content == Content::Text).then(|| Origin {
                name: "Звідки".into(),
                chat: -9,
            }),
            pinned: true,
            can_forward: false,
            can_pin: true,
            stirs: true,
            extra: if content == Content::Poll {
                crate::extra::samples::extra()
            } else {
                MessageExtra::default()
            },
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
            topic: 43,
            part,
            start: true,
            end: false,
            at: 8,
            messages: messages(),
        };
        PARTS.map(one).into()
    }

    pub(crate) fn refusals() -> [ChatRefusal; 8] {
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
        assert_eq!(Content::Guarded.code(), 26);
        assert_eq!(Content::GuardAsked.code(), 27);
        assert_eq!(Content::Cleared.code(), 28);
        for code in 0..29 {
            assert_eq!(Content::from_code(code).map(Content::code), Some(code));
        }
        assert_eq!(Content::from_code(29), None);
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
