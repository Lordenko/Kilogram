//! Кнопки ботів, inline-боти, картки, коментарі, запрошення й «Збережене» — рядками.

use std::io::{self, Write};

use kg_ipc::{
    ForumAct, Gift, HintKind, InlineAct, Keys, Message, Numbers, PressStep, Quest, ReachAsk,
    ReachNews, Reacting, Said, SearchFilter, Thing, ToCore, consent, read_spot,
};

use super::talk::Words;

/// Кадр команди; `None` — вона не звідси.
pub fn command(command: &str, rest: &str) -> io::Result<Option<Vec<u8>>> {
    let mut w = Words(rest);
    let numbers;
    let ask = match command {
        // Згода: «sure», «write», «phone», «plain» — через пробіл.
        "press" => {
            let (chat, id, key) = (w.number(), w.number(), w.number());
            let how = w.0.split_whitespace().map(|word| match word {
                "sure" => consent::SURE,
                "write" => consent::WRITE,
                "phone" => consent::PHONE,
                "plain" => consent::PLAIN,
                _ => 0,
            });
            let how = how.fold(0, |all, bit| all | bit);
            ReachAsk::Press { chat, id, key, how }
        }
        "give" => {
            let (chat, id, key) = (w.number(), w.number(), w.number());
            let what = match (read_spot(w.0), w.0.parse()) {
                (Some((lat, long)), _) => Gift::Place(lat, long),
                (None, Ok(peer)) => Gift::Peer(peer),
                (None, Err(_)) => Gift::Phone,
            };
            ReachAsk::Give {
                chat,
                id,
                key,
                what,
            }
        }
        "open-card" | "open-place" | "add-contact" | "comments" => ReachAsk::Open {
            chat: w.number(),
            id: w.number(),
            what: match command {
                "open-card" => Thing::Card,
                "open-place" => Thing::Place,
                "add-contact" => Thing::Contact,
                _ => Thing::Comments,
            },
            sure: w.next() == "sure",
        },
        "inline" => ReachAsk::Inline {
            number: w.number(),
            chat: w.number(),
            text: w.0,
        },
        "inline-more" | "inline-trust" | "inline-button" => ReachAsk::InlineAct {
            number: w.number(),
            act: match command {
                "inline-more" => InlineAct::More,
                "inline-trust" => InlineAct::Trust,
                _ => InlineAct::Button,
            },
        },
        "inline-pick" => ReachAsk::Pick {
            number: w.number(),
            item: w.number(),
            chat: w.number(),
            topic: w.number(),
            reply: 0.into(),
            quiet: false,
        },
        "hint-people" | "hint-tags" | "hint-bots" => ReachAsk::Hint {
            number: w.number(),
            chat: w.number(),
            topic: w.number(),
            what: match command {
                "hint-people" => HintKind::People,
                "hint-tags" => HintKind::Tags,
                _ => HintKind::Bots,
            },
            text: w.0,
        },
        "say-place" | "say-contact" => {
            let (number, chat, topic) = (w.number(), w.number(), w.number());
            let what = match read_spot(w.0) {
                Some((lat, long)) => Said::Place(lat, long),
                None => Said::Contact(w.number()),
            };
            ReachAsk::Say {
                number,
                chat,
                topic,
                reply: 0.into(),
                what,
            }
        }
        "flat" => ReachAsk::Forum {
            chat: w.number(),
            act: ForumAct::Flat(w.on()),
        },
        "order-topics" => {
            let chat = w.number();
            numbers = Numbers::pack(&w.numbers());
            ReachAsk::Forum {
                chat,
                act: ForumAct::Order(Numbers::new(&numbers).map_err(io::Error::other)?),
            }
        }
        "saved" => ReachAsk::Saved(w.on()),
        "join-invite" => ReachAsk::Join {
            number: w.number(),
            yes: w.on(),
        },
        // Чат, автор, межі часу, тег («-» — без нього), а далі слова.
        "find-by" | "find-public" => {
            let (search, chat, topic) = (w.number(), w.number(), w.number());
            let (from, since, until) = (w.number(), w.number(), w.number());
            let tag = w.next();
            ReachAsk::Find(Quest {
                search,
                chat,
                topic,
                filter: SearchFilter::All,
                from,
                since,
                until,
                public: command == "find-public",
                tag: (tag != "-").then_some(Reacting::Emoji(tag)),
                query: w.0,
            })
        }
        _ => return Ok(None),
    };
    let frame = ToCore::Reach(ask).frame().map_err(io::Error::other)?;
    Ok(Some(frame.to_vec()))
}

fn keys(keys: &Keys) -> String {
    let row = |row: &Vec<kg_ipc::KeyInfo>| {
        let keys = row.iter().map(|key| format!("{}:{:?}", key.text, key.kind));
        keys.collect::<Vec<_>>().join(",")
    };
    keys.iter().map(row).collect::<Vec<_>>().join("/")
}

/// Кнопки, картка, місце, контакт, коментарі й подія — якщо вони в повідомлення є.
pub fn tell_more(told: &mut impl Write, m: &Message) -> io::Result<()> {
    let Some(reach) = &m.extra.reach else {
        return Ok(());
    };
    let id = m.id;
    if !reach.keys.is_empty() {
        writeln!(told, "keys {id} {}", keys(&reach.keys))?;
    }
    if let Some(card) = &reach.card {
        let (site, title, url) = (&card.site, &card.title, &card.url);
        writeln!(told, "card {id} {} {site} | {title} | {url}", card.large)?;
    }
    if let Some(place) = &reach.place {
        writeln!(
            told,
            "place {id} {} {} {}",
            place.lat, place.long, place.title
        )?;
    }
    if let Some(contact) = &reach.contact {
        let (user, known) = (contact.user, contact.known);
        writeln!(
            told,
            "contact {id} {user} {known} {} | {}",
            contact.name, contact.phone
        )?;
    }
    if let Some(talk) = reach.comments {
        writeln!(told, "commented {id} {} {}", talk.count, talk.fresh)?;
    }
    if let Some(deed) = &reach.deed {
        writeln!(
            told,
            "deed {id} {:?} {} {} | {}",
            deed.kind,
            deed.number,
            deed.text,
            deed.names.join(",")
        )?;
    }
    if !reach.via.is_empty() {
        writeln!(told, "via {id} {}", reach.via)?;
    }
    Ok(())
}

fn step(step: &PressStep) -> String {
    match step {
        PressStep::Done => "done".to_owned(),
        PressStep::Toast(text) => format!("toast {text}"),
        PressStep::Alert(text) => format!("alert {text}"),
        PressStep::Later(kind) => format!("later {kind:?}"),
        PressStep::Failed => "failed".to_owned(),
        PressStep::AskPhone { bot } => format!("ask-phone {bot}"),
        PressStep::AskPlace { bot } => format!("ask-place {bot}"),
        PressStep::AskLogin {
            bot,
            domain,
            write,
            phone,
        } => format!("ask-login {domain} {write} {phone} {bot}"),
        PressStep::Copy(text) => format!("copy {text}"),
        PressStep::Fill(text, elsewhere) => format!("fill {elsewhere} {text}"),
        PressStep::Poll(quiz) => format!("poll {quiz:?}"),
        PressStep::AskPeer { bot, whom } => format!("ask-peer {whom:?} {bot}"),
    }
}

pub fn tell(told: &mut impl Write, news: &ReachNews) -> io::Result<()> {
    match news {
        ReachNews::Board(board) => writeln!(
            told,
            "board {} {} {} {} {}",
            board.chat,
            board.topic,
            board.id,
            board.flags,
            keys(&board.keys)
        ),
        ReachNews::Commands(list) => {
            let all = list.commands.iter();
            let all: Vec<_> = all.map(|c| format!("{}@{}", c.command, c.bot)).collect();
            writeln!(
                told,
                "commands {} {:?} {}",
                list.chat,
                list.menu,
                all.join(" ")
            )
        }
        ReachNews::Pressed(news) => writeln!(
            told,
            "pressed {} {} {} {}",
            news.chat,
            news.id,
            news.key,
            step(&news.step)
        ),
        ReachNews::Inline(list) => {
            for item in &list.items {
                writeln!(told, "item {} {} | {}", item.doc, item.title, item.about)?;
            }
            let (step, more, start) = (list.step, list.more, list.start);
            let (bot, button, count) = (&list.bot, &list.button, list.items.len());
            let number = list.number;
            writeln!(
                told,
                "inline {number} {step:?} {count} {start} {more} {bot} | {button}"
            )
        }
        ReachNews::Hints(list) => {
            let all = list.hints.iter();
            let all: Vec<_> = all
                .map(|hint| format!("{}:{}:{}", hint.chat, hint.title, hint.name))
                .collect();
            writeln!(told, "hints {} {}", list.number, all.join(" "))
        }
        ReachNews::Invite(invite) => writeln!(
            told,
            "invite {} {:?} {} {} {} | {}",
            invite.number,
            invite.step,
            invite.request,
            invite.members,
            invite.title,
            invite.names.join(",")
        ),
        ReachNews::Saved(list) => {
            for chat in &list.chats {
                let (topic, from, title) = (chat.topic, chat.from, &chat.title);
                writeln!(
                    told,
                    "saved-chat {topic} {from} {} {title} | {}",
                    chat.pinned, chat.text
                )?;
            }
            for tag in &list.tags {
                writeln!(
                    told,
                    "saved-tag {}{} {} {}",
                    tag.emoji, tag.custom, tag.count, tag.title
                )?;
            }
            let (chat, loading, premium) = (list.chat, list.loading, list.premium);
            writeln!(told, "saved {chat} {loading} {premium}")
        }
    }
}
