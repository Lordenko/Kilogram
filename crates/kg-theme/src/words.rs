//! Словник формату: усе, що дизайн може назвати. З цих таблиць беруть своє валідатор, схема, набір
//! для нейронки й Dart (`app/lib/src/design/generated.dart`), тож перелік один.
//!
//! Бракує кольору, розміру чи іконки — додай рядок сюди, значення — в обидва боки
//! `designs/standard.json`, і запусти `cargo run -p kg-theme --bin kg-design -- dart`. Порядок
//! рядків нічого не означає: між Rust і Dart номери ходять лише в межах однієї збірки.

/// Від чого залежить колір.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vary {
    One,
    /// Рядок списку: звичайний, під вказівником, відкритий.
    Row,
    /// Бульбашка: чужа й своя.
    Side,
}

impl Vary {
    /// Кінцівки ключів.
    pub const fn tails(self) -> &'static [&'static str] {
        match self {
            Self::One => &[""],
            Self::Row => &["", "_over", "_active"],
            Self::Side => &["_in", "_out"],
        }
    }
}

/// Роль кольору.
#[derive(Debug)]
pub struct Paint {
    pub key: &'static str,
    pub vary: Vary,
    pub about: &'static str,
}

const fn one(key: &'static str, about: &'static str) -> Paint {
    Paint {
        key,
        vary: Vary::One,
        about,
    }
}

const fn row(key: &'static str, about: &'static str) -> Paint {
    Paint {
        key,
        vary: Vary::Row,
        about,
    }
}

const fn side(key: &'static str, about: &'static str) -> Paint {
    Paint {
        key,
        vary: Vary::Side,
        about,
    }
}

pub const PAINTS: &[Paint] = &[
    // Загальне.
    one("window_bg", "background of panels, menus and dialogs"),
    one("window_bg_over", "the same background under the pointer"),
    one("window_bg_ripple", "the same background while pressed"),
    one("window_fg", "main text on window_bg"),
    one("window_sub_fg", "secondary text on window_bg"),
    one("window_bold_fg", "headings on window_bg"),
    one("accent_bg", "filled highlights: switches, badges, progress"),
    one("accent_fg", "text and icons on accent_bg"),
    one("link_fg", "links and text buttons on window_bg"),
    one("line", "thin lines between panes"),
    one("shadow", "shadow under menus and floating buttons"),
    one("layer_bg", "shade over the window behind the main menu"),
    one("good_fg", "text about success on window_bg"),
    one("danger_fg", "destructive actions and errors on window_bg"),
    one(
        "danger_bg_over",
        "background of a destructive action under the pointer",
    ),
    one("button_bg", "main button"),
    one("button_bg_over", "main button under the pointer"),
    one("button_fg", "text on the main button"),
    one(
        "button_light_bg_over",
        "background of a text button under the pointer",
    ),
    one("icon_fg", "icons on window_bg"),
    one("icon_fg_over", "icons on window_bg under the pointer"),
    one("disabled_fg", "text and icons that cannot be used now"),
    one("input_line", "border of a text field"),
    one("input_line_active", "border of the focused text field"),
    one("placeholder_fg", "hint inside an empty text field"),
    one("search_bg", "search field"),
    one("search_bg_active", "focused search field"),
    one("scroll_bar", "scroll bar"),
    one("focus", "frame around what the keyboard is on"),
    one("secret_fg", "badge of a secret chat"),
    // Список чатів.
    row("list_bg", "chat list row"),
    row("list_name", "chat title"),
    row("list_icon", "group, channel and bot icon before the title"),
    row("list_text", "last message"),
    row("list_service", "author of the last message, kind of media"),
    row("list_date", "time of the last message"),
    row("list_draft", "word Draft"),
    row("list_sent", "ticks of a sent message"),
    row("list_sending", "clock of a message on its way"),
    row("list_unread_bg", "unread counter"),
    row(
        "list_unread_muted_bg",
        "unread counter of a muted chat, pin",
    ),
    row("list_unread_fg", "number in the unread counter"),
    row("list_verified_bg", "verified badge"),
    row("list_verified_fg", "tick inside the verified badge"),
    row("list_scam", "scam and fake badge"),
    row("list_secret", "lock of a secret chat"),
    row("list_online", "dot of a person who is online"),
    // Папки.
    row("folders_bg", "column of folders"),
    row("folders_fg", "folder name"),
    row("folders_icon", "folder icon"),
    one("folders_badge_bg", "unread counter of a folder"),
    one(
        "folders_badge_muted_bg",
        "unread counter of a folder with muted chats only",
    ),
    one("folders_badge_fg", "number in the counter of a folder"),
    // Шапка чату.
    one("header_bg", "bar above the chat and above the chat list"),
    one("header_title", "chat title in the bar"),
    one("header_status", "line under the title"),
    one("header_status_active", "typing and online in that line"),
    // Тло чату.
    one(
        "chat_bg_1",
        "chat background, top left corner of the gradient",
    ),
    one("chat_bg_2", "chat background, top right corner"),
    one("chat_bg_3", "chat background, bottom right corner"),
    one("chat_bg_4", "chat background, bottom left corner"),
    one(
        "chat_pattern",
        "built-in line pattern over the gradient; transparent hides it",
    ),
    one(
        "service_bg",
        "pill with a date or an event over the chat background",
    ),
    one("service_fg", "text in that pill"),
    one("unread_bar_bg", "strip above the first unread message"),
    one("unread_bar_fg", "text of that strip"),
    one("select", "layer over a selected or highlighted message"),
    one("to_end_bg", "round button that scrolls to the end"),
    one("to_end_fg", "arrow in that button"),
    // Бульбашка.
    side("bubble_bg", "message bubble"),
    side("bubble_shadow", "thin shadow under the bubble"),
    side("bubble_text", "message text"),
    side("bubble_link", "links in the text"),
    side("bubble_mono", "monospace text"),
    side(
        "bubble_service",
        "forwarded from, quote title, file actions",
    ),
    side("bubble_date", "time, edited, file size"),
    side("bubble_state", "ticks and clock next to the time"),
    side("bubble_quote_line", "vertical line of a quote"),
    side(
        "bubble_file_bg",
        "round button of a file or a voice message",
    ),
    side("bubble_file_fg", "icon in that button"),
    side("bubble_wave", "part of a voice message still to hear"),
    side("bubble_wave_active", "part already heard"),
    side("bubble_reaction_bg", "reaction"),
    side("bubble_reaction_fg", "number of a reaction"),
    side("bubble_reaction_mine_bg", "reaction with yours in it"),
    side("bubble_reaction_mine_fg", "its number"),
    one("media_bg", "pill with time over a picture"),
    one("media_fg", "text in that pill"),
    one("keyboard_bg", "button of a bot under its message"),
    one("keyboard_fg", "text of that button"),
    // Люди.
    one("peer_1", "name of a person in a group, colour 1 of 7"),
    one("peer_2", "colour 2"),
    one("peer_3", "colour 3"),
    one("peer_4", "colour 4"),
    one("peer_5", "colour 5"),
    one("peer_6", "colour 6"),
    one("peer_7", "colour 7"),
    one("avatar_1", "avatar without a photo, colour 1 of 7, top"),
    one("avatar_2", "colour 2, top"),
    one("avatar_3", "colour 3, top"),
    one("avatar_4", "colour 4, top"),
    one("avatar_5", "colour 5, top"),
    one("avatar_6", "colour 6, top"),
    one("avatar_7", "colour 7, top"),
    one("avatar_1_end", "colour 1, bottom"),
    one("avatar_2_end", "colour 2, bottom"),
    one("avatar_3_end", "colour 3, bottom"),
    one("avatar_4_end", "colour 4, bottom"),
    one("avatar_5_end", "colour 5, bottom"),
    one("avatar_6_end", "colour 6, bottom"),
    one("avatar_7_end", "colour 7, bottom"),
    one("avatar_saved", "avatar of Saved messages, top"),
    one("avatar_saved_end", "avatar of Saved messages, bottom"),
    one("avatar_archive", "avatar of the archive"),
    one("avatar_fg", "letters in an avatar"),
    // Поле вводу.
    one("composer_bg", "area with the message field"),
    one("composer_fg", "text in the message field"),
    one(
        "composer_to",
        "who gets the message, in the field and above the text",
    ),
    one("composer_icon", "icons around the field"),
    one("composer_icon_over", "the same icons under the pointer"),
    one("composer_send", "send button"),
    one(
        "composer_title",
        "title of the message being answered or edited",
    ),
    one("composer_record", "recording in progress"),
];

/// Скільки кольорів у таблиці: роль, помножена на її стани.
pub fn slots() -> usize {
    PAINTS.iter().map(|paint| paint.vary.tails().len()).sum()
}

/// Ключі всіх кольорів у порядку місць.
pub fn slot_keys() -> impl Iterator<Item = String> {
    PAINTS.iter().flat_map(|paint| {
        paint
            .vary
            .tails()
            .iter()
            .map(move |tail| format!("{}{tail}", paint.key))
    })
}

/// Роль тексту: розмір і насиченість.
#[derive(Debug)]
pub struct TextRole {
    pub key: &'static str,
    /// Найменший розмір: дрібнішого не прочитати.
    pub min: f64,
    pub about: &'static str,
}

const fn text(key: &'static str, min: f64, about: &'static str) -> TextRole {
    TextRole { key, min, about }
}

pub const TEXTS: &[TextRole] = &[
    text("body", 12.0, "text of panels, menus and settings"),
    text("title", 13.0, "title of a panel or a dialog"),
    text("section", 12.0, "heading of a group of settings"),
    text("small", 10.0, "notes under a setting"),
    text("button", 12.0, "text of a button"),
    text("list_name", 12.0, "chat title in the list"),
    text("list_text", 11.0, "last message in the list"),
    text("list_date", 10.0, "time in the list"),
    text("badge", 9.0, "number in an unread counter"),
    text("folder", 9.0, "folder name"),
    text("header_title", 12.0, "title above the chat"),
    text("header_status", 11.0, "line under that title"),
    text("message", 12.0, "message text"),
    text("author", 12.0, "author above a message in a group"),
    text("message_date", 9.0, "time of a message"),
    text("service", 11.0, "dates and events between messages"),
    text("composer", 12.0, "message field"),
    text("mono", 11.0, "monospace text"),
];

pub const WEIGHTS: &[(&str, i32)] = &[("regular", 400), ("semibold", 600), ("bold", 700)];

/// Вбудовані шрифти інтерфейсу: назва у форматі й родина в `app/pubspec.yaml`.
pub const FONTS: &[(&str, &str)] = &[
    ("open_sans", "Open Sans"),
    ("inter", "Inter"),
    ("roboto", "Roboto"),
];

/// Що можна назвати значенням властивості.
#[derive(Clone, Copy, Debug)]
pub enum Kind {
    Number(f64, f64),
    Flag,
    /// Одне з названого; у Dart іде номер.
    Choice(&'static [&'static str]),
    Paint,
    Text,
    Icon,
    /// Ім'я з `images`.
    Image,
    /// Поле екрана.
    Field,
    /// Булеве поле екрана.
    Condition,
    /// Дія екрана.
    Action,
}

/// Властивість компонента чи віджета.
#[derive(Debug)]
pub struct Prop {
    pub key: &'static str,
    pub kind: Kind,
    /// Без неї віджет не має змісту.
    pub needed: bool,
    pub about: &'static str,
}

const fn prop(key: &'static str, kind: Kind, about: &'static str) -> Prop {
    Prop {
        key,
        kind,
        needed: false,
        about,
    }
}

const fn needed(prop: Prop) -> Prop {
    Prop {
        needed: true,
        ..prop
    }
}

const fn number(key: &'static str, min: f64, max: f64, about: &'static str) -> Prop {
    prop(key, Kind::Number(min, max), about)
}

/// Компонент: те, що малює Dart, а дизайн лише налаштовує.
#[derive(Debug)]
pub struct Component {
    pub key: &'static str,
    pub props: &'static [Prop],
}

pub const COMPONENTS: &[Component] = &[
    Component {
        key: "window",
        props: &[
            number("list_width", 260.0, 540.0, "width of the chat list"),
            number(
                "chat_min_width",
                380.0,
                600.0,
                "the list and the chat stay side by side while the chat has this much",
            ),
            number("folders_width", 48.0, 120.0, "width of the folder column"),
            number(
                "header_height",
                40.0,
                80.0,
                "height of the bars above the list and the chat",
            ),
        ],
    },
    Component {
        key: "avatar",
        props: &[prop(
            "shape",
            Kind::Choice(&["circle", "rounded", "square"]),
            "shape of every avatar",
        )],
    },
    Component {
        key: "list",
        props: &[
            number("row_height", 44.0, 100.0, "height of a chat list row"),
            number(
                "row_radius",
                0.0,
                24.0,
                "corner radius of the row background",
            ),
            number(
                "row_inset",
                0.0,
                12.0,
                "gap between the row background and the edges of the list",
            ),
        ],
    },
    Component {
        key: "chat",
        props: &[
            prop("image", Kind::Image, "picture over the background gradient"),
            number("image_opacity", 0.0, 1.0, "how visible that picture is"),
            number(
                "service_radius",
                0.0,
                20.0,
                "corner radius of the date pill",
            ),
        ],
    },
    Component {
        key: "bubble",
        props: &[
            number("max_width", 240.0, 900.0, "widest bubble"),
            number("radius", 0.0, 24.0, "corner radius"),
            number(
                "radius_joined",
                0.0,
                24.0,
                "corner radius next to another message of the same author",
            ),
            prop(
                "tail",
                Kind::Flag,
                "small tail at the last message of a group",
            ),
            number("padding_x", 4.0, 24.0, "left and right padding"),
            number("padding_y", 2.0, 20.0, "top and bottom padding"),
            number("gap", 0.0, 20.0, "space above a message"),
            number(
                "gap_joined",
                0.0,
                20.0,
                "space above the next message of the same author",
            ),
            number(
                "margin_near",
                0.0,
                60.0,
                "space between the bubble and the edge it is attached to",
            ),
            number("margin_far", 0.0, 200.0, "least space on the other side"),
            number("avatar", 24.0, 48.0, "avatar next to messages of a group"),
        ],
    },
    Component {
        key: "composer",
        props: &[
            number("min_height", 36.0, 80.0, "height of the empty message area"),
            number(
                "max_height",
                80.0,
                400.0,
                "the field scrolls after this height",
            ),
        ],
    },
    Component {
        key: "menu",
        props: &[
            number("radius", 0.0, 20.0, "corner radius of menus and dialogs"),
            number("item_height", 28.0, 56.0, "height of a menu item"),
        ],
    },
    Component {
        key: "button",
        props: &[
            number("radius", 0.0, 24.0, "corner radius of buttons"),
            number("height", 32.0, 56.0, "height of buttons"),
        ],
    },
    Component {
        key: "settings",
        props: &[
            number("row_height", 36.0, 72.0, "height of a settings row"),
            number("padding_x", 8.0, 40.0, "left and right padding of settings"),
        ],
    },
];

/// Іконка: ключ у форматі й файл у `Telegram/Resources/icons/` зразка. Копії, вже прозорі, —
/// `app/assets/icons/`; кладе їх `third_party/tdesktop/import.py` за цими ж рядками.
#[derive(Debug)]
pub struct Icon {
    pub key: &'static str,
    pub from: &'static str,
}

const fn icon(key: &'static str, from: &'static str) -> Icon {
    Icon { key, from }
}

/// Знаки, якими застосунок каже про захист і справжність. Вузлом `icon` їх не малюють: дизайн
/// поставив би замок біля звичайного чату чи галочку біля шахрая (`SECURITY.md`, інваріант 14).
pub const SIGNS: &[&str] = &["lock", "unlock", "verified_star", "verified_check"];

/// Іконки для вузла `icon`.
pub fn free_icons() -> impl Iterator<Item = &'static str> + Clone {
    let icons = ICONS.iter().map(|icon| icon.key);
    icons.filter(|key| !SIGNS.contains(key))
}

pub const ICONS: &[Icon] = &[
    // Навігація й шапки.
    icon("menu", "dialogs/dialogs_menu"),
    icon("back", "title_back"),
    icon("close", "dialogs/dialogs_cancel_search"),
    icon("search", "top_bar_search"),
    icon("more", "info/edit/dotsmini"),
    icon("call", "top_bar_call"),
    icon("video_call", "calls/call_camera_active"),
    icon("down", "history_down_arrow"),
    icon("arrow_right", "menu/submenu_arrow"),
    icon("lock", "dialogs/dialogs_lock_on"),
    icon("unlock", "dialogs/dialogs_lock_off"),
    icon("calendar", "dialogs/dialogs_calendar"),
    // Рядок списку.
    icon("group", "dialogs/dialogs_chat"),
    icon("channel", "dialogs/dialogs_channel"),
    icon("bot", "dialogs/dialogs_bot"),
    icon("forum", "dialogs/dialogs_forum"),
    icon("pinned", "dialogs/dialogs_pinned"),
    icon("muted", "dialogs/dialogs_mute"),
    icon("mention", "dialogs/dialogs_mention"),
    icon("reaction", "dialogs/dialogs_reaction"),
    icon("sent", "dialogs/dialogs_sent"),
    icon("received", "dialogs/dialogs_received"),
    icon("sending", "dialogs/dialogs_sending"),
    icon("verified_star", "dialogs/dialogs_verified_star"),
    icon("verified_check", "dialogs/dialogs_verified_check"),
    icon("saved_avatar", "dialogs/avatar_notes"),
    icon("topic_arrow", "dialogs/dialogs_topic_arrow"),
    // Бульбашка.
    icon("views", "history_views"),
    icon("replies", "history_replies"),
    icon("bubble_pin", "history_pin"),
    icon("bubble_tail", "bubble_tail"),
    icon("bubble_sent", "history_sent"),
    icon("bubble_received", "history_received"),
    icon("file", "history_file_document"),
    icon("file_download", "history_file_download"),
    icon("file_cancel", "history_file_cancel"),
    icon("play", "history_file_play"),
    icon("pause", "history_file_pause"),
    // Поле вводу.
    icon("attach", "chat/input_attach"),
    icon("emoji", "chat/input_smile_face"),
    icon("send", "chat/input_send"),
    icon("save", "chat/input_save"),
    icon("record_voice", "chat/input_record"),
    icon("record_round", "chat/input_video"),
    icon("composer_reply", "chat/input_reply_settings"),
    icon("composer_edit", "chat/input_edit"),
    icon("composer_forward", "chat/input_forward"),
    icon("schedule", "chat/input_schedule"),
    icon("scheduled", "chat/input_scheduled"),
    icon("silent", "chat/input_silent"),
    icon("silent_on", "chat/input_silent_on"),
    icon("bot_keyboard", "chat/input_bot_keyboard"),
    icon("bot_command", "chat/input_bot_command"),
    icon("timer", "chat/input_autodelete"),
    // Меню.
    icon("reply", "menu/reply"),
    icon("edit", "menu/edit"),
    icon("copy", "menu/copy"),
    icon("link", "menu/link"),
    icon("forward", "menu/forward"),
    icon("delete", "menu/delete"),
    icon("pin", "menu/pin"),
    icon("unpin", "menu/unpin"),
    icon("select", "menu/select"),
    icon("download", "menu/download"),
    icon("image", "menu/image"),
    icon("info", "menu/info"),
    icon("read", "menu/read"),
    icon("unread", "menu/unread"),
    icon("mute", "menu/mute"),
    icon("unmute", "menu/unmute"),
    icon("archive", "menu/archive"),
    icon("unarchive", "menu/unarchive"),
    icon("folder_add", "menu/add_to_folder"),
    icon("leave", "menu/leave"),
    icon("block", "menu/block"),
    icon("unblock", "menu/unblock"),
    icon("report", "menu/report"),
    icon("poll", "menu/create_poll"),
    icon("translate", "menu/translate"),
    icon("stickers", "menu/stickers"),
    icon("gif", "menu/gif"),
    icon("sound", "menu/sound_enable"),
    icon("sound_off", "menu/sound_disable"),
    icon("topics", "menu/topics"),
    icon("discussion", "menu/discussion"),
    icon("restart", "menu/restart_bot"),
    icon("add", "menu/add"),
    icon("remove", "menu/remove"),
    icon("ttl", "menu/timer"),
    icon("clear", "menu/clear"),
    icon("show_in_chat", "menu/show_in_chat"),
    // Головне меню й налаштування.
    icon("settings", "menu/settings"),
    icon("saved", "menu/saved_messages"),
    icon("contacts", "menu/profile"),
    icon("groups", "menu/groups"),
    icon("night", "menu/night_mode"),
    icon("palette", "menu/palette"),
    icon("add_account", "menu/add_account"),
    icon("devices", "menu/devices"),
    icon("permissions", "menu/permissions"),
    icon("notifications", "menu/info_notifications"),
    icon("network", "menu/network"),
    icon("storage", "menu/storage"),
    icon("two_step", "menu/2sv_on"),
    icon("two_step_off", "menu/2sv_off"),
    icon("qr", "menu/qr_code"),
    icon("phone", "menu/phone"),
    icon("fake", "menu/fake"),
    icon("spoiler", "menu/spoiler_on"),
    icon("fonts", "menu/fonts"),
    // Перегляд і плеєр.
    icon("viewer_next", "mediaview/next"),
    icon("viewer_save", "mediaview/download"),
    icon("viewer_more", "mediaview/more"),
    icon("viewer_rotate", "mediaview/rotate"),
    icon("photo_flip", "photo_editor/flip"),
    icon("photo_undo", "photo_editor/undo"),
    icon("fullscreen", "media_fullscreen_to"),
    icon("fullscreen_exit", "media_fullscreen_from"),
    icon("video_play", "media_video_play"),
    icon("player_play", "player/player_play"),
    icon("player_pause", "player/player_pause"),
    icon("player_close", "player/panel_close"),
    icon("player_previous", "player/player_backward"),
    icon("player_next", "player/player_forward"),
    icon("player_speed", "player/player_speed"),
    icon("volume", "player/player_volume_on"),
    icon("volume_off", "player/player_volume_off"),
    // Папки.
    icon("folder_all", "folders/folders_all"),
    icon("folder_unread", "folders/folders_unread"),
    icon("folder_unmuted", "folders/folders_unmuted"),
    icon("folder_private", "folders/folders_private"),
    icon("folder_group", "folders/folders_group"),
    icon("folder_channel", "folders/folders_channels"),
    icon("folder_bot", "folders/folders_bots"),
    icon("folder_custom", "folders/folders_custom"),
    icon("folder_setup", "folders/folders_setup"),
    icon("folder_edit", "folders/folders_edit"),
    icon("folder_favorite", "folders/folders_favorite"),
    icon("folder_home", "folders/folders_home"),
    icon("folder_work", "folders/folders_work"),
    icon("folder_study", "folders/folders_study"),
    icon("folder_money", "folders/folders_money"),
    icon("folder_game", "folders/folders_game"),
    icon("folder_sport", "folders/folders_sport"),
    icon("folder_travel", "folders/folders_travel"),
    icon("folder_airplane", "folders/folders_airplane"),
    icon("folder_book", "folders/folders_book"),
    icon("folder_cat", "folders/folders_cat"),
    icon("folder_crown", "folders/folders_crown"),
    icon("folder_flower", "folders/folders_flower"),
    icon("folder_light", "folders/folders_light"),
    icon("folder_like", "folders/folders_like"),
    icon("folder_love", "folders/folders_love"),
    icon("folder_mask", "folders/folders_mask"),
    icon("folder_note", "folders/folders_note"),
    icon("folder_palette", "folders/folders_palette"),
    icon("folder_party", "folders/folders_party"),
    icon("folder_trade", "folders/folders_trade"),
];

/// Скільки дітей у віджета.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Children {
    None,
    One,
    Many,
}

/// Віджет розкладки чи показу: однаковий на всіх екранах.
#[derive(Debug)]
pub struct Widget {
    pub key: &'static str,
    pub children: Children,
    pub props: &'static [Prop],
    pub about: &'static str,
}

const GAP: Prop = number("gap", 0.0, 64.0, "space between children");
const ALIGN: Prop = prop(
    "align",
    Kind::Choice(&["start", "center", "end", "stretch"]),
    "children across the direction",
);
const JUSTIFY: Prop = prop(
    "justify",
    Kind::Choice(&["start", "center", "end", "between"]),
    "children along the direction",
);
const COLOR: Prop = prop("color", Kind::Paint, "colour role");

/// Властивості кожного віджета.
pub const COMMON: &[Prop] = &[
    number(
        "flex",
        0.0,
        10.0,
        "share of the free space in a row or a column; text there must have it",
    ),
    prop("show_if", Kind::Condition, "show only while this is true"),
    prop("hide_if", Kind::Condition, "hide while this is true"),
];

pub const WIDGETS: &[Widget] = &[
    Widget {
        key: "row",
        children: Children::Many,
        props: &[GAP, ALIGN, JUSTIFY],
        about: "children from left to right",
    },
    Widget {
        key: "column",
        children: Children::Many,
        props: &[GAP, ALIGN, JUSTIFY],
        about: "children from top to bottom",
    },
    Widget {
        key: "stack",
        children: Children::Many,
        props: &[prop(
            "at",
            Kind::Choice(PLACES),
            "where children smaller than the first one go",
        )],
        about: "children on top of each other, the last one is above",
    },
    Widget {
        key: "pad",
        children: Children::One,
        props: &[
            number("left", 0.0, 64.0, "space on the left"),
            number("top", 0.0, 64.0, "space above"),
            number("right", 0.0, 64.0, "space on the right"),
            number("bottom", 0.0, 64.0, "space below"),
        ],
        about: "space around the child",
    },
    Widget {
        key: "size",
        children: Children::One,
        props: &[
            number("width", 0.0, 600.0, "fixed width"),
            number("height", 0.0, 200.0, "fixed height"),
        ],
        about: "fixed size of the child",
    },
    Widget {
        key: "place",
        children: Children::One,
        props: &[prop(
            "at",
            Kind::Choice(PLACES),
            "where the child goes in the free space",
        )],
        about: "child at one side of the free space",
    },
    Widget {
        key: "surface",
        children: Children::One,
        props: &[
            COLOR,
            number("radius", 0.0, 40.0, "corner radius"),
            prop("border", Kind::Paint, "colour role of a border 1 px wide"),
            prop(
                "image",
                Kind::Image,
                "picture over that colour, behind the child",
            ),
        ],
        about: "background under the child",
    },
    Widget {
        key: "gap",
        children: Children::None,
        props: &[number(
            "size",
            0.0,
            64.0,
            "size along the row or the column",
        )],
        about: "empty space; with flex it takes all that is free",
    },
    Widget {
        key: "line",
        children: Children::None,
        props: &[needed(COLOR)],
        about: "line 1 px thick across the row or the column",
    },
    Widget {
        key: "text",
        children: Children::None,
        props: &[
            needed(prop("field", Kind::Field, "what to show")),
            needed(prop("style", Kind::Text, "text role")),
            needed(COLOR),
            number("lines", 1.0, 3.0, "at most this many lines"),
            prop(
                "align",
                Kind::Choice(&["start", "center", "end"]),
                "text alignment",
            ),
        ],
        about: "text from the application",
    },
    Widget {
        key: "icon",
        children: Children::None,
        props: &[
            needed(prop("name", Kind::Icon, "icon")),
            needed(COLOR),
            number("size", 8.0, 48.0, "side; without it the natural size"),
        ],
        about: "built-in icon",
    },
    Widget {
        key: "image",
        children: Children::None,
        props: &[
            needed(prop("name", Kind::Image, "name from `images`")),
            needed(number("width", 8.0, 600.0, "width")),
            needed(number("height", 8.0, 200.0, "height")),
            number("radius", 0.0, 40.0, "corner radius"),
        ],
        about: "picture of the design",
    },
    Widget {
        key: "avatar",
        children: Children::None,
        props: &[needed(number("size", 16.0, 96.0, "side"))],
        about: "avatar of the chat",
    },
    Widget {
        key: "button",
        children: Children::None,
        props: &[
            needed(prop(
                "action",
                Kind::Action,
                "what it does; icon and hint come with it",
            )),
            needed(COLOR),
            number("width", 28.0, 72.0, "width of the area to press"),
            number("height", 28.0, 72.0, "height of the area to press"),
        ],
        about: "icon button",
    },
];

/// Місця дитини у вільному просторі: номер — рядок, помножений на три, плюс стовпець.
pub const PLACES: &[&str] = &[
    "top_left",
    "top",
    "top_right",
    "left",
    "center",
    "right",
    "bottom_left",
    "bottom",
    "bottom_right",
];

/// Віджет, який малює Dart: дизайн каже лише, де він стоїть.
#[derive(Debug)]
pub struct Part {
    pub key: &'static str,
    /// Мусить бути рівно один, завжди видимий.
    pub required: bool,
    /// Найменші ширина й висота, без яких його обріже; 0 — наперед невідомі, тож і задати їх
    /// дизайн не може.
    pub width: f64,
    pub height: f64,
    /// Кольори, якими Dart малює просто на тому, що під віджетом.
    pub paints: &'static [(&'static str, Grade)],
    /// Займає все вільне місце, тож уздовж рядка чи стовпця мусить мати `flex`.
    pub grows: Grows,
    pub about: &'static str,
}

/// У який бік віджет займає все, що дадуть.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grows {
    No,
    Wide,
    Tall,
    Both,
}

const fn part(key: &'static str, width: f64, height: f64, about: &'static str) -> Part {
    Part {
        key,
        required: false,
        width,
        height,
        paints: &[],
        grows: Grows::No,
        about,
    }
}

const fn must(key: &'static str, width: f64, height: f64, about: &'static str) -> Part {
    Part {
        required: true,
        ..part(key, width, height, about)
    }
}

const fn drawn(part: Part, paints: &'static [(&'static str, Grade)]) -> Part {
    Part { paints, ..part }
}

const fn grows(part: Part, grows: Grows) -> Part {
    Part { grows, ..part }
}

/// Поле тексту, яке знає екран.
#[derive(Debug)]
pub struct Field {
    pub key: &'static str,
    /// Довжина непередбачувана: без `flex` витіснило б решту рядка.
    pub long: bool,
    /// Нечитабельне — помилка, а не попередження.
    pub vital: bool,
    pub about: &'static str,
}

const fn field(key: &'static str, long: bool, vital: bool, about: &'static str) -> Field {
    Field {
        key,
        long,
        vital,
        about,
    }
}

/// Скільки висоти в екрана.
#[derive(Clone, Copy, Debug)]
pub enum Height {
    /// Скільки треба вмісту, але не більше за це.
    Free(f64),
    /// Скільки дасть вікно: найменшого — `WINDOW_HEIGHT` — мусить вистачити.
    Window,
    /// Властивість компонента: усе видиме мусить у неї поміститись.
    Metric(&'static str, &'static str),
}

/// Нижчого вікна не розраховуємо: у ньому однаково нема де читати.
pub const WINDOW_HEIGHT: f64 = 400.0;

/// Екран чи його частина: корінь дерева.
#[derive(Debug)]
pub struct Screen {
    pub key: &'static str,
    /// На чому лежить дерево.
    pub under: &'static str,
    /// Найменша ширина, у якій усе обов'язкове мусить поміститись; 0 — її дають властивості
    /// компонентів.
    pub width: f64,
    pub height: Height,
    /// Дії, без яких екран не має сенсу: кнопка мусить бути видна завжди.
    pub needs: &'static [&'static str],
    pub parts: &'static [Part],
    pub fields: &'static [Field],
    pub flags: &'static [(&'static str, &'static str)],
    pub actions: &'static [(&'static str, &'static str)],
    pub about: &'static str,
}

pub const SCREENS: &[Screen] = &[
    Screen {
        key: "main",
        under: "window_bg",
        width: 0.0,
        height: Height::Window,
        needs: &[],
        parts: &[
            grows(
                part(
                    "folders_column",
                    48.0,
                    0.0,
                    "column of folders; hidden when there are none",
                ),
                Grows::Tall,
            ),
            grows(
                must("list_pane", 0.0, 0.0, "chat list with its bar"),
                Grows::Tall,
            ),
            grows(
                must(
                    "chat_pane",
                    0.0,
                    0.0,
                    "open chat; it takes all that is free",
                ),
                Grows::Both,
            ),
        ],
        fields: &[],
        flags: &[],
        actions: &[],
        about: "whole window while the list and the chat are side by side; a narrow window shows one of them",
    },
    Screen {
        key: "list",
        under: "window_bg",
        width: 0.0,
        height: Height::Window,
        needs: &[],
        parts: &[
            grows(
                must(
                    "list_header",
                    0.0,
                    0.0,
                    "bar above the list, see the screen `list_header`",
                ),
                Grows::Wide,
            ),
            grows(
                must(
                    "notices",
                    0.0,
                    0.0,
                    "warnings about security; empty most of the time",
                ),
                Grows::Wide,
            ),
            grows(
                part(
                    "folders_strip",
                    0.0,
                    36.0,
                    "folders in one line above the list",
                ),
                Grows::Wide,
            ),
            grows(must("chat_list", 0.0, 0.0, "the list itself"), Grows::Both),
        ],
        fields: &[],
        flags: &[],
        actions: &[],
        about: "left pane",
    },
    Screen {
        key: "list_header",
        under: "header_bg",
        width: 0.0,
        height: Height::Metric("window", "header_height"),
        needs: &["open_menu", "lock"],
        parts: &[
            grows(
                part("search_field", 80.0, 32.0, "search in chats"),
                Grows::Wide,
            ),
            grows(
                drawn(
                    part(
                        "link_state",
                        40.0,
                        16.0,
                        "line about a lost connection; empty while connected",
                    ),
                    &[("window_sub_fg", Grade::Soft)],
                ),
                Grows::Wide,
            ),
        ],
        fields: &[field("account", true, false, "name of the account")],
        flags: &[("has_warnings", "the Security screen has something to say")],
        actions: &[
            ("open_menu", "main menu: account, settings, security"),
            ("open_security", "Security screen"),
            ("lock", "lock the application"),
        ],
        about: "bar above the chat list; it must have a button with open_menu",
    },
    Screen {
        key: "chat_row",
        under: "list_bg",
        width: 0.0,
        height: Height::Metric("list", "row_height"),
        needs: &[],
        parts: &[
            drawn(
                must(
                    "secret_badge",
                    16.0,
                    16.0,
                    "lock of a secret chat; empty in other chats",
                ),
                &[("list_secret", Grade::Mark)],
            ),
            drawn(
                must(
                    "peer_badges",
                    34.0,
                    16.0,
                    "scam, fake and verified; empty most of the time",
                ),
                &[
                    ("list_scam", Grade::Mark),
                    ("list_verified_bg", Grade::Shape),
                ],
            ),
            drawn(
                part(
                    "kind_icon",
                    // У секретного чату такої немає, тож місце ділять на двох.
                    0.0,
                    16.0,
                    "icon of a group, a channel or a bot; a secret chat has none",
                ),
                &[("list_icon", Grade::Shape)],
            ),
            grows(
                drawn(
                    part(
                        "preview",
                        40.0,
                        17.0,
                        "last message with its author, or the draft",
                    ),
                    &[
                        ("list_text", Grade::Soft),
                        ("list_service", Grade::Soft),
                        ("list_draft", Grade::Soft),
                    ],
                ),
                Grows::Wide,
            ),
            drawn(
                part("delivery", 20.0, 14.0, "ticks of your last message"),
                &[("list_sent", Grade::Shape)],
            ),
            part("unread", 24.0, 19.0, "counter of unread messages"),
            part("pin", 20.0, 19.0, "pin, when there is nothing unread"),
            part("mute", 16.0, 14.0, "icon of a muted chat"),
        ],
        fields: &[
            field("title", true, true, "chat title"),
            field("time", false, false, "time or date of the last message"),
        ],
        flags: &[
            ("is_secret", "secret chat"),
            ("is_group", "group"),
            ("is_channel", "channel"),
            ("is_bot", "bot"),
            ("is_saved", "Saved messages"),
            ("is_pinned", "pinned"),
            ("is_muted", "muted"),
            ("is_open", "this chat is open now"),
            ("is_out", "the last message is yours"),
            ("has_unread", "there are unread messages"),
        ],
        actions: &[],
        about: "one row of the chat list; it must show title",
    },
    Screen {
        key: "chat",
        under: "window_bg",
        width: 360.0,
        height: Height::Window,
        needs: &[],
        parts: &[
            grows(
                must(
                    "chat_header",
                    0.0,
                    0.0,
                    "bar above the chat, see the screen `chat_header`",
                ),
                Grows::Wide,
            ),
            grows(
                must(
                    "strips",
                    0.0,
                    0.0,
                    "pinned message, sponsored message, bot manager, call",
                ),
                Grows::Wide,
            ),
            grows(
                must("messages", 0.0, 0.0, "messages; they take all that is free"),
                Grows::Both,
            ),
            grows(
                must(
                    "composer",
                    0.0,
                    0.0,
                    "message field with its panels, see the screen `composer`",
                ),
                Grows::Wide,
            ),
        ],
        fields: &[],
        flags: &[],
        actions: &[],
        about: "right pane",
    },
    Screen {
        key: "chat_header",
        under: "header_bg",
        width: 360.0,
        height: Height::Metric("window", "header_height"),
        needs: &[],
        parts: &[
            drawn(
                must(
                    "back",
                    40.0,
                    40.0,
                    "way back to the list in a narrow window; empty in a wide one",
                ),
                &[("icon_fg", Grade::Shape)],
            ),
            drawn(
                must(
                    "secret_badge",
                    16.0,
                    16.0,
                    "lock of a secret chat; empty in other chats",
                ),
                &[("secret_fg", Grade::Mark)],
            ),
            drawn(
                must(
                    "peer_badges",
                    34.0,
                    16.0,
                    "scam, fake and verified; empty most of the time",
                ),
                &[
                    ("list_scam", Grade::Mark),
                    ("list_verified_bg", Grade::Shape),
                ],
            ),
            grows(
                drawn(
                    part(
                        "status",
                        40.0,
                        16.0,
                        "members, last seen, typing; timer of a secret chat",
                    ),
                    &[
                        ("header_status", Grade::Soft),
                        ("header_status_active", Grade::Soft),
                    ],
                ),
                Grows::Wide,
            ),
            drawn(
                part(
                    "call_buttons",
                    80.0,
                    40.0,
                    "voice and video call, when the person can be called",
                ),
                &[("icon_fg", Grade::Shape)],
            ),
            drawn(
                must("chat_menu", 40.0, 40.0, "other actions with the chat"),
                &[("icon_fg", Grade::Shape)],
            ),
        ],
        fields: &[field("title", true, true, "chat title")],
        flags: &[
            ("is_secret", "secret chat"),
            ("is_group", "group"),
            ("is_channel", "channel"),
            ("is_narrow", "the window shows the chat alone"),
        ],
        actions: &[("search_chat", "search in this chat")],
        about: "bar above the open chat; it must show title",
    },
    Screen {
        key: "bubble",
        under: "bubble_bg",
        // Скільки лишають поля бульбашки: рахує перевірка.
        width: 0.0,
        height: Height::Free(200.0),
        needs: &[],
        parts: &[
            grows(
                part("author", 0.0, 0.0, "author of a message in a group"),
                Grows::Wide,
            ),
            grows(
                drawn(
                    part(
                        "forwarded",
                        0.0,
                        0.0,
                        "where the message was forwarded from",
                    ),
                    &[("bubble_service", Grade::Soft)],
                ),
                Grows::Wide,
            ),
            grows(
                drawn(
                    part("quote", 0.0, 0.0, "message this one answers"),
                    &[
                        ("bubble_service", Grade::Soft),
                        ("bubble_text", Grade::Soft),
                    ],
                ),
                Grows::Wide,
            ),
            grows(
                drawn(
                    must(
                        "content",
                        0.0,
                        0.0,
                        "text, picture or file with time and ticks",
                    ),
                    &[
                        ("bubble_text", Grade::Text),
                        ("bubble_link", Grade::Soft),
                        ("bubble_mono", Grade::Soft),
                        ("bubble_service", Grade::Soft),
                        ("bubble_date", Grade::Soft),
                    ],
                ),
                Grows::Wide,
            ),
            grows(part("reactions", 0.0, 0.0, "reactions"), Grows::Wide),
        ],
        fields: &[],
        flags: &[
            ("is_out", "your message"),
            ("is_group", "the chat is a group"),
        ],
        actions: &[],
        about: "inside of a message bubble",
    },
    Screen {
        key: "composer",
        under: "composer_bg",
        width: 360.0,
        height: Height::Free(140.0),
        needs: &[],
        parts: &[
            grows(
                drawn(
                    must(
                        "message_field",
                        120.0,
                        36.0,
                        "message field; it says who gets the message",
                    ),
                    &[("composer_fg", Grade::Text), ("composer_to", Grade::Text)],
                ),
                Grows::Wide,
            ),
            drawn(
                must("send_button", 40.0, 40.0, "send, save or record"),
                &[("composer_send", Grade::Shape)],
            ),
        ],
        fields: &[],
        flags: &[("is_secret", "secret chat"), ("is_channel", "channel")],
        actions: &[
            ("attach", "send a file"),
            ("emoji", "emoji, stickers and GIF"),
        ],
        about: "row under the messages",
    },
];

/// Наскільки колір мусить відрізнятись від того, що під ним (`ARCHITECTURE.md` §9.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grade {
    /// Нижче 4.5:1 — помилка.
    Text,
    /// Нижче 3:1 — помилка: позначки, які дизайн не має права сховати.
    Mark,
    /// Нижче 1.9:1 — помилка, нижче 4.5:1 — попередження.
    Soft,
    /// Те саме для іконок: попередження — нижче 3:1.
    Shape,
}

/// Пара кольорів, які мусять відрізнятись.
#[derive(Debug)]
pub struct Contrast {
    pub over: &'static str,
    pub under: &'static str,
    pub grade: Grade,
}

const fn soft(over: &'static str, under: &'static str) -> Contrast {
    Contrast {
        over,
        under,
        grade: Grade::Soft,
    }
}

const fn shape(over: &'static str, under: &'static str) -> Contrast {
    Contrast {
        over,
        under,
        grade: Grade::Shape,
    }
}

const fn vital(over: &'static str, under: &'static str) -> Contrast {
    Contrast {
        over,
        under,
        grade: Grade::Text,
    }
}

const fn mark(over: &'static str, under: &'static str) -> Contrast {
    Contrast {
        over,
        under,
        grade: Grade::Mark,
    }
}

/// Кольори, якими Dart малює сам: де їх покладено в дереві, тут не видно. Решту звіряє розкладка.
pub const CONTRASTS: &[Contrast] = &[
    vital("window_fg", "window_bg"),
    vital("window_bold_fg", "window_bg"),
    soft("window_sub_fg", "window_bg"),
    soft("link_fg", "window_bg"),
    // Ним пише й про невдалі спроби входу та втрачені секретні чати.
    mark("danger_fg", "window_bg"),
    soft("good_fg", "window_bg"),
    shape("icon_fg", "window_bg"),
    soft("accent_fg", "accent_bg"),
    soft("button_fg", "button_bg"),
    shape("focus", "window_bg"),
    soft("placeholder_fg", "search_bg"),
    mark("secret_fg", "header_bg"),
    mark("secret_fg", "window_bg"),
    mark("list_scam", "list_bg"),
    vital("list_name", "list_bg"),
    soft("list_text", "list_bg"),
    soft("list_service", "list_bg"),
    soft("list_draft", "list_bg"),
    soft("list_unread_fg", "list_unread_bg"),
    soft("list_unread_fg", "list_unread_muted_bg"),
    shape("list_verified_fg", "list_verified_bg"),
    soft("folders_fg", "folders_bg"),
    shape("folders_icon", "folders_bg"),
    vital("header_title", "header_bg"),
    soft("header_status", "header_bg"),
    vital("bubble_text", "bubble_bg"),
    soft("bubble_link", "bubble_bg"),
    soft("bubble_mono", "bubble_bg"),
    soft("bubble_service", "bubble_bg"),
    soft("bubble_date", "bubble_bg"),
    shape("bubble_file_fg", "bubble_file_bg"),
    shape("to_end_fg", "to_end_bg"),
    soft("service_fg", "service_bg"),
    soft("unread_bar_fg", "unread_bar_bg"),
    soft("media_fg", "media_bg"),
    soft("keyboard_fg", "keyboard_bg"),
    soft("avatar_fg", "avatar_6"),
    vital("composer_fg", "composer_bg"),
    shape("composer_icon", "composer_bg"),
    shape("composer_send", "composer_bg"),
    soft("composer_title", "composer_bg"),
    vital("composer_to", "composer_bg"),
];

/// Під чим уже нічого немає: такий колір мусить бути непрозорим, інакше контраст із ним нічого не
/// каже.
pub const SOLID: &[&str] = &[
    "window_bg",
    "header_bg",
    "list_bg",
    "folders_bg",
    "composer_bg",
    "bubble_bg",
    "chat_bg_1",
    "chat_bg_2",
    "chat_bg_3",
    "chat_bg_4",
];

/// На чому лежить напівпрозоре тло ролі; порожньо — на чужій картинці, тобто на будь-чому.
pub fn lies_on(paint: &str) -> &'static [&'static str] {
    const CHAT: &[&str] = &["chat_bg_1", "chat_bg_2", "chat_bg_3", "chat_bg_4"];
    match paint {
        "media_bg" => &[],
        "service_bg" | "unread_bar_bg" | "to_end_bg" | "keyboard_bg" => CHAT,
        "search_bg" => &["header_bg"],
        _ if paint.starts_with("bubble_") => &["bubble_bg"],
        _ if paint.starts_with("list_") => &["list_bg"],
        _ if paint.starts_with("folders_") => &["folders_bg"],
        _ => &["window_bg"],
    }
}

/// Номер у таблиці за ключем.
macro_rules! find {
    ($name:ident, $table:expr) => {
        pub fn $name(key: &str) -> Option<usize> {
            $table.iter().position(|item| item.key == key)
        }
    };
}

find!(paint_at, PAINTS);
find!(text_at, TEXTS);
find!(icon_at, ICONS);
find!(widget_at, WIDGETS);
find!(screen_at, SCREENS);

/// Перше місце ролі серед кольорів.
pub fn slot_of(paint: usize) -> usize {
    PAINTS
        .iter()
        .take(paint)
        .map(|paint| paint.vary.tails().len())
        .sum()
}

/// Властивості компонентів підряд: так вони лежать і в дизайні.
pub fn metrics() -> impl Iterator<Item = (&'static Component, &'static Prop)> {
    COMPONENTS
        .iter()
        .flat_map(|component| component.props.iter().map(move |prop| (component, prop)))
}

/// Без повторів, у порядку появи.
fn shared(keys: impl Iterator<Item = &'static str>) -> Vec<&'static str> {
    let mut found = Vec::new();
    for key in keys {
        if !found.contains(&key) {
            found.push(key);
        }
    }
    found
}

/// Вбудовані віджети всіх екранів: у Dart перелік один.
pub fn parts() -> Vec<&'static str> {
    shared(
        SCREENS
            .iter()
            .flat_map(|screen| screen.parts.iter().map(|part| part.key)),
    )
}

pub fn fields() -> Vec<&'static str> {
    shared(
        SCREENS
            .iter()
            .flat_map(|screen| screen.fields.iter().map(|field| field.key)),
    )
}

pub fn flags() -> Vec<&'static str> {
    shared(
        SCREENS
            .iter()
            .flat_map(|screen| screen.flags.iter().map(|(key, _)| *key)),
    )
}

pub fn actions() -> Vec<&'static str> {
    shared(
        SCREENS
            .iter()
            .flat_map(|screen| screen.actions.iter().map(|(key, _)| *key)),
    )
}
