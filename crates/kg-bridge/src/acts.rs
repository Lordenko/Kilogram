//! Дії: з типів `kg_ipc` у типи Dart.

use kg_ipc::{ActNews, ReportStep, chat_acts};

use crate::api::act as to;
use crate::chats::refused;
use crate::duty::mark;

const EMPTY: to::ActInfo = to::ActInfo {
    place: None,
    who: None,
    reported: None,
    link: None,
    invites: None,
    invited: None,
    tags: None,
};

pub(crate) fn info(news: ActNews) -> to::ActInfo {
    let mut info = EMPTY;
    match news {
        ActNews::Place { chat, topic, id } => info.place = Some(to::PlaceInfo { chat, topic, id }),
        ActNews::Who(list) => {
            let all = list.all.into_iter().map(|one| to::SomeoneInfo {
                peer: one.peer,
                name: one.name,
                photo: one.photo,
                date: one.date,
                mark: one.mark.map(mark),
            });
            info.who = Some(to::WhoInfo {
                chat: list.chat,
                id: list.id,
                loading: list.loading,
                known: list.known,
                all: all.collect(),
            });
        }
        ActNews::Reported(report) => {
            info.reported = Some(to::ReportInfo {
                chat: report.chat,
                step: match report.step {
                    ReportStep::Choose => to::ReportStep::Choose,
                    ReportStep::Explain => to::ReportStep::Explain,
                    ReportStep::MustExplain => to::ReportStep::MustExplain,
                    ReportStep::Done => to::ReportStep::Done,
                    ReportStep::Failed => to::ReportStep::Failed,
                },
                title: report.title,
                options: report.options,
            });
        }
        ActNews::Link { chat, id, url } => {
            info.link = Some(to::MessageLinkInfo { chat, id, url });
        }
        ActNews::Invites(list) => {
            let invites = list.invites.into_iter().map(|one| to::InviteInfo {
                at: one.at,
                url: one.url,
                chats: one.chats,
            });
            info.invites = Some(to::InviteListInfo {
                folder: list.folder,
                loading: list.loading,
                why: list.why.map(refused),
                invites: invites.collect(),
                chats: chats(list.chats),
            });
        }
        ActNews::Invited(invited) => {
            info.invited = Some(match invited {
                Some(one) => to::InvitedInfo {
                    found: true,
                    title: one.title,
                    joined: one.joined,
                    chats: chats(one.chats),
                },
                None => to::InvitedInfo {
                    found: false,
                    title: String::new(),
                    joined: false,
                    chats: Vec::new(),
                },
            });
        }
        ActNews::Tags(list) => {
            let tags = list.colors.into_iter();
            let tags = tags.map(|(folder, color)| to::TagInfo { folder, color });
            info.tags = Some(to::TagListInfo {
                on: list.on,
                allowed: list.allowed,
                tags: tags.collect(),
            });
        }
    }
    info
}

fn chats(all: Vec<kg_ipc::InviteChat>) -> Vec<to::InviteChatInfo> {
    let all = all.into_iter().map(|one| to::InviteChatInfo {
        chat: one.chat,
        title: one.title,
        on: one.on,
    });
    all.collect()
}

pub(crate) const fn can(acts: u16) -> to::ChatActs {
    to::ChatActs {
        clear: acts & chat_acts::CLEAR != 0,
        clear_both: acts & chat_acts::CLEAR_BOTH != 0,
        delete: acts & chat_acts::DELETE != 0,
        delete_both: acts & chat_acts::DELETE_BOTH != 0,
        leave: acts & chat_acts::LEAVE != 0,
        destroy: acts & chat_acts::DESTROY != 0,
        lives: acts & chat_acts::LIVES != 0,
        mute: acts & chat_acts::MUTE != 0,
        report: acts & chat_acts::REPORT != 0,
        link: acts & chat_acts::LINK != 0,
        mark: acts & chat_acts::MARK != 0,
    }
}
