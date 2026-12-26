//! Що бачить Dart. Команди синхронні: кадр уже в сокеті, коли виклик повернувся, тож «вікно
//! закрито» встигає до виходу з процесу.
//!
//! Типи — без enum із даними: їх `flutter_rust_bridge` генерує лише разом із `freezed`. Функції —
//! лише `#[frb(sync)]`: решті потрібен пул потоків, якого в мосту немає (і `derive(Default)` теж).

use flutter_rust_bridge::frb;

use self::act::{ActInfo, ReplySpot};
use self::duty::DutyInfo;
use self::reach::ReachInfo;
use self::scene::SceneInfo;
use self::talk::{ChatMore, ChatPlace, ChatRowMore, MarkInfo, MessageMore, TalkInfo};
use self::warm::WarmInfo;
use crate::frb_generated::StreamSink;

pub mod act;
pub mod duty;
pub mod panel;
pub mod reach;
pub mod scene;
pub mod studio;
pub mod talk;
pub mod warm;

/// Одне повідомлення ядра: заповнене рівно одне поле.
#[derive(Clone)]
pub struct FromCore {
    /// Сховища немає.
    pub setup: Option<SetupInfo>,
    /// Екран блокування.
    pub lock: Option<LockInfo>,
    /// Профіль відкрито.
    pub session: Option<SessionInfo>,
    /// Створення триває.
    pub progress: Option<ProgressInfo>,
    /// Ядро відмовило.
    pub refused: Option<RefusedInfo>,
    /// Налаштування блокування, які діють тепер.
    pub lock_settings: Option<LockSettingsInfo>,
    /// Попередження змінились.
    pub warnings: Option<WarningsInfo>,
    /// Зв'язок із Telegram змінився.
    pub link: Option<LinkState>,
    /// Що питає вхід у Telegram.
    pub login: Option<LoginInfo>,
    /// Крок входу чи вихід не вдався.
    pub login_refused: Option<LoginRefusedInfo>,
    /// Вхід є: ім'я власника акаунта.
    pub account: Option<String>,
    /// Вікно списку чатів.
    pub chats: Option<ChatListInfo>,
    /// Шапка відкритого чату.
    pub chat: Option<ChatInfo>,
    /// Частина історії відкритого чату.
    pub history: Option<HistoryInfo>,
    /// Нові чи змінені повідомлення відкритого чату.
    pub messages: Option<MessagesInfo>,
    /// Повідомлень більше немає.
    pub gone: Option<GoneInfo>,
    /// Дія в чаті не вдалась.
    pub chat_refused: Option<ChatRefusedInfo>,
    /// Розпочатий секретний чат уже є.
    pub secret_ready: Option<SecretReadyInfo>,
    /// Картинка чи звістка, що її не буде.
    pub picture: Option<PictureInfo>,
    /// Фото чату чи автора або звістка, що його не буде.
    pub face: Option<FaceInfo>,
    /// Одноразове фото відкрито чи закрито.
    pub once: Option<OnceInfo>,
    /// Файл у дорозі.
    pub moving: Option<MovingInfo>,
    /// Дорогу файла закінчено.
    pub moved: Option<MovedInfo>,
    /// Файл для надсилання вибрано.
    pub picked: Option<PickedInfo>,
    /// Файл не вибрано.
    pub not_picked: Option<FileTroubleWhy>,
    /// Скільки місця займають забрані файли.
    pub cache: Option<CacheInfo>,
    /// Дзвінок змінився.
    pub call: Option<CallInfo>,
    /// Розмір кадрів дзвінка.
    pub call_frame: Option<CallFrameInfo>,
    /// Дзвінок під час блокування.
    pub covered_call: Option<CoveredCall>,
    /// Чи можна з'єднуватись із контактами напряму.
    pub call_direct: Option<bool>,
    /// Теми, папки, чернетки, знайдене.
    pub talk: Option<TalkInfo>,
    /// Реакції, відкладене, реклама, картки, боти, посилання.
    pub duty: Option<DutyInfo>,
    /// Переходи, хто прочитав, скарга, запрошення й теги папок.
    pub act: Option<ActInfo>,
    /// Кнопки ботів, inline-боти, підказки, «Збережене», запрошення.
    pub reach: Option<ReachInfo>,
    /// Повернення в чат.
    pub warm: Option<WarmInfo>,
    /// Вигляд чату, люди в мережі, рух.
    pub scene: Option<SceneInfo>,
    /// Дію з паролем зроблено.
    pub guard_done: Option<GuardDoneInfo>,
    /// Дії з паролем не зроблено.
    pub guard_refused: Option<GuardRefusedInfo>,
    /// Резервний акаунт.
    pub reserve: Option<ReserveInfo>,
    /// Акаунти профілю.
    pub accounts: Option<AccountsInfo>,
    /// На екрані інший акаунт: усе показане про чати — вже не про нього.
    pub switched: Option<bool>,
    /// Що сталось з акаунтом.
    pub account_notice: Option<AccountNoticeInfo>,
    /// Після скількох невдалих спроб усе стирається; 0 — ніколи.
    pub erases_after: Option<u8>,
    /// Пристрої акаунта.
    pub devices: Option<Vec<DeviceInfo>>,
    /// Дія з пристроями не вдалась.
    pub device_refused: Option<DeviceRefusedInfo>,
    /// Чи є хмарний пароль.
    pub two_factor: Option<TwoFactorInfo>,
    /// Проксі.
    pub proxy: Option<ProxyNews>,
    /// Які сповіщення показуються.
    pub notify: Option<NotifyMode>,
    /// Чи забираються файли без натиску.
    pub autoload: Option<bool>,
    /// Людина натиснула на сповіщення про цей чат: відкрити його.
    pub open: Option<i64>,
    /// Чи можна прив'язати нове сховище до чипа.
    pub chip: Option<ChipInfo>,
    /// Приватність акаунта.
    pub privacy: Option<PrivacyNews>,
    /// Рухомий стікер пішов чи не піде.
    pub sticker: Option<StickerInfo>,
    /// Відео пішло, спинилось чи скінчилось.
    pub film: Option<FilmInfo>,
    /// Голосове грає чи замовкло.
    pub voice: Option<VoicePlay>,
    /// Мікрофон слухає чи вже ні.
    pub record: Option<RecordInfo>,
    /// Яку тему вибрала людина.
    pub theme: Option<ThemeChoice>,
    /// Чи просить система темне.
    pub system_dark: Option<bool>,
    /// Дизайн, що діє.
    pub design: Option<DesignShown>,
    /// Що показала перевірка дизайну, який дала людина.
    pub design_checked: Option<DesignInfo>,
    /// Файл дизайну не вибрано.
    pub design_not_picked: Option<FileTroubleWhy>,
    /// Кольори екрана блокування.
    pub lock_look: Option<LockLook>,
    /// Панель стікерів, GIF і емодзі, перетягнуте.
    pub panel: Option<panel::PanelInfo>,
    /// Автозавантаження за видом чату, обрізання, кружечок і музика.
    pub studio: Option<studio::StudioInfo>,
    /// Нотатка живої перевірки: лише збірка розробника.
    pub note: Option<String>,
}

/// Екран створення.
#[derive(Clone)]
pub struct SetupInfo {
    /// Найменша довжина нового пароля.
    pub min_chars: u32,
    /// Рекомендований розмір, ГіБ; 0 — не влазить жоден.
    pub suggested: u32,
    /// Розміри на вибір, ГіБ.
    pub sizes: Vec<u32>,
    /// Старе сховище стерто, але на диску міг лишитись його зашифрований слід.
    pub header_left: bool,
}

/// Екран блокування.
#[derive(Clone, Copy)]
pub struct LockInfo {
    /// Скільки чекати до першої спроби, мс.
    pub wait_ms: u32,
    /// Сховище вже ніхто не відкриє: лишається почати спочатку.
    pub dead: bool,
    /// Стирання, про яке просили, не вдалось.
    pub not_erased: bool,
}

/// Відкритий профіль.
#[derive(Clone, Copy)]
pub struct SessionInfo {
    /// Невдалих спроб до цього входу.
    pub failed_before: u32,
    /// Налаштування «стерти після N» могло зникнути.
    pub erase_after_lost: bool,
    /// Найменша довжина нового пароля.
    pub min_chars: u32,
    /// Налаштування блокування.
    pub lock: LockSettingsInfo,
    /// Попередження.
    pub warnings: WarningsInfo,
}

/// Те саме, що `kg_ipc::LockPrefs`.
#[derive(Clone, Copy)]
pub struct LockSettingsInfo {
    /// Суворий режим замість онлайн.
    pub strict: bool,
    /// Паніка стирає все.
    pub panic_erases: bool,
    /// Блокувати, щойно вікно втратило фокус.
    pub on_blur: bool,
    /// Хвилин без дій до блокування.
    pub idle_minutes: u8,
}

/// Те саме, що `kg_ipc::Status`: що на цьому пристрої слабше, ніж мало б бути.
#[derive(Clone, Copy)]
pub struct WarningsInfo {
    /// Файли застосунку може підмінити користувач без прав адміністратора.
    pub replaceable: bool,
    /// Ключі — у слабше захищеній пам'яті.
    pub weaker_memory: bool,
    /// У каталоги над даними може писати група.
    pub shared_parent: bool,
    /// Ядро ОС обмежує цей процес менше, ніж мало б.
    pub weaker_sandbox: bool,
    /// Про блокування екрана ніхто не скаже.
    pub lock_unseen: bool,
    /// Сон не чекає на блокування.
    pub sleep_unheld: bool,
    /// Файлова система тримає старі копії змінених файлів.
    pub keeps_old: bool,
    /// Стерте в секретних чатах може відкрити той, хто знає пароль і має стару копію диска.
    pub soft_erase: bool,
    /// Секретні чати втрачено: чип забув їхній ключ.
    pub secrets_lost: bool,
}

/// Те саме, що `kg_ipc::Link`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkState {
    /// З'єднання немає, і ядро його не шукає.
    Off,
    /// Шукає.
    Connecting,
    /// Є.
    Online,
}

/// Крок входу в Telegram. Поля, яких крок не має, — нулі й порожнє.
#[derive(Clone)]
pub struct LoginInfo {
    /// Який саме.
    pub step: LoginStepKind,
    /// QR-код: сторона в модулях.
    pub qr_side: u8,
    /// QR-код: модулі рядками, від старшого біта; 1 — темний.
    pub qr_modules: Vec<u8>,
    /// Код: де його шукати.
    pub via: CodeVia,
    /// Код: скільки в ньому знаків; 0 — невідомо.
    pub digits: u8,
    /// Код: через скільки секунд можна просити інший спосіб; `None` — не можна.
    pub resend_after: Option<u32>,
    /// Підказка до коду чи хмарного пароля.
    pub hint: String,
}

/// Різновид [`LoginInfo`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoginStepKind {
    /// Номер телефону чи QR-код.
    Phone,
    /// QR-код для телефону з Telegram.
    Qr,
    /// Код.
    Code,
    /// Хмарний пароль.
    Password,
}

/// Те саме, що `kg_ipc::CodeVia`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeVia {
    /// Повідомлення в Telegram на іншому пристрої.
    App,
    /// SMS.
    Sms,
    /// Дзвінок, код продиктують.
    Call,
    /// Пропущений дзвінок: код — останні цифри номера.
    MissedCall,
    /// Лист.
    Email,
    /// Анонімний номер Fragment.
    Fragment,
    /// Слово чи фраза з SMS.
    Words,
}

/// Відмова під час входу чи виходу.
#[derive(Clone, Copy)]
pub struct LoginRefusedInfo {
    /// Причина.
    pub why: LoginRefusedWhy,
    /// Скільки секунд просить чекати сервер; 0 — нічого не каже.
    pub wait: u32,
}

/// Те саме, що `kg_ipc::LoginRefusal`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoginRefusedWhy {
    /// Номер з помилкою.
    Phone,
    /// Номер заблоковано.
    Banned,
    /// Код не той.
    Code,
    /// Код застарів.
    CodeExpired,
    /// Хмарний пароль не той.
    Password,
    /// Забагато спроб.
    TooMany,
    /// Акаунта з таким номером немає.
    NoAccount,
    /// Цей вхід можливий лише в офіційному застосунку.
    OfficialOnly,
    /// Сервер не відповідає.
    Offline,
    /// Сеанс завершено з іншого пристрою.
    SignedOut,
    /// Збірка без `api_id`.
    NoApiId,
    /// Інше.
    Failed,
}

/// Те саме, що `kg_ipc::ChatKind`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatKind {
    /// Людина.
    Person,
    /// Бот.
    Bot,
    /// Збережене.
    Saved,
    /// Група.
    Group,
    /// Канал.
    Channel,
    /// Секретний чат із людиною.
    Secret,
}

/// Те саме, що `kg_ipc::Once`: чи відкривали одноразове.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnceStage {
    /// Не одноразове або невідомо: казати нічого.
    No,
    /// Чуже фото, яке можна відкрити тут.
    Fresh,
    /// Чуже, вже відкрите.
    Viewed,
    /// Чуже, ще не відкрите, але ця версія його не показує.
    Foreign,
    /// Своє, ще не відкрите.
    Waiting,
    /// Своє, відкрите співрозмовником; коли — у подробиці.
    Seen,
}

/// Те саме, що `kg_ipc::Content`: що в повідомленні.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContentKind {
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
    /// Медіа, що зникає після перегляду.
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
    /// Служебне: змінено автовидалення.
    TimerChanged,
    /// Служебне: решта.
    Service,
    /// Служебне: запрошення в секретний чат.
    SecretInvite,
    /// Служебне: у секретному чаті зробили знімок екрана.
    Screenshot,
    /// Служебне: копіювати заборонено чи знову можна; подробиця — `1` чи `0`.
    Guarded,
    /// Служебне: просять знову дозволити копіювати; подробиця `1` — відповіді вже не треба.
    GuardAsked,
    /// Служебне: історію очищено.
    Cleared,
}

/// Те саме, що `kg_ipc::Delivery`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeliveryState {
    /// На сервері.
    Sent,
    /// Чекає на зв'язок.
    Pending,
    /// Сервер відмовив.
    Failed,
}

/// Те саме, що `kg_ipc::ChatRow`.
#[derive(Clone)]
pub struct ChatRowInfo {
    /// Номер чату.
    pub chat: i64,
    /// З ким.
    pub kind: ChatKind,
    /// Назва; порожня — акаунт видалено.
    pub title: String,
    /// Автор останнього повідомлення групи; порожнє — не показувати.
    pub author: String,
    /// Чи своє останнє повідомлення.
    pub out: bool,
    /// Чи прочитала його інша сторона.
    pub read: bool,
    /// Чи дійшло.
    pub delivery: DeliveryState,
    /// Що в ньому.
    pub content: ContentKind,
    /// Уривок тексту чи подробиця.
    pub text: String,
    /// Час, Unix; 0 — повідомлень немає.
    pub date: i32,
    /// Скільки непрочитаних.
    pub unread: u32,
    /// Позначено непрочитаним руками.
    pub marked: bool,
    /// Закріплено.
    pub pinned: bool,
    /// В архіві.
    pub archived: bool,
    /// Решта: теми, мовчання, чернетка.
    pub more: ChatRowMore,
}

/// Те саме, що `kg_ipc::ChatList`.
#[derive(Clone)]
pub struct ChatListInfo {
    /// Який це список.
    pub place: ChatPlace,
    /// Номер першого рядка.
    pub first: u32,
    /// Усього чатів.
    pub total: u32,
    /// Чи ще завантажується.
    pub loading: bool,
    /// Рядки.
    pub rows: Vec<ChatRowInfo>,
}

/// Те саме, що `kg_ipc::ChatInfo`: шапка відкритого чату.
#[derive(Clone)]
pub struct ChatInfo {
    /// Номер.
    pub chat: i64,
    /// З ким.
    pub kind: ChatKind,
    /// Назва; порожня — акаунт видалено.
    pub title: String,
    /// Чи можна сюди писати.
    pub can_write: bool,
    /// Копіювати звідси заборонено.
    pub protected: bool,
    /// До якого повідомлення прочитала інша сторона.
    pub read_out: i64,
    /// До якого прочитали ми.
    pub read_in: i64,
    /// Скільки непрочитаних.
    pub unread: u32,
    /// Лише в секретного чату.
    pub secret: Option<SecretInfo>,
    /// Решта: тема, права, мовчання.
    pub more: ChatMore,
}

/// Те саме, що `kg_ipc::SecretStage`.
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

/// Те саме, що `kg_ipc::SecretInfo`.
#[derive(Clone)]
pub struct SecretInfo {
    /// Крок.
    pub stage: SecretStage,
    /// Скільки секунд живуть нові повідомлення після прочитання; 0 — завжди.
    pub timer: u32,
    /// Відбиток ключа, 36 байтів; порожній — ключа ще немає. Не ключ: за ним двоє лише звіряють,
    /// що посередині нікого.
    pub key_print: Vec<u8>,
}

/// Розпочатий секретний чат.
#[derive(Clone, Copy)]
pub struct SecretReadyInfo {
    /// З ким просили.
    pub with: i64,
    /// Номер нового чату.
    pub chat: i64,
}

/// Те саме, що `kg_ipc::Message`.
#[derive(Clone)]
pub struct MessageInfo {
    /// Номер: від'ємний — ще не надіслане.
    pub id: i64,
    /// Номер, який було, доки не дійшло; 0 — не було.
    pub was: i64,
    /// Час, Unix.
    pub date: i32,
    /// Чи редаговане.
    pub edited: bool,
    /// Чи своє.
    pub out: bool,
    /// Чи дійшло.
    pub delivery: DeliveryState,
    /// Хто написав; порожнє — зрозуміло й так.
    pub author: String,
    /// Число автора.
    pub author_id: i64,
    /// Номер фото автора; 0 — немає.
    pub author_photo: i64,
    /// Що в ньому.
    pub content: ContentKind,
    /// Текст чи підпис.
    pub text: String,
    /// Подробиця вмісту.
    pub detail: String,
    /// На що це відповідь.
    pub reply: Option<ReplyInfo>,
    /// Чи можна редагувати.
    pub can_edit: bool,
    /// Чи можна видалити в усіх.
    pub can_revoke: bool,
    /// Чи можна видалити хоч у себе.
    pub can_delete: bool,
    /// Копіювати заборонено.
    pub protected: bool,
    /// Фото чи файл, який можна забрати.
    pub media: Option<MediaInfo>,
    /// Альбом: сусідні повідомлення з тим самим числом показують разом; 0 — саме.
    pub album: i64,
    /// Чи відкривали одноразове.
    pub once: OnceStage,
    /// Решта: тема, оформлення, автор пересланого.
    pub more: MessageMore,
}

/// Те саме, що `kg_ipc::Media`; мініатюру вже декодовано.
#[derive(Clone)]
pub struct MediaInfo {
    /// Ширина; 0 — невідома. Слова відправника: картинка може бути й іншою.
    pub width: u32,
    /// Висота; 0 — невідома.
    pub height: u32,
    /// Довжина, байтів.
    pub size: i64,
    /// Картинку можна показати ([`show_picture`]).
    pub picture: bool,
    /// Чим це є для екрана.
    pub kind: MediaKind,
    /// Подробиці голосового.
    pub voice: Option<VoiceInfo>,
    /// Подробиці відео, кружечка чи анімації.
    pub film: Option<FilmPreview>,
    /// Скільки триває музика, секунд; 0 — невідомо, `None` — це не вона.
    pub song: Option<u32>,
    /// Файл можна зберегти ([`save_file`]).
    pub save: bool,
    /// Відправник сховав: показати — лише з натиску.
    pub spoiler: bool,
    /// Мініатюра: ширина; 0 — її немає.
    pub tiny_width: u32,
    /// Мініатюра: висота.
    pub tiny_height: u32,
    /// Мініатюра: пікселі RGBA.
    pub tiny: Vec<u8>,
}

/// Те саме, що `kg_ipc::MediaKind`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKind {
    /// Лише файл.
    File,
    /// Фото чи картинка.
    Picture,
    /// Нерухомий стікер: [`show_picture`], пікселі — з прозорістю.
    Sticker,
    /// Векторний стікер: у русі — [`play_sticker`], один кадр — [`show_picture`].
    Vector,
    /// Відеостікер: лише [`play_sticker`], з `clip`.
    Clip,
    /// Голосове.
    Voice,
    /// Відео: [`show_picture`] дає обкладинку, а грає [`play_film`].
    Video,
    /// Кружечок: так само.
    Round,
    /// Анімація: відео без звуку, яке повторюється.
    Gif,
    /// Музика: грає чергою, [`studio::play_song`].
    Music,
}

/// Відео: те, що відомо й без файла.
#[derive(Clone, Copy)]
pub struct FilmPreview {
    /// Тривалість, секунд.
    pub seconds: u32,
    /// Кружечок ще не переглянуто: чужий — нами, свій — співрозмовником.
    pub unseen: bool,
}

/// Відео, яке показують. Пікселів тут немає: їх малює `Texture` каналу `kilogram/film/<місце>`.
#[derive(Clone, Copy)]
pub struct FilmTake {
    /// Номер показу: з ним приходять новини.
    pub take: u32,
    /// Місце.
    pub place: u32,
}

/// Що з відео.
#[derive(Clone, Copy)]
pub struct FilmInfo {
    /// Котрий це показ.
    pub take: u32,
    /// Що сталося.
    pub stage: FilmStage,
    /// Ширина кадру.
    pub width: u32,
    /// Висота кадру.
    pub height: u32,
    /// Скільки триває, мілісекунд.
    pub length: u32,
    /// На якому місці спинилось, мілісекунд; лише для [`FilmStage::Stalled`].
    pub at: u32,
    /// Разом із кадрами йде й звук.
    pub loud: bool,
    /// Чому скінчилось; порожнє — дограло до кінця.
    pub trouble: Option<PlayTroubleWhy>,
}

/// Стан відео.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilmStage {
    /// Перший кадр ось-ось буде: розмір, тривалість і звук — тут.
    Shown,
    /// Звуку немає: пристрою не знайшлось чи він зник. Кадри йдуть.
    Muted,
    /// Байти не встигають: грати знову з місця `at`, щоб звук не втік.
    Stalled,
    /// Зазвучало інше.
    Stopped,
    /// Скінчилось.
    Over,
}

/// Голосове: те, що відомо й без файла.
#[derive(Clone)]
pub struct VoiceInfo {
    /// Тривалість, секунд.
    pub seconds: u32,
    /// Сто стовпчиків від 0 до 31; порожнє — відправник хвилі не дав.
    pub wave: Vec<u8>,
    /// Ще не прослухано: чуже — нами, своє — співрозмовником.
    pub unheard: bool,
}

/// Рухомий стікер. Пікселів тут немає: їх малює `Texture` каналу `kilogram/sticker/<місце>`.
#[derive(Clone, Copy)]
pub struct StickerInfo {
    /// Чат.
    pub chat: i64,
    /// Повідомлення.
    pub id: i64,
    /// Ширина кадру; 0 — стікер не рухатиметься, і місце вже вільне.
    pub width: u32,
    /// Висота кадру.
    pub height: u32,
    /// Чому не рухатиметься.
    pub trouble: Option<PlayTroubleWhy>,
}

/// Голосове грає чи замовкло.
#[derive(Clone, Copy)]
pub struct VoicePlay {
    /// Чат.
    pub chat: i64,
    /// Повідомлення.
    pub id: i64,
    /// Місце, мілісекунд від початку. У того, що замовкло, 0 — дограло до кінця.
    pub at: u32,
    /// Як швидко грає; порожнє — замовкло. Далі час рахує екран.
    pub speed: Option<VoiceSpeed>,
    /// Чому замовкло; порожнє — так і мало бути.
    pub trouble: Option<PlayTroubleWhy>,
}

/// Швидкість голосового чи відео.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoiceSpeed {
    /// Як записано.
    Usual,
    /// У півтора раза швидше.
    Fast,
    /// Удвічі швидше.
    Double,
}

/// Запис голосового.
#[derive(Clone, Copy)]
pub struct RecordInfo {
    /// Записане є; ні — воно пішло, забуте чи не вдалося.
    pub on: bool,
    /// Мікрофон слухає; ні, хоч записане є, — він спинився сам, і людину вже не чути.
    pub listening: bool,
    /// Скільки записано, мілісекунд.
    pub at: u32,
    /// Гучність щойно, 0–31.
    pub level: u8,
    /// Чому запису немає; порожнє — так і мало бути.
    pub trouble: Option<PlayTroubleWhy>,
}

/// Те, що каже `kg_ipc::PlayTrouble`, без причин, яких тут не буває.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayTroubleWhy {
    /// Бракує пакета FFmpeg.
    NoDecoder,
    /// Немає пристрою звуку.
    NoDevice,
    /// Камери немає, або її тримає дзвінок чи інша програма.
    NoCamera,
    /// Записано замало.
    TooShort,
    /// Повідомлення чи файла вже немає.
    Gone,
    /// Файл зіпсовано.
    Unreadable,
    /// Немає місця.
    NoSpace,
    /// Завеликий.
    TooLarge,
    /// Інше.
    Failed,
    /// Автозавантаження вимкнено: грати, коли людина натисне.
    Off,
}

/// Чия це картинка.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureKind {
    /// Повідомлення.
    Message,
    /// Вибраного файла: чат — 0, а замість повідомлення — місце серед вибраних.
    Picked,
    /// Так само, але без правок і великим: для редактора.
    Origin,
}

/// Картинка.
#[derive(Clone)]
pub struct PictureInfo {
    /// Чия.
    pub of: PictureKind,
    /// Чат.
    pub chat: i64,
    /// Повідомлення.
    pub id: i64,
    /// На весь екран чи для чату.
    pub full: bool,
    /// Ширина; 0 — картинки не буде.
    pub width: u32,
    /// Висота.
    pub height: u32,
    /// Пікселі RGBA.
    pub rgba: Vec<u8>,
    /// Чому картинки не буде.
    pub trouble: Option<FileTroubleWhy>,
}

/// Фото чату чи автора: [`show_face`].
#[derive(Clone)]
pub struct FaceInfo {
    /// Чиє.
    pub chat: i64,
    /// Номер фото; 0 — фото не буде.
    pub photo: i64,
    /// Ширина.
    pub width: u32,
    /// Висота.
    pub height: u32,
    /// Пікселі RGBA.
    pub rgba: Vec<u8>,
    /// Чому фото не буде.
    pub trouble: Option<FileTroubleWhy>,
}

/// Одноразове. Пікселів тут немає: фото малює `Texture` (`app/linux/runner/bridge_texture.h`), а
/// відео й голосове грають, як звичайні, доки це відкрито.
#[derive(Clone, Copy)]
pub struct OnceInfo {
    /// Чат.
    pub chat: i64,
    /// Повідомлення.
    pub id: i64,
    /// `true` — кадр готовий; `false` — фото вже немає: час минув, його закрили чи не вийшло.
    pub open: bool,
    /// Що це.
    pub kind: MediaKind,
    /// Скільки триває відео чи голосове, секунд.
    pub length: u32,
    /// Скільки секунд лишилось; `None` — доки не закриють. Час рахує бібліотека, а не Dart.
    pub seconds: Option<u32>,
    /// Ширина кадру.
    pub width: u32,
    /// Висота.
    pub height: u32,
    /// Чому не вийшло.
    pub trouble: Option<FileTroubleWhy>,
}

/// Файл зберігається чи надсилається.
#[derive(Clone, Copy)]
pub struct MovingInfo {
    /// Чат.
    pub chat: i64,
    /// Повідомлення; 0 — вибраний файл готується до надсилання.
    pub id: i64,
    /// Скільки пройшло, байтів.
    pub done: i64,
    /// Скільки всього.
    pub total: i64,
}

/// Дорогу файла закінчено.
#[derive(Clone, Copy)]
pub struct MovedInfo {
    /// Чат.
    pub chat: i64,
    /// Повідомлення; 0 — вибраний файл: далі про нього каже саме повідомлення.
    pub id: i64,
    /// `None` — вдалося.
    pub trouble: Option<FileTroubleWhy>,
}

/// Файл, який вибрала людина. Ні шляху, ні вмісту Dart не бачить. Про схожий на відео кажуть двічі:
/// спершу що він є, тоді — чим піде.
#[derive(Clone)]
pub struct PickedInfo {
    /// Котрий із вибраних, від 0.
    pub place: u8,
    /// Скільки їх усього: надіслати можна, коли прийшли всі.
    pub count: u8,
    /// Ім'я.
    pub name: String,
    /// Довжина, байтів.
    pub size: i64,
    /// Чи схожий на фото: тоді прийде `picture` — сама картинка чи звістка, що це не фото. У відео
    /// це його перший кадр.
    pub picture: bool,
    /// Скільки триває відео, секунд; 0 — не відео.
    pub length: u32,
    /// Відео чи фото, яке піде лише файлом, з усім, що дописала камера: про це треба сказати.
    pub raw: bool,
}

/// Скільки показувати одноразове.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnceLimit {
    /// Доки не закриють.
    View,
    /// Три секунди.
    Three,
    /// Десять.
    Ten,
    /// Тридцять.
    Thirty,
}

/// Скільки місця можуть займати забрані фото й файли.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CacheLimit {
    /// 256 МіБ.
    Mib256,
    /// 1 ГіБ.
    Gib1,
    /// 4 ГіБ.
    Gib4,
    /// Скільки є в сховищі.
    Whole,
}

/// Те саме, що `kg_ipc::CacheKind`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CacheKind {
    /// Фото.
    Photos,
    /// Відео, кружечки й GIF.
    Films,
    /// Стікери.
    Stickers,
    /// Аватари.
    Faces,
    /// Решта: голосові, файли й усе із секретних чатів.
    Other,
}

/// Скільки займає один вид.
#[derive(Clone, Copy)]
pub struct CacheShare {
    /// Вид.
    pub kind: CacheKind,
    /// Байтів.
    pub used: i64,
}

/// Забрані фото й файли.
#[derive(Clone)]
pub struct CacheInfo {
    /// Скільки займає кожен вид.
    pub used: Vec<CacheShare>,
    /// Скільки можна всім разом.
    pub limit: CacheLimit,
    /// У сховищі бракує місця: нове показуємо, але не лишаємо.
    pub full: bool,
}

/// Те саме, що `kg_ipc::FileTrouble`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileTroubleWhy {
    /// Людина передумала.
    Cancelled,
    /// Повідомлення чи файла вже немає.
    Gone,
    /// Чат захищено від копіювання чи прав немає.
    Forbidden,
    /// Немає місця.
    NoSpace,
    /// Завеликий.
    TooLarge,
    /// Порожній.
    Empty,
    /// Це не те, що можна прочитати.
    Unreadable,
    /// Змінився, поки його читали.
    Changed,
    /// Зайнято іншим файлом.
    Busy,
    /// Вибрано більше, ніж іде за раз.
    TooMany,
    /// Системного діалогу файлів немає.
    NoDialog,
    /// Інше.
    Failed,
    /// Автозавантаження вимкнено: забрати, коли людина натисне.
    Off,
}

/// Наскільки потрібна картинка. Те саме, що `kg_ipc::Need`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureNeed {
    /// Ще не видно, але до неї вже недалеко.
    Ahead,
    /// Перед очима.
    Seen,
    /// Людина натиснула: діє й тоді, коли автозавантаження вимкнено.
    Tapped,
}

/// Те саме, що `kg_ipc::Reply`.
#[derive(Clone)]
pub struct ReplyInfo {
    /// Номер у цьому ж чаті; 0 — перейти нема куди.
    pub id: i64,
    /// Хто його написав; порожнє — невідомо.
    pub author: String,
    /// Що в ньому; `None` — самого повідомлення тут немає.
    pub content: Option<ContentKind>,
    /// Уривок; порожній — тексту в ньому немає.
    pub text: String,
}

/// Те саме, що `kg_ipc::Part`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryPart {
    /// Чат відкрито: попереднє вікно забути.
    Opened,
    /// Старіші за найстаріше у вікні.
    Older,
    /// Новіші за найновіше у вікні.
    Newer,
}

/// Те саме, що `kg_ipc::History`.
#[derive(Clone)]
pub struct HistoryInfo {
    /// Чат.
    pub chat: i64,
    /// Тема; 0 — без теми.
    pub topic: i32,
    /// Куди це.
    pub part: HistoryPart,
    /// Старіших немає.
    pub start: bool,
    /// Новіших немає.
    pub end: bool,
    /// До якого повідомлення прокрутити; 0 — до кінця.
    pub at: i64,
    /// Від старіших до новіших.
    pub messages: Vec<MessageInfo>,
}

/// Повідомлення відкритого чату.
#[derive(Clone)]
pub struct MessagesInfo {
    /// Чат.
    pub chat: i64,
    /// Тема; 0 — без теми.
    pub topic: i32,
    /// Нові чи змінені.
    pub messages: Vec<MessageInfo>,
}

/// Яких повідомлень більше немає.
#[derive(Clone)]
pub struct GoneInfo {
    /// Чат.
    pub chat: i64,
    /// Номери.
    pub ids: Vec<i64>,
}

/// Дія в чаті не вдалась.
#[derive(Clone, Copy)]
pub struct ChatRefusedInfo {
    /// Чат.
    pub chat: i64,
    /// Причина.
    pub why: ChatRefusedWhy,
    /// Скільки секунд чекати; 0 — не треба.
    pub wait: u32,
    /// Повідомлення, якого не вдалось змінити; 0 — відмова про інше.
    pub edit: i64,
}

/// Те саме, що `kg_ipc::ChatRefusal`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatRefusedWhy {
    /// Зв'язку немає.
    Offline,
    /// Прав немає.
    Forbidden,
    /// Повідомлення задовге.
    TooLong,
    /// Чату чи повідомлення вже немає.
    Gone,
    /// Забагато дій.
    TooMany,
    /// Файл треба вкласти знову.
    Attach,
    /// Заявку на вступ надіслано.
    Requested,
    /// Інше.
    Failed,
}

/// Те саме, що `kg_ipc::CallInfo`.
#[derive(Clone)]
pub struct CallInfo {
    /// Чат із співрозмовником.
    pub chat: i64,
    /// Його ім'я; порожнє — ще невідоме.
    pub name: String,
    /// Дзвонимо ми.
    pub outgoing: bool,
    /// Дзвінок почато з камерою.
    pub video: bool,
    /// Де він зараз.
    pub stage: CallStageKind,
    /// Чим закінчився; лише для [`CallStageKind::Ended`].
    pub end: Option<CallEndWhy>,
    /// Скільки секунд триває розмова.
    pub seconds: u32,
    /// Емодзі, які співрозмовники звіряють голосом: чотири або жодного.
    pub emoji: Vec<String>,
    /// З'єднання напряму: співрозмовник бачить нашу IP-адресу.
    pub direct: bool,
    /// Свій мікрофон.
    pub microphone: GearState,
    /// Своя камера.
    pub camera: GearState,
    /// Чи є чим слухати.
    pub speaker: bool,
    /// Чи ввімкнено мікрофон співрозмовника.
    pub their_microphone: bool,
    /// Чи ввімкнено його камеру.
    pub their_camera: bool,
}

/// Те саме, що `kg_ipc::CallStage`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallStageKind {
    /// Шукаємо співрозмовника.
    Dialing,
    /// У нього дзвонить.
    Ringing,
    /// Дзвонять нам.
    Incoming,
    /// З'єднуємось.
    Connecting,
    /// Розмова.
    Talking,
    /// Зв'язок зник, відновлюємо.
    Reconnecting,
    /// Кінець; далі про цей дзвінок нічого не буде.
    Ended,
}

/// Те саме, що `kg_ipc::CallEnd`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallEndWhy {
    /// Хтось поклав слухавку.
    HungUp,
    /// Співрозмовник відхилив чи говорить з іншим.
    Busy,
    /// Ніхто не відповів.
    Missed,
    /// Відповіли з іншого пристрою.
    Elsewhere,
    /// Співрозмовник не дозволяє собі дзвонити.
    Forbidden,
    /// Спільної версії протоколу немає.
    Version,
    /// Ключі не збіглись.
    Unsafe,
    /// Зв'язок утрачено.
    Lost,
    /// Інше.
    Failed,
}

/// Те саме, що `kg_ipc::Gear`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GearState {
    /// Вимкнено.
    Off,
    /// Увімкнено.
    On,
    /// Увімкнули б, але пристрою немає.
    Broken,
}

/// Те саме, що `kg_ipc::Covered`: дзвінок очима екрана блокування.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoveredCall {
    /// Дзвінка немає.
    Nothing,
    /// Дзвонять.
    Incoming,
    /// Розмова чи дзвінок від нас.
    Going,
}

/// Розмір кадрів дзвінка. Самих пікселів тут немає: їх малює `Texture`
/// (`app/linux/runner/bridge_texture.h`).
#[derive(Clone, Copy)]
pub struct CallFrameInfo {
    /// Своя камера чи співрозмовник.
    pub ours: bool,
    /// Ширина, вже повернутого.
    pub width: u32,
    /// Висота.
    pub height: u32,
}

/// Скільки сховища створено.
#[derive(Clone, Copy)]
pub struct ProgressInfo {
    /// Готово.
    pub done: u32,
    /// Усього.
    pub total: u32,
}

/// Відмова.
#[derive(Clone, Copy)]
pub struct RefusedInfo {
    /// Причина.
    pub why: RefusedWhy,
    /// Скільки чекати до наступної спроби, мс.
    pub wait_ms: u32,
}

/// Те саме, що `kg_ipc::Refusal`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefusedWhy {
    /// Пароль нічого не відкрив.
    WrongPassword,
    /// Зарано.
    TooEarly,
    /// Закороткий.
    TooShort,
    /// Задовгий.
    TooLong,
    /// Недозволений символ.
    Forbidden,
    /// Сховище пошкоджене.
    Damaged,
    /// Сховище новішої версії.
    Newer,
    /// Файли замінено старішими.
    RolledBack,
    /// Немає місця.
    NoSpace,
    /// Чип не відповідає.
    Chip,
    /// Ключа цього сховища в чипі вже немає.
    ChipGone,
    /// У чипі немає місця.
    ChipFull,
    /// Інше.
    Failed,
}

/// Чип, до якого можна прив'язати нове сховище.
#[derive(Clone, Copy)]
pub struct ChipInfo {
    /// Найменша довжина пароля прив'язаного сховища; 0 — прив'язати не вийде.
    pub min_chars: u32,
    /// Скільки місць у ньому займають сховища Kilogram.
    pub places: u32,
}

/// Записаний проксі й чому останню зміну не записано.
#[derive(Clone)]
pub struct ProxyNews {
    /// `None` — його немає.
    pub saved: Option<ProxyInfo>,
    /// `None` — записано.
    pub refused: Option<ProxyRefusedWhy>,
}

/// Те саме, що `kg_ipc::ProxyInfo`.
#[derive(Clone)]
pub struct ProxyInfo {
    /// Ім'я чи адреса.
    pub host: String,
    /// Порт.
    pub port: u16,
    /// Чи з'єднуємось через нього зараз.
    pub on: bool,
}

/// Чому проксі не записано.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProxyRefusedWhy {
    /// Це не посилання на MTProxy.
    Link,
    /// Інше.
    Failed,
}

/// Приватність акаунта й чому прохання не виконано.
#[derive(Clone, Copy)]
pub struct PrivacyNews {
    /// `None` — ще не відома.
    pub now: Option<PrivacyInfo>,
    /// `None` — виконано.
    pub refused: Option<PrivacyRefusedWhy>,
}

/// Те саме, що `kg_ipc::Privacy`.
#[derive(Clone, Copy)]
pub struct PrivacyInfo {
    /// Хто бачить, коли людина востаннє була в мережі.
    pub last_seen: LastSeenBy,
    /// Чи є винятки, задані в іншому застосунку.
    pub exceptions: bool,
    /// Чи сховано час прочитання.
    pub hides_read: bool,
}

/// Те саме, що `kg_ipc::LastSeen`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LastSeenBy {
    /// Усі.
    Everybody,
    /// Лише контакти.
    Contacts,
    /// Ніхто.
    Nobody,
}

/// Чому приватності не показано чи не змінено.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrivacyRefusedWhy {
    /// Немає зв'язку.
    Offline,
    /// Сервер просить зачекати.
    TooMany,
    /// Інше.
    Failed,
}

/// Те саме, що `kg_ipc::Notify`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotifyMode {
    /// Нічого не показувати.
    Off,
    /// «Нове повідомлення», без імені.
    Plain,
    /// Ім'я чату.
    Names,
}

/// Дію з паролем зроблено.
#[derive(Clone, Copy)]
pub struct GuardDoneInfo {
    /// Яку саме.
    pub what: GuardDoneWhat,
    /// Старий заголовок міг лишитись на диску: він відкривається тим, чим відкривався.
    pub old_left: bool,
}

/// Те саме, що `kg_ipc::GuardDone`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuardDoneWhat {
    /// Пароль змінено.
    PasswordChanged,
    /// Пароль-примус додано.
    DuressAdded,
    /// Паролі-примуси прибрано.
    DuressRemoved,
    /// Прихований профіль створено.
    HiddenCreated,
    /// Місце для резервного акаунта є: далі — вхід у нього.
    ReserveReady,
    /// Межу невдалих спроб послаблено.
    LimitChanged,
}

/// Дії з паролем не зроблено, і нічого не змінилось.
#[derive(Clone, Copy)]
pub struct GuardRefusedInfo {
    /// Чому.
    pub why: GuardRefusedWhy,
    /// Скільки чекати до наступної спроби, мс.
    pub wait_ms: u32,
}

/// Те саме, що `kg_ipc::GuardRefusal`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuardRefusedWhy {
    /// Поточний пароль не той.
    WrongPassword,
    /// Зарано.
    TooEarly,
    /// Новий закороткий.
    TooShort,
    /// Задовгий.
    TooLong,
    /// Недозволений символ.
    Forbidden,
    /// Новий уже зайнятий.
    InUse,
    /// Місць більше немає або цей профіль так не вміє.
    Unavailable,
    /// Спершу прибрати паролі-примуси.
    DuressFirst,
    /// На диску немає місця.
    NoSpace,
    /// Інше.
    Failed,
    /// Людина передумала.
    Closed,
}

/// Резервний акаунт.
#[derive(Clone)]
pub struct ReserveInfo {
    /// Ім'я власника; `None` — у нього ще не ввійшли або звідси його не видно.
    pub name: Option<String>,
}

/// Акаунти профілю.
#[derive(Clone)]
pub struct AccountsInfo {
    /// Номер того, що на екрані.
    pub shown: u8,
    /// Чи триває вхід і куди.
    pub entering: EnteringWhere,
    /// Більше не додати.
    pub full: bool,
    /// Записані, в порядку показу.
    pub rows: Vec<AccountInfo>,
}

/// Рядок у списку акаунтів.
#[derive(Clone)]
pub struct AccountInfo {
    /// Номер, яким його просять показати.
    pub slot: u8,
    /// Скільки чатів із непрочитаним.
    pub unread: u32,
    /// Новий вхід, якого ніхто не підтвердив.
    pub alert: bool,
    /// Ім'я власника.
    pub name: String,
}

/// Те саме, що `kg_ipc::Entering`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnteringWhere {
    /// Входу немає.
    Nobody,
    /// Ще один свій акаунт.
    Own,
    /// Резервний.
    Reserve,
}

/// Подія з акаунтом.
#[derive(Clone)]
pub struct AccountNoticeInfo {
    /// Що сталось.
    pub what: AccountNoticeWhat,
    /// Ім'я власника; може бути порожнє.
    pub name: String,
}

/// Те саме, що `kg_ipc::AccountEvent`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountNoticeWhat {
    /// Більше акаунтів не додати.
    Full,
    /// Цей акаунт уже є.
    Same,
    /// Сеанс завершили не тут.
    Lost,
}

/// Те саме, що `kg_ipc::Device`.
#[derive(Clone)]
pub struct DeviceInfo {
    /// Номер сесії.
    pub id: i64,
    /// Це він і є.
    pub current: bool,
    /// Нещодавній вхід, якого ніхто не підтвердив.
    pub unconfirmed: bool,
    /// Пароля ще не ввели.
    pub half: bool,
    /// Назва пристрою.
    pub name: String,
    /// Застосунок і його версія.
    pub app: String,
    /// Система.
    pub system: String,
    /// Місто й країна за IP-адресою.
    pub place: String,
    /// IP-адреса.
    pub address: String,
    /// Коли востаннє був у мережі, Unix-час.
    pub seen: i64,
}

/// Дія з пристроями не вдалась.
#[derive(Clone, Copy)]
pub struct DeviceRefusedInfo {
    /// Чому.
    pub why: DeviceRefusedWhy,
    /// Скільки секунд чекати; 0 — не треба.
    pub wait: u32,
}

/// Те саме, що `kg_ipc::DeviceRefusal`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceRefusedWhy {
    /// Немає зв'язку.
    Offline,
    /// Сервер просить зачекати.
    TooMany,
    /// Цей вхід надто свіжий.
    TooFresh,
    /// Інше.
    Failed,
}

/// Хмарний пароль акаунта.
#[derive(Clone, Copy)]
pub struct TwoFactorInfo {
    /// Його немає.
    pub missing: bool,
    /// Нагадати про це зараз.
    pub remind: bool,
}

/// Забирає канал до ядра й починає читати. Кликати раз на процес: удруге потік одразу
/// закінчиться, як і тоді, коли `fd` — не канал до ядра. Кінець потоку — ядра більше немає.
#[frb(sync)]
pub fn connect(fd: i32, sink: StreamSink<FromCore>) {
    #[cfg(target_os = "linux")]
    crate::client::connect(fd, sink);
    // На Android і Windows каналу ще немає (фази 10 і 11).
    #[cfg(not(target_os = "linux"))]
    drop((fd, sink));
}

/// Створити сховище. `false` — пароль задовгий: ядру нічого не надіслано, відповіді не буде.
#[frb(sync)]
pub fn create(gib: u32, bind: bool, password: String) -> bool {
    send(&kg_ipc::ToCore::Create {
        gib,
        bind,
        password: &password,
    })
}

/// Перевірити пароль. `false` — як у [`create`].
#[frb(sync)]
pub fn unlock(password: String) -> bool {
    send(&kg_ipc::ToCore::Unlock {
        password: &password,
    })
}

/// Власникові показано, скільки спроб не вдалося: наступний вхід про них уже не скаже.
#[frb(sync)]
pub fn seen() {
    send(&kg_ipc::ToCore::Seen);
}

/// Змінити налаштування блокування. Відповідь — `lock_settings`.
#[frb(sync)]
pub fn set_lock(settings: LockSettingsInfo) {
    send(&kg_ipc::ToCore::SetLock(kg_ipc::LockPrefs {
        strict: settings.strict,
        panic_erases: settings.panic_erases,
        on_blur: settings.on_blur,
        idle_minutes: settings.idle_minutes,
    }));
}

/// Стерти сховище, якого вже не відкрити, і почати спочатку.
#[frb(sync)]
pub fn start_over() {
    send(&kg_ipc::ToCore::StartOver);
}

/// Увійти в Telegram за номером. `false` — задовгий: ядру нічого не надіслано.
#[frb(sync)]
pub fn login_phone(phone: String) -> bool {
    send(&kg_ipc::ToCore::Phone(&phone))
}

/// Увійти за QR-кодом.
#[frb(sync)]
pub fn login_qr() {
    send(&kg_ipc::ToCore::Qr);
}

/// Код. `false` — як у [`login_phone`].
#[frb(sync)]
pub fn login_code(code: String) -> bool {
    send(&kg_ipc::ToCore::Code(&code))
}

/// Хмарний пароль. `false` — як у [`login_phone`].
#[frb(sync)]
pub fn login_password(password: String) -> bool {
    send(&kg_ipc::ToCore::CloudPassword(&password))
}

/// Надіслати код іншим способом.
#[frb(sync)]
pub fn login_resend() {
    send(&kg_ipc::ToCore::Resend);
}

/// Назад до вибору способу входу.
#[frb(sync)]
pub fn login_back() {
    send(&kg_ipc::ToCore::Back);
}

/// Вийти з акаунта Telegram.
#[frb(sync)]
pub fn log_out() {
    send(&kg_ipc::ToCore::LogOut);
}

/// Відкрити чат біля повідомлення `at`; 0 — з кінця. Відповідь — `chat` і `history`.
#[frb(sync)]
pub fn open_chat(chat: i64, at: i64) {
    send(&kg_ipc::ToCore::OpenChat { chat, at });
}

/// Чат закрито.
#[frb(sync)]
pub fn close_chat() {
    #[cfg(target_os = "linux")]
    crate::moving::rest();
    send(&kg_ipc::ToCore::CloseChat);
}

/// Наступна частина історії: старіші чи новіші за `from`. Відповідь — `history`.
#[frb(sync)]
pub fn load_history(chat: i64, from: i64, newer: bool) {
    send(&kg_ipc::ToCore::Page { chat, from, newer });
}

/// Надіслати текст; `topic` — 0 чи тема, `quiet` — без звуку в тих, хто одержить. `false` —
/// задовгий: ядру нічого не надіслано.
#[frb(sync)]
pub fn send_text(
    chat: i64,
    topic: i32,
    reply: ReplySpot,
    text: String,
    marks: Vec<MarkInfo>,
    quiet: bool,
) -> bool {
    send(&kg_ipc::ToCore::Send {
        chat,
        topic,
        reply: reply.into(),
        quiet,
        marks: &crate::marks::pack(&text, marks),
        text: &text,
    })
}

/// Замінити текст свого повідомлення. `false` — як у [`send_text`].
#[frb(sync)]
pub fn edit_text(chat: i64, id: i64, text: String, marks: Vec<MarkInfo>) -> bool {
    send(&kg_ipc::ToCore::Edit {
        chat,
        id,
        marks: &crate::marks::pack(&text, marks),
        text: &text,
    })
}

/// Видалити повідомлення чи прибрати ненадіслане.
#[frb(sync)]
pub fn delete_message(chat: i64, id: i64, for_all: bool) {
    send(&kg_ipc::ToCore::Delete { chat, id, for_all });
}

/// Надіслати ще раз те, у чому сервер відмовив.
#[frb(sync)]
pub fn retry_message(chat: i64, id: i64) {
    send(&kg_ipc::ToCore::Retry { chat, id });
}

/// Повідомлення до `id` показано.
#[frb(sync)]
pub fn read_chat(chat: i64, id: i64) {
    send(&kg_ipc::ToCore::Read { chat, id });
}

/// Почати секретний чат із людиною. Відповідь — `secret_ready` чи `chat_refused`.
#[frb(sync)]
pub fn start_secret(chat: i64) {
    send(&kg_ipc::ToCore::StartSecret { chat });
}

/// Прийняти запрошення в секретний чат.
#[frb(sync)]
pub fn accept_secret(chat: i64) {
    send(&kg_ipc::ToCore::AcceptSecret { chat });
}

/// Закрити секретний чат чи відхилити запрошення; `forget` — стерти й історію, `for_all` — і в
/// співрозмовника.
#[frb(sync)]
pub fn close_secret(chat: i64, forget: bool, for_all: bool) {
    send(&kg_ipc::ToCore::CloseSecret {
        chat,
        forget,
        for_all,
    });
}

/// Скільки секунд житимуть нові повідомлення секретного чату після прочитання; 0 — завжди.
#[frb(sync)]
pub fn set_secret_timer(chat: i64, seconds: u32) {
    send(&kg_ipc::ToCore::SecretTimer { chat, seconds });
}

/// Людина набирає текст.
#[frb(sync)]
pub fn typing(chat: i64) {
    send(&kg_ipc::ToCore::Typing { chat });
}

/// Потрібна картинка повідомлення: для чату чи на весь екран; `side` — довша сторона, в якій її
/// видно, пікселів екрана. Відповідь — `picture`.
#[frb(sync)]
pub fn show_picture(chat: i64, id: i64, full: bool, side: u32, need: PictureNeed) {
    #[cfg(target_os = "linux")]
    {
        let need = match need {
            PictureNeed::Ahead => kg_ipc::Need::Ahead,
            PictureNeed::Seen => kg_ipc::Need::Seen,
            PictureNeed::Tapped => kg_ipc::Need::Tapped,
        };
        crate::pictures::show((chat, id, full), side, need);
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (chat, id, full, side, need);
}

/// Відкрити одноразове. Відповідь — `once`.
#[frb(sync)]
pub fn open_once(chat: i64, id: i64) {
    #[cfg(target_os = "linux")]
    crate::pictures::open_once(chat, id);
    #[cfg(not(target_os = "linux"))]
    let _ = (chat, id);
}

/// Закрити одноразове фото: кадр стирається одразу.
#[frb(sync)]
pub fn close_once() {
    #[cfg(target_os = "linux")]
    crate::pictures::close_once();
}

/// Показати фото чату чи автора зі стороною до `side` пікселів екрана. `tapped` — людина натиснула:
/// забрати й тоді, коли автозавантаження вимкнено. Відповідь — `face`.
#[frb(sync)]
pub fn show_face(chat: i64, side: u32, tapped: bool) {
    #[cfg(target_os = "linux")]
    crate::pictures::show_face(chat, side, tapped);
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (chat, side, tapped);
    }
}

/// Зберегти файл повідомлення: місце вибирають у системному діалозі. Відповідь — `moving` і
/// `moved`.
#[frb(sync)]
pub fn save_file(chat: i64, id: i64) {
    file(kg_ipc::FileAsk::SaveFile { chat, id });
}

/// Кинути збереження.
#[frb(sync)]
pub fn stop_file(chat: i64, id: i64) {
    file(kg_ipc::FileAsk::StopFile { chat, id });
}

/// Вибрати файли для надсилання в системному діалозі, один чи `many`. Відповідь — `picked` на
/// кожен чи `not_picked`.
#[frb(sync)]
pub fn pick_files(many: bool) {
    file(kg_ipc::FileAsk::Pick { many });
}

/// Вибраного не треба, або його надсилання — спинити, доки воно не стало повідомленням.
#[frb(sync)]
pub fn unpick_files() {
    #[cfg(target_os = "linux")]
    crate::pictures::unpick();
}

/// Як надіслати один із вибраних файлів.
#[derive(Clone)]
pub struct PickedLook {
    /// Котрий, від 0.
    pub place: u8,
    /// Як фото чи відео: без координат і решти того, що камера дописала поруч із кадрами
    /// (`AUDIT.md` S148, D146); для нього вже мусила прийти `picture`. Ні — файлом, яким він є.
    pub photo: bool,
    /// Сховати під спойлером: лише для фото й відео.
    pub spoiler: bool,
    /// Свій підпис; порожній — спільний.
    pub text: String,
    /// Оформлення цього підпису.
    pub marks: Vec<MarkInfo>,
}

/// Як надіслати все вибране разом.
#[derive(Clone, Copy)]
pub struct PickedHow {
    /// Фото — з довшою стороною до 2560, а не 1280.
    pub hd: bool,
    /// Без звуку в тих, хто одержить.
    pub quiet: bool,
    /// Одноразове: лише для одного фото чи відео.
    pub once: Option<OnceLimit>,
    /// Коли надіслати, Unix; 0 — одразу, [`kg_ipc::WHEN_ONLINE`] — щойно людина буде в мережі.
    pub later: i32,
}

/// Надіслати все вибране: по [`PickedLook`] на кожне. `text` — спільний підпис. `false` — котрийсь
/// підпис задовгий: ядру нічого не надіслано.
#[frb(sync)]
pub fn send_picked(
    chat: i64,
    reply: ReplySpot,
    text: String,
    marks: Vec<MarkInfo>,
    looks: Vec<PickedLook>,
    how: PickedHow,
) -> bool {
    let PickedHow {
        hd,
        quiet,
        once,
        later,
    } = how;
    let once = once.map(|once| match once {
        OnceLimit::View => kg_ipc::OnceFor::View,
        OnceLimit::Three => kg_ipc::OnceFor::Three,
        OnceLimit::Ten => kg_ipc::OnceFor::Ten,
        OnceLimit::Thirty => kg_ipc::OnceFor::Thirty,
    });
    #[cfg(target_os = "linux")]
    {
        let sending = crate::pictures::Asked {
            chat,
            to: crate::pictures::SendTo::New(reply.into()),
            caption: (crate::marks::pack(&text, marks), text),
            looks,
            hd,
            quiet,
            once,
            later,
        };
        crate::pictures::send_picked(sending)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (chat, reply, text, marks, looks, hd, quiet, once, later);
        false
    }
}

/// Скільки місця можна забраним фото й файлам. Відповідь — `cache`.
#[frb(sync)]
pub fn set_cache(limit: CacheLimit) {
    file(kg_ipc::FileAsk::SetCache(match limit {
        CacheLimit::Mib256 => kg_ipc::CacheLimit::Mib256,
        CacheLimit::Gib1 => kg_ipc::CacheLimit::Gib1,
        CacheLimit::Gib4 => kg_ipc::CacheLimit::Gib4,
        CacheLimit::Whole => kg_ipc::CacheLimit::Whole,
    }));
}

/// Забути забрані фото й файли, усі чи виду `kind`: сервер віддасть їх знову. Ненадіслане
/// лишається. Відповідь — `cache`.
#[frb(sync)]
pub fn clear_cache(kind: Option<CacheKind>) {
    file(kg_ipc::FileAsk::ClearCache(kind.map(|kind| match kind {
        CacheKind::Photos => kg_ipc::CacheKind::Photos,
        CacheKind::Films => kg_ipc::CacheKind::Films,
        CacheKind::Stickers => kg_ipc::CacheKind::Stickers,
        CacheKind::Faces => kg_ipc::CacheKind::Faces,
        CacheKind::Other => kg_ipc::CacheKind::Other,
    })));
}

/// Спитати, скільки вони займають. Відповідь — `cache`.
#[frb(sync)]
pub fn ask_cache() {
    file(kg_ipc::FileAsk::AskCache);
}

/// Показувати стікер у русі, у квадраті `side` пікселів. `clip` — це відеостікер. Повертає місце:
/// номер каналу `Texture`; порожнє — рухається вже найбільша кількість. `tapped` — людина натиснула:
/// забрати й тоді, коли автозавантаження вимкнено. Відповідь — `sticker`.
#[frb(sync)]
pub fn play_sticker(chat: i64, id: i64, clip: bool, side: u16, tapped: bool) -> Option<u32> {
    #[cfg(target_os = "linux")]
    {
        let place = crate::moving::play((chat, id), clip, side, tapped)?;
        place.try_into().ok()
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (chat, id, clip, side, tapped);
        None
    }
}

/// Стікера не видно: місце вільне одразу. `keep` — до нього ще можуть погортати; у чаті, де
/// повідомлення стираються самі, — ніколи.
#[frb(sync)]
pub fn stop_sticker(chat: i64, id: i64, keep: bool) {
    #[cfg(target_os = "linux")]
    crate::moving::stop(chat, id, keep);
    #[cfg(not(target_os = "linux"))]
    let _ = (chat, id, keep);
}

/// Як показувати відео.
#[derive(Clone, Copy)]
pub struct FilmHow {
    /// Від якого місця, мілісекунд.
    pub from: u32,
    /// Зі звуком: інше тоді замовкає.
    pub loud: bool,
    /// Довша сторона кадру в пікселях.
    pub side: u16,
    /// Як у [`play_sticker`]; зі звуком — завжди так.
    pub tapped: bool,
    /// На анімацію не діє.
    pub speed: VoiceSpeed,
    /// У відсотках.
    pub volume: u8,
}

/// Показувати відео. `instead` — замість показу, який уже на екрані: місце й останній кадр
/// лишаються, доки не прийде новий.
/// Порожнє — показується вже найбільша кількість. Відповідь — `film`.
#[frb(sync)]
pub fn play_film(chat: i64, id: i64, how: FilmHow, instead: Option<u32>) -> Option<FilmTake> {
    #[cfg(target_os = "linux")]
    {
        let asked = crate::films::Asked {
            chat,
            id,
            from: how.from,
            loud: how.loud,
            side: how.side,
            tapped: how.tapped,
            speed: speed_of(how.speed),
            volume: how.volume,
        };
        let (take, place) = crate::films::play(asked, instead)?;
        let place = place.try_into().ok()?;
        Some(FilmTake { take, place })
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (chat, id, how, instead);
        None
    }
}

/// Спинити відео, лишивши кадр. Повертає місце, від якого грати далі ([`play_film`] з `instead`).
#[frb(sync)]
pub fn pause_film(take: u32) -> Option<u32> {
    #[cfg(target_os = "linux")]
    return crate::films::pause(take);
    #[cfg(not(target_os = "linux"))]
    {
        let _ = take;
        None
    }
}

/// Відео більше не видно: місце вільне одразу.
#[frb(sync)]
pub fn stop_film(take: u32) {
    #[cfg(target_os = "linux")]
    crate::films::stop(take);
    #[cfg(not(target_os = "linux"))]
    let _ = take;
}

/// На якому місці відео зараз, мілісекунд.
#[frb(sync)]
pub fn film_at(take: u32) -> Option<u32> {
    #[cfg(target_os = "linux")]
    return crate::films::at(take);
    #[cfg(not(target_os = "linux"))]
    {
        let _ = take;
        None
    }
}

/// Грати голосове від місця `from`, мілісекунд. Те, що грало, замовкає. Відповідь — `voice`.
#[frb(sync)]
pub fn play_voice(chat: i64, id: i64, from: u32, speed: VoiceSpeed) {
    play(kg_ipc::PlayAsk::Voice {
        chat,
        id,
        from,
        speed: speed_of(speed),
    });
}

const fn speed_of(speed: VoiceSpeed) -> kg_ipc::Speed {
    match speed {
        VoiceSpeed::Usual => kg_ipc::Speed::Usual,
        VoiceSpeed::Fast => kg_ipc::Speed::Fast,
        VoiceSpeed::Double => kg_ipc::Speed::Double,
    }
}

/// Замовкнути; далі — [`play_voice`] від місця, яке назве `voice`.
#[frb(sync)]
pub fn stop_voice() {
    play(kg_ipc::PlayAsk::Stop);
}

/// Записувати голосове. Відповідь — `record`, раз на частку секунди.
#[frb(sync)]
pub fn record_voice() {
    play(kg_ipc::PlayAsk::Record);
}

/// Досить: надіслати записане. `once` — послухати його можна буде лише раз.
#[frb(sync)]
pub fn send_voice(chat: i64, reply: ReplySpot, once: bool) {
    let reply = reply.into();
    play(kg_ipc::PlayAsk::SendRecord { chat, reply, once });
}

/// Досить: забути записане.
#[frb(sync)]
pub fn drop_voice() {
    play(kg_ipc::PlayAsk::DropRecord);
}

fn play(ask: kg_ipc::PlayAsk) {
    send(&kg_ipc::ToCore::Play(ask));
}

/// Користувач щось зробив у вікні.
#[frb(sync)]
pub fn active() {
    send(&kg_ipc::ToCore::Active);
}

/// Вікно живе й показує розмову зі своєю камерою чи грає відео або голосове.
#[frb(sync)]
pub fn filming() {
    send(&kg_ipc::ToCore::Filming);
}

/// Вікно втратило фокус чи згорнуте.
#[frb(sync)]
pub fn blurred() {
    send(&kg_ipc::ToCore::Blurred);
}

/// До вікна повернувся фокус.
#[frb(sync)]
pub fn focused() {
    send(&kg_ipc::ToCore::Focused);
}

/// Подзвонити людині з чату `chat`; `video` — одразу з камерою. Відповідь — `call`, і далі щоразу,
/// як дзвінок зміниться.
#[frb(sync)]
pub fn dial(chat: i64, video: bool) {
    call(kg_ipc::CallAsk::Dial { chat, video });
}

/// Відповісти на дзвінок.
#[frb(sync)]
pub fn answer_call(video: bool) {
    call(kg_ipc::CallAsk::Answer { video });
}

/// Покласти слухавку чи відхилити.
#[frb(sync)]
pub fn hang_up() {
    call(kg_ipc::CallAsk::HangUp);
}

/// Увімкнути чи вимкнути свій мікрофон.
#[frb(sync)]
pub fn set_microphone(on: bool) {
    call(kg_ipc::CallAsk::Microphone(on));
}

/// Увімкнути чи вимкнути свою камеру.
#[frb(sync)]
pub fn set_camera(on: bool) {
    call(kg_ipc::CallAsk::Camera(on));
}

/// Чи можна з'єднуватись із контактами напряму. Відповідь — `call_direct`.
#[frb(sync)]
pub fn set_call_direct(on: bool) {
    call(kg_ipc::CallAsk::Direct(on));
}

/// Вибір теми.
#[derive(Clone, Copy)]
pub enum ThemeChoice {
    /// Як у системі.
    System,
    Light,
    Dark,
}

/// Вибрати тему. Відповідь — `theme`.
#[frb(sync)]
pub fn set_theme(theme: ThemeChoice) {
    let theme = match theme {
        ThemeChoice::System => kg_ipc::ThemeChoice::System,
        ThemeChoice::Light => kg_ipc::ThemeChoice::Light,
        ThemeChoice::Dark => kg_ipc::ThemeChoice::Dark,
    };
    look(kg_ipc::LookAsk::Theme(theme));
}

/// Чому діє саме цей дизайн: те саме, що `kg_ipc::DesignState`.
#[derive(Clone, Copy)]
pub enum DesignState {
    /// Його лишила людина.
    Kept,
    /// Він на пробі.
    Trial,
    /// З ним упало вікно: діє стандартний, доки людина не вирішить.
    Paused,
}

/// Чий це дизайн.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DesignKind {
    /// Вбудований стандартний.
    Standard,
    /// Вбудований контрастний.
    Contrast,
    /// Людини.
    Own,
}

/// Дизайн, який назвало ядро.
#[derive(Clone)]
pub struct DesignShown {
    /// Чому саме він.
    pub state: DesignState,
    /// Скільки ще триває проба, мс.
    pub left_ms: u32,
    /// Сам дизайн.
    pub design: DesignInfo,
}

/// Файл дизайну після перевірки.
#[derive(Clone)]
pub struct DesignInfo {
    /// Чий.
    pub kind: DesignKind,
    /// Назва, яку дав автор.
    pub name: String,
    /// Сам файл: його й застосовують.
    pub text: String,
    /// Перевірений дизайн числами (`kg_theme::encode`); порожньо — не прийнято або стандартний.
    pub cells: Vec<i32>,
    /// Зображення: номери — у числах.
    pub pictures: Vec<DesignPicture>,
    /// Помилки, а в прийнятого — попередження.
    pub problems: Vec<DesignProblem>,
    /// Що сказати нейронці про помилки.
    pub retry: String,
}

/// Зображення дизайну.
#[derive(Clone)]
pub struct DesignPicture {
    /// Ширина.
    pub width: u32,
    /// Висота.
    pub height: u32,
    /// RGBA, непрозорі.
    pub pixels: Vec<u8>,
}

/// Що не так у файлі.
#[derive(Clone)]
pub struct DesignProblem {
    /// Де: JSON Pointer; порожньо — весь файл.
    pub pointer: String,
    /// Рядок файла; 0 — не про місце.
    pub line: u32,
    /// Чого чекали.
    pub expected: String,
    /// Що там є.
    pub got: String,
}

/// Запит до нейронки з побажанням людини. Нікуди не йде: його копіює сама людина.
#[frb(sync)]
#[must_use]
pub fn design_prompt(wish: String) -> String {
    kg_theme::prompt(&wish)
}

/// Перевірити відповідь нейронки. Відповідь — `design_checked`.
#[frb(sync)]
pub fn check_design(answer: String) {
    #[cfg(target_os = "linux")]
    crate::designs::check(answer);
    #[cfg(not(target_os = "linux"))]
    drop(answer);
}

/// Вибрати файл дизайну. Відповідь — `design_checked` чи `design_not_picked`.
#[frb(sync)]
pub fn pick_design() {
    look(kg_ipc::LookAsk::Pick);
}

/// Показати дизайн на пробу; `false` — задовгий. Відповідь — `design`.
#[frb(sync)]
#[must_use]
pub fn try_design(text: String) -> bool {
    look(kg_ipc::LookAsk::Try(&text))
}

/// Лишити дизайн, що на пробі.
#[frb(sync)]
pub fn keep_design() {
    look(kg_ipc::LookAsk::Keep);
}

/// Повернути попередній, не чекаючи кінця проби.
#[frb(sync)]
pub fn drop_design() {
    look(kg_ipc::LookAsk::Back);
}

/// Стандартний дизайн замість будь-якого.
#[frb(sync)]
pub fn reset_design() {
    look(kg_ipc::LookAsk::Reset);
}

/// Вбудований контрастний дизайн.
#[frb(sync)]
pub fn use_contrast_design() {
    #[cfg(target_os = "linux")]
    crate::designs::use_contrast();
}

/// Кольори екрана блокування: ті самі для всіх профілів, і видно їх без пароля.
#[derive(Clone)]
pub struct LockLook {
    /// Запис, як він лежить на диску; порожній — стандартні.
    pub record: Vec<u8>,
    /// Готовий дизайн числами (`kg_theme::encode`); порожньо — стандартний.
    pub cells: Vec<i32>,
}

/// Запис кольорів дизайну `cells` для екрана блокування; порожній — вони й так стандартні. `dark` —
/// яку тему тримає людина; `null` — як у системі.
#[frb(sync)]
#[must_use]
pub fn lock_colors(cells: Vec<i32>, dark: Option<bool>) -> Vec<u8> {
    kg_theme::lock_colors(&cells, dark)
}

/// Показувати на екрані блокування ці кольори; порожній запис — стандартні. Відповідь — `lock_look`.
#[frb(sync)]
pub fn set_lock_look(record: Vec<u8>) {
    look(kg_ipc::LookAsk::Lock(&record));
}

fn look(ask: kg_ipc::LookAsk<'_>) -> bool {
    send(&kg_ipc::ToCore::Look(ask))
}

fn call(ask: kg_ipc::CallAsk) {
    send(&kg_ipc::ToCore::Call(ask));
}

/// Змінити пароль профілю. Відповідь на це й далі до [`create_hidden`] — `guard_done` чи
/// `guard_refused`; `false` — як у [`create`].
#[frb(sync)]
pub fn change_password(current: String, fresh: String) -> bool {
    guard(kg_ipc::GuardAsk::ChangePassword {
        current: &current,
        new: &fresh,
    })
}

/// Додати пароль-примус. `log_out` — ще й вийти з акаунта на сервері, `end_others` — завершити там
/// решту сесій.
#[frb(sync)]
pub fn add_duress(log_out: bool, end_others: bool, current: String, fresh: String) -> bool {
    guard(kg_ipc::GuardAsk::AddDuress {
        log_out,
        end_others,
        current: &current,
        new: &fresh,
    })
}

/// Прибрати всі паролі-примуси.
#[frb(sync)]
pub fn remove_duress(current: String) -> bool {
    guard(kg_ipc::GuardAsk::RemoveDuress { current: &current })
}

/// Створити прихований профіль.
#[frb(sync)]
pub fn create_hidden(current: String, fresh: String) -> bool {
    guard(kg_ipc::GuardAsk::CreateHidden {
        current: &current,
        new: &fresh,
    })
}

/// Увійти в резервний акаунт. Відповідь — `guard_done` і `switched` чи `guard_refused`.
#[frb(sync)]
pub fn enter_reserve(current: String) -> bool {
    guard(kg_ipc::GuardAsk::Reserve { current: &current })
}

/// Показати інший акаунт. Відповідь — завжди `switched`.
#[frb(sync)]
pub fn switch_account(slot: u8) {
    guard(kg_ipc::GuardAsk::Switch(slot));
}

/// Увійти ще в один акаунт. Відповідь — `switched` чи `account_notice`.
#[frb(sync)]
pub fn add_account() {
    guard(kg_ipc::GuardAsk::AddAccount);
}

/// Відповідь на кожне `switched`: попереднього акаунта на екрані вже немає.
#[frb(sync)]
pub fn account_arrived() {
    guard(kg_ipc::GuardAsk::Arrived);
}

/// Після скількох невдалих спроб стирати все; 0 — ніколи. Відповідь — `erases_after`; послабити
/// межу можна лише з поточним паролем, і тоді відповідь — `guard_done` чи `guard_refused`.
#[frb(sync)]
pub fn erase_after(times: u8, current: String) -> bool {
    guard(kg_ipc::GuardAsk::EraseAfter {
        times,
        current: &current,
    })
}

/// Форму, у якій набирали пароль, закрито. Ядро замінить цей процес свіжим.
#[frb(sync)]
pub fn leave_password() {
    guard(kg_ipc::GuardAsk::Left);
}

/// З'єднуватись через проксі з цього посилання. Відповідь на це й далі — `proxy`; `false` —
/// задовге: ядро його не отримало.
#[frb(sync)]
pub fn set_proxy(link: String) -> bool {
    system(kg_ipc::SystemAsk::SetProxy(&link))
}

/// Увімкнути чи вимкнути записаний проксі.
#[frb(sync)]
pub fn use_proxy(on: bool) {
    system(kg_ipc::SystemAsk::UseProxy(on));
}

/// Забути проксі.
#[frb(sync)]
pub fn forget_proxy() {
    system(kg_ipc::SystemAsk::ForgetProxy);
}

/// Звільнити в чипі місця сховищ Kilogram. Лише екран створення. `places` — скільки їх було на
/// екрані, коли людина погодилась. Відповідь — `chip`.
#[frb(sync)]
pub fn free_chip(places: u32) {
    system(kg_ipc::SystemAsk::FreeChip { places });
}

/// Які сповіщення показувати. Відповідь — `notify`.
#[frb(sync)]
pub fn set_notify(mode: NotifyMode) {
    let mode = match mode {
        NotifyMode::Off => kg_ipc::Notify::Off,
        NotifyMode::Plain => kg_ipc::Notify::Plain,
        NotifyMode::Names => kg_ipc::Notify::Names,
    };
    system(kg_ipc::SystemAsk::Notify(mode));
}

/// Чи забирати фото, відео, стікери й голосові, на які людина ще не натискала. Відповідь —
/// `autoload`.
#[frb(sync)]
pub fn set_autoload(on: bool) {
    system(kg_ipc::SystemAsk::Autoload(on));
}

/// Показати приватність акаунта. Відповідь на це й далі — `privacy`.
#[frb(sync)]
pub fn show_privacy() {
    system(kg_ipc::SystemAsk::Privacy);
}

/// Хто бачить, коли людина востаннє була в мережі.
#[frb(sync)]
pub fn set_last_seen(by: LastSeenBy) {
    let by = match by {
        LastSeenBy::Everybody => kg_ipc::LastSeen::Everybody,
        LastSeenBy::Contacts => kg_ipc::LastSeen::Contacts,
        LastSeenBy::Nobody => kg_ipc::LastSeen::Nobody,
    };
    system(kg_ipc::SystemAsk::LastSeen(by));
}

/// Чи ховати час прочитання.
#[frb(sync)]
pub fn hide_read(hide: bool) {
    system(kg_ipc::SystemAsk::HideRead(hide));
}

/// Показати пристрої. Відповідь на це й далі — `devices` чи `device_refused`.
#[frb(sync)]
pub fn show_devices() {
    guard(kg_ipc::GuardAsk::Devices);
}

/// Завершити сесію пристрою.
#[frb(sync)]
pub fn end_device(id: i64) {
    guard(kg_ipc::GuardAsk::EndDevice(id));
}

/// Завершити всі сесії, крім цієї.
#[frb(sync)]
pub fn end_other_devices() {
    guard(kg_ipc::GuardAsk::EndOthers);
}

/// Новий вхід — це я.
#[frb(sync)]
pub fn confirm_device(id: i64) {
    guard(kg_ipc::GuardAsk::ConfirmDevice(id));
}

/// Про хмарний пароль нагадати пізніше. Відповідь — `two_factor`.
#[frb(sync)]
pub fn remind_later() {
    guard(kg_ipc::GuardAsk::RemindLater);
}

fn guard(ask: kg_ipc::GuardAsk<'_>) -> bool {
    send(&kg_ipc::ToCore::Guard(ask))
}

fn system(ask: kg_ipc::SystemAsk<'_>) -> bool {
    send(&kg_ipc::ToCore::System(ask))
}

/// Заблокувати зараз.
#[frb(sync)]
pub fn lock() {
    send(&kg_ipc::ToCore::Lock);
}

/// Вікно закрито.
#[frb(sync)]
pub fn bye() {
    send(&kg_ipc::ToCore::Bye);
}

/// Записати нотатку живої перевірки. У збірці без `dev` — нічого.
#[frb(sync)]
pub fn put_note(text: String) {
    #[cfg(feature = "dev")]
    send(&kg_ipc::ToCore::PutNote(&text));
    #[cfg(not(feature = "dev"))]
    drop(text);
}

fn file(ask: kg_ipc::FileAsk<'_>) -> bool {
    send(&kg_ipc::ToCore::File(ask))
}

fn send(message: &kg_ipc::ToCore<'_>) -> bool {
    #[cfg(target_os = "linux")]
    return crate::client::send(message);
    #[cfg(not(target_os = "linux"))]
    message.frame().is_ok()
}
