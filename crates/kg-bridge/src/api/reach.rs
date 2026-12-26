//! Кнопки ботів, картки посилань, місця й контакти, inline-боти, коментарі, «Збережене», запрошення
//! й точний пошук: типи й команди для Dart.
//!
//! Адреси кнопки чи картки UI не бачить і назад не каже: лише номер того, що ядро йому показало
//! (`ARCHITECTURE.md` §1.18).

use flutter_rust_bridge::frb;

use super::act::ReplySpot;
use super::duty::{ReactionMarkInfo, TrustKind};
use super::talk::SearchFilter;
use super::{ChatKind, MediaKind, send};

/// Новина: заповнено рівно одне поле.
#[derive(Clone)]
pub struct ReachInfo {
    /// Клавіатура бота змінилась.
    pub board: Option<BoardInfo>,
    /// Команди ботів чату.
    pub commands: Option<CommandListInfo>,
    /// Відповідь на натиснуту кнопку.
    pub pressed: Option<PressedInfo>,
    /// Знайдене ботом.
    pub inline: Option<InlineListInfo>,
    /// Підказки.
    pub hints: Option<HintListInfo>,
    /// Запрошення до чату.
    pub join: Option<JoinInfo>,
    /// Розмови й теги «Збереженого».
    pub saved: Option<SavedListInfo>,
}

/// Те саме, що `kg_ipc::KeyKind`: що робить кнопка: за цим екран малює значок і знає, чи чекати на бота.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyKind {
    /// Надсилає свій напис.
    Text,
    /// Відповідає бот.
    Data,
    /// Відкриває адресу.
    Url,
    /// Входить на сайт від імені людини.
    Login,
    /// Вставляє запит до бота.
    Inline,
    /// Просить телефон.
    Phone,
    /// Просить місце.
    Place,
    /// Просить опитування.
    Poll,
    /// Просить вибрати людину чи чат.
    Peer,
    /// Копіює.
    Copy,
    /// Відкриває людину.
    Person,
    /// Міні-застосунок.
    App,
    /// Оплата.
    Pay,
    /// Гра.
    Game,
    /// Вимкнена ботом або така, якої ми не знаємо.
    Off,
}

/// Те саме, що `kg_ipc::KeyLook`: якого кольору кнопку просить бот.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyLook {
    /// Звичайна.
    Plain,
    /// Головна.
    Primary,
    /// Небезпечна.
    Danger,
    /// Згода.
    Success,
}

/// Те саме, що `kg_ipc::KeyInfo`: кнопка бота.
#[derive(Clone)]
pub struct KeyInfo {
    /// Напис.
    pub text: String,
    /// Що вона робить.
    pub kind: KeyKind,
    /// Якого вона кольору.
    pub look: KeyLook,
}

/// Ряд кнопок.
#[derive(Clone)]
pub struct KeyRow {
    /// Зліва направо.
    pub keys: Vec<KeyInfo>,
}

/// Те саме, що `kg_ipc::WebCard`: картка посилання.
#[derive(Clone)]
pub struct WebCardInfo {
    /// Назва сайту.
    pub site: String,
    /// Заголовок.
    pub title: String,
    /// Опис.
    pub text: String,
    /// Адреса, як її показує сервер.
    pub url: String,
    /// Картинка — на всю ширину, а не збоку.
    pub large: bool,
    /// Скільки триває відео за посиланням, секунд; 0 — не відео.
    pub seconds: u32,
}

/// Те саме, що `kg_ipc::PlaceInfo`: точка на карті, мільйонні частки градуса.
#[derive(Clone, PartialEq, Eq)]
pub struct GeoInfo {
    /// Широта.
    pub lat: i32,
    /// Довгота.
    pub long: i32,
    /// Назва; порожня — просто точка.
    pub title: String,
    /// Адреса.
    pub address: String,
    /// До якого часу місце рухається, Unix; 0 — стоїть.
    pub until: i32,
}

/// Те саме, що `kg_ipc::ContactInfo`.
#[derive(Clone)]
pub struct ContactInfo {
    /// Ім'я.
    pub name: String,
    /// Телефон, як його прислали.
    pub phone: String,
    /// Людина в Telegram; 0 — такої немає.
    pub user: i64,
    /// Вона вже в контактах.
    pub known: bool,
}

/// Те саме, що `kg_ipc::CommentsInfo`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommentsInfo {
    /// Скільки їх.
    pub count: u32,
    /// Є новіші за прочитані.
    pub fresh: bool,
}

/// Те саме, що `kg_ipc::DeedKind`: що сталось у службовому повідомленні: те, чого вид вмісту сам не каже.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeedKind {
    /// Додали названих.
    Added,
    /// Прибрали названого.
    Removed,
    /// Прийшов за посиланням.
    ByLink,
    /// Прийшов, бо заявку схвалили.
    ByRequest,
    /// Група стала супергрупою.
    Grown,
    /// Прибрали фото.
    PhotoGone,
    /// Історію очищено.
    Cleared,
    /// Набрав у грі стільки очок.
    Score,
    /// Оплата; текст — сума.
    Paid,
    /// Оплату повернуто; текст — сума.
    Refunded,
    /// Дозволив боту писати; текст — сайт чи застосунок.
    BotAllowed,
    /// Людина тепер у Telegram.
    SignedUp,
    /// Двоє зблизились; число — метри.
    Near,
    /// Почався дзвінок у групі.
    TalkBegan,
    /// Скінчився; число — секунди.
    TalkEnded,
    /// Покликали до нього.
    TalkInvite,
    /// Заплановано; число — коли, Unix.
    TalkPlanned,
    /// Тема чату; текст — емодзі.
    Theme,
    /// Тему прибрано.
    ThemeGone,
    /// Шпалери.
    Wall,
    /// Боту передано дані; текст — кнопка.
    AppData,
    /// Подарунок: Premium; число — днів.
    Premium,
    /// Тему групи створено.
    TopicMade,
    /// Перейменовано.
    TopicNamed,
    /// Значок теми змінено.
    TopicIcon,
    /// Тему закрито.
    TopicClosed,
    /// Відкрито знову.
    TopicOpened,
    /// Схована.
    TopicHidden,
    /// Показана знову.
    TopicShown,
    /// Пропонує фото профілю.
    PhotoOffer,
    /// Поділився з ботом людьми чи чатами; число — скількома.
    Shared,
    /// Розіграш почався.
    Giveaway,
    /// Розіграш скінчився; число — переможців.
    Winners,
    /// Підсилив групу; число — скільки разів.
    Boost,
    /// Подарунок: зірки; число — скільки.
    Stars,
    /// Подарунок.
    Gift,
    /// Скільки коштує написати; число — зірок, 0 — нічого.
    Price,
    /// Виконано пунктів; число — скільки.
    TodoDone,
    /// Пункт знову не виконано.
    TodoUndone,
    /// Додано пунктів; число — скільки.
    TodoMore,
    /// Запропонований допис прийнято.
    PostTaken,
    /// Відхилено; текст — чому.
    PostRefused,
    /// Нагадує вписати день народження.
    Birthday,
    /// Група матиме нового власника.
    OwnerSoon,
    /// Має.
    Owner,
    /// До опитування додано відповідь; текст — яку.
    AnswerMore,
    /// Прибрано.
    AnswerGone,
    /// Створено бота.
    BotMade,
    /// Бота додано.
    BotAdded,
    /// Дзвінок удвох; число — секунди.
    Call,
    /// Не відповіли.
    CallMissed,
    /// Відхилили.
    CallRefused,
    /// Таймер; число — секунди, 0 — вимкнено.
    Timer,
    /// Сказане ботом чи Telegram, як воно є.
    Said,
    /// Зробив знімок екрана.
    Screenshot,
    /// Передав боту документи з Telegram Passport.
    Documents,
    /// Операція з гаманцем.
    Wallet,
    /// Пропозиція щодо подарунка.
    GiftOffer,
    /// Група перейшла до іншої спільноти.
    Community,
    /// Прийшов через спільноту.
    ViaCommunity,
    /// Написав без плати, хоч вона тут є.
    Free,
}

/// Те саме, що `kg_ipc::DeedInfo`: подробиці службового повідомлення.
#[derive(Clone)]
pub struct DeedInfo {
    /// Що сталось.
    pub kind: DeedKind,
    /// Число: скільки чи коли.
    pub number: i64,
    /// Слова.
    pub text: String,
    /// Кого стосується, окрім автора.
    pub names: Vec<String>,
}

/// Те саме, що `kg_ipc::MessageReach`: те, що є лише в декотрих повідомлень.
#[derive(Clone)]
pub struct MessageReach {
    /// Кнопки під повідомленням.
    pub keys: Vec<KeyRow>,
    /// Картка посилання.
    pub card: Option<WebCardInfo>,
    /// Місце.
    pub spot: Option<GeoInfo>,
    /// Контакт.
    pub contact: Option<ContactInfo>,
    /// Коментарі до допису.
    pub comments: Option<CommentsInfo>,
    /// Що сталось.
    pub deed: Option<DeedInfo>,
    /// Бот, через якого це надіслано; порожнє — сам.
    pub via: String,
}

/// Те саме, що `kg_ipc::BoardInfo`: клавіатура бота замість звичайної.
#[expect(
    clippy::struct_excessive_bools,
    reason = "Dart читає кожне окремо, а зашифрованих бітів йому не треба"
)]
#[derive(Clone)]
pub struct BoardInfo {
    /// Чат.
    pub chat: i64,
    /// Тема; 0 — чат увесь.
    pub topic: i32,
    /// Повідомлення, яке її принесло; 0 — клавіатури немає.
    pub id: i64,
    /// Ховається після першого натискання.
    pub once: bool,
    /// Завжди розгорнута.
    pub fixed: bool,
    /// Невисокі кнопки.
    pub small: bool,
    /// Бот чекає на відповідь саме на це повідомлення.
    pub reply: bool,
    /// Нею вже скористались.
    pub used: bool,
    /// Що написати в порожньому полі.
    pub hint: String,
    /// Кнопки; порожньо — бот лише чекає на відповідь.
    pub keys: Vec<KeyRow>,
}

/// Те саме, що `kg_ipc::CommandInfo`.
#[derive(Clone)]
pub struct CommandInfo {
    /// Без косої риски.
    pub command: String,
    /// Що вона робить.
    pub about: String,
    /// @ім'я бота без знаку: у групі ботів буває кілька.
    pub bot: String,
}

/// Те саме, що `kg_ipc::MenuKind`: що відкриває кнопка меню біля поля.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuKind {
    /// Меню немає.
    None,
    /// Перелік команд.
    Commands,
    /// Міні-застосунок.
    App,
}

/// Те саме, що `kg_ipc::CommandList`.
#[derive(Clone)]
pub struct CommandListInfo {
    /// Чат.
    pub chat: i64,
    /// Кнопка меню.
    pub menu: MenuKind,
    /// Команди.
    pub commands: Vec<CommandInfo>,
}

/// Вид `kg_ipc::PressStep`: чим скінчилось натискання.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PressStep {
    /// Бот відповів, казати нічого.
    Done,
    /// Коротке слово бота: `text`.
    Toast,
    /// Те саме, але треба, щоб людина прочитала.
    Alert,
    /// Цього ще не вміємо: `later`.
    Later,
    /// Бот не відповів або сервер відмовив.
    Failed,
    /// Бот `bot` просить телефон: спитати людину.
    AskPhone,
    /// Бот просить місце.
    AskPlace,
    /// Сайт `text` просить увійти.
    AskLogin,
    /// Скопіювати `text`.
    Copy,
    /// Вставити `text` у поле.
    Fill,
    /// Скласти опитування.
    Poll,
    /// Вибрати, ким поділитись із ботом: `whom`.
    AskPeer,
}

/// Те саме, що `kg_ipc::PeerWanted`: кого просить бот.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeerWanted {
    /// Людину чи бота.
    Person,
    /// Групу.
    Group,
    /// Канал.
    Channel,
}

/// Те саме, що `kg_ipc::Pressed`: відповідь на натиснуту кнопку.
#[derive(Clone)]
pub struct PressedInfo {
    /// Чат.
    pub chat: i64,
    /// Повідомлення з кнопкою.
    pub id: i64,
    /// Котра кнопка.
    pub key: u16,
    /// Чим скінчилось.
    pub step: PressStep,
    /// Слова кроку: що сказав бот, що скопіювати чи вставити, на який сайт увійти.
    pub text: String,
    /// Хто отримає те, про що питаємо.
    pub bot: String,
    /// Чого не вміємо.
    pub later: Option<KeyKind>,
    /// Кого вибрати.
    pub whom: Option<PeerWanted>,
    /// Вставити — у чат, який людина ще вибере.
    pub choose: bool,
    /// Бот хоче писати.
    pub write: bool,
    /// Сайт хоче телефон.
    pub phone: bool,
    /// Опитування мусить бути вікториною; `None` — вирішує людина.
    pub quiz: Option<bool>,
}

/// На що погодилась людина, натискаючи кнопку: `kg_ipc::consent`.
#[expect(
    clippy::struct_excessive_bools,
    reason = "кожна згода окрема, і складати їх в одну не можна"
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PressConsent {
    /// Прочитала й погодилась.
    pub sure: bool,
    /// Дозволяє боту писати.
    pub write: bool,
    /// Дає сайту свій телефон.
    pub phone: bool,
    /// Відкрити сайт, але не входити.
    pub plain: bool,
}

/// Те саме, що `kg_ipc::Thing`: що відкрити в повідомленні.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThingKind {
    /// Посилання картки.
    Card,
    /// Місце — на карті в браузері.
    Place,
    /// Додати контакт до своїх.
    Contact,
    /// Коментарі до допису.
    Comments,
}

/// Те саме, що `kg_ipc::InlineStep`: на чому стоїть запит до бота.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InlineStep {
    /// Такого бота немає або питати його нічого: місце для знайденого сховати.
    None,
    /// Перший запит до цього бота: спершу сказати людині, що він побачить набране.
    Ask,
    /// Питаємо.
    Loading,
    /// Відповів.
    Ready,
    /// Не відповів.
    Failed,
}

/// Те саме, що `kg_ipc::InlineItem`: одне зі знайденого ботом.
#[derive(Clone)]
pub struct InlineItemInfo {
    /// Заголовок.
    pub title: String,
    /// Опис.
    pub about: String,
    /// Номер картинки серед документів панелі; 0 — її немає.
    pub doc: i64,
    /// Чим вона є для екрана.
    pub kind: MediaKind,
    /// Ширина; 0 — невідома.
    pub width: u32,
    /// Висота; 0 — невідома.
    pub height: u32,
    /// Скільки триває, секунд; 0 — не триває.
    pub seconds: u32,
    /// Мініатюра: ширина; 0 — її немає.
    pub tiny_width: u32,
    /// Мініатюра: висота.
    pub tiny_height: u32,
    /// Мініатюра: пікселі RGBA.
    pub tiny: Vec<u8>,
}

/// Те саме, що `kg_ipc::InlineList`: відповідь бота на набране.
#[derive(Clone)]
pub struct InlineListInfo {
    /// Номер запиту.
    pub number: u32,
    /// На чому він стоїть.
    pub step: InlineStep,
    /// Як звуть бота.
    pub bot: String,
    /// Що він підказує написати.
    pub hint: String,
    /// Показати сіткою, а не рядками.
    pub gallery: bool,
    /// Перша частина: попереднє забути.
    pub start: bool,
    /// Є ще.
    pub more: bool,
    /// Кнопка над знайденим; порожня — її немає.
    pub button: String,
    /// Саме воно.
    pub items: Vec<InlineItemInfo>,
}

/// Те саме, що `kg_ipc::InlineAct`: що зробити зі знайденим ботом.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InlineAct {
    /// Наступна частина.
    More,
    /// Людина знає, що бот бачить набране: можна питати. Лише після [`InlineStep::Ask`].
    Trust,
    /// Натиснуто кнопку над знайденим: перейти до бота.
    Button,
}

/// Те саме, що `kg_ipc::HintKind`: що підказувати.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HintKind {
    /// Учасників чату.
    People,
    /// Хештеги, які людина писала сама.
    Tags,
    /// Ботів, якими вже користувались у полі.
    Bots,
}

/// Те саме, що `kg_ipc::Hint`.
#[derive(Clone)]
pub struct HintInfo {
    /// Людина чи бот; 0 — це слово.
    pub chat: i64,
    /// Ім'я чи хештег без знаку.
    pub title: String,
    /// @ім'я без знаку; порожнє — немає, тоді згадка несе номер.
    pub name: String,
    /// Номер фото; 0 — немає.
    pub photo: i64,
}

/// Підказки.
#[derive(Clone)]
pub struct HintListInfo {
    /// Номер запиту.
    pub number: u32,
    /// Самі вони, від найдоречнішої.
    pub hints: Vec<HintInfo>,
}

/// Те саме, що `kg_ipc::JoinStep`: на чому стоїть запрошення.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinStep {
    /// Ось що це за чат: спитати людину.
    Ask,
    /// Заявку надіслано: пускає адміністратор.
    Requested,
    /// Запрошення більше не діє.
    Expired,
    /// Забагато чатів чи учасників.
    Full,
    /// Сервер просить зачекати чи не відповів.
    Failed,
    /// Спершу бот чату хоче показати своє вікно, а цього ще не вміємо.
    Later,
    /// Туди пускають лише за оплату, а цього ще не вміємо.
    Paid,
}

/// Те саме, що `kg_ipc::JoinInfo`: чат, куди кличе посилання.
#[derive(Clone)]
pub struct JoinInfo {
    /// Номер: з ним UI відповідає.
    pub number: u32,
    /// На чому воно стоїть.
    pub step: JoinStep,
    /// Назва.
    pub title: String,
    /// Опис.
    pub about: String,
    /// Це канал, а не група.
    pub channel: bool,
    /// Скільки в ньому людей.
    pub members: u32,
    /// Кого з них людина знає.
    pub names: Vec<String>,
    /// Приєднатись — це лише подати заявку.
    pub request: bool,
    /// Що про нього каже Telegram.
    pub trust: TrustKind,
}

/// Те саме, що `kg_ipc::SavedTag`.
#[derive(Clone)]
pub struct SavedTagInfo {
    /// Чим позначено.
    pub mark: ReactionMarkInfo,
    /// Як його назвала людина.
    pub title: String,
    /// Скільки повідомлень із ним.
    pub count: u32,
}

/// Те саме, що `kg_ipc::SavedChat`: усе, що збережено з одного чату.
#[derive(Clone)]
pub struct SavedChatInfo {
    /// Тема, якою її відкрити.
    pub topic: i32,
    /// Звідки збережено.
    pub from: i64,
    /// З ким той чат.
    pub kind: ChatKind,
    /// Його назва.
    pub title: String,
    /// Номер фото; 0 — немає.
    pub photo: i64,
    /// Закріплена.
    pub pinned: bool,
    /// Коли збережено останнє, Unix.
    pub date: i32,
    /// Уривок останнього.
    pub text: String,
}

/// Те саме, що `kg_ipc::SavedList`.
#[derive(Clone)]
pub struct SavedListInfo {
    /// Сам чат «Збережене».
    pub chat: i64,
    /// Ще питаємо сервер.
    pub loading: bool,
    /// Чи вміє сервер шукати за тегом: без Premium — ні.
    pub premium: bool,
    /// Теги.
    pub tags: Vec<SavedTagInfo>,
    /// Розмови, від закріплених і новіших.
    pub chats: Vec<SavedChatInfo>,
}

/// Межі точного пошуку: `kg_ipc::Quest` без слів.
#[derive(Clone)]
pub struct QuestInfo {
    /// Де; 0 — усюди.
    pub chat: i64,
    /// Тема; 0 — весь чат.
    pub topic: i32,
    /// Що.
    pub filter: SearchFilter,
    /// Чиї повідомлення; 0 — усіх.
    pub from: i64,
    /// Не раніше, Unix; 0 — без межі.
    pub since: i32,
    /// Раніше за це, Unix; 0 — без межі.
    pub until: i32,
    /// Серед відкритих дописів усього Telegram: запит — хештег.
    pub public: bool,
    /// З цим тегом у «Збереженому».
    pub tag: Option<ReactionMarkInfo>,
}

/// Натиснути кнопку бота: під повідомленням `id` чи на клавіатурі, яку воно принесло. Відповідь —
/// `reach.pressed` або `duty.link`.
#[frb(sync)]
pub fn press_key(chat: i64, id: i64, key: u16, consent: PressConsent) {
    use kg_ipc::consent as bits;
    let all = [
        (consent.sure, bits::SURE),
        (consent.write, bits::WRITE),
        (consent.phone, bits::PHONE),
        (consent.plain, bits::PLAIN),
    ];
    let on = all.into_iter().filter(|(on, _)| *on);
    let how = on.fold(0, |how, (_, bit)| how | bit);
    reach(kg_ipc::ReachAsk::Press { chat, id, key, how });
}

/// Дати боту свій телефон: лише після [`PressStep::AskPhone`] і згоди людини.
#[frb(sync)]
pub fn give_phone(chat: i64, id: i64, key: u16) {
    give(chat, id, key, kg_ipc::Gift::Phone);
}

/// Дати боту місце, яке назвала людина.
#[frb(sync)]
pub fn give_spot(chat: i64, id: i64, key: u16, lat: i32, long: i32) {
    give(chat, id, key, kg_ipc::Gift::Place(lat, long));
}

/// Поділитись із ботом людиною чи чатом.
#[frb(sync)]
pub fn give_peer(chat: i64, id: i64, key: u16, peer: i64) {
    give(chat, id, key, kg_ipc::Gift::Peer(peer));
}

/// Відкрити те, що є в повідомленні: картку, карту, коментарі — чи додати контакт.
#[frb(sync)]
pub fn open_thing(chat: i64, id: i64, what: ThingKind, sure: bool) {
    let what = match what {
        ThingKind::Card => kg_ipc::Thing::Card,
        ThingKind::Place => kg_ipc::Thing::Place,
        ThingKind::Contact => kg_ipc::Thing::Contact,
        ThingKind::Comments => kg_ipc::Thing::Comments,
    };
    reach(kg_ipc::ReachAsk::Open {
        chat,
        id,
        what,
        sure,
    });
}

/// У полі набрано «@бот запит»; порожнє — вже ні. Відповідь — `reach.inline`. `false` — задовге.
#[frb(sync)]
pub fn ask_inline(number: u32, chat: i64, text: String) -> bool {
    let text = &text;
    reach(kg_ipc::ReachAsk::Inline { number, chat, text })
}

/// Про показане знайдене: ще, згода чи кнопка над ним.
#[frb(sync)]
pub fn act_inline(number: u32, act: InlineAct) {
    let act = match act {
        InlineAct::More => kg_ipc::InlineAct::More,
        InlineAct::Trust => kg_ipc::InlineAct::Trust,
        InlineAct::Button => kg_ipc::InlineAct::Button,
    };
    reach(kg_ipc::ReachAsk::InlineAct { number, act });
}

/// Надіслати знайдене ботом: котре, від нуля.
#[frb(sync)]
pub fn pick_inline(number: u32, item: u16, chat: i64, topic: i32, reply: ReplySpot, quiet: bool) {
    reach(kg_ipc::ReachAsk::Pick {
        number,
        item,
        chat,
        topic,
        reply: reply.into(),
        quiet,
    });
}

/// Підказати, що дописати: `text` — початок слова без знаку перед ним. Відповідь — `reach.hints`.
#[frb(sync)]
pub fn ask_hints(number: u32, chat: i64, topic: i32, what: HintKind, text: String) -> bool {
    reach(kg_ipc::ReachAsk::Hint {
        number,
        chat,
        topic,
        what: match what {
            HintKind::People => kg_ipc::HintKind::People,
            HintKind::Tags => kg_ipc::HintKind::Tags,
            HintKind::Bots => kg_ipc::HintKind::Bots,
        },
        text: &text,
    })
}

/// Надіслати місце. Відповідь — `duty.posted` із цим номером.
#[frb(sync)]
pub fn send_spot(number: u32, chat: i64, topic: i32, reply: ReplySpot, lat: i32, long: i32) {
    say(number, (chat, topic), reply, kg_ipc::Said::Place(lat, long));
}

/// Надіслати людину зі своїх контактів; 0 — себе. Відповідь — так само.
#[frb(sync)]
pub fn send_contact(number: u32, chat: i64, topic: i32, reply: ReplySpot, user: i64) {
    say(number, (chat, topic), reply, kg_ipc::Said::Contact(user));
}

/// Показувати групу з темами одним чатом чи темами.
#[frb(sync)]
pub fn show_forum_flat(chat: i64, on: bool) {
    let act = kg_ipc::ForumAct::Flat(on);
    reach(kg_ipc::ReachAsk::Forum { chat, act });
}

/// Закріплені теми в новому порядку, від верхньої. `false` — їх забагато.
#[frb(sync)]
pub fn order_topics(chat: i64, topics: Vec<i32>) -> bool {
    let topics: Vec<i64> = topics.into_iter().map(i64::from).collect();
    let topics = kg_ipc::Numbers::pack(&topics);
    kg_ipc::Numbers::new(&topics).is_ok_and(|topics| {
        let act = kg_ipc::ForumAct::Order(topics);
        reach(kg_ipc::ReachAsk::Forum { chat, act })
    })
}

/// Чи видно розмови й теги «Збереженого». Відповідь — `reach.saved`.
#[frb(sync)]
pub fn show_saved(on: bool) {
    reach(kg_ipc::ReachAsk::Saved(on));
}

/// Відповідь на запрошення [`JoinInfo::number`]: приєднатись чи ні.
#[frb(sync)]
pub fn answer_join(number: u32, yes: bool) {
    reach(kg_ipc::ReachAsk::Join { number, yes });
}

/// Точний пошук: людина, дні, тег чи відкриті дописи. Відповідь — `talk.found`. `false` — запит
/// задовгий.
#[frb(sync)]
pub fn find_messages(number: u32, quest: QuestInfo, query: String) -> bool {
    let tag = quest.tag.as_ref().map(|mark| {
        if mark.custom == 0 {
            kg_ipc::Reacting::Emoji(&mark.emoji)
        } else {
            kg_ipc::Reacting::Custom(mark.custom)
        }
    });
    reach(kg_ipc::ReachAsk::Find(kg_ipc::Quest {
        search: number,
        chat: quest.chat,
        topic: quest.topic,
        filter: super::talk::filter(quest.filter),
        from: quest.from,
        since: quest.since,
        until: quest.until,
        public: quest.public,
        tag,
        query: &query,
    }))
}

/// Точка з набраного чи вставленого: координати або посилання карт. `None` — її там немає.
#[frb(sync)]
#[must_use]
pub fn read_spot(text: String) -> Option<GeoInfo> {
    let (lat, long) = kg_ipc::read_spot(&text)?;
    Some(GeoInfo {
        lat,
        long,
        title: String::new(),
        address: String::new(),
        until: 0,
    })
}

fn reach(ask: kg_ipc::ReachAsk<'_>) -> bool {
    send(&kg_ipc::ToCore::Reach(ask))
}

fn give(chat: i64, id: i64, key: u16, what: kg_ipc::Gift) {
    reach(kg_ipc::ReachAsk::Give {
        chat,
        id,
        key,
        what,
    });
}

fn say(number: u32, (chat, topic): (i64, i32), reply: ReplySpot, what: kg_ipc::Said) {
    reach(kg_ipc::ReachAsk::Say {
        number,
        chat,
        topic,
        reply: reply.into(),
        what,
    });
}
