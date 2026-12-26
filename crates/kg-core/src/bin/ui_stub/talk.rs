//! Теми, папки, закріплене, чернетки, пересилання й пошук — рядками.

use std::io::{self, Write};

use kg_ipc::{
    Bare, ChatAct, ChatPrefs, ChatView, FolderAsk, Found, Mark, MarkKind, Message, Numbers, PinAct,
    Places, ReplyTo, SearchAsk, SearchFilter, TalkAsk, TalkNews, ToCore, TopicAct, pack,
};

/// Слова команди по одному.
pub struct Words<'a>(pub &'a str);

impl<'a> Words<'a> {
    pub fn next(&mut self) -> &'a str {
        let (word, rest) = self.0.split_once(' ').unwrap_or((self.0, ""));
        self.0 = rest;
        word
    }

    pub fn number<T: std::str::FromStr + Default>(&mut self) -> T {
        self.next().parse().unwrap_or_default()
    }

    pub fn on(&mut self) -> bool {
        self.next() == "on"
    }

    /// На що відповідь: `12`, а з фрагментом — `12:4+7` (одиниці UTF-16).
    pub fn reply(&mut self) -> ReplyTo {
        let word = self.next();
        let (id, place) = word.split_once(':').unwrap_or((word, ""));
        let (start, len) = place.split_once('+').unwrap_or_default();
        ReplyTo {
            id: id.parse().unwrap_or(0),
            start: start.parse().unwrap_or(0),
            len: len.parse().unwrap_or(0),
        }
    }

    pub fn numbers(&mut self) -> Vec<i64> {
        let words = self.next().split(',');
        words.filter_map(|id| id.parse().ok()).collect()
    }
}

/// Жирне перше слово.
pub fn bold(text: &str) -> Vec<u8> {
    let word = text.split(' ').next().unwrap_or_default();
    let mark = Mark {
        kind: MarkKind::Bold,
        start: 0,
        len: word.encode_utf16().count().try_into().unwrap_or(0),
        detail: String::new(),
        number: 0,
    };
    pack(text, vec![mark]).0
}

pub fn view(word: &str) -> ChatView {
    match word {
        "all" => ChatView::All,
        "main" => ChatView::Main,
        "archive" => ChatView::Archive,
        folder => ChatView::Folder(folder.parse().unwrap_or(0)),
    }
}

/// Кадр команди; `None` — вона не звідси.
pub fn command(command: &str, rest: &str) -> io::Result<Option<Vec<u8>>> {
    let mut w = Words(rest);
    let (numbers, places, marks);
    let ask = match command {
        // Вікно списку: де, з якого рядка й скільки.
        "view" => {
            let (view, first, count) = (view(w.next()), w.number(), w.number());
            let frame = ToCore::Chats { view, first, count }.frame();
            return frame
                .map(|frame| Some(frame.to_vec()))
                .map_err(io::Error::other);
        }
        // Перше слово тексту — жирне.
        "say-in" | "say-quietly" => {
            let (chat, topic, reply) = (w.number(), w.number(), w.reply());
            let send = ToCore::Send {
                chat,
                topic,
                reply,
                quiet: command == "say-quietly",
                marks: &bold(w.0),
                text: w.0,
            };
            let frame = send.frame().map_err(io::Error::other)?;
            return Ok(Some(frame.to_vec()));
        }
        "topics" => TalkAsk::Topics {
            chat: w.number(),
            first: w.number(),
            count: w.number(),
        },
        "open-topic" => TalkAsk::OpenTopic {
            chat: w.number(),
            topic: w.number(),
            at: 0,
        },
        "new-topic" | "rename-topic" | "close-topic" | "pin-topic" | "delete-topic" => {
            let (chat, topic) = (w.number(), w.number());
            let act = match command {
                "new-topic" => TopicAct::Create {
                    title: w.0,
                    color: 0x6f_b9f0,
                    icon: 0,
                },
                "rename-topic" => TopicAct::Rename {
                    title: w.0,
                    icon: 0,
                },
                "close-topic" => TopicAct::Close(w.on()),
                "pin-topic" => TopicAct::Pin(w.on()),
                _ => TopicAct::Delete,
            };
            TalkAsk::Topic { chat, topic, act }
        }
        "folders" => TalkAsk::Folders(FolderAsk::Watch),
        "folder" => TalkAsk::Folders(FolderAsk::Show(w.number())),
        // Номер, `local` чи `server`, прапорці, чати через кому, назва.
        "save-folder" => {
            let (id, local, flags) = (w.number(), w.next() == "local", w.number());
            let chats: Vec<(i64, i32)> = w.numbers().into_iter().map(|chat| (chat, 0)).collect();
            places = Places::pack(&chats);
            TalkAsk::Folders(FolderAsk::Save {
                id,
                local,
                flags,
                title: w.0,
                emoticon: "",
                chats: Places::new(&places).map_err(io::Error::other)?,
            })
        }
        "delete-folder" => TalkAsk::Folders(FolderAsk::Delete(w.number())),
        "order-folders" => {
            numbers = Numbers::pack(&w.numbers());
            let order = Numbers::new(&numbers).map_err(io::Error::other)?;
            TalkAsk::Folders(FolderAsk::Order(order))
        }
        "archive" => TalkAsk::Arrange(ChatAct::Archive {
            chat: w.number(),
            on: w.on(),
        }),
        "pin-chat" => TalkAsk::Arrange(ChatAct::Pin {
            view: view(w.next()),
            chat: w.number(),
            on: w.on(),
        }),
        "join" => TalkAsk::Arrange(ChatAct::Join {
            chat: w.number(),
            on: w.on(),
        }),
        "pin" | "unpin" | "unpin-all" => TalkAsk::Pin {
            chat: w.number(),
            id: w.number(),
            act: match command {
                "pin" => PinAct::Pin {
                    loud: false,
                    both: true,
                },
                "unpin" => PinAct::Unpin,
                _ => PinAct::UnpinAll,
            },
        },
        // Звідки, куди, тема, номери через кому, `bare` — без автора.
        "forward" => {
            let (from, to, topic) = (w.number(), w.number(), w.number());
            numbers = Numbers::pack(&w.numbers());
            TalkAsk::Forward {
                from,
                to,
                topic,
                bare: if w.next() == "bare" {
                    Bare::Author
                } else {
                    Bare::Whole
                },
                ids: Numbers::new(&numbers).map_err(io::Error::other)?,
            }
        }
        "draft" => {
            let (chat, topic, reply) = (w.number(), w.number(), w.reply());
            marks = bold(w.0);
            TalkAsk::Draft {
                chat,
                topic,
                reply,
                marks: &marks,
                text: w.0,
            }
        }
        // Номер пошуку, чат чи 0, тема, слова.
        "search" => TalkAsk::Search(SearchAsk::Start {
            search: w.number(),
            chat: w.number(),
            topic: w.number(),
            filter: SearchFilter::All,
            query: w.0,
        }),
        "search-more" => TalkAsk::Search(SearchAsk::More(w.number())),
        "search-stop" => TalkAsk::Search(SearchAsk::Stop),
        "prefs" => TalkAsk::Prefs((!rest.is_empty()).then(|| ChatPrefs {
            confirm: rest.contains("confirm"),
            for_all: rest.contains("for-all"),
            previews: rest.contains("previews"),
        })),
        _ => return Ok(None),
    };
    let frame = ToCore::Talk(ask).frame().map_err(io::Error::other)?;
    Ok(Some(frame.to_vec()))
}

/// Чого немає в рядку `message`: оформлення, тема, автор пересланого, закріплене.
pub fn tell_more(told: &mut impl Write, m: &Message) -> io::Result<()> {
    if m.topic != 0 {
        writeln!(told, "in-topic {} {}", m.id, m.topic)?;
    }
    if !m.marks.is_empty() {
        let kinds: Vec<_> = m.marks.iter().map(|m| (m.kind, m.start, m.len)).collect();
        writeln!(told, "marks {} {kinds:?}", m.id)?;
    }
    if let Some(origin) = &m.origin {
        writeln!(told, "origin {} {} {}", m.id, origin.chat, origin.name)?;
    }
    if m.pinned {
        writeln!(told, "is-pinned {}", m.id)?;
    }
    Ok(())
}

fn found(told: &mut impl Write, found: &Found) -> io::Result<()> {
    let n = found.search;
    for c in &found.chats {
        let (chat, known) = (c.chat, c.known);
        writeln!(
            told,
            "found-chat {n} {chat} {known} @{} {}",
            c.name, c.title
        )?;
        if c.trust != kg_ipc::Trust::None {
            writeln!(told, "found-trust {n} {chat} {:?}", c.trust)?;
        }
    }
    for m in &found.messages {
        let (chat, topic, id) = (m.chat, m.topic, m.id);
        writeln!(
            told,
            "found-message {n} {chat} {topic} {id} {} | {}",
            m.title, m.text
        )?;
    }
    let (loading, more, total) = (found.loading, found.more, found.total);
    writeln!(
        told,
        "found {n} {loading} {more} {total} {:?}",
        found.trouble
    )
}

pub fn tell(told: &mut impl Write, news: &TalkNews) -> io::Result<()> {
    match news {
        TalkNews::Topics(list) => {
            for row in &list.rows {
                let i = &row.info;
                let (topic, unread, pinned, closed) = (i.topic, row.unread, i.pinned, i.closed);
                writeln!(
                    told,
                    "topic {topic} {unread} {pinned} {closed} {} | {} | {}",
                    i.title, row.text, row.draft
                )?;
            }
            let (chat, total, loading) = (list.chat, list.total, list.loading);
            writeln!(told, "topics {chat} {total} {loading} {}", list.can_create)
        }
        TalkNews::Folders(list) => {
            for f in &list.folders {
                writeln!(told, "folder {} {} {}", f.id, f.unread, f.title)?;
            }
            let (archived, unread) = (list.archived, list.archived_unread);
            writeln!(told, "folders {} {archived} {unread}", list.folders.len())
        }
        TalkNews::Pins(pins) => {
            let ids: Vec<i64> = pins.messages.iter().map(|m| m.id).collect();
            writeln!(
                told,
                "pins {} {} {} {ids:?}",
                pins.chat, pins.topic, pins.total
            )
        }
        TalkNews::Draft(d) => {
            let (chat, topic, marks) = (d.chat, d.topic, d.marks.len());
            writeln!(
                told,
                "draft {chat} {topic} {} {marks} {}",
                d.reply.id, d.text
            )
        }
        TalkNews::Typing(t) => {
            writeln!(told, "types {} {} {:?} {}", t.chat, t.topic, t.act, t.name)
        }
        TalkNews::Notice(notice) => writeln!(told, "notice {} {}", notice.popup, notice.text),
        TalkNews::Folder(f) => {
            let chats: Vec<_> = f.chats.iter().map(|c| (c.chat, c.how)).collect();
            writeln!(
                told,
                "folder-body {} {} {chats:?} {}",
                f.id, f.flags, f.title
            )
        }
        TalkNews::Found(news) => found(told, news),
        TalkNews::Prefs(p) => {
            writeln!(told, "prefs {} {} {}", p.confirm, p.for_all, p.previews)
        }
    }
}
