//! Теми, папки, закріплене, чернетки й знайдене: з типів `kg_ipc` у типи Dart.

use kg_ipc::{TalkNews, folder_bits};

use crate::api::{self, talk as to};
use crate::chats::{content, delivery, kind, message, refused};
use crate::marks::shown;

const EMPTY: to::TalkInfo = to::TalkInfo {
    topics: None,
    folders: None,
    folder: None,
    pins: None,
    draft: None,
    typing: None,
    notice: None,
    found: None,
    prefs: None,
};

pub(crate) fn info(news: TalkNews) -> to::TalkInfo {
    let mut info = EMPTY;
    match news {
        TalkNews::Topics(list) => info.topics = Some(topics(list)),
        TalkNews::Folders(list) => info.folders = Some(folders(list)),
        TalkNews::Folder(body) => info.folder = Some(folder(body)),
        TalkNews::Pins(pins) => {
            info.pins = Some(to::PinListInfo {
                chat: pins.chat,
                topic: pins.topic,
                total: pins.total,
                messages: pins.messages.into_iter().map(message).collect(),
            });
        }
        TalkNews::Draft(draft) => {
            info.draft = Some(to::DraftInfo {
                chat: draft.chat,
                topic: draft.topic,
                reply: api::act::ReplySpot {
                    id: draft.reply.id,
                    start: draft.reply.start,
                    len: draft.reply.len,
                },
                text: draft.text,
                marks: shown(draft.marks),
            });
        }
        TalkNews::Typing(typing) => {
            info.typing = Some(to::TypingInfo {
                chat: typing.chat,
                topic: typing.topic,
                who: typing.who,
                name: typing.name,
                act: act(typing.act),
            });
        }
        TalkNews::Notice(notice) => {
            info.notice = Some(to::NoticeInfo {
                popup: notice.popup,
                text: notice.text,
                marks: shown(notice.marks),
            });
        }
        TalkNews::Found(news) => info.found = Some(found(news)),
        TalkNews::Prefs(prefs) => {
            info.prefs = Some(to::ChatPrefsInfo {
                confirm: prefs.confirm,
                for_all: prefs.for_all,
                previews: prefs.previews,
            });
        }
    }
    info
}

pub(crate) const fn place(view: kg_ipc::ChatView) -> to::ChatPlace {
    use to::ChatPlaceKind as Kind;
    let (kind, folder) = match view {
        kg_ipc::ChatView::All => (Kind::All, 0),
        kg_ipc::ChatView::Main => (Kind::Main, 0),
        kg_ipc::ChatView::Archive => (Kind::Archive, 0),
        kg_ipc::ChatView::Folder(id) => (Kind::Folder, id),
    };
    to::ChatPlace { kind, folder }
}

pub(crate) fn topic(info: kg_ipc::TopicInfo) -> to::TopicInfo {
    to::TopicInfo {
        topic: info.topic,
        title: info.title,
        color: info.color,
        icon: info.icon,
        closed: info.closed,
        hidden: info.hidden,
        pinned: info.pinned,
        muted: info.muted,
        can_edit: info.can_edit,
    }
}

fn topics(list: kg_ipc::TopicList) -> to::TopicListInfo {
    let rows = list.rows.into_iter().map(|row| to::TopicRowInfo {
        info: topic(row.info),
        author: row.author,
        out: row.out,
        read: row.read,
        delivery: delivery(row.delivery),
        content: content(row.content),
        text: row.text,
        date: row.date,
        unread: row.unread,
        mentions: row.mentions,
        reactions: row.reactions,
        draft: row.draft,
        deed: row.deed.map(crate::reach::deed),
    });
    to::TopicListInfo {
        chat: list.chat,
        first: list.first,
        total: list.total,
        loading: list.loading,
        can_create: list.can_create,
        can_manage: list.can_manage,
        rows: rows.collect(),
    }
}

fn folders(list: kg_ipc::FolderList) -> to::FolderListInfo {
    let folders = list.folders.into_iter().map(|folder| to::FolderInfo {
        id: folder.id,
        title: folder.title,
        emoticon: folder.emoticon,
        unread: folder.unread,
    });
    to::FolderListInfo {
        folders: folders.collect(),
        archived: list.archived,
        archived_unread: list.archived_unread,
    }
}

fn folder(body: kg_ipc::FolderBody) -> to::FolderBodyInfo {
    let chats = body.chats.into_iter().map(|chat| to::FolderChatInfo {
        chat: chat.chat,
        how: chat.how,
        title: chat.title,
    });
    to::FolderBodyInfo {
        id: body.id,
        title: body.title,
        emoticon: body.emoticon,
        rules: rules(body.flags),
        shared: body.flags & folder_bits::SHARED != 0,
        chats: chats.collect(),
    }
}

const fn rules(flags: u32) -> to::FolderRules {
    to::FolderRules {
        contacts: flags & folder_bits::CONTACTS != 0,
        strangers: flags & folder_bits::STRANGERS != 0,
        groups: flags & folder_bits::GROUPS != 0,
        channels: flags & folder_bits::BROADCASTS != 0,
        bots: flags & folder_bits::BOTS != 0,
        no_muted: flags & folder_bits::NO_MUTED != 0,
        no_read: flags & folder_bits::NO_READ != 0,
        no_archived: flags & folder_bits::NO_ARCHIVED != 0,
    }
}

const fn act(from: kg_ipc::TypingAct) -> to::TypingAct {
    match from {
        kg_ipc::TypingAct::Nothing => to::TypingAct::Nothing,
        kg_ipc::TypingAct::Text => to::TypingAct::Text,
        kg_ipc::TypingAct::Voice => to::TypingAct::Voice,
        kg_ipc::TypingAct::Video => to::TypingAct::Video,
        kg_ipc::TypingAct::Round => to::TypingAct::Round,
        kg_ipc::TypingAct::Photo => to::TypingAct::Photo,
        kg_ipc::TypingAct::File => to::TypingAct::File,
        kg_ipc::TypingAct::Sticker => to::TypingAct::Sticker,
        kg_ipc::TypingAct::Game => to::TypingAct::Game,
    }
}

fn found(news: kg_ipc::Found) -> to::FoundInfo {
    let chats = news.chats.into_iter().map(|chat| to::FoundChatInfo {
        chat: chat.chat,
        kind: kind(chat.kind),
        title: chat.title,
        name: chat.name,
        known: chat.known,
        trust: crate::duty::trust(chat.trust),
        photo: chat.photo,
    });
    let messages = news.messages.into_iter().map(|m| to::FoundMessageInfo {
        chat: m.chat,
        topic: m.topic,
        id: m.id,
        kind: kind(m.kind),
        title: m.title,
        author: m.author,
        out: m.out,
        content: content(m.content),
        text: m.text,
        date: m.date,
    });
    to::FoundInfo {
        search: news.search,
        loading: news.loading,
        more: news.more,
        total: news.total,
        trouble: news.trouble.map(refused),
        chats: chats.collect(),
        messages: messages.collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Що людина вибрала в папці, те й повертається.
    #[test]
    fn folder_rules_go_both_ways() {
        for bit in 0..32 {
            let flags = 1 << bit;
            let known = to::flags(rules(flags));
            assert!(known == 0 || known == flags, "{flags:#x}");
        }
        let all = to::flags(rules(u32::MAX));
        assert_eq!(all.count_ones(), 8);
        assert_eq!(all & folder_bits::SHARED, 0);
    }
}
