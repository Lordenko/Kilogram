//! Реакції, опитування, відкладене, реклама, картка чату, бізнес-боти й посилання: типи й команди
//! для Dart.
//!
//! Рекламу, відповіді опитування й посилання Dart називає номером: адреси він лише показує, а
//! відкриває їх ядро (інваріант 17).

use flutter_rust_bridge::frb;

use super::talk::MarkInfo;
use super::{ChatKind, ChatRefusedWhy, MessageInfo, send};
use crate::marks::pack;

/// Новина: заповнено рівно одне поле.
#[derive(Clone)]
pub struct DutyInfo {
    /// Чим можна відреагувати.
    pub choice: Option<ReactionChoiceInfo>,
    /// Відкладені повідомлення.
    pub later: Option<LaterListInfo>,
    /// Відповідь на нове відкладене чи опитування.
    pub posted: Option<PostedInfo>,
    /// Реклама.
    pub ads: Option<AdListInfo>,
    /// Хід скарги на неї.
    pub report: Option<AdReportInfo>,
    /// Картка чату.
    pub card: Option<ChatCardInfo>,
    /// Подробиці повідомлення.
    pub facts: Option<MessageFactsInfo>,
    /// Бізнес-боти.
    pub bots: Option<BotListInfo>,
    /// Куди привело посилання.
    pub link: Option<LinkInfo>,
}

/// Те саме, що `kg_ipc::Trust`: що про чат каже Telegram.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrustKind {
    /// Нічого.
    None,
    /// Підтверджений.
    Verified,
    /// Шахрайство.
    Scam,
    /// Видає себе за іншого.
    Fake,
}

/// Те саме, що `kg_ipc::ReactionMark`: заповнене одне з трьох.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReactionMarkInfo {
    /// Звичайний емодзі; порожній — не він.
    pub emoji: String,
    /// Номер свого емодзі; 0 — не він.
    pub custom: i64,
    /// Зірка.
    pub paid: bool,
}

/// Те саме, що `kg_ipc::ReactionInfo`.
#[derive(Clone)]
pub struct ReactionInfo {
    /// Чим.
    pub mark: ReactionMarkInfo,
    /// Скільки таких.
    pub count: u32,
    /// Є і наша.
    pub mine: bool,
}

/// Те саме, що `kg_ipc::AnswerInfo`.
#[derive(Clone)]
pub struct AnswerInfo {
    /// Текст.
    pub text: String,
    /// Скільки голосів; `None` — ще не видно.
    pub voters: Option<u32>,
    /// Наш голос.
    pub chosen: bool,
    /// Правильна.
    pub correct: bool,
}

/// Те саме, що `kg_ipc::PollInfo`.
#[derive(Clone)]
pub struct PollInfo {
    /// Питання.
    pub question: String,
    /// Закрите.
    pub closed: bool,
    /// Видно, хто як проголосував: сказати до голосування.
    pub public_votes: bool,
    /// Кілька відповідей.
    pub multiple: bool,
    /// Вікторина.
    pub quiz: bool,
    /// Результати — лише після закриття.
    pub hidden: bool,
    /// Голосують лише давні підписники.
    pub subscribers: bool,
    /// Голосують лише з названих країн.
    pub countries: bool,
    /// Ми вже проголосували.
    pub voted: bool,
    /// Голосувати зараз можна.
    pub can_vote: bool,
    /// Голос можна забрати.
    pub can_retract: bool,
    /// Можна закрити.
    pub can_close: bool,
    /// Коли закриється, Unix; 0 — само не закриється.
    pub closes: i32,
    /// Скільки людей проголосувало.
    pub total: u32,
    /// Пояснення вікторини; порожнє — немає чи ще не видно.
    pub solution: String,
    /// Відповіді.
    pub answers: Vec<AnswerInfo>,
}

/// Те саме, що `kg_ipc::ReactionChoice`.
#[derive(Clone)]
pub struct ReactionChoiceInfo {
    /// Чат.
    pub chat: i64,
    /// Повідомлення.
    pub id: i64,
    /// Скільки різних можна поставити.
    pub limit: u32,
    /// Чим; порожньо — тут не можна.
    pub marks: Vec<ReactionMarkInfo>,
}

/// Те саме, що `kg_ipc::LaterList`. Номери в них свої, а дата — коли підуть.
#[derive(Clone)]
pub struct LaterListInfo {
    /// Чат.
    pub chat: i64,
    /// Сервер ще не відповів.
    pub loading: bool,
    /// Повідомлення.
    pub messages: Vec<MessageInfo>,
}

/// Те саме, що `kg_ipc::Posted`: чи взяв сервер відкладене чи опитування.
#[derive(Clone)]
pub struct PostedInfo {
    /// Номер, з яким його надсилали.
    pub number: u32,
    /// Чому не взяв; `None` — узяв.
    pub why: Option<ChatRefusedWhy>,
}

/// Те саме, що `kg_ipc::AdPlace`: де показувати рекламу.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdPlace {
    /// Під останнім дописом каналу.
    Post,
    /// Панеллю над чатом із ботом.
    Bar,
    /// Серед знайдених чатів.
    Search,
}

/// Те саме, що `kg_ipc::AdInfo`. Показувати всю: так вимагають умови Telegram API.
#[derive(Clone)]
pub struct AdInfo {
    /// Номер.
    pub ad: u32,
    /// Позначка «Рекомендоване» замість «Реклама».
    pub recommended: bool,
    /// Можна поскаржитись.
    pub can_report: bool,
    /// Заголовок.
    pub title: String,
    /// Текст.
    pub text: String,
    /// Його оформлення.
    pub marks: Vec<MarkInfo>,
    /// Напис на кнопці.
    pub button: String,
    /// Хто рекламодавець; порожнє — не сказано.
    pub sponsor: String,
    /// Що ще про нього сказано.
    pub more: String,
    /// Колір акценту; -1 — звичайний.
    pub color: i32,
    /// Знайдений чат; 0 — це не пошук.
    pub chat: i64,
    /// Позначка Telegram.
    pub trust: TrustKind,
}

/// Те саме, що `kg_ipc::AdList`.
#[derive(Clone)]
pub struct AdListInfo {
    /// Чат; 0 — пошук.
    pub chat: i64,
    /// Де показувати.
    pub place: AdPlace,
    /// Скільки дописів мусить бути між двома; 0 — реклама лише одна.
    pub between: u32,
    /// Сама реклама.
    pub ads: Vec<AdInfo>,
}

/// Те саме, що `kg_ipc::AdStep`: крок скарги.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdReportStep {
    /// Вибрати варіант.
    Choose,
    /// Прийнято.
    Done,
    /// Реклами більше не буде: Premium.
    Hidden,
    /// Для цього потрібен Premium.
    Premium,
    /// Реклама вже недійсна.
    Expired,
    /// Не вийшло.
    Failed,
}

/// Те саме, що `kg_ipc::AdReport`.
#[derive(Clone)]
pub struct AdReportInfo {
    /// На яку рекламу.
    pub ad: u32,
    /// Що далі.
    pub step: AdReportStep,
    /// Заголовок вибору.
    pub title: String,
    /// Варіанти, як їх назвав сервер.
    pub options: Vec<String>,
}

/// Те саме, що `kg_ipc::Guard`: хто заборонив копіювати й пересилати.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuardKind {
    /// Ніхто.
    Off,
    /// Ми.
    Mine,
    /// Співрозмовник: зняти можна лише його згодою.
    Theirs,
    /// Власник групи чи каналу.
    Chat,
}

/// Те саме, що `kg_ipc::BotBar`: панель «Чатом керує бот».
#[derive(Clone)]
pub struct BotBarInfo {
    /// Бот.
    pub bot: i64,
    /// Його ім'я.
    pub name: String,
    /// Може відповідати від нашого імені.
    pub can_reply: bool,
    /// Спинений.
    pub paused: bool,
}

/// Те саме, що `kg_ipc::CardInfo`.
#[derive(Clone)]
pub struct ChatCardInfo {
    /// Чат.
    pub chat: i64,
    /// З ким.
    pub kind: ChatKind,
    /// Подробиць сервер ще не прислав.
    pub loading: bool,
    /// @ім'я без @; порожнє — немає.
    pub name: String,
    /// Про себе.
    pub about: String,
    /// Скільки учасників; 0 — невідомо.
    pub members: u32,
    /// Дата-центр фото; 0 — невідомо.
    pub dc: u8,
    /// Позначка Telegram.
    pub trust: TrustKind,
    /// Людина сидить із застосунку, який не виконує умов безпеки Telegram: сказати про це.
    pub risk: bool,
    /// Хто захистив вміст.
    pub guard: GuardKind,
    /// Захист можна міняти.
    pub can_guard: bool,
    /// Є відкладені повідомлення.
    pub later: bool,
    /// Чатом керує бот.
    pub bot: Option<BotBarInfo>,
}

/// Те саме, що `kg_ipc::FactsInfo`. Нуль і порожнє — такого в повідомлення немає.
#[derive(Clone)]
pub struct MessageFactsInfo {
    /// Чат.
    pub chat: i64,
    /// Номер.
    pub id: i64,
    /// Хто написав.
    pub from: i64,
    /// Коли.
    pub date: i32,
    /// Коли редаговано.
    pub edited: i32,
    /// Через якого бота.
    pub via: i64,
    /// Переглядів.
    pub views: u32,
    /// Пересилань.
    pub forwards: u32,
    /// Звідки переслано.
    pub origin: i64,
    /// Коли написано там.
    pub origin_date: i32,
    /// Альбом.
    pub album: i64,
    /// Дата-центр файла.
    pub dc: u8,
    /// Номер файла.
    pub file: i64,
    /// Довжина файла.
    pub size: i64,
    /// Його тип.
    pub mime: String,
}

/// Право бізнес-бота: екран підключення показує їх усі.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BotRight {
    /// Відповідати від нашого імені.
    Reply,
    /// Позначати прочитаним.
    Read,
    /// Видаляти надіслане.
    DeleteSent,
    /// Видаляти одержане.
    DeleteReceived,
    /// Міняти ім'я.
    Name,
    /// Міняти «про себе».
    Bio,
    /// Міняти фото.
    Photo,
    /// Міняти @ім'я.
    Username,
    /// Бачити подарунки й зірки.
    Gifts,
    /// Продавати подарунки.
    SellGifts,
    /// Міняти налаштування подарунків.
    GiftSettings,
    /// Передавати й покращувати подарунки.
    MoveGifts,
    /// Передавати зірки.
    Stars,
    /// Керувати історіями.
    Stories,
}

/// З ким працює бізнес-бот.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BotReach {
    /// Наявні чати.
    pub existing: bool,
    /// Нові чати.
    pub fresh: bool,
    /// Контакти.
    pub contacts: bool,
    /// Не контакти.
    pub strangers: bool,
    /// Навпаки: з усіма, крім названих.
    pub except: bool,
}

/// Те саме, що `kg_ipc::Named`.
#[derive(Clone)]
pub struct NamedChatInfo {
    /// Чат.
    pub chat: i64,
    /// Назва.
    pub title: String,
}

/// Те саме, що `kg_ipc::BotInfo`.
#[derive(Clone)]
pub struct BusinessBotInfo {
    /// Бот.
    pub bot: i64,
    /// Його ім'я.
    pub name: String,
    /// Позначка Telegram.
    pub trust: TrustKind,
    /// Що йому можна.
    pub rights: Vec<BotRight>,
    /// З ким.
    pub reach: BotReach,
    /// Названі прямо.
    pub chosen: Vec<NamedChatInfo>,
    /// Вилучені.
    pub except: Vec<NamedChatInfo>,
    /// Названо всіх: урізаний перелік зберігати не можна.
    pub whole: bool,
    /// Коли підключено; 0 — невідомо.
    pub date: i32,
    /// З якого пристрою.
    pub device: String,
    /// Звідки.
    pub location: String,
}

/// Те саме, що `kg_ipc::FoundBot`.
#[derive(Clone)]
pub struct FoundBotInfo {
    /// Бот; 0 — такого немає.
    pub bot: i64,
    /// Ім'я.
    pub name: String,
    /// Позначка Telegram.
    pub trust: TrustKind,
    /// Його можна підключити.
    pub business: bool,
}

/// Те саме, що `kg_ipc::BotList`.
#[derive(Clone)]
pub struct BotListInfo {
    /// Сервер ще не відповів.
    pub loading: bool,
    /// Підключені.
    pub bots: Vec<BusinessBotInfo>,
    /// Що знайшли.
    pub found: Option<FoundBotInfo>,
}

/// Те саме, що `kg_ipc::LinkStep`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkStep {
    /// Показати адресу й спитати.
    Confirm,
    /// Відкрито поза застосунком.
    Opened,
    /// Веде в чат: відкрити його.
    Chat,
    /// Веде в бота, якому є що передати: спершу кнопка «Почати».
    Start,
    /// Такого ще не вміємо.
    Unsupported,
    /// Нічого не знайшли або не відкрилось.
    Failed,
}

/// Те саме, що `kg_ipc::LinkInfo`.
#[derive(Clone)]
pub struct LinkInfo {
    /// Що далі.
    pub step: LinkStep,
    /// Реклама, з якої воно; 0 — з повідомлення.
    pub ad: u32,
    /// Адреса.
    pub url: String,
    /// Чат.
    pub chat: i64,
    /// Тема.
    pub topic: i32,
    /// Повідомлення; 0 — чат від місця, де спинились.
    pub at: i64,
}

/// Нове опитування.
#[derive(Clone)]
pub struct NewPollInfo {
    /// Номер, з яким прийде [`PostedInfo`].
    pub number: u32,
    /// Куди.
    pub chat: i64,
    /// Тема; 0 — без теми.
    pub topic: i32,
    /// Питання.
    pub question: String,
    /// Відповіді.
    pub answers: Vec<String>,
    /// Видно, хто як проголосував.
    pub public_votes: bool,
    /// Кілька відповідей.
    pub multiple: bool,
    /// Вікторина: номер правильної відповіді.
    pub correct: Option<u8>,
    /// Пояснення вікторини.
    pub solution: String,
}

/// Чим можна відреагувати на повідомлення. Відповідь — `duty.choice`.
#[frb(sync)]
pub fn ask_reactions(chat: i64, id: i64) {
    react(chat, id, kg_ipc::ReactAct::Choice);
}

/// Поставити реакцію чи забрати. `false` — зіркою не можна: це гроші.
#[frb(sync)]
pub fn set_reaction(chat: i64, id: i64, mark: ReactionMarkInfo, on: bool) -> bool {
    let what = if mark.paid {
        return false;
    } else if mark.custom != 0 {
        kg_ipc::Reacting::Custom(mark.custom)
    } else {
        kg_ipc::Reacting::Emoji(&mark.emoji)
    };
    react(chat, id, kg_ipc::ReactAct::Set(on, what))
}

/// Проголосувати: номери відповідей. Порожньо — забрати голос. `false` — їх забагато.
#[frb(sync)]
pub fn vote_poll(chat: i64, id: i64, answers: Vec<u8>) -> bool {
    let answers = &answers;
    poll(kg_ipc::PollAsk::Vote { chat, id, answers })
}

/// Закрити своє опитування.
#[frb(sync)]
pub fn close_poll(chat: i64, id: i64) {
    poll(kg_ipc::PollAsk::Close { chat, id });
}

/// Створити опитування. `false` — порожнє чи задовге питання або відповідь, відповідей замало чи
/// забагато: ядру нічого не надіслано.
#[frb(sync)]
pub fn create_poll(new: NewPollInfo) -> bool {
    use kg_ipc::poll_bits as bits;
    // Перенос рядка ділить відповіді, тож у них самих йому не місце.
    let line = |text: &str| text.replace(['\r', '\n'], " ");
    let mut text = line(&new.question);
    for answer in &new.answers {
        text.push('\n');
        text.push_str(&line(answer));
    }
    let flags = [
        (new.public_votes, bits::PUBLIC),
        (new.multiple, bits::MULTIPLE),
        (new.correct.is_some(), bits::QUIZ),
    ];
    poll(kg_ipc::PollAsk::New(kg_ipc::NewPoll {
        number: new.number,
        chat: new.chat,
        topic: new.topic,
        flags: gather(flags),
        correct: new.correct.unwrap_or(0),
        solution: &new.solution,
        text: &text,
    }))
}

/// Показувати відкладені повідомлення чату; 0 — вже ні. Відповідь — `duty.later`, і далі щоразу,
/// як вони зміняться.
#[frb(sync)]
pub fn watch_later(chat: i64) {
    later(kg_ipc::LaterAsk::Watch(chat));
}

/// Відкласти повідомлення до `date`; [`kg_ipc::WHEN_ONLINE`] — доки людина не з'явиться в мережі. `false`
/// — текст задовгий.
#[frb(sync)]
pub fn send_later(
    number: u32,
    chat: i64,
    topic: i32,
    reply: super::act::ReplySpot,
    date: i32,
    text: String,
    marks: Vec<MarkInfo>,
) -> bool {
    later(kg_ipc::LaterAsk::Send {
        number,
        chat,
        topic,
        reply: reply.into(),
        date,
        marks: &pack(&text, marks),
        text: &text,
    })
}

/// Перенести відкладене на інший час.
#[frb(sync)]
pub fn move_later(chat: i64, id: i32, date: i32) {
    later(kg_ipc::LaterAsk::Move { chat, id, date });
}

/// Надіслати відкладене вже.
#[frb(sync)]
pub fn send_later_now(chat: i64, id: i32) {
    later(kg_ipc::LaterAsk::Now { chat, id });
}

/// Викинути відкладене.
#[frb(sync)]
pub fn delete_later(chat: i64, id: i32) {
    later(kg_ipc::LaterAsk::Delete { chat, id });
}

/// Текст реклами видно цілим.
#[frb(sync)]
pub fn ad_seen(ad: u32) {
    about_ad(ad, kg_ipc::AdAct::Seen);
}

/// Рекламу натиснули: `media` — на фото чи відео, `full` — відео на весь екран. Відповідь —
/// `duty.link`.
#[frb(sync)]
pub fn click_ad(ad: u32, media: bool, full: bool) {
    about_ad(ad, kg_ipc::AdAct::Click { media, full });
}

/// Людина згодна відкрити адресу реклами.
#[frb(sync)]
pub fn open_ad(ad: u32) {
    about_ad(ad, kg_ipc::AdAct::Go);
}

/// Поскаржитись на рекламу: `None` — спитати варіанти. Відповідь — `duty.report`.
#[frb(sync)]
pub fn report_ad(ad: u32, option: Option<u8>) {
    about_ad(ad, kg_ipc::AdAct::Report(option));
}

/// Картка чату. Відповідь — `duty.card`, і далі щоразу, як вона зміниться.
#[frb(sync)]
pub fn show_card(chat: i64) {
    about(kg_ipc::AboutAsk::Card(chat));
}

/// Подробиці повідомлення. Відповідь — `duty.facts`.
#[frb(sync)]
pub fn show_facts(chat: i64, id: i64) {
    about(kg_ipc::AboutAsk::Facts { chat, id });
}

/// Заборонити чи дозволити копіювати й пересилати.
#[frb(sync)]
pub fn protect_chat(chat: i64, on: bool) {
    about(kg_ipc::AboutAsk::Protect { chat, on });
}

/// Відповісти на прохання зняти заборону.
#[frb(sync)]
pub fn answer_unprotect(chat: i64, id: i64, yes: bool) {
    about(kg_ipc::AboutAsk::Unprotect { chat, id, yes });
}

/// Спинити бізнес-бота в чаті чи пустити далі.
#[frb(sync)]
pub fn pause_bot(chat: i64, on: bool) {
    about(kg_ipc::AboutAsk::Pause { chat, on });
}

/// Прибрати бізнес-бота з чату назовсім.
#[frb(sync)]
pub fn remove_bot(chat: i64) {
    about(kg_ipc::AboutAsk::Unmanage(chat));
}

/// Відкрити керування ботом. Відповідь — `duty.link`.
#[frb(sync)]
pub fn manage_bot(chat: i64, sure: bool) {
    about(kg_ipc::AboutAsk::Manage { chat, sure });
}

/// Підключені бізнес-боти. Відповідь — `duty.bots`.
#[frb(sync)]
pub fn ask_bots() {
    about(kg_ipc::AboutAsk::Bots);
}

/// Знайти бота за @ім'ям. Відповідь — `duty.bots`. `false` — ім'я задовге.
#[frb(sync)]
pub fn find_bot(name: String) -> bool {
    about(kg_ipc::AboutAsk::FindBot(&name))
}

/// Підключити бота чи змінити підключення: `chosen` — названі прямо, `except` — вилучені. `false`
/// — людей забагато.
#[frb(sync)]
pub fn connect_bot(
    bot: i64,
    rights: Vec<BotRight>,
    reach: BotReach,
    chosen: Vec<i64>,
    except: Vec<i64>,
) -> bool {
    let Ok(count) = u16::try_from(chosen.len()) else {
        return false;
    };
    let chats = kg_ipc::Numbers::pack(&[chosen, except].concat());
    let rights = RIGHTS.map(|(right, bit)| (rights.contains(&right), bit));
    kg_ipc::Numbers::new(&chats).is_ok_and(|chats| {
        about(kg_ipc::AboutAsk::Connect {
            bot,
            rights: gather(rights),
            who: gather(reach_bits(reach)),
            chosen: count,
            chats,
        })
    })
}

/// Відключити бізнес-бота.
#[frb(sync)]
pub fn disconnect_bot(bot: i64) {
    about(kg_ipc::AboutAsk::Disconnect(bot));
}

/// Відкрити посилання: `at` — котра мітка повідомлення, `sure` — людина вже бачила адресу.
/// Відповідь — `duty.link`.
#[frb(sync)]
pub fn open_link(chat: i64, id: i64, at: u16, sure: bool) {
    let ask = kg_ipc::LinkAsk::Mark { chat, id, at, sure };
    duty(kg_ipc::DutyAsk::Link(ask));
}

/// Почати розмову з ботом, на якого привело посилання.
#[frb(sync)]
pub fn start_bot(chat: i64) {
    duty(kg_ipc::DutyAsk::Link(kg_ipc::LinkAsk::Start(chat)));
}

fn duty(ask: kg_ipc::DutyAsk<'_>) -> bool {
    send(&kg_ipc::ToCore::Duty(ask))
}

fn react(chat: i64, id: i64, act: kg_ipc::ReactAct<'_>) -> bool {
    duty(kg_ipc::DutyAsk::React { chat, id, act })
}

fn poll(ask: kg_ipc::PollAsk<'_>) -> bool {
    duty(kg_ipc::DutyAsk::Poll(ask))
}

fn later(ask: kg_ipc::LaterAsk<'_>) -> bool {
    duty(kg_ipc::DutyAsk::Later(ask))
}

fn about_ad(ad: u32, act: kg_ipc::AdAct) -> bool {
    duty(kg_ipc::DutyAsk::Ad { ad, act })
}

fn about(ask: kg_ipc::AboutAsk<'_>) -> bool {
    duty(kg_ipc::DutyAsk::About(ask))
}

fn gather<const N: usize>(all: [(bool, u32); N]) -> u32 {
    let on = all.into_iter().filter(|(on, _)| *on);
    on.fold(0, |flags, (_, bit)| flags | bit)
}

/// Права й біти `kg_ipc::bot_rights`.
pub(crate) const RIGHTS: [(BotRight, u32); 14] = {
    use kg_ipc::bot_rights as bits;
    [
        (BotRight::Reply, bits::REPLY),
        (BotRight::Read, bits::READ),
        (BotRight::DeleteSent, bits::DELETE_SENT),
        (BotRight::DeleteReceived, bits::DELETE_RECEIVED),
        (BotRight::Name, bits::NAME),
        (BotRight::Bio, bits::BIO),
        (BotRight::Photo, bits::PHOTO),
        (BotRight::Username, bits::USERNAME),
        (BotRight::Gifts, bits::GIFTS),
        (BotRight::SellGifts, bits::SELL_GIFTS),
        (BotRight::GiftSettings, bits::GIFT_SETTINGS),
        (BotRight::MoveGifts, bits::MOVE_GIFTS),
        (BotRight::Stars, bits::STARS),
        (BotRight::Stories, bits::STORIES),
    ]
};

const fn reach_bits(reach: BotReach) -> [(bool, u32); 5] {
    use kg_ipc::bot_chats as bits;
    [
        (reach.existing, bits::EXISTING),
        (reach.fresh, bits::NEW),
        (reach.contacts, bits::CONTACTS),
        (reach.strangers, bits::STRANGERS),
        (reach.except, bits::EXCEPT),
    ]
}
