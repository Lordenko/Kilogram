//! Кнопки, картки, inline-боти, «Збережене» й запрошення: з типів `kg_ipc` у типи Dart.

use kg_ipc::{ReachNews, board_bits};

use crate::api::duty::ReactionMarkInfo;
use crate::api::reach as to;
use crate::{chats, duty, pictures, play};

const EMPTY: to::ReachInfo = to::ReachInfo {
    board: None,
    commands: None,
    pressed: None,
    inline: None,
    hints: None,
    join: None,
    saved: None,
};

pub(crate) fn info(news: ReachNews) -> to::ReachInfo {
    let mut info = EMPTY;
    match news {
        ReachNews::Board(one) => info.board = Some(board(one)),
        ReachNews::Commands(list) => info.commands = Some(commands(list)),
        ReachNews::Pressed(one) => info.pressed = Some(pressed(one)),
        ReachNews::Inline(list) => info.inline = Some(inline(list)),
        ReachNews::Hints(list) => {
            let hints = list.hints.into_iter().map(|one| to::HintInfo {
                chat: one.chat,
                title: one.title,
                name: one.name,
                photo: one.photo,
            });
            info.hints = Some(to::HintListInfo {
                number: list.number,
                hints: hints.collect(),
            });
        }
        ReachNews::Invite(one) => {
            info.join = Some(to::JoinInfo {
                number: one.number,
                step: join_step(one.step),
                title: one.title,
                about: one.about,
                channel: one.channel,
                members: one.members,
                names: one.names,
                request: one.request,
                trust: duty::trust(one.trust),
            });
        }
        ReachNews::Saved(list) => info.saved = Some(saved(list)),
    }
    info
}

/// Те, що є лише в декотрих повідомлень.
pub(crate) fn of(reach: kg_ipc::MessageReach) -> to::MessageReach {
    to::MessageReach {
        keys: keys(reach.keys),
        card: reach.card.map(|card| to::WebCardInfo {
            site: card.site,
            title: card.title,
            text: card.text,
            url: card.url,
            large: card.large,
            seconds: card.seconds,
        }),
        spot: reach.place.map(|place| to::GeoInfo {
            lat: place.lat,
            long: place.long,
            title: place.title,
            address: place.address,
            until: place.until,
        }),
        contact: reach.contact.map(|contact| to::ContactInfo {
            name: contact.name,
            phone: contact.phone,
            user: contact.user,
            known: contact.known,
        }),
        comments: reach.comments.map(|comments| to::CommentsInfo {
            count: comments.count,
            fresh: comments.fresh,
        }),
        deed: reach.deed.map(deed),
        via: reach.via,
    }
}

pub(crate) fn deed(deed: kg_ipc::DeedInfo) -> to::DeedInfo {
    to::DeedInfo {
        kind: deed_kind(deed.kind),
        number: deed.number,
        text: deed.text,
        names: deed.names,
    }
}

fn keys(keys: kg_ipc::Keys) -> Vec<to::KeyRow> {
    let rows = keys.into_iter().map(|row| {
        let keys = row.into_iter().map(|key| to::KeyInfo {
            text: key.text,
            kind: key_kind(key.kind),
            look: key_look(key.look),
        });
        to::KeyRow {
            keys: keys.collect(),
        }
    });
    rows.collect()
}

fn board(board: kg_ipc::BoardInfo) -> to::BoardInfo {
    let is = |bit| board.flags & bit != 0;
    to::BoardInfo {
        chat: board.chat,
        topic: board.topic,
        id: board.id,
        once: is(board_bits::ONCE),
        fixed: is(board_bits::FIXED),
        small: is(board_bits::SMALL),
        reply: is(board_bits::REPLY),
        used: is(board_bits::USED),
        hint: board.hint,
        keys: keys(board.keys),
    }
}

fn commands(list: kg_ipc::CommandList) -> to::CommandListInfo {
    let commands = list.commands.into_iter().map(|one| to::CommandInfo {
        command: one.command,
        about: one.about,
        bot: one.bot,
    });
    to::CommandListInfo {
        chat: list.chat,
        menu: menu(list.menu),
        commands: commands.collect(),
    }
}

fn pressed(one: kg_ipc::Pressed) -> to::PressedInfo {
    use kg_ipc::PressStep as From;
    use to::PressStep as To;
    let mut info = to::PressedInfo {
        chat: one.chat,
        id: one.id,
        key: one.key,
        step: To::Done,
        text: String::new(),
        bot: String::new(),
        later: None,
        whom: None,
        choose: false,
        write: false,
        phone: false,
        quiz: None,
    };
    info.step = match one.step {
        From::Done => To::Done,
        From::Toast(text) => {
            info.text = text;
            To::Toast
        }
        From::Alert(text) => {
            info.text = text;
            To::Alert
        }
        From::Later(kind) => {
            info.later = Some(key_kind(kind));
            To::Later
        }
        From::Failed => To::Failed,
        From::AskPhone { bot } => {
            info.bot = bot;
            To::AskPhone
        }
        From::AskPlace { bot } => {
            info.bot = bot;
            To::AskPlace
        }
        From::AskLogin {
            bot,
            domain,
            write,
            phone,
        } => {
            (info.bot, info.text) = (bot, domain);
            (info.write, info.phone) = (write, phone);
            To::AskLogin
        }
        From::Copy(text) => {
            info.text = text;
            To::Copy
        }
        From::Fill(text, choose) => {
            (info.text, info.choose) = (text, choose);
            To::Fill
        }
        From::Poll(quiz) => {
            info.quiz = quiz;
            To::Poll
        }
        From::AskPeer { bot, whom } => {
            (info.bot, info.whom) = (bot, Some(wanted(whom)));
            To::AskPeer
        }
    };
    info
}

fn inline(list: kg_ipc::InlineList) -> to::InlineListInfo {
    let items = list.items.into_iter().map(|one| {
        let (tiny_width, tiny_height, tiny) = pictures::tiny(&one.tiny);
        to::InlineItemInfo {
            title: one.title,
            about: one.about,
            doc: one.doc,
            kind: play::kind(one.kind),
            width: one.width,
            height: one.height,
            seconds: one.seconds,
            tiny_width,
            tiny_height,
            tiny,
        }
    });
    to::InlineListInfo {
        number: list.number,
        step: inline_step(list.step),
        bot: list.bot,
        hint: list.hint,
        gallery: list.gallery,
        start: list.start,
        more: list.more,
        button: list.button,
        items: items.collect(),
    }
}

fn saved(list: kg_ipc::SavedList) -> to::SavedListInfo {
    let tags = list.tags.into_iter().map(|one| to::SavedTagInfo {
        mark: ReactionMarkInfo {
            emoji: one.emoji,
            custom: one.custom,
            paid: false,
        },
        title: one.title,
        count: one.count,
    });
    let chats = list.chats.into_iter().map(|one| to::SavedChatInfo {
        topic: one.topic,
        from: one.from,
        kind: chats::kind(one.kind),
        title: one.title,
        photo: one.photo,
        pinned: one.pinned,
        date: one.date,
        text: one.text,
    });
    to::SavedListInfo {
        chat: list.chat,
        loading: list.loading,
        premium: list.premium,
        tags: tags.collect(),
        chats: chats.collect(),
    }
}

const fn key_kind(from: kg_ipc::KeyKind) -> to::KeyKind {
    use kg_ipc::KeyKind as From;
    use to::KeyKind as To;
    match from {
        From::Text => To::Text,
        From::Data => To::Data,
        From::Url => To::Url,
        From::Login => To::Login,
        From::Inline => To::Inline,
        From::Phone => To::Phone,
        From::Place => To::Place,
        From::Poll => To::Poll,
        From::Peer => To::Peer,
        From::Copy => To::Copy,
        From::Person => To::Person,
        From::App => To::App,
        From::Pay => To::Pay,
        From::Game => To::Game,
        From::Off => To::Off,
    }
}

const fn key_look(from: kg_ipc::KeyLook) -> to::KeyLook {
    use kg_ipc::KeyLook as From;
    use to::KeyLook as To;
    match from {
        From::Plain => To::Plain,
        From::Primary => To::Primary,
        From::Danger => To::Danger,
        From::Success => To::Success,
    }
}

const fn deed_kind(from: kg_ipc::DeedKind) -> to::DeedKind {
    use kg_ipc::DeedKind as From;
    use to::DeedKind as To;
    match from {
        From::Added => To::Added,
        From::Removed => To::Removed,
        From::ByLink => To::ByLink,
        From::ByRequest => To::ByRequest,
        From::Grown => To::Grown,
        From::PhotoGone => To::PhotoGone,
        From::Cleared => To::Cleared,
        From::Score => To::Score,
        From::Paid => To::Paid,
        From::Refunded => To::Refunded,
        From::BotAllowed => To::BotAllowed,
        From::SignedUp => To::SignedUp,
        From::Near => To::Near,
        From::TalkBegan => To::TalkBegan,
        From::TalkEnded => To::TalkEnded,
        From::TalkInvite => To::TalkInvite,
        From::TalkPlanned => To::TalkPlanned,
        From::Theme => To::Theme,
        From::ThemeGone => To::ThemeGone,
        From::Wall => To::Wall,
        From::AppData => To::AppData,
        From::Premium => To::Premium,
        From::TopicMade => To::TopicMade,
        From::TopicNamed => To::TopicNamed,
        From::TopicIcon => To::TopicIcon,
        From::TopicClosed => To::TopicClosed,
        From::TopicOpened => To::TopicOpened,
        From::TopicHidden => To::TopicHidden,
        From::TopicShown => To::TopicShown,
        From::PhotoOffer => To::PhotoOffer,
        From::Shared => To::Shared,
        From::Giveaway => To::Giveaway,
        From::Winners => To::Winners,
        From::Boost => To::Boost,
        From::Stars => To::Stars,
        From::Gift => To::Gift,
        From::Price => To::Price,
        From::TodoDone => To::TodoDone,
        From::TodoUndone => To::TodoUndone,
        From::TodoMore => To::TodoMore,
        From::PostTaken => To::PostTaken,
        From::PostRefused => To::PostRefused,
        From::Birthday => To::Birthday,
        From::OwnerSoon => To::OwnerSoon,
        From::Owner => To::Owner,
        From::AnswerMore => To::AnswerMore,
        From::AnswerGone => To::AnswerGone,
        From::BotMade => To::BotMade,
        From::BotAdded => To::BotAdded,
        From::Call => To::Call,
        From::CallMissed => To::CallMissed,
        From::CallRefused => To::CallRefused,
        From::Timer => To::Timer,
        From::Said => To::Said,
        From::Screenshot => To::Screenshot,
        From::Documents => To::Documents,
        From::Wallet => To::Wallet,
        From::GiftOffer => To::GiftOffer,
        From::Community => To::Community,
        From::ViaCommunity => To::ViaCommunity,
        From::Free => To::Free,
    }
}

const fn menu(from: kg_ipc::MenuKind) -> to::MenuKind {
    use kg_ipc::MenuKind as From;
    use to::MenuKind as To;
    match from {
        From::None => To::None,
        From::Commands => To::Commands,
        From::App => To::App,
    }
}

const fn wanted(from: kg_ipc::PeerWanted) -> to::PeerWanted {
    use kg_ipc::PeerWanted as From;
    use to::PeerWanted as To;
    match from {
        From::Person => To::Person,
        From::Group => To::Group,
        From::Channel => To::Channel,
    }
}

const fn inline_step(from: kg_ipc::InlineStep) -> to::InlineStep {
    use kg_ipc::InlineStep as From;
    use to::InlineStep as To;
    match from {
        From::None => To::None,
        From::Ask => To::Ask,
        From::Loading => To::Loading,
        From::Ready => To::Ready,
        From::Failed => To::Failed,
    }
}

const fn join_step(from: kg_ipc::JoinStep) -> to::JoinStep {
    use kg_ipc::JoinStep as From;
    use to::JoinStep as To;
    match from {
        From::Ask => To::Ask,
        From::Requested => To::Requested,
        From::Expired => To::Expired,
        From::Full => To::Full,
        From::Failed => To::Failed,
        From::Later => To::Later,
        From::Paid => To::Paid,
    }
}
