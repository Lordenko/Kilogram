//! Реакції, опитування, відкладене, реклама, картка чату, боти й посилання — рядками.

use std::io::{self, Write};

use kg_ipc::{
    AboutAsk, AdAct, AdInfo, BotList, CardInfo, DutyAsk, DutyNews, LaterAsk, LinkAsk, Message,
    NewPoll, Numbers, PollAsk, ReactAct, Reacting, ReactionMark, ReplyTo, ToCore,
};

use super::talk::{Words, bold};

fn mark(mark: &ReactionMark) -> String {
    match mark {
        ReactionMark::Emoji(emoji) => emoji.clone(),
        ReactionMark::Custom(id) => format!("#{id}"),
        ReactionMark::Paid => "paid".to_owned(),
    }
}

/// Кадр команди; `None` — вона не звідси.
pub fn command(command: &str, rest: &str) -> io::Result<Option<Vec<u8>>> {
    let mut w = Words(rest);
    let (numbers, marks, answers, text);
    let ask = match command {
        "choice" => DutyAsk::React {
            chat: w.number(),
            id: w.number(),
            act: ReactAct::Choice,
        },
        "react" | "unreact" => DutyAsk::React {
            chat: w.number(),
            id: w.number(),
            act: ReactAct::Set(command == "react", Reacting::Emoji(w.0)),
        },
        // Номери відповідей через кому; порожньо — забрати голос.
        "vote" => {
            let (chat, id) = (w.number(), w.number());
            let all = w.0.split(',').filter_map(|n| n.parse().ok());
            answers = all.collect::<Vec<u8>>();
            let answers = &answers;
            DutyAsk::Poll(PollAsk::Vote { chat, id, answers })
        }
        "close-poll" => DutyAsk::Poll(PollAsk::Close {
            chat: w.number(),
            id: w.number(),
        }),
        // Прапорці, правильна відповідь, а далі питання й відповіді через `|`.
        "new-poll" => {
            let (chat, topic) = (w.number(), w.number());
            let (flags, correct) = (w.number(), w.number());
            text = w.0.replace('|', "\n");
            DutyAsk::Poll(PollAsk::New(NewPoll {
                number: 1,
                chat,
                topic,
                flags,
                correct,
                solution: "",
                text: &text,
            }))
        }
        "later" => DutyAsk::Later(LaterAsk::Watch(w.number())),
        "postpone" => {
            let (chat, topic, date) = (w.number(), w.number(), w.number());
            marks = bold(w.0);
            DutyAsk::Later(LaterAsk::Send {
                number: 2,
                chat,
                topic,
                reply: ReplyTo::default(),
                date,
                marks: &marks,
                text: w.0,
            })
        }
        "move-later" => DutyAsk::Later(LaterAsk::Move {
            chat: w.number(),
            id: w.number(),
            date: w.number(),
        }),
        "now-later" => DutyAsk::Later(LaterAsk::Now {
            chat: w.number(),
            id: w.number(),
        }),
        "drop-later" => DutyAsk::Later(LaterAsk::Delete {
            chat: w.number(),
            id: w.number(),
        }),
        "ad-seen" | "ad-click" | "ad-go" | "ad-report" => DutyAsk::Ad {
            ad: w.number(),
            act: match command {
                "ad-seen" => AdAct::Seen,
                "ad-click" => AdAct::Click {
                    media: false,
                    full: false,
                },
                "ad-go" => AdAct::Go,
                _ => AdAct::Report(w.0.parse().ok()),
            },
        },
        "link" => DutyAsk::Link(LinkAsk::Mark {
            chat: w.number(),
            id: w.number(),
            at: w.number(),
            sure: w.next() == "sure",
        }),
        "start-bot" => DutyAsk::Link(LinkAsk::Start(w.number())),
        "connect-bot" => {
            let (bot, rights, who) = (w.number(), w.number(), w.number());
            let chosen = w.number();
            numbers = Numbers::pack(&w.numbers());
            DutyAsk::About(AboutAsk::Connect {
                bot,
                rights,
                who,
                chosen,
                chats: Numbers::new(&numbers).map_err(io::Error::other)?,
            })
        }
        _ => match about(command, &mut w) {
            Some(ask) => DutyAsk::About(ask),
            None => return Ok(None),
        },
    };
    let frame = ToCore::Duty(ask).frame().map_err(io::Error::other)?;
    Ok(Some(frame.to_vec()))
}

fn about<'a>(command: &str, w: &mut Words<'a>) -> Option<AboutAsk<'a>> {
    Some(match command {
        "card" => AboutAsk::Card(w.number()),
        "facts" => AboutAsk::Facts {
            chat: w.number(),
            id: w.number(),
        },
        "protect" => AboutAsk::Protect {
            chat: w.number(),
            on: w.on(),
        },
        "unprotect" => AboutAsk::Unprotect {
            chat: w.number(),
            id: w.number(),
            yes: w.on(),
        },
        "pause" => AboutAsk::Pause {
            chat: w.number(),
            on: w.on(),
        },
        "unmanage" => AboutAsk::Unmanage(w.number()),
        "manage" => AboutAsk::Manage {
            chat: w.number(),
            sure: w.next() == "sure",
        },
        "bots" => AboutAsk::Bots,
        "find-bot" => AboutAsk::FindBot(w.0),
        "disconnect-bot" => AboutAsk::Disconnect(w.number()),
        _ => return None,
    })
}

/// Реакції, опитування й звання — якщо вони в повідомлення є.
pub fn tell_more(told: &mut impl Write, m: &Message) -> io::Result<()> {
    let extra = &m.extra;
    if !extra.rank.is_empty() {
        writeln!(told, "rank {} {}", m.id, extra.rank)?;
    }
    if !extra.reactions.is_empty() {
        let all = extra.reactions.iter();
        let all = all.map(|one| {
            let mine = if one.mine { "+" } else { "" };
            format!("{}{}{mine}", mark(&one.mark), one.count)
        });
        let all: Vec<String> = all.collect();
        writeln!(told, "reactions {} {}", m.id, all.join(" "))?;
    }
    if let Some(poll) = &extra.poll {
        let answers = poll.answers.iter().map(|answer| {
            let chosen = if answer.chosen { "+" } else { "" };
            let voters = answer.voters.map_or("?".to_owned(), |n| n.to_string());
            format!("{}={voters}{chosen}", answer.text)
        });
        let answers: Vec<String> = answers.collect();
        let (flags, total) = (poll.flags, poll.total);
        writeln!(
            told,
            "poll {} {flags} {total} {} | {}",
            m.id,
            poll.question,
            answers.join(", ")
        )?;
    }
    Ok(())
}

fn ad(told: &mut impl Write, ad: &AdInfo) -> io::Result<()> {
    let (number, chat, report) = (ad.ad, ad.chat, ad.can_report);
    writeln!(
        told,
        "ad {number} {chat} {report} {} | {} | {} | {}",
        ad.title, ad.text, ad.button, ad.sponsor
    )
}

fn card(told: &mut impl Write, card: &CardInfo) -> io::Result<()> {
    let c = card;
    let (chat, loading, members, trust) = (c.chat, c.loading, c.members, c.trust);
    let (risk, guard, can_guard, later) = (c.risk, c.guard, c.can_guard, c.later);
    writeln!(
        told,
        "card {chat} {loading} {members} {trust:?} {risk} {guard:?} {can_guard} {later} @{} {}",
        c.name, c.about
    )?;
    match &c.bot {
        Some(b) => {
            let (bot, reply, paused) = (b.bot, b.can_reply, b.paused);
            writeln!(told, "bar {chat} {bot} {reply} {paused} {}", b.name)
        }
        None => writeln!(told, "bar {chat} none"),
    }
}

fn bots(told: &mut impl Write, list: &BotList) -> io::Result<()> {
    for b in &list.bots {
        let chosen: Vec<i64> = b.chosen.iter().map(|one| one.chat).collect();
        let except: Vec<i64> = b.except.iter().map(|one| one.chat).collect();
        let (bot, rights, who) = (b.bot, b.rights, b.who);
        writeln!(
            told,
            "bot {bot} {rights} {who} {chosen:?} {except:?} {} | {} | {}",
            b.name, b.device, b.location
        )?;
    }
    if let Some(found) = &list.found {
        let (bot, business, trust) = (found.bot, found.business, found.trust);
        writeln!(told, "found-bot {bot} {business} {trust:?} {}", found.name)?;
    }
    writeln!(told, "bots {} {}", list.bots.len(), list.loading)
}

pub fn tell(told: &mut impl Write, news: &DutyNews) -> io::Result<()> {
    match news {
        DutyNews::Choice(choice) => {
            let marks: Vec<String> = choice.marks.iter().map(mark).collect();
            let (chat, id, limit) = (choice.chat, choice.id, choice.limit);
            writeln!(told, "choice {chat} {id} {limit} {}", marks.join(" "))
        }
        DutyNews::Later(list) => {
            for m in &list.messages {
                writeln!(told, "postponed {} {} {}", m.id, m.date, m.text)?;
            }
            let (chat, count) = (list.chat, list.messages.len());
            writeln!(told, "later {chat} {} {count}", list.loading)
        }
        DutyNews::Posted(posted) => writeln!(told, "posted {} {:?}", posted.number, posted.why),
        DutyNews::Ads(list) => {
            list.ads.iter().try_for_each(|one| ad(told, one))?;
            let (chat, place, count) = (list.chat, list.place, list.ads.len());
            writeln!(told, "ads {chat} {place:?} {} {count}", list.between)
        }
        DutyNews::Report(report) => {
            let (ad, step) = (report.ad, report.step);
            let options = report.options.join(", ");
            writeln!(told, "ad-report {ad} {step:?} {} | {options}", report.title)
        }
        DutyNews::Card(info) => card(told, info),
        DutyNews::Facts(f) => {
            let (chat, id, from) = (f.chat, f.id, f.from);
            writeln!(told, "facts {chat} {id} {from} {} {}", f.date, f.origin)
        }
        DutyNews::Bots(list) => bots(told, list),
        DutyNews::Link(link) => {
            let (step, ad, chat) = (link.step, link.ad, link.chat);
            let (topic, at) = (link.topic, link.at);
            writeln!(told, "led {step:?} {ad} {chat} {topic} {at} {}", link.url)
        }
    }
}
