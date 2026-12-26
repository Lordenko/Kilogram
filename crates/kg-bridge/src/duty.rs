//! Реакції, опитування, відкладене, реклама, картка чату, боти й посилання: з типів `kg_ipc` у типи
//! Dart.

use kg_ipc::{DutyNews, ReactionMark, bot_chats, poll_bits};

use crate::api::duty as to;
use crate::chats::{kind, message, refused};
use crate::marks::shown;
use crate::pictures;

const EMPTY: to::DutyInfo = to::DutyInfo {
    choice: None,
    later: None,
    posted: None,
    ads: None,
    report: None,
    card: None,
    facts: None,
    bots: None,
    link: None,
};

pub(crate) fn info(news: DutyNews) -> to::DutyInfo {
    let mut info = EMPTY;
    match news {
        DutyNews::Choice(choice) => {
            info.choice = Some(to::ReactionChoiceInfo {
                chat: choice.chat,
                id: choice.id,
                limit: choice.limit.into(),
                marks: choice.marks.into_iter().map(mark).collect(),
            });
        }
        DutyNews::Later(list) => {
            info.later = Some(to::LaterListInfo {
                chat: list.chat,
                loading: list.loading,
                messages: list.messages.into_iter().map(message).collect(),
            });
        }
        DutyNews::Posted(posted) => {
            info.posted = Some(to::PostedInfo {
                number: posted.number,
                why: posted.why.map(refused),
            });
        }
        DutyNews::Ads(list) => {
            info.ads = Some(to::AdListInfo {
                chat: list.chat,
                place: match list.place {
                    kg_ipc::AdPlace::Post => to::AdPlace::Post,
                    kg_ipc::AdPlace::Bar => to::AdPlace::Bar,
                    kg_ipc::AdPlace::Search => to::AdPlace::Search,
                },
                between: list.between,
                ads: list.ads.into_iter().map(ad).collect(),
            });
        }
        DutyNews::Report(report) => {
            info.report = Some(to::AdReportInfo {
                ad: report.ad,
                step: match report.step {
                    kg_ipc::AdStep::Choose => to::AdReportStep::Choose,
                    kg_ipc::AdStep::Done => to::AdReportStep::Done,
                    kg_ipc::AdStep::Hidden => to::AdReportStep::Hidden,
                    kg_ipc::AdStep::Premium => to::AdReportStep::Premium,
                    kg_ipc::AdStep::Expired => to::AdReportStep::Expired,
                    kg_ipc::AdStep::Failed => to::AdReportStep::Failed,
                },
                title: report.title,
                options: report.options,
            });
        }
        DutyNews::Card(card) => info.card = Some(self::card(*card)),
        DutyNews::Facts(facts) => info.facts = Some(self::facts(facts)),
        DutyNews::Bots(list) => info.bots = Some(bots(list)),
        DutyNews::Link(link) => {
            info.link = Some(to::LinkInfo {
                step: match link.step {
                    kg_ipc::LinkStep::Confirm => to::LinkStep::Confirm,
                    kg_ipc::LinkStep::Opened => to::LinkStep::Opened,
                    kg_ipc::LinkStep::Chat => to::LinkStep::Chat,
                    kg_ipc::LinkStep::Start => to::LinkStep::Start,
                    kg_ipc::LinkStep::Unsupported => to::LinkStep::Unsupported,
                    kg_ipc::LinkStep::Failed => to::LinkStep::Failed,
                },
                ad: link.ad,
                url: link.url,
                chat: link.chat,
                topic: link.topic,
                at: link.at,
            });
        }
    }
    info
}

pub(crate) const fn trust(from: kg_ipc::Trust) -> to::TrustKind {
    match from {
        kg_ipc::Trust::None => to::TrustKind::None,
        kg_ipc::Trust::Verified => to::TrustKind::Verified,
        kg_ipc::Trust::Scam => to::TrustKind::Scam,
        kg_ipc::Trust::Fake => to::TrustKind::Fake,
    }
}

pub(crate) fn mark(from: ReactionMark) -> to::ReactionMarkInfo {
    let (emoji, custom, paid) = match from {
        ReactionMark::Emoji(emoji) => (emoji, 0, false),
        ReactionMark::Custom(id) => (String::new(), id, false),
        ReactionMark::Paid => (String::new(), 0, true),
    };
    to::ReactionMarkInfo {
        emoji,
        custom,
        paid,
    }
}

pub(crate) fn reactions(all: Vec<kg_ipc::ReactionInfo>) -> Vec<to::ReactionInfo> {
    let all = all.into_iter().map(|one| to::ReactionInfo {
        mark: mark(one.mark),
        count: one.count,
        mine: one.mine,
    });
    all.collect()
}

pub(crate) fn poll(poll: kg_ipc::PollInfo) -> to::PollInfo {
    let is = |bit| poll.flags & bit != 0;
    let answers = poll.answers.into_iter().map(|answer| to::AnswerInfo {
        text: answer.text,
        voters: answer.voters,
        chosen: answer.chosen,
        correct: answer.correct,
    });
    to::PollInfo {
        closed: is(poll_bits::CLOSED),
        public_votes: is(poll_bits::PUBLIC),
        multiple: is(poll_bits::MULTIPLE),
        quiz: is(poll_bits::QUIZ),
        hidden: is(poll_bits::HIDDEN),
        subscribers: is(poll_bits::SUBSCRIBERS),
        countries: is(poll_bits::COUNTRIES),
        voted: is(poll_bits::VOTED),
        can_vote: is(poll_bits::CAN_VOTE),
        can_retract: is(poll_bits::CAN_RETRACT),
        can_close: is(poll_bits::MINE) && !is(poll_bits::CLOSED),
        question: poll.question,
        closes: poll.closes,
        total: poll.total,
        solution: poll.solution,
        answers: answers.collect(),
    }
}

fn ad(ad: kg_ipc::AdInfo) -> to::AdInfo {
    to::AdInfo {
        ad: ad.ad,
        recommended: ad.recommended,
        can_report: ad.can_report,
        title: ad.title,
        text: ad.text,
        marks: shown(ad.marks),
        button: ad.button,
        sponsor: ad.sponsor,
        more: ad.more,
        color: ad.color,
        chat: ad.chat,
        trust: trust(ad.trust),
    }
}

fn card(card: kg_ipc::CardInfo) -> to::ChatCardInfo {
    to::ChatCardInfo {
        chat: card.chat,
        kind: kind(card.kind),
        loading: card.loading,
        name: card.name,
        about: card.about,
        members: card.members,
        dc: card.dc,
        trust: trust(card.trust),
        risk: card.risk,
        guard: match card.guard {
            kg_ipc::Guard::Off => to::GuardKind::Off,
            kg_ipc::Guard::Mine => to::GuardKind::Mine,
            kg_ipc::Guard::Theirs => to::GuardKind::Theirs,
            kg_ipc::Guard::Chat => to::GuardKind::Chat,
        },
        can_guard: card.can_guard,
        later: card.later,
        bot: card.bot.map(|bar| to::BotBarInfo {
            bot: bar.bot,
            name: bar.name,
            can_reply: bar.can_reply,
            paused: bar.paused,
        }),
    }
}

fn facts(facts: kg_ipc::FactsInfo) -> to::MessageFactsInfo {
    to::MessageFactsInfo {
        chat: facts.chat,
        id: facts.id,
        from: facts.from,
        date: facts.date,
        edited: facts.edited,
        via: facts.via,
        views: facts.views,
        forwards: facts.forwards,
        origin: facts.origin,
        origin_date: facts.origin_date,
        album: facts.album,
        dc: facts.dc,
        file: facts.file,
        size: pictures::size(facts.size),
        mime: facts.mime,
    }
}

fn named(all: Vec<kg_ipc::Named>) -> Vec<to::NamedChatInfo> {
    let all = all.into_iter().map(|one| to::NamedChatInfo {
        chat: one.chat,
        title: one.title,
    });
    all.collect()
}

fn bots(list: kg_ipc::BotList) -> to::BotListInfo {
    let bots = list.bots.into_iter().map(|bot| {
        let allowed = to::RIGHTS.iter().filter(|(_, bit)| bot.rights & bit != 0);
        to::BusinessBotInfo {
            bot: bot.bot,
            name: bot.name,
            trust: trust(bot.trust),
            rights: allowed.map(|(right, _)| *right).collect(),
            reach: to::BotReach {
                existing: bot.who & bot_chats::EXISTING != 0,
                fresh: bot.who & bot_chats::NEW != 0,
                contacts: bot.who & bot_chats::CONTACTS != 0,
                strangers: bot.who & bot_chats::STRANGERS != 0,
                except: bot.who & bot_chats::EXCEPT != 0,
            },
            chosen: named(bot.chosen),
            except: named(bot.except),
            whole: bot.whole,
            date: bot.date,
            device: bot.device,
            location: bot.location,
        }
    });
    to::BotListInfo {
        loading: list.loading,
        bots: bots.collect(),
        found: list.found.map(|found| to::FoundBotInfo {
            bot: found.bot,
            name: found.name,
            trust: trust(found.trust),
            business: found.business,
        }),
    }
}
