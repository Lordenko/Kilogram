//! Дії над кількома чатами й повідомленнями, переходи, хто прочитав, скарга, запрошення й теги
//! папок: типи й команди для Dart.

use flutter_rust_bridge::frb;

use super::duty::ReactionMarkInfo;
use super::talk::{ChatPlace, ForwardLook, MarkInfo, bare, view};
use super::{ChatRefusedWhy, PickedLook, send};
use crate::marks::pack;

/// Новина про дії: заповнено рівно одне поле.
#[derive(Clone)]
pub struct ActInfo {
    /// Де те, до чого переходимо.
    pub place: Option<PlaceInfo>,
    /// Хто прочитав і відреагував.
    pub who: Option<WhoInfo>,
    /// Хід скарги.
    pub reported: Option<ReportInfo>,
    /// Посилання на повідомлення.
    pub link: Option<MessageLinkInfo>,
    /// Посилання папки.
    pub invites: Option<InviteListInfo>,
    /// Запрошення в папку, на яке привело посилання.
    pub invited: Option<InvitedInfo>,
    /// Теги папок.
    pub tags: Option<TagListInfo>,
}

/// Те саме, що `kg_ipc::chat_acts`: що можна зробити з чатом.
#[expect(
    clippy::struct_excessive_bools,
    reason = "Dart читає кожне окремо, а зашифрованих бітів йому не треба"
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChatActs {
    /// Очистити історію в себе.
    pub clear: bool,
    /// І в співрозмовника теж.
    pub clear_both: bool,
    /// Прибрати чат.
    pub delete: bool,
    /// І в співрозмовника теж.
    pub delete_both: bool,
    /// Прибрати — це вийти.
    pub leave: bool,
    /// Видалити в усіх: ми — власник.
    pub destroy: bool,
    /// Змінити автовидалення.
    pub lives: bool,
    /// Вимкнути звук.
    pub mute: bool,
    /// Поскаржитись.
    pub report: bool,
    /// На повідомлення є посилання.
    pub link: bool,
    /// Позначити прочитаним чи непрочитаним.
    pub mark: bool,
}

/// Те саме, що `kg_ipc::ReplyTo`: на що відповідь. Самого тексту фрагмента тут немає: ядро бере
/// його зі своєї бази.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReplySpot {
    /// Повідомлення; 0 — ні на що.
    pub id: i64,
    /// Де починається фрагмент, одиниць UTF-16.
    pub start: u16,
    /// Скільки одиниць; 0 — відповідь на все повідомлення.
    pub len: u16,
}

impl From<ReplySpot> for kg_ipc::ReplyTo {
    fn from(from: ReplySpot) -> Self {
        Self {
            id: from.id,
            start: from.start,
            len: from.len,
        }
    }
}

/// Що зробити з вибраними чатами. Чого з котримось не можна, те ядро минає.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowAct {
    /// Прочитано.
    Read,
    /// Непрочитано.
    Unread,
    /// В архів.
    Archive,
    /// З архіву.
    Unarchive,
    /// Очистити історію в себе.
    Clear,
    /// І в співрозмовника теж.
    ClearBoth,
    /// Прибрати чат: з групи й каналу — вийти.
    Delete,
    /// І в співрозмовника теж.
    DeleteBoth,
    /// Видалити свою групу чи канал в усіх.
    Destroy,
}

/// Куди перейти в розмові.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeekTo {
    /// До найстарішої згадки, якої ще не бачили.
    Mention,
    /// До найстарішої реакції, якої ще не бачили.
    Reaction,
    /// На початок.
    Start,
    /// Нікуди: усі згадки побачено.
    MentionsSeen,
    /// Так само — реакції.
    ReactionsSeen,
}

/// Місце, до якого переходимо; повідомлення 0 — такого немає.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlaceInfo {
    /// Чат.
    pub chat: i64,
    /// Тема; 0 — без теми.
    pub topic: i32,
    /// Повідомлення.
    pub id: i64,
}

/// Те саме, що `kg_ipc::Someone`.
#[derive(Clone)]
pub struct SomeoneInfo {
    /// Число людини чи каналу.
    pub peer: i64,
    /// Ім'я.
    pub name: String,
    /// Номер фото; 0 — немає.
    pub photo: i64,
    /// Коли, Unix; 0 — невідомо.
    pub date: i32,
    /// Чим відреагувала; `None` — лише прочитала.
    pub mark: Option<ReactionMarkInfo>,
}

/// Те саме, що `kg_ipc::WhoList`.
#[derive(Clone)]
pub struct WhoInfo {
    /// Чат.
    pub chat: i64,
    /// Повідомлення.
    pub id: i64,
    /// Сервер ще відповідає.
    pub loading: bool,
    /// Хто прочитав, сервер скаже: повідомлення свіже, а чат малий.
    pub known: bool,
    /// Люди: спершу ті, хто відреагував.
    pub all: Vec<SomeoneInfo>,
}

/// Крок скарги.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReportStep {
    /// Вибрати варіант.
    Choose,
    /// Пояснити; можна й не пояснювати.
    Explain,
    /// Пояснити: без цього скарги не візьмуть.
    MustExplain,
    /// Прийнято.
    Done,
    /// Не вийшло.
    Failed,
}

/// Те саме, що `kg_ipc::ReportInfo`.
#[derive(Clone)]
pub struct ReportInfo {
    /// На який чат.
    pub chat: i64,
    /// Що далі.
    pub step: ReportStep,
    /// Заголовок вибору.
    pub title: String,
    /// Варіанти, як їх назвав сервер.
    pub options: Vec<String>,
}

/// Посилання на повідомлення.
#[derive(Clone)]
pub struct MessageLinkInfo {
    /// Чат.
    pub chat: i64,
    /// Повідомлення.
    pub id: i64,
    /// Адреса; порожня — її немає.
    pub url: String,
}

/// Те саме, що `kg_ipc::InviteChat`.
#[derive(Clone)]
pub struct InviteChatInfo {
    /// Чат.
    pub chat: i64,
    /// Назва.
    pub title: String,
    /// Сюди можна запросити, або ми тут уже є.
    pub on: bool,
}

/// Одне посилання папки.
#[derive(Clone)]
pub struct InviteInfo {
    /// Яким номером його відкликати.
    pub at: u16,
    /// Адреса.
    pub url: String,
    /// Скільки чатів воно відкриває.
    pub chats: u16,
}

/// Те саме, що `kg_ipc::InviteList`.
#[derive(Clone)]
pub struct InviteListInfo {
    /// Папка.
    pub folder: i32,
    /// Сервер ще відповідає.
    pub loading: bool,
    /// Чому не вийшло.
    pub why: Option<ChatRefusedWhy>,
    /// Самі посилання.
    pub invites: Vec<InviteInfo>,
    /// Чати папки: якими можна поділитись.
    pub chats: Vec<InviteChatInfo>,
}

/// Те саме, що `kg_ipc::Invited`.
#[derive(Clone)]
pub struct InvitedInfo {
    /// Посилання діє.
    pub found: bool,
    /// Назва папки.
    pub title: String,
    /// Папка вже є: можна лише додати чати.
    pub joined: bool,
    /// Чати; `on` — ми там уже є.
    pub chats: Vec<InviteChatInfo>,
}

/// Колір тегу однієї папки.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TagInfo {
    /// Папка.
    pub folder: i32,
    /// Який із семи кольорів.
    pub color: u8,
}

/// Те саме, що `kg_ipc::TagList`.
#[derive(Clone)]
pub struct TagListInfo {
    /// Показувати їх.
    pub on: bool,
    /// Можна вмикати: це функція Premium.
    pub allowed: bool,
    /// Папки, що мають тег.
    pub tags: Vec<TagInfo>,
}

/// Зробити одне й те саме з кількома чатами. `false` — їх забагато.
#[frb(sync)]
pub fn act_on_chats(act: RowAct, chats: Vec<i64>) -> bool {
    use kg_ipc::RowAct as To;
    let act = match act {
        RowAct::Read => To::Read(true),
        RowAct::Unread => To::Read(false),
        RowAct::Archive => To::Archive(true),
        RowAct::Unarchive => To::Archive(false),
        RowAct::Clear => To::Clear { both: false },
        RowAct::ClearBoth => To::Clear { both: true },
        RowAct::Delete => To::Delete { both: false },
        RowAct::DeleteBoth => To::Delete { both: true },
        RowAct::Destroy => To::Destroy,
    };
    row(act, &chats)
}

/// Вимкнути звук чатів до цього часу, Unix; 0 — увімкнути, `i32::MAX` — назавжди.
#[frb(sync)]
pub fn mute_chats(until: i32, chats: Vec<i64>) -> bool {
    row(kg_ipc::RowAct::Mute(until), &chats)
}

/// Закріпити кілька чатів у цьому списку чи відкріпити.
#[frb(sync)]
pub fn pin_chats(place: ChatPlace, on: bool, chats: Vec<i64>) -> bool {
    row(kg_ipc::RowAct::Pin(view(place), on), &chats)
}

/// Прочитати все в цьому списку, зокрема те, чого на екрані немає.
#[frb(sync)]
pub fn read_all_chats(place: ChatPlace) {
    act(kg_ipc::ActAsk::ReadAll(view(place)));
}

/// Скільки живуть нові повідомлення чату, секунд; 0 — завжди.
#[frb(sync)]
pub fn set_chat_lives(chat: i64, seconds: u32) {
    act(kg_ipc::ActAsk::Lives { chat, seconds });
}

/// Видалити кілька повідомлень чи прибрати ненадіслані: усі або жодного. `false` — їх забагато.
#[frb(sync)]
pub fn delete_messages(chat: i64, for_all: bool, ids: Vec<i64>) -> bool {
    with(&numbers(&ids), |ids| kg_ipc::ActAsk::Delete {
        chat,
        for_all,
        ids,
    })
}

/// Переслати повідомлення одного чату в кілька; чат 0 — «Збережене». `false` — чогось забагато.
#[frb(sync)]
pub fn spread_messages(from: i64, to: Vec<PlaceInfo>, ids: Vec<i64>, look: ForwardLook) -> bool {
    let to: Vec<(i64, i32)> = to.iter().map(|to| (to.chat, to.topic)).collect();
    let to = kg_ipc::Places::pack(&to);
    let bare = bare(look);
    kg_ipc::Places::new(&to).is_ok_and(|to| {
        with(&numbers(&ids), |ids| kg_ipc::ActAsk::Spread {
            from,
            bare,
            to,
            ids,
        })
    })
}

/// Перейти в розмові. Відповідь — `act.place`.
#[frb(sync)]
pub fn seek_in_chat(chat: i64, topic: i32, to: SeekTo) {
    let to = match to {
        SeekTo::Mention => kg_ipc::Seek::Mention,
        SeekTo::Reaction => kg_ipc::Seek::Reaction,
        SeekTo::Start => kg_ipc::Seek::Start,
        SeekTo::MentionsSeen => kg_ipc::Seek::MentionsSeen,
        SeekTo::ReactionsSeen => kg_ipc::Seek::ReactionsSeen,
    };
    act(kg_ipc::ActAsk::Seek { chat, topic, to });
}

/// До першого повідомлення з цього часу, Unix. Відповідь — `act.place`.
#[frb(sync)]
pub fn seek_date(chat: i64, topic: i32, date: i32) {
    let to = kg_ipc::Seek::Date(date.max(1));
    act(kg_ipc::ActAsk::Seek { chat, topic, to });
}

/// Хто прочитав і хто відреагував. Відповідь — `act.who`.
#[frb(sync)]
pub fn ask_who(chat: i64, id: i64) {
    act(kg_ipc::ActAsk::Who { chat, id });
}

/// Почати скаргу на ці повідомлення чату. Відповідь — `act.reported`.
#[frb(sync)]
pub fn report_messages(chat: i64, ids: Vec<i64>) -> bool {
    with(&numbers(&ids), |ids| kg_ipc::ActAsk::Report {
        chat,
        option: None,
        comment: "",
        ids,
    })
}

/// Далі: котрий із показаних варіантів і пояснення. `false` — воно задовге.
#[frb(sync)]
pub fn go_on_report(chat: i64, option: u8, comment: String) -> bool {
    with(&numbers(&[]), |ids| kg_ipc::ActAsk::Report {
        chat,
        option: Some(option),
        comment: &comment,
        ids,
    })
}

/// Посилання на повідомлення. Відповідь — `act.link`.
#[frb(sync)]
pub fn ask_message_link(chat: i64, id: i64) {
    act(kg_ipc::ActAsk::Link { chat, id });
}

/// Переглянути розмову, не позначаючи прочитаною; `at` — як в `open_chat`.
#[frb(sync)]
pub fn peek_chat(chat: i64, topic: i32, at: i64) {
    act(kg_ipc::ActAsk::Peek { chat, topic, at });
}

/// Посилання папки. Відповідь — `act.invites`.
#[frb(sync)]
pub fn show_invites(folder: i32) {
    act(kg_ipc::ActAsk::Invites(kg_ipc::InviteAsk::Show(folder)));
}

/// Створити посилання на ці чати папки. `false` — їх забагато.
#[frb(sync)]
pub fn create_invite(folder: i32, chats: Vec<i64>) -> bool {
    with(&numbers(&chats), |chats| {
        kg_ipc::ActAsk::Invites(kg_ipc::InviteAsk::New { folder, chats })
    })
}

/// Відкликати посилання: котре з показаних.
#[frb(sync)]
pub fn drop_invite(folder: i32, at: u16) {
    let ask = kg_ipc::InviteAsk::Drop { folder, at };
    act(kg_ipc::ActAsk::Invites(ask));
}

/// Прийняти запрошення, показане останнім: лише ці чати.
#[frb(sync)]
pub fn accept_invite(chats: Vec<i64>) -> bool {
    with(&numbers(&chats), |chats| {
        kg_ipc::ActAsk::Invites(kg_ipc::InviteAsk::Join(chats))
    })
}

/// Показувати теги папок чи ні.
#[frb(sync)]
pub fn show_tags(on: bool) {
    act(kg_ipc::ActAsk::Tags(kg_ipc::TagAsk::Show(on)));
}

/// Колір тегу папки; `None` — без тегу.
#[frb(sync)]
pub fn color_tag(folder: i32, color: Option<u8>) {
    act(kg_ipc::ActAsk::Tags(kg_ipc::TagAsk::Color {
        folder,
        color,
    }));
}

/// Замінити файл надісланого повідомлення першим із вибраних: `look` — чим його показати, `hd` — як
/// у [`crate::api::PickedHow`]. Щоб він пішов як фото чи відео, для нього вже мусила прийти
/// `picture`. `false` — підпис задовгий.
#[frb(sync)]
pub fn replace_file(
    chat: i64,
    id: i64,
    text: String,
    marks: Vec<MarkInfo>,
    look: PickedLook,
    hd: bool,
) -> bool {
    #[cfg(target_os = "linux")]
    {
        let sending = crate::pictures::Asked {
            chat,
            to: crate::pictures::SendTo::Instead(id),
            caption: (pack(&text, marks), text),
            looks: vec![look],
            hd,
            quiet: false,
            once: None,
            later: 0,
        };
        crate::pictures::send_picked(sending)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (chat, id, pack(&text, marks), look, hd);
        false
    }
}

fn act(ask: kg_ipc::ActAsk<'_>) -> bool {
    send(&kg_ipc::ToCore::Act(ask))
}

fn numbers(ids: &[i64]) -> Vec<u8> {
    kg_ipc::Numbers::pack(ids)
}

/// `false` — чисел забагато: ядру нічого не надіслано.
fn with<'a>(ids: &'a [u8], ask: impl FnOnce(kg_ipc::Numbers<'a>) -> kg_ipc::ActAsk<'a>) -> bool {
    kg_ipc::Numbers::new(ids).is_ok_and(|ids| act(ask(ids)))
}

fn row(act: kg_ipc::RowAct, chats: &[i64]) -> bool {
    with(&numbers(chats), |chats| kg_ipc::ActAsk::Chats {
        act,
        chats,
    })
}
