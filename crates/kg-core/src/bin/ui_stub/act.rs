//! Дії над чатами й повідомленнями — рядками.

use std::io::{self, Write};

use kg_ipc::{
    ActAsk, ActNews, Bare, InviteAsk, Message, Numbers, Places, RowAct, Seek, TagAsk, ToCore,
};

use super::talk::{Words, bold, view};

fn act(command: &str, w: &mut Words<'_>) -> Option<RowAct> {
    Some(match command {
        "mute" => RowAct::Mute(w.number()),
        "mark" => RowAct::Read(w.next() == "read"),
        "archive-all" => RowAct::Archive(w.on()),
        "clear" => RowAct::Clear {
            both: w.next() == "both",
        },
        "drop" => RowAct::Delete {
            both: w.next() == "both",
        },
        "destroy" => RowAct::Destroy,
        _ => return None,
    })
}

/// Кадр команди; `None` — вона не звідси. Чати й повідомлення — через кому.
pub fn command(command: &str, rest: &str) -> io::Result<Option<Vec<u8>>> {
    let mut w = Words(rest);
    let (all, places, marks);
    let numbers = |all| Numbers::new(all).map_err(io::Error::other);
    let ask = if let Some(act) = act(command, &mut w) {
        all = Numbers::pack(&w.numbers());
        let chats = numbers(&all)?;
        ActAsk::Chats { act, chats }
    } else {
        match command {
            "read-all" => ActAsk::ReadAll(view(w.next())),
            "lives" => ActAsk::Lives {
                chat: w.number(),
                seconds: w.number(),
            },
            "delete-many" => {
                let (chat, for_all) = (w.number(), w.next() == "all");
                all = Numbers::pack(&w.numbers());
                let ids = numbers(&all)?;
                ActAsk::Delete { chat, for_all, ids }
            }
            "spread" => {
                let from = w.number();
                let to: Vec<_> = w.numbers().into_iter().map(|chat| (chat, 0)).collect();
                places = Places::pack(&to);
                all = Numbers::pack(&w.numbers());
                ActAsk::Spread {
                    from,
                    bare: Bare::Whole,
                    to: Places::new(&places).map_err(io::Error::other)?,
                    ids: numbers(&all)?,
                }
            }
            "seek" => ActAsk::Seek {
                chat: w.number(),
                topic: w.number(),
                to: match w.next() {
                    "mention" => Seek::Mention,
                    "reaction" => Seek::Reaction,
                    "start" => Seek::Start,
                    "mentions-seen" => Seek::MentionsSeen,
                    "reactions-seen" => Seek::ReactionsSeen,
                    date => Seek::Date(date.parse().unwrap_or(1)),
                },
            },
            "looked" => {
                let chat = w.number();
                all = Numbers::pack(&w.numbers());
                let ids = numbers(&all)?;
                ActAsk::Seen { chat, ids }
            }
            "who" => ActAsk::Who {
                chat: w.number(),
                id: w.number(),
            },
            // Котрий варіант (`-` — почати), повідомлення й пояснення.
            "report" => {
                let (chat, option) = (w.number(), w.next().parse().ok());
                all = Numbers::pack(&w.numbers());
                ActAsk::Report {
                    chat,
                    option,
                    comment: w.0,
                    ids: numbers(&all)?,
                }
            }
            "message-link" => ActAsk::Link {
                chat: w.number(),
                id: w.number(),
            },
            "peek" => ActAsk::Peek {
                chat: w.number(),
                topic: w.number(),
                at: 0,
            },
            "invites" => ActAsk::Invites(InviteAsk::Show(w.number())),
            "new-invite" => {
                let folder = w.number();
                all = Numbers::pack(&w.numbers());
                let chats = numbers(&all)?;
                ActAsk::Invites(InviteAsk::New { folder, chats })
            }
            "drop-invite" => ActAsk::Invites(InviteAsk::Drop {
                folder: w.number(),
                at: w.number(),
            }),
            "take-invite" => {
                all = Numbers::pack(&w.numbers());
                ActAsk::Invites(InviteAsk::Join(numbers(&all)?))
            }
            "tags" => ActAsk::Tags(TagAsk::Show(w.on())),
            "tag" => ActAsk::Tags(TagAsk::Color {
                folder: w.number(),
                color: w.next().parse().ok(),
            }),
            "replace" => {
                let (chat, id) = (w.number(), w.number());
                marks = bold(w.0);
                ActAsk::Replace {
                    chat,
                    id,
                    marks: &marks,
                    text: w.0,
                }
            }
            _ => return Ok(None),
        }
    };
    let frame = ToCore::Act(ask).frame().map_err(io::Error::other)?;
    Ok(Some(frame.to_vec()))
}

/// Чого немає в рядку `message`: на що відповідають і чи є тут небачена згадка.
pub fn tell_more(told: &mut impl Write, m: &Message) -> io::Result<()> {
    if let Some(reply) = &m.reply {
        writeln!(told, "replies {} {} {}", m.id, reply.id, reply.text)?;
    }
    if m.fresh {
        writeln!(told, "fresh {}", m.id)?;
    }
    Ok(())
}

pub fn tell(told: &mut impl Write, news: &ActNews) -> io::Result<()> {
    match news {
        ActNews::Place { chat, topic, id } => writeln!(told, "place {chat} {topic} {id}"),
        ActNews::Who(list) => {
            let names = list.all.iter().map(|one| {
                let mark = if one.mark.is_some() { "+" } else { "" };
                format!("{}{mark}", one.name)
            });
            let names = names.collect::<Vec<_>>().join(", ");
            let (loading, known) = (list.loading, list.known);
            writeln!(
                told,
                "who {} {} {loading} {known} {names}",
                list.chat, list.id
            )
        }
        ActNews::Reported(info) => {
            let options = info.options.join(", ");
            writeln!(told, "reported {} {:?} {options}", info.chat, info.step)
        }
        ActNews::Link { chat, id, url } => writeln!(told, "link-to {chat} {id} {url}"),
        ActNews::Invites(list) => {
            let chats = list.chats.iter().map(|one| (one.chat, one.on));
            let chats: Vec<_> = chats.collect();
            let urls = list.invites.iter().map(|one| one.url.as_str());
            let urls = urls.collect::<Vec<_>>().join(", ");
            let (folder, loading, why) = (list.folder, list.loading, list.why);
            writeln!(told, "invites {folder} {loading} {why:?} {chats:?} {urls}")
        }
        ActNews::Invited(None) => writeln!(told, "invited none"),
        ActNews::Invited(Some(one)) => {
            let chats: Vec<_> = one.chats.iter().map(|one| (one.chat, one.on)).collect();
            writeln!(told, "invited {} {chats:?} {}", one.joined, one.title)
        }
        ActNews::Tags(list) => {
            writeln!(told, "tags {} {} {:?}", list.on, list.allowed, list.colors)
        }
    }
}
