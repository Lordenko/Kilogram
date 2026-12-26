//! Звук, очищення, вихід, автовидалення, згадки, хто прочитав, скарга й запрошення в папки
//! вигаданого акаунта.

use std::collections::BTreeSet;

use super::*;

/// Чим чат відрізняється від звичайного.
#[derive(Default)]
pub struct ChatActs {
    /// Непрочитаним його позначили руками.
    pub marked: bool,
    /// Скільки секунд живуть нові повідомлення.
    pub lives: Option<i32>,
    /// Ми — власник.
    pub owned: bool,
    /// Згадки й реакції, яких власник акаунта ще не бачив.
    pub mentions: BTreeSet<i32>,
    pub reactions: BTreeSet<i32>,
}

/// Чим акаунт відповідає понад листування.
#[derive(Default)]
pub struct Acts {
    pub tags: bool,
    /// Посилання папок: папка, ім'я й чати.
    invites: Vec<(i32, String, Vec<i64>)>,
}

/// Папка, у яку кличе хтось інший: посилання з цим іменем діє завжди.
const INVITED: &str = "friends";

fn affected(pts: i32, pts_count: i32) -> Vec<u8> {
    let affected = types::messages::AffectedHistory {
        pts,
        pts_count,
        offset: 0,
    };
    enums::messages::AffectedHistory::History(affected).to_bytes()
}

const fn folder_of(chatlist: &enums::InputChatlist) -> i32 {
    let enums::InputChatlist::DialogFilter(filter) = chatlist;
    filter.filter_id
}

fn text(text: String) -> enums::TextWithEntities {
    let entities = Vec::new();
    types::TextWithEntities { text, entities }.into()
}

impl World {
    /// Рядок від того, хто керує.
    pub(super) fn act_command(&mut self, command: &str, chat: i64, rest: &str) -> Option<()> {
        match command {
            // Відреагували на наше: `love <чат> <номер> <емодзі>`.
            "love" => {
                let (id, emoji) = rest.split_once(' ')?;
                let id = id.parse().ok()?;
                self.letter(chat, id)?;
                self.chat(chat)?.acts.reactions.insert(id);
                self.reacted(chat, id, emoji, None);
                let update = self.reactions_update(chat, id)?;
                self.push_updates(vec![update]);
            }
            "own" => self.chat(chat)?.acts.owned = true,
            // Публічне ім'я чату.
            "name" => self.chat(chat)?.talk.name = Some(rest.to_owned()),
            _ => return None,
        }
        Some(())
    }

    pub(super) fn acts(&mut self, body: &[u8]) -> Option<(&'static str, Answer)> {
        self.quieting(body)
            .or_else(|| self.leaving(body))
            .or_else(|| self.jumping(body))
            .or_else(|| self.telling(body))
            .or_else(|| self.inviting(body))
    }

    /// Звук, позначка, автовидалення й теги.
    fn quieting(&mut self, body: &[u8]) -> Option<(&'static str, Answer)> {
        self.on(
            "mute",
            body,
            |world, r: functions::account::UpdateNotifySettings| {
                let enums::InputNotifyPeer::Peer(of) = r.peer else {
                    return None;
                };
                let enums::InputPeerNotifySettings::Settings(asked) = r.settings;
                let (chat, until) = (number(&of.peer)?, asked.mute_until?);
                world.chat(chat)?;
                world.hushed.insert(chat.to_string(), until);
                say(&format!("muted {chat} {until}"));
                Some(true.to_bytes())
            },
        )
        .or_else(|| {
            self.on(
                "mark",
                body,
                |world, r: functions::messages::MarkDialogUnread| {
                    let enums::InputDialogPeer::Peer(peer) = r.peer else {
                        return None;
                    };
                    let chat = number(&peer.peer)?;
                    world.chat(chat)?.acts.marked = r.unread;
                    say(&format!("marked {chat} {}", r.unread));
                    Some(true.to_bytes())
                },
            )
        })
        .or_else(|| {
            self.on(
                "lives",
                body,
                |world, r: functions::messages::SetHistoryTtl| {
                    let (chat, period) = (number(&r.peer)?, r.period);
                    world.chat(chat)?.acts.lives = Some(period).filter(|period| *period != 0);
                    let action = types::MessageActionSetMessagesTtl {
                        period,
                        auto_setting_from: None,
                    };
                    world.act(chat, 0, action.into())?;
                    say(&format!("lives {chat} {period}"));
                    let told = world.last_update(chat)?;
                    let changed = types::UpdatePeerHistoryTtl {
                        peer: peer(chat),
                        ttl_period: Some(period).filter(|period| *period != 0),
                    };
                    Some(world.updates(vec![told, changed.into()]).to_bytes())
                },
            )
        })
        .or_else(|| {
            self.on(
                "tags",
                body,
                |world, r: functions::messages::ToggleDialogFilterTags| {
                    world.acts.tags = r.enabled;
                    say(&format!("tags {}", r.enabled));
                    Some(true.to_bytes())
                },
            )
        })
    }

    /// Стирає повідомлення чату; скільки їх було.
    fn wipe(&mut self, chat: i64) -> Option<i32> {
        let own = self.letters.iter().filter(|l| l.chat == chat);
        let ids: Vec<i32> = own.map(|l| l.id).collect();
        for id in &ids {
            self.remove(chat, *id)?;
        }
        i32::try_from(ids.len()).ok()
    }

    /// Очищення: як і в справжнього сервера, замість останнього повідомлення лишається мітка —
    /// саме з нею чат стоїть у списку далі.
    fn clear(&mut self, chat: i64) -> Option<i32> {
        let Some(last) = self.top(chat).map(|l| l.id) else {
            return Some(0);
        };
        let own = self.letters.iter().filter(|l| l.chat == chat);
        let ids: Vec<i32> = own.map(|l| l.id).filter(|id| *id != last).collect();
        for id in &ids {
            self.remove(chat, *id)?;
        }
        let letter = self.letter(chat, last)?;
        letter.text.clear();
        (letter.media, letter.reply, letter.album) = (None, None, None);
        letter.talk = LetterTalk::event(enums::MessageAction::HistoryClear);
        self.happen(chat, What::Edited { chat, id: last });
        i32::try_from(ids.len() + 1).ok()
    }

    /// Очищення, видалення чату й вихід.
    fn leaving(&mut self, body: &[u8]) -> Option<(&'static str, Answer)> {
        self.on(
            "clear",
            body,
            |world, r: functions::messages::DeleteHistory| {
                let chat = number(&r.peer)?;
                let count = if r.just_clear {
                    world.clear(chat)?
                } else {
                    world.wipe(chat)?
                };
                world.chat(chat)?.talk.away = !r.just_clear;
                let what = if r.just_clear { "cleared" } else { "dropped" };
                say(&format!("{what} {chat} {}", r.revoke));
                Some(affected(world.common.pts(), count))
            },
        )
        .or_else(|| {
            self.on(
                "clear",
                body,
                |world, r: functions::channels::DeleteHistory| {
                    let chat = channel_number(&r.channel)?;
                    say(&format!("cleared {chat} {}", r.for_everyone));
                    // Стерте лише в себе потоку каналу не чіпає.
                    let update = types::UpdateChannelAvailableMessages {
                        channel_id: channel_id(chat),
                        available_min_id: r.max_id,
                    };
                    let gone = |l: &Letter| l.chat == chat && l.id <= r.max_id;
                    world.letters.retain(|l| !gone(l));
                    Some(world.updates(vec![update.into()]).to_bytes())
                },
            )
        })
        .or_else(|| {
            self.on(
                "quit",
                body,
                |world, r: functions::messages::DeleteChatUser| {
                    let chat = r.chat_id.checked_neg()?;
                    world.chat(chat)?;
                    let own = matches!(r.user_id, enums::InputUser::UserSelf);
                    say(&format!("quit {chat} {own}"));
                    Some(world.updates(Vec::new()).to_bytes())
                },
            )
        })
        .or_else(|| {
            self.on(
                "destroy",
                body,
                |world, r: functions::messages::DeleteChat| {
                    let chat = r.chat_id.checked_neg()?;
                    world.wipe(chat)?;
                    world.chat(chat)?.talk.away = true;
                    say(&format!("destroyed {chat}"));
                    Some(true.to_bytes())
                },
            )
        })
        .or_else(|| {
            self.on(
                "destroy",
                body,
                |world, r: functions::channels::DeleteChannel| {
                    let chat = channel_number(&r.channel)?;
                    world.chat(chat)?.talk.away = true;
                    say(&format!("destroyed {chat}"));
                    let channel_id = channel_id(chat);
                    let gone = types::UpdateChannel { channel_id };
                    Some(world.updates(vec![gone.into()]).to_bytes())
                },
            )
        })
    }

    /// Згадки й реакції, яких ще не бачили.
    fn unseen(&mut self, chat: i64, mentions: bool) -> Option<&mut BTreeSet<i32>> {
        let acts = &mut self.chat(chat)?.acts;
        Some(if mentions {
            &mut acts.mentions
        } else {
            &mut acts.reactions
        })
    }

    /// Вікно від найновішого, як і в історії: `add_offset` від'ємний — новіші за `offset_id`.
    fn window(&mut self, chat: i64, mentions: bool, at: (i32, i32, i32)) -> Option<Vec<u8>> {
        let (from, shift, limit) = at;
        let all = self.unseen(chat, mentions)?.clone();
        let what = if mentions { "mentions" } else { "reactions" };
        say(&format!("asked {what} {chat} {from} {shift}"));
        let passed = all.iter().filter(|id| from != 0 && **id >= from).count();
        let first = i32::try_from(passed).ok()?.saturating_add(shift);
        let last = usize::try_from(first.saturating_add(limit)).unwrap_or(0);
        let first = usize::try_from(first).unwrap_or(0);
        let page = all.iter().rev().take(last).skip(first);
        let page: Vec<(i64, i32)> = page.map(|id| (chat, *id)).collect();
        Some(self.whole(&page))
    }

    fn jumping(&mut self, body: &[u8]) -> Option<(&'static str, Answer)> {
        self.on(
            "unseen",
            body,
            |world, r: functions::messages::GetUnreadMentions| {
                let at = (r.offset_id, r.add_offset, r.limit);
                world.window(number(&r.peer)?, true, at)
            },
        )
        .or_else(|| {
            self.on(
                "unseen",
                body,
                |world, r: functions::messages::GetUnreadReactions| {
                    let at = (r.offset_id, r.add_offset, r.limit);
                    world.window(number(&r.peer)?, false, at)
                },
            )
        })
        .or_else(|| {
            self.on(
                "look",
                body,
                |world, r: functions::messages::ReadMentions| {
                    let chat = number(&r.peer)?;
                    world.unseen(chat, true)?.clear();
                    say(&format!("looked {chat} mentions"));
                    Some(affected(world.flow(chat).pts(), 0))
                },
            )
        })
        .or_else(|| {
            self.on(
                "look",
                body,
                |world, r: functions::messages::ReadReactions| {
                    let chat = number(&r.peer)?;
                    world.unseen(chat, false)?.clear();
                    say(&format!("looked {chat} reactions"));
                    Some(affected(world.flow(chat).pts(), 0))
                },
            )
        })
        .or_else(|| {
            self.on(
                "opened",
                body,
                |world, r: functions::channels::ReadMessageContents| {
                    let chat = channel_number(&r.channel)?;
                    for id in &r.id {
                        world.look(chat, *id);
                    }
                    Some(true.to_bytes())
                },
            )
        })
    }

    /// Власник побачив згадку чи реакцію в цьому повідомленні.
    pub(super) fn look(&mut self, chat: i64, id: i32) {
        if let Some(chat) = self.chat(chat) {
            chat.acts.mentions.remove(&id);
            chat.acts.reactions.remove(&id);
        }
        say(&format!("looked {chat} {id}"));
    }

    /// Хто прочитав, хто відреагував, скарга й посилання.
    fn telling(&mut self, body: &[u8]) -> Option<(&'static str, Answer)> {
        self.on(
            "readers",
            body,
            |world, r: functions::messages::GetOutboxReadDate| {
                let chat = number(&r.peer)?;
                say(&format!("asked readers {chat} {}", r.msg_id));
                (world.chat(chat)?.read_out >= r.msg_id).then(|| {
                    let date = now();
                    enums::OutboxReadDate::from(types::OutboxReadDate { date }).to_bytes()
                })
            },
        )
        .or_else(|| {
            self.on(
                "readers",
                body,
                |world, r: functions::messages::GetMessageReadParticipants| {
                    let chat = number(&r.peer)?;
                    say(&format!("asked readers {chat} {}", r.msg_id));
                    world.chat(chat)?;
                    let one = |user_id| -> enums::ReadParticipantDate {
                        let date = now();
                        types::ReadParticipantDate { user_id, date }.into()
                    };
                    Some([5, 100].map(one).to_vec().to_bytes())
                },
            )
        })
        .or_else(|| {
            self.on(
                "members",
                body,
                |world, r: functions::channels::GetParticipants| {
                    let chat = channel_number(&r.channel)?;
                    say(&format!("asked members {chat}"));
                    let all = types::channels::ChannelParticipants {
                        count: 0,
                        participants: Vec::new(),
                        chats: world.groups(),
                        users: world.users(),
                    };
                    let all = enums::channels::ChannelParticipants::Participants(all);
                    Some(all.to_bytes())
                },
            )
        })
        .or_else(|| {
            self.on(
                "reacted",
                body,
                |world, r: functions::messages::GetMessageReactionsList| {
                    let chat = number(&r.peer)?;
                    say(&format!("asked reacted {chat} {}", r.id));
                    let reactions = world.who_reacted(chat, r.id)?;
                    let list = types::messages::MessageReactionsList {
                        count: i32::try_from(reactions.len()).ok()?,
                        reactions,
                        chats: world.groups(),
                        users: world.users(),
                        next_offset: None,
                    };
                    let list = enums::messages::MessageReactionsList::List(list);
                    Some(list.to_bytes())
                },
            )
        })
        .or_else(|| {
            self.on("report", body, |world, r: functions::messages::Report| {
                let chat = number(&r.peer)?;
                world.chat(chat)?;
                let option = String::from_utf8(r.option).ok()?;
                say(&format!("report {chat} {:?} {option} {}", r.id, r.message));
                Some(Self::report_step(&option, r.message.is_empty()).to_bytes())
            })
        })
        .or_else(|| {
            self.on(
                "link",
                body,
                |world, r: functions::channels::ExportMessageLink| {
                    let chat = channel_number(&r.channel)?;
                    let place = match &world.chat(chat)?.talk.name {
                        Some(name) => name.clone(),
                        None => format!("c/{}", channel_id(chat)),
                    };
                    let link = types::ExportedMessageLink {
                        link: format!("https://t.me/{place}/{}", r.id),
                        html: String::new(),
                    };
                    Some(enums::ExportedMessageLink::Link(link).to_bytes())
                },
            )
        })
    }

    /// «Спам» береться одразу, «Інше» треба пояснити.
    fn report_step(option: &str, silent: bool) -> enums::ReportResult {
        let choice = |text: &str, option: &str| {
            let (text, option) = (text.to_owned(), option.as_bytes().to_vec());
            types::MessageReportOption { text, option }.into()
        };
        match option {
            "" => types::ReportResultChooseOption {
                title: "Що не так?".to_owned(),
                options: vec![choice("Спам", "spam"), choice("Інше", "other")],
            }
            .into(),
            "other" if silent => types::ReportResultAddComment {
                optional: false,
                option: b"other".to_vec(),
            }
            .into(),
            _ => enums::ReportResult::Reported,
        }
    }

    fn invitation(slug: &str, chats: &[i64]) -> enums::ExportedChatlistInvite {
        types::ExportedChatlistInvite {
            title: String::new(),
            url: format!("https://t.me/addlist/{slug}"),
            peers: chats.iter().map(|chat| peer(*chat)).collect(),
        }
        .into()
    }

    fn inviting(&mut self, body: &[u8]) -> Option<(&'static str, Answer)> {
        self.on(
            "invites",
            body,
            |world, r: functions::chatlists::GetExportedInvites| {
                let folder = folder_of(&r.chatlist);
                say(&format!("asked invites {folder}"));
                let own = world.acts.invites.iter().filter(|one| one.0 == folder);
                let own = own.map(|(_, slug, chats)| Self::invitation(slug, chats));
                let all = types::chatlists::ExportedInvites {
                    invites: own.collect(),
                    chats: world.groups(),
                    users: world.users(),
                };
                Some(enums::chatlists::ExportedInvites::Invites(all).to_bytes())
            },
        )
        .or_else(|| {
            self.on(
                "invites",
                body,
                |world, r: functions::chatlists::ExportChatlistInvite| {
                    let folder = folder_of(&r.chatlist);
                    let chats: Vec<i64> = r.peers.iter().map(number).collect::<Option<_>>()?;
                    let slug = format!("own-{}", world.acts.invites.len());
                    say(&format!("invite {folder} {chats:?} {slug}"));
                    let invite = Self::invitation(&slug, &chats);
                    world.acts.invites.push((folder, slug, chats));
                    let known = world.folders.iter().find(|(id, _)| *id == folder)?;
                    let filter = known.1.clone();
                    let made = types::chatlists::ExportedChatlistInvite { filter, invite };
                    Some(enums::chatlists::ExportedChatlistInvite::Invite(made).to_bytes())
                },
            )
        })
        .or_else(|| {
            self.on(
                "invites",
                body,
                |world, r: functions::chatlists::DeleteExportedInvite| {
                    let folder = folder_of(&r.chatlist);
                    let own = &mut world.acts.invites;
                    own.retain(|(id, slug, _)| *id != folder || *slug != r.slug);
                    say(&format!("uninvite {folder} {}", r.slug));
                    Some(true.to_bytes())
                },
            )
        })
        .or_else(|| {
            self.on(
                "invited",
                body,
                |world, r: functions::chatlists::CheckChatlistInvite| {
                    say(&format!("asked invite {}", r.slug));
                    (r.slug == INVITED).then(|| {
                        let away = world.chats.iter().filter(|chat| chat.talk.away);
                        let found = types::chatlists::ChatlistInvite {
                            title_noanimate: false,
                            title: text("Друзям".to_owned()),
                            emoticon: None,
                            peers: away.map(|chat| peer(chat.id)).collect(),
                            chats: world.groups(),
                            users: world.users(),
                        };
                        enums::chatlists::ChatlistInvite::Invite(found).to_bytes()
                    })
                },
            )
        })
        .or_else(|| {
            self.on(
                "invited",
                body,
                |world, r: functions::chatlists::JoinChatlistInvite| {
                    let chats: Vec<i64> = r.peers.iter().map(number).collect::<Option<_>>()?;
                    say(&format!("accepted {} {chats:?}", r.slug));
                    let mut updates = Vec::new();
                    for chat in &chats {
                        world.chat(*chat)?.talk.away = false;
                        let channel_id = channel_id(*chat);
                        updates.push(types::UpdateChannel { channel_id }.into());
                    }
                    let filter = Self::filter(9, "Друзям", chats)?;
                    world.put_filter(9, Some(filter.clone()));
                    let filter = Some(filter);
                    updates.push(types::UpdateDialogFilter { id: 9, filter }.into());
                    Some(world.updates(updates).to_bytes())
                },
            )
        })
    }
}
