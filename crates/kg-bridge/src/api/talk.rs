//! Теми, папки, закріплене, чернетки, пересилання й пошук: типи й команди для Dart.

use flutter_rust_bridge::frb;

use super::act::{ChatActs, ReplySpot};
use super::duty::{PollInfo, ReactionInfo, TrustKind};
use super::reach::{DeedInfo, MessageReach};
use super::{ChatKind, ChatRefusedWhy, ContentKind, DeliveryState, MessageInfo, send};
use crate::marks::pack;

/// Новина про розмови: заповнено рівно одне поле.
#[derive(Clone)]
pub struct TalkInfo {
    /// Вікно списку тем.
    pub topics: Option<TopicListInfo>,
    /// Папки.
    pub folders: Option<FolderListInfo>,
    /// Одна папка, щоб її правити.
    pub folder: Option<FolderBodyInfo>,
    /// Закріплені повідомлення відкритої розмови.
    pub pins: Option<PinListInfo>,
    /// Чернетка: після відкриття й коли її змінив інший пристрій.
    pub draft: Option<DraftInfo>,
    /// Хтось набирає.
    pub typing: Option<TypingInfo>,
    /// Слово Telegram.
    pub notice: Option<NoticeInfo>,
    /// Знайдене.
    pub found: Option<FoundInfo>,
    /// Про що перепитувати.
    pub prefs: Option<ChatPrefsInfo>,
}

/// Те саме, що `kg_ipc::ChatView`: який список чатів.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChatPlace {
    /// Який.
    pub kind: ChatPlaceKind,
    /// Номер папки; у решти 0.
    pub folder: i32,
}

/// Вид списку чатів.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatPlaceKind {
    /// Усе: архівні — після решти.
    All,
    /// Без архіву.
    Main,
    /// Лише архів.
    Archive,
    /// Папка.
    Folder,
}

/// Те саме, що `kg_ipc::Mark`.
#[derive(Clone)]
pub struct MarkInfo {
    /// Чим позначено.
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

/// Те саме, що `kg_ipc::MarkKind`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

/// Подробиці повідомлення, яких немає в [`MessageInfo`].
#[derive(Clone)]
pub struct MessageMore {
    /// Тема; 0 — без теми.
    pub topic: i32,
    /// Оформлення тексту.
    pub marks: Vec<MarkInfo>,
    /// Від кого переслано; `None` — не переслане.
    pub origin: Option<OriginInfo>,
    /// Закріплене.
    pub pinned: bool,
    /// Можна переслати.
    pub can_forward: bool,
    /// Можна закріпити чи відкріпити.
    pub can_pin: bool,
    /// Звання автора в групі; порожнє — немає.
    pub rank: String,
    /// Реакції.
    pub reactions: Vec<ReactionInfo>,
    /// Опитування.
    pub poll: Option<PollInfo>,
    /// Тут є згадка чи реакція, якої людина ще не бачила: [`saw_stir`](super::scene::saw_stir).
    pub stirs: bool,
    /// Кнопки, картка, місце, контакт, коментарі, подія; `None` — нічого з цього.
    pub reach: Option<MessageReach>,
}

/// Те саме, що `kg_ipc::Origin`.
#[derive(Clone)]
pub struct OriginInfo {
    /// Ім'я; порожнє — невідоме.
    pub name: String,
    /// Чат, куди можна перейти; 0 — нікуди.
    pub chat: i64,
}

/// Подробиці відкритого чату.
#[derive(Clone)]
pub struct ChatMore {
    /// Група з темами.
    pub forum: bool,
    /// Відкрита тема; `None` — розмова без тем.
    pub topic: Option<TopicInfo>,
    /// Можна закріплювати повідомлення.
    pub can_pin: bool,
    /// Мовчить.
    pub muted: bool,
    /// Нас тут немає, але приєднатись можна.
    pub can_join: bool,
    /// Можна вийти.
    pub can_leave: bool,
    /// Що про чат каже Telegram: шахрайство й підробку показувати завжди.
    pub trust: TrustKind,
    /// Номер фото; 0 — немає.
    pub photo: i64,
    /// Що з ним можна зробити.
    pub acts: ChatActs,
    /// Скільки згадок, яких ще не бачили.
    pub mentions: u32,
    /// Скільки реакцій на свої повідомлення, яких ще не бачили.
    pub reactions: u32,
    /// Скільки живуть нові повідомлення, секунд; 0 — завжди.
    pub lives: u32,
    /// Група з темами, яку людина показує одним чатом.
    pub flat: bool,
}

/// Подробиці рядка списку чатів.
#[derive(Clone)]
pub struct ChatRowMore {
    /// Група з темами: відкривати список тем, а не історію.
    pub forum: bool,
    /// Мовчить.
    pub muted: bool,
    /// Уривок чернетки; порожній — її немає.
    pub draft: String,
    /// Як у [`ChatMore`].
    pub trust: TrustKind,
    /// Так само.
    pub photo: i64,
    /// Що з ним можна зробити.
    pub acts: ChatActs,
    /// Папки, теги яких тут показати.
    pub tags: Vec<i32>,
    /// Скільки разів тут згадали людину, а вона ще не бачила.
    pub mentions: u32,
    /// Скільки реакцій на її повідомлення вона ще не бачила.
    pub reactions: u32,
    /// Що сталось, якщо останнє — подія.
    pub deed: Option<DeedInfo>,
}

/// Те саме, що `kg_ipc::TopicInfo`.
#[derive(Clone)]
pub struct TopicInfo {
    /// Номер; 1 — «General».
    pub topic: i32,
    /// Назва.
    pub title: String,
    /// Колір значка, RGB.
    pub color: i32,
    /// Емодзі замість значка; 0 — немає.
    pub icon: i64,
    /// Закрита: писати можуть лише адміністратори.
    pub closed: bool,
    /// Схована.
    pub hidden: bool,
    /// Закріплена.
    pub pinned: bool,
    /// Мовчить.
    pub muted: bool,
    /// Можна перейменувати, закрити й відкрити.
    pub can_edit: bool,
}

/// Те саме, що `kg_ipc::TopicRow`.
#[derive(Clone)]
pub struct TopicRowInfo {
    /// Сама тема.
    pub info: TopicInfo,
    /// Автор останнього повідомлення; порожнє — не показувати.
    pub author: String,
    /// Чи своє воно.
    pub out: bool,
    /// Чи прочитано його.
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
    /// Як у [`ChatRowMore`].
    pub mentions: u32,
    /// Так само.
    pub reactions: u32,
    /// Уривок чернетки; порожній — її немає.
    pub draft: String,
    /// Як у [`ChatRowMore`].
    pub deed: Option<DeedInfo>,
}

/// Те саме, що `kg_ipc::TopicList`.
#[derive(Clone)]
pub struct TopicListInfo {
    /// Група.
    pub chat: i64,
    /// Номер першого рядка.
    pub first: u32,
    /// Усього тем.
    pub total: u32,
    /// Ще завантажується.
    pub loading: bool,
    /// Можна створювати нові.
    pub can_create: bool,
    /// Можна закріплювати, ховати й видаляти.
    pub can_manage: bool,
    /// Рядки.
    pub rows: Vec<TopicRowInfo>,
}

/// Те саме, що `kg_ipc::FolderInfo`.
#[derive(Clone)]
pub struct FolderInfo {
    /// Номер; 0 — «усі чати», від'ємний — лише на цьому пристрої.
    pub id: i32,
    /// Назва; в «усіх чатів» порожня.
    pub title: String,
    /// Емодзі-значок; порожній — немає.
    pub emoticon: String,
    /// Скільки в ній чатів із непрочитаним.
    pub unread: u32,
}

/// Те саме, що `kg_ipc::FolderList`.
#[derive(Clone)]
pub struct FolderListInfo {
    /// Папки в порядку людини.
    pub folders: Vec<FolderInfo>,
    /// Скільки чатів в архіві.
    pub archived: u32,
    /// Скільки з них із непрочитаним.
    pub archived_unread: u32,
}

/// Кого папка бере сама, без назв чатів, і кого минає.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FolderRules {
    /// Контакти.
    pub contacts: bool,
    /// Люди не з контактів.
    pub strangers: bool,
    /// Групи.
    pub groups: bool,
    /// Канали.
    pub channels: bool,
    /// Боти.
    pub bots: bool,
    /// Крім тих, що мовчать.
    pub no_muted: bool,
    /// Крім прочитаних.
    pub no_read: bool,
    /// Крім архівних.
    pub no_archived: bool,
}

/// Чат, названий у папці прямо.
#[derive(Clone)]
pub struct FolderChatInfo {
    /// Чат.
    pub chat: i64,
    /// −1 — вилучено, 0 — додано, більше — закріплено, більше — вище.
    pub how: i32,
    /// Назва.
    pub title: String,
}

/// Те саме, що `kg_ipc::FolderBody`.
#[derive(Clone)]
pub struct FolderBodyInfo {
    /// Номер.
    pub id: i32,
    /// Назва.
    pub title: String,
    /// Емодзі-значок.
    pub emoticon: String,
    /// Кого бере сама.
    pub rules: FolderRules,
    /// Спільна за посиланням: складу змінити не можна.
    pub shared: bool,
    /// Чати, названі прямо.
    pub chats: Vec<FolderChatInfo>,
}

/// Те саме, що `kg_ipc::PinList`.
#[derive(Clone)]
pub struct PinListInfo {
    /// Чат.
    pub chat: i64,
    /// Тема; 0 — без теми.
    pub topic: i32,
    /// Скільки закріплено всього.
    pub total: u32,
    /// Від найновішого.
    pub messages: Vec<MessageInfo>,
}

/// Те саме, що `kg_ipc::DraftInfo`.
#[derive(Clone)]
pub struct DraftInfo {
    /// Чат.
    pub chat: i64,
    /// Тема; 0 — без теми.
    pub topic: i32,
    /// На що відповідь.
    pub reply: ReplySpot,
    /// Текст; порожній — чернетки немає.
    pub text: String,
    /// Його оформлення.
    pub marks: Vec<MarkInfo>,
}

/// Те саме, що `kg_ipc::TypingAct`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypingAct {
    /// Уже нічого.
    Nothing,
    /// Набирає.
    Text,
    /// Записує голосове.
    Voice,
    /// Записує відео.
    Video,
    /// Записує кружечок.
    Round,
    /// Надсилає фото.
    Photo,
    /// Надсилає файл.
    File,
    /// Вибирає стікер.
    Sticker,
    /// Грає.
    Game,
}

/// Те саме, що `kg_ipc::TypingInfo`. Діє шість секунд.
#[derive(Clone)]
pub struct TypingInfo {
    /// Чат.
    pub chat: i64,
    /// Тема; 0 — без теми.
    pub topic: i32,
    /// Число того, хто набирає.
    pub who: i64,
    /// Його ім'я; порожнє — зрозуміло й так.
    pub name: String,
    /// Що робить.
    pub act: TypingAct,
}

/// Те саме, що `kg_ipc::Notice`.
#[derive(Clone)]
pub struct NoticeInfo {
    /// Показати одразу поверх усього.
    pub popup: bool,
    /// Текст.
    pub text: String,
    /// Його оформлення.
    pub marks: Vec<MarkInfo>,
}

/// Те саме, що `kg_ipc::SearchFilter`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchFilter {
    /// Усе.
    All,
    /// Фото й відео.
    Media,
    /// Файли.
    Files,
    /// Посилання.
    Links,
    /// Голосові й кружечки.
    Voice,
    /// Музика.
    Music,
}

/// Те саме, що `kg_ipc::FoundChat`.
#[derive(Clone)]
pub struct FoundChatInfo {
    /// Чат.
    pub chat: i64,
    /// Хто це.
    pub kind: ChatKind,
    /// Назва.
    pub title: String,
    /// Публічне ім'я; порожнє — немає.
    pub name: String,
    /// Свій: зі списку чатів чи контактів.
    pub known: bool,
    /// Що про нього каже Telegram.
    pub trust: TrustKind,
    /// Номер фото; 0 — немає.
    pub photo: i64,
}

/// Те саме, що `kg_ipc::FoundMessage`.
#[derive(Clone)]
pub struct FoundMessageInfo {
    /// Чат.
    pub chat: i64,
    /// Тема; 0 — без теми.
    pub topic: i32,
    /// Номер.
    pub id: i64,
    /// Хто цей чат.
    pub kind: ChatKind,
    /// Назва чату.
    pub title: String,
    /// Автор; порожнє — зрозуміло й так.
    pub author: String,
    /// Чи своє.
    pub out: bool,
    /// Що в ньому.
    pub content: ContentKind,
    /// Уривок біля знайденого слова.
    pub text: String,
    /// Час, Unix.
    pub date: i32,
}

/// Те саме, що `kg_ipc::Found`: кожна наступна з тим самим номером додає до попередньої.
#[derive(Clone)]
pub struct FoundInfo {
    /// Номер пошуку.
    pub search: u32,
    /// Ще шукає.
    pub loading: bool,
    /// Є ще: [`more_found`].
    pub more: bool,
    /// Скільки повідомлень усього; 0 — невідомо чи немає.
    pub total: u32,
    /// Чому не вийшло.
    pub trouble: Option<ChatRefusedWhy>,
    /// Чати.
    pub chats: Vec<FoundChatInfo>,
    /// Повідомлення.
    pub messages: Vec<FoundMessageInfo>,
}

/// Те саме, що `kg_ipc::ChatPrefs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChatPrefsInfo {
    /// Перепитувати перед надсиланням.
    pub confirm: bool,
    /// «Видалити в усіх» вибрано одразу.
    pub for_all: bool,
    /// Просити Telegram показати, що за посиланням: тоді він ходить туди сам.
    pub previews: bool,
}

/// Те саме, що `kg_ipc::Bare`: що прибрати з пересланого.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ForwardLook {
    /// Нічого: видно, від кого.
    Whole,
    /// Автора.
    NoAuthor,
    /// Автора й підписи.
    NoCaption,
}

/// Яке вікно якого списку чатів видно. Відповідь — `chats`, і далі щоразу, як воно зміниться.
#[frb(sync)]
pub fn show_chats(place: ChatPlace, first: u32, count: u16) {
    let view = view(place);
    send(&kg_ipc::ToCore::Chats { view, first, count });
}

/// Яке вікно списку тем групи видно. Рядків 0 — уже не видно. Відповідь — `talk.topics`.
#[frb(sync)]
pub fn show_topics(chat: i64, first: u32, count: u16) {
    talk(kg_ipc::TalkAsk::Topics { chat, first, count });
}

/// Відкрити тему біля повідомлення `at`; 0 — з кінця. Далі все як із чатом.
#[frb(sync)]
pub fn open_topic(chat: i64, topic: i32, at: i64) {
    talk(kg_ipc::TalkAsk::OpenTopic { chat, topic, at });
}

/// Створити тему. `false` — назва задовга: ядру нічого не надіслано.
#[frb(sync)]
pub fn create_topic(chat: i64, title: String, color: i32, icon: i64) -> bool {
    let act = kg_ipc::TopicAct::Create {
        title: &title,
        color,
        icon,
    };
    topic(chat, 0, act)
}

/// Перейменувати тему. `false` — як у [`create_topic`].
#[frb(sync)]
pub fn rename_topic(chat: i64, topic: i32, title: String, icon: i64) -> bool {
    let title = &title;
    self::topic(chat, topic, kg_ipc::TopicAct::Rename { title, icon })
}

/// Закрити тему чи відкрити знову.
#[frb(sync)]
pub fn close_topic(chat: i64, topic: i32, on: bool) {
    self::topic(chat, topic, kg_ipc::TopicAct::Close(on));
}

/// Закріпити тему чи відкріпити.
#[frb(sync)]
pub fn pin_topic(chat: i64, topic: i32, on: bool) {
    self::topic(chat, topic, kg_ipc::TopicAct::Pin(on));
}

/// Сховати «General» чи показати.
#[frb(sync)]
pub fn hide_topic(chat: i64, topic: i32, on: bool) {
    self::topic(chat, topic, kg_ipc::TopicAct::Hide(on));
}

/// Видалити тему з усіма повідомленнями — в усіх.
#[frb(sync)]
pub fn delete_topic(chat: i64, topic: i32) {
    self::topic(chat, topic, kg_ipc::TopicAct::Delete);
}

/// Показувати папки й далі казати про зміни. Відповідь — `talk.folders`.
#[frb(sync)]
pub fn watch_folders() {
    folders(kg_ipc::FolderAsk::Watch);
}

/// Склад однієї папки. Відповідь — `talk.folder`.
#[frb(sync)]
pub fn show_folder(id: i32) {
    folders(kg_ipc::FolderAsk::Show(id));
}

/// Створити папку (`id` 0) чи змінити; `local` — лише на цьому пристрої, діє для нової. `false` —
/// назва задовга чи чатів забагато: ядру нічого не надіслано.
#[frb(sync)]
pub fn save_folder(folder: FolderBodyInfo, local: bool) -> bool {
    let chats: Vec<(i64, i32)> = folder.chats.iter().map(|c| (c.chat, c.how)).collect();
    let chats = kg_ipc::Places::pack(&chats);
    let Ok(chats) = kg_ipc::Places::new(&chats) else {
        return false;
    };
    folders(kg_ipc::FolderAsk::Save {
        id: folder.id,
        local,
        flags: flags(folder.rules),
        title: &folder.title,
        emoticon: &folder.emoticon,
        chats,
    })
}

/// Видалити папку; чати лишаються.
#[frb(sync)]
pub fn delete_folder(id: i32) {
    folders(kg_ipc::FolderAsk::Delete(id));
}

/// Новий порядок папок; 0 — «усі чати». `false` — їх забагато.
#[frb(sync)]
pub fn order_folders(ids: Vec<i32>) -> bool {
    let ids: Vec<i64> = ids.into_iter().map(i64::from).collect();
    let ids = kg_ipc::Numbers::pack(&ids);
    kg_ipc::Numbers::new(&ids).is_ok_and(|ids| folders(kg_ipc::FolderAsk::Order(ids)))
}

/// Усі закріплені чати списку, від верхнього. `false` — їх забагато.
#[frb(sync)]
pub fn order_pinned_chats(place: ChatPlace, chats: Vec<i64>) -> bool {
    let view = view(place);
    let chats = kg_ipc::Numbers::pack(&chats);
    kg_ipc::Numbers::new(&chats).is_ok_and(|chats| arrange(kg_ipc::ChatAct::Order { view, chats }))
}

/// Приєднатись до каналу чи групи або вийти.
#[frb(sync)]
pub fn join_chat(chat: i64, on: bool) {
    arrange(kg_ipc::ChatAct::Join { chat, on });
}

/// Закріпити повідомлення: `loud` — сповістити всіх, `both` — у чаті удвох і в співрозмовника.
#[frb(sync)]
pub fn pin_message(chat: i64, id: i64, loud: bool, both: bool) {
    let act = kg_ipc::PinAct::Pin { loud, both };
    talk(kg_ipc::TalkAsk::Pin { chat, id, act });
}

/// Відкріпити повідомлення.
#[frb(sync)]
pub fn unpin_message(chat: i64, id: i64) {
    let act = kg_ipc::PinAct::Unpin;
    talk(kg_ipc::TalkAsk::Pin { chat, id, act });
}

/// Відкріпити все в чаті.
#[frb(sync)]
pub fn unpin_all(chat: i64) {
    let act = kg_ipc::PinAct::UnpinAll;
    talk(kg_ipc::TalkAsk::Pin { chat, id: 0, act });
}

/// Переслати повідомлення одного чату. `false` — їх забагато.
#[frb(sync)]
pub fn forward_messages(from: i64, to: i64, topic: i32, ids: Vec<i64>, look: ForwardLook) -> bool {
    let bare = bare(look);
    let ids = kg_ipc::Numbers::pack(&ids);
    kg_ipc::Numbers::new(&ids).is_ok_and(|ids| {
        talk(kg_ipc::TalkAsk::Forward {
            from,
            to,
            topic,
            bare,
            ids,
        })
    })
}

/// Набране й не надіслане; порожній текст — стерте. `false` — задовгий.
#[frb(sync)]
pub fn save_draft(
    chat: i64,
    topic: i32,
    reply: ReplySpot,
    text: String,
    marks: Vec<MarkInfo>,
) -> bool {
    talk(kg_ipc::TalkAsk::Draft {
        chat,
        topic,
        reply: reply.into(),
        marks: &pack(&text, marks),
        text: &text,
    })
}

/// Шукати: `chat` 0 — усюди. Номер дає UI: з ним приходить `talk.found`. `false` — запит задовгий.
#[frb(sync)]
pub fn search(number: u32, chat: i64, topic: i32, filter: SearchFilter, query: String) -> bool {
    seek(kg_ipc::SearchAsk::Start {
        search: number,
        chat,
        topic,
        filter: self::filter(filter),
        query: &query,
    })
}

/// Наступні повідомлення цього пошуку.
#[frb(sync)]
pub fn more_found(number: u32) {
    seek(kg_ipc::SearchAsk::More(number));
}

/// Пошук закрито.
#[frb(sync)]
pub fn stop_search() {
    seek(kg_ipc::SearchAsk::Stop);
}

/// Про що перепитувати. Відповідь — `talk.prefs`.
#[frb(sync)]
pub fn ask_chat_prefs() {
    talk(kg_ipc::TalkAsk::Prefs(None));
}

/// Змінити це. Відповідь — `talk.prefs`: показувати слід її.
#[frb(sync)]
pub fn set_chat_prefs(prefs: ChatPrefsInfo) {
    talk(kg_ipc::TalkAsk::Prefs(Some(kg_ipc::ChatPrefs {
        confirm: prefs.confirm,
        for_all: prefs.for_all,
        previews: prefs.previews,
    })));
}

pub(crate) const fn filter(filter: SearchFilter) -> kg_ipc::SearchFilter {
    use kg_ipc::SearchFilter as To;
    match filter {
        SearchFilter::All => To::All,
        SearchFilter::Media => To::Media,
        SearchFilter::Files => To::Files,
        SearchFilter::Links => To::Links,
        SearchFilter::Voice => To::Voice,
        SearchFilter::Music => To::Music,
    }
}

fn talk(ask: kg_ipc::TalkAsk<'_>) -> bool {
    send(&kg_ipc::ToCore::Talk(ask))
}

fn topic(chat: i64, topic: i32, act: kg_ipc::TopicAct<'_>) -> bool {
    talk(kg_ipc::TalkAsk::Topic { chat, topic, act })
}

fn folders(ask: kg_ipc::FolderAsk<'_>) -> bool {
    talk(kg_ipc::TalkAsk::Folders(ask))
}

fn arrange(act: kg_ipc::ChatAct<'_>) -> bool {
    talk(kg_ipc::TalkAsk::Arrange(act))
}

fn seek(ask: kg_ipc::SearchAsk<'_>) -> bool {
    talk(kg_ipc::TalkAsk::Search(ask))
}

pub(crate) const fn bare(look: ForwardLook) -> kg_ipc::Bare {
    match look {
        ForwardLook::Whole => kg_ipc::Bare::Whole,
        ForwardLook::NoAuthor => kg_ipc::Bare::Author,
        ForwardLook::NoCaption => kg_ipc::Bare::Caption,
    }
}

pub(crate) const fn view(place: ChatPlace) -> kg_ipc::ChatView {
    match place.kind {
        ChatPlaceKind::All => kg_ipc::ChatView::All,
        ChatPlaceKind::Main => kg_ipc::ChatView::Main,
        ChatPlaceKind::Archive => kg_ipc::ChatView::Archive,
        ChatPlaceKind::Folder => kg_ipc::ChatView::Folder(place.folder),
    }
}

/// Прапорці `kg_ipc::folder_bits`. Спільною папку робить лише сервер.
pub(crate) fn flags(rules: FolderRules) -> u32 {
    use kg_ipc::folder_bits as bits;
    let all = [
        (rules.contacts, bits::CONTACTS),
        (rules.strangers, bits::STRANGERS),
        (rules.groups, bits::GROUPS),
        (rules.channels, bits::BROADCASTS),
        (rules.bots, bits::BOTS),
        (rules.no_muted, bits::NO_MUTED),
        (rules.no_read, bits::NO_READ),
        (rules.no_archived, bits::NO_ARCHIVED),
    ];
    let on = all.into_iter().filter(|(on, _)| *on);
    on.fold(0, |flags, (_, bit)| flags | bit)
}
