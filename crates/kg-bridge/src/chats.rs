//! Чати: з типів `kg_ipc` у типи Dart.

use kg_ipc::{ChatKind, ChatRefusal, Content, Delivery, Part, SecretStage};

use crate::{acts, api, duty, marks, pictures, play, reach, talk};

pub(crate) const fn refused(from: ChatRefusal) -> api::ChatRefusedWhy {
    match from {
        ChatRefusal::Offline => api::ChatRefusedWhy::Offline,
        ChatRefusal::Forbidden => api::ChatRefusedWhy::Forbidden,
        ChatRefusal::TooLong => api::ChatRefusedWhy::TooLong,
        ChatRefusal::Gone => api::ChatRefusedWhy::Gone,
        ChatRefusal::TooMany => api::ChatRefusedWhy::TooMany,
        ChatRefusal::Attach => api::ChatRefusedWhy::Attach,
        ChatRefusal::Requested => api::ChatRefusedWhy::Requested,
        ChatRefusal::Failed => api::ChatRefusedWhy::Failed,
    }
}

pub(crate) const fn kind(from: ChatKind) -> api::ChatKind {
    match from {
        ChatKind::Person => api::ChatKind::Person,
        ChatKind::Bot => api::ChatKind::Bot,
        ChatKind::Saved => api::ChatKind::Saved,
        ChatKind::Group => api::ChatKind::Group,
        ChatKind::Channel => api::ChatKind::Channel,
        ChatKind::Secret => api::ChatKind::Secret,
    }
}

pub(crate) const fn delivery(from: Delivery) -> api::DeliveryState {
    match from {
        Delivery::Sent => api::DeliveryState::Sent,
        Delivery::Pending => api::DeliveryState::Pending,
        Delivery::Failed => api::DeliveryState::Failed,
    }
}

const fn part(from: Part) -> api::HistoryPart {
    match from {
        Part::Opened => api::HistoryPart::Opened,
        Part::Older => api::HistoryPart::Older,
        Part::Newer => api::HistoryPart::Newer,
    }
}

pub(crate) const fn content(from: Content) -> api::ContentKind {
    match from {
        Content::Text => api::ContentKind::Text,
        Content::Photo => api::ContentKind::Photo,
        Content::Video => api::ContentKind::Video,
        Content::VideoNote => api::ContentKind::VideoNote,
        Content::Voice => api::ContentKind::Voice,
        Content::Audio => api::ContentKind::Audio,
        Content::Animation => api::ContentKind::Animation,
        Content::Sticker => api::ContentKind::Sticker,
        Content::File => api::ContentKind::File,
        Content::Contact => api::ContentKind::Contact,
        Content::Location => api::ContentKind::Location,
        Content::Poll => api::ContentKind::Poll,
        Content::Story => api::ContentKind::Story,
        Content::OneTime => api::ContentKind::OneTime,
        Content::Unsupported => api::ContentKind::Unsupported,
        Content::Joined => api::ContentKind::Joined,
        Content::Left => api::ContentKind::Left,
        Content::Created => api::ContentKind::Created,
        Content::Renamed => api::ContentKind::Renamed,
        Content::PhotoChanged => api::ContentKind::PhotoChanged,
        Content::Pinned => api::ContentKind::Pinned,
        Content::Call => api::ContentKind::Call,
        Content::TimerChanged => api::ContentKind::TimerChanged,
        Content::Service => api::ContentKind::Service,
        Content::SecretInvite => api::ContentKind::SecretInvite,
        Content::Screenshot => api::ContentKind::Screenshot,
        Content::Guarded => api::ContentKind::Guarded,
        Content::GuardAsked => api::ContentKind::GuardAsked,
        Content::Cleared => api::ContentKind::Cleared,
    }
}

fn row(row: kg_ipc::ChatRow) -> api::ChatRowInfo {
    api::ChatRowInfo {
        chat: row.chat,
        kind: kind(row.kind),
        title: row.title,
        author: row.author,
        out: row.out,
        read: row.read,
        delivery: delivery(row.delivery),
        content: content(row.content),
        text: row.text,
        date: row.date,
        unread: row.unread,
        marked: row.marked,
        pinned: row.pinned,
        archived: row.archived,
        more: api::talk::ChatRowMore {
            forum: row.forum,
            muted: row.muted,
            draft: row.draft,
            trust: duty::trust(row.trust),
            photo: row.photo,
            acts: acts::can(row.acts),
            tags: row.tags,
            mentions: row.mentions,
            reactions: row.reactions,
            deed: row.deed.map(crate::reach::deed),
        },
    }
}

pub(crate) fn list(list: kg_ipc::ChatList) -> api::ChatListInfo {
    api::ChatListInfo {
        place: talk::place(list.view),
        first: list.first,
        total: list.total,
        loading: list.loading,
        rows: list.rows.into_iter().map(row).collect(),
    }
}

pub(crate) fn info(info: kg_ipc::ChatInfo) -> api::ChatInfo {
    api::ChatInfo {
        chat: info.chat,
        kind: kind(info.kind),
        title: info.title,
        can_write: info.can_write,
        protected: info.protected,
        read_out: info.read_out,
        read_in: info.read_in,
        unread: info.unread,
        secret: info.secret.map(|secret| api::SecretInfo {
            stage: stage(secret.stage),
            timer: secret.timer,
            key_print: secret.print,
        }),
        more: api::talk::ChatMore {
            forum: info.forum,
            topic: info.topic.map(talk::topic),
            can_pin: info.can_pin,
            muted: info.muted,
            can_join: info.can_join,
            can_leave: info.can_leave,
            trust: duty::trust(info.trust),
            photo: info.photo,
            acts: acts::can(info.acts),
            mentions: info.mentions,
            reactions: info.reactions,
            lives: info.lives,
            flat: info.flat,
        },
    }
}

const fn stage(from: SecretStage) -> api::SecretStage {
    match from {
        SecretStage::Waiting => api::SecretStage::Waiting,
        SecretStage::Invited => api::SecretStage::Invited,
        SecretStage::Joining => api::SecretStage::Joining,
        SecretStage::Open => api::SecretStage::Open,
        SecretStage::Closed => api::SecretStage::Closed,
    }
}

fn media(media: kg_ipc::Media) -> api::MediaInfo {
    let (tiny_width, tiny_height, tiny) = pictures::tiny(&media.tiny);
    let voice = play::voice(&media);
    api::MediaInfo {
        width: media.width,
        height: media.height,
        size: pictures::size(media.size),
        picture: media.kind == kg_ipc::MediaKind::Picture,
        kind: play::kind(media.kind),
        voice,
        film: media.kind.is_film().then_some(api::FilmPreview {
            seconds: media.seconds,
            unseen: media.unheard,
        }),
        song: (media.kind == kg_ipc::MediaKind::Music).then_some(media.seconds),
        save: media.save,
        spoiler: media.spoiler,
        tiny_width,
        tiny_height,
        tiny,
    }
}

const fn once(stage: kg_ipc::Once) -> api::OnceStage {
    match stage {
        kg_ipc::Once::No => api::OnceStage::No,
        kg_ipc::Once::Fresh => api::OnceStage::Fresh,
        kg_ipc::Once::Viewed => api::OnceStage::Viewed,
        kg_ipc::Once::Foreign => api::OnceStage::Foreign,
        kg_ipc::Once::Waiting => api::OnceStage::Waiting,
        kg_ipc::Once::Seen => api::OnceStage::Seen,
    }
}

pub(crate) fn message(message: kg_ipc::Message) -> api::MessageInfo {
    api::MessageInfo {
        id: message.id,
        was: message.was,
        date: message.date,
        edited: message.edited,
        out: message.out,
        delivery: delivery(message.delivery),
        author: message.author,
        author_id: message.author_id,
        author_photo: message.author_photo,
        content: content(message.content),
        text: message.text,
        detail: message.detail,
        reply: message.reply.map(|reply| api::ReplyInfo {
            id: reply.id,
            author: reply.author,
            content: reply.content.map(content),
            text: reply.text,
        }),
        can_edit: message.can_edit,
        can_revoke: message.can_revoke,
        can_delete: message.can_delete,
        protected: message.protected,
        album: message.album,
        media: message.media.map(media),
        once: once(message.once),
        more: api::talk::MessageMore {
            topic: message.topic,
            marks: marks::shown(message.marks),
            origin: message.origin.map(|origin| api::talk::OriginInfo {
                name: origin.name,
                chat: origin.chat,
            }),
            pinned: message.pinned,
            can_forward: message.can_forward,
            can_pin: message.can_pin,
            rank: message.extra.rank,
            reactions: duty::reactions(message.extra.reactions),
            poll: message.extra.poll.map(duty::poll),
            stirs: message.stirs,
            reach: message.extra.reach.map(|reach| reach::of(*reach)),
        },
    }
}

pub(crate) fn messages(chat: i64, topic: i32, messages: Vec<kg_ipc::Message>) -> api::MessagesInfo {
    api::MessagesInfo {
        chat,
        topic,
        messages: messages.into_iter().map(message).collect(),
    }
}

pub(crate) fn history(history: kg_ipc::History) -> api::HistoryInfo {
    api::HistoryInfo {
        chat: history.chat,
        topic: history.topic,
        part: part(history.part),
        start: history.start,
        end: history.end,
        at: history.at,
        messages: history.messages.into_iter().map(message).collect(),
    }
}
