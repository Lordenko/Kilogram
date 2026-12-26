//! Теми, папки, архів, закріплене, чернетки, пересилання й пошук вигаданого акаунта.

use std::collections::BTreeMap;

use super::*;

/// Тема, яка є в кожній групі з темами.
const GENERAL: i32 = 1;

/// Чим чат відрізняється від звичайного.
#[derive(Default)]
pub struct ChatTalk {
    pub forum: bool,
    pub archived: bool,
    /// Нас у ньому немає.
    pub away: bool,
    /// Публічне ім'я.
    pub name: Option<String>,
    topics: Vec<Topic>,
    drafts: BTreeMap<i32, enums::DraftMessage>,
}

/// Чим повідомлення відрізняється від простого тексту.
#[derive(Clone, Default)]
pub struct LetterTalk {
    /// Тема; 0 — без неї.
    pub topic: i32,
    pub entities: Option<Vec<enums::MessageEntity>>,
    /// Процитований фрагмент і його місце.
    pub quote: Option<(String, i32)>,
    /// Хто написав його спершу.
    from: Option<i64>,
    pinned: bool,
    action: Option<enums::MessageAction>,
}

impl LetterTalk {
    /// Службове повідомлення.
    pub fn event(action: enums::MessageAction) -> Self {
        Self {
            action: Some(action),
            ..Self::default()
        }
    }
}

struct Topic {
    id: i32,
    title: String,
    closed: bool,
    pinned: bool,
    read_in: i32,
}

fn affected(pts: i32, pts_count: i32) -> Vec<u8> {
    let affected = types::messages::AffectedHistory {
        pts,
        pts_count,
        offset: 0,
    };
    enums::messages::AffectedHistory::History(affected).to_bytes()
}

fn settings() -> Option<enums::PeerNotifySettings> {
    let raw: types::PeerNotifySettings = blank(&[&[0; 4]])?;
    Some(raw.into())
}

fn dialog_peer(peer: &enums::InputDialogPeer) -> Option<i64> {
    match peer {
        enums::InputDialogPeer::Peer(peer) => number(&peer.peer),
        _ => None,
    }
}

impl World {
    /// Рядок від того, хто керує.
    pub fn talk_command(&mut self, command: &str, chat: i64, rest: &str) -> Option<()> {
        let (word, text) = rest.split_once(' ').unwrap_or((rest, ""));
        match command {
            "forum" => {
                let from = now().saturating_sub(DAY);
                self.settle(chat, rest, true, 12, from);
                let read_in = self.top(chat).map_or(0, |l| l.id);
                let talk = &mut self.chat(chat)?.talk;
                talk.forum = true;
                talk.topics.push(Topic {
                    id: GENERAL,
                    title: "General".to_owned(),
                    closed: false,
                    pinned: false,
                    read_in,
                });
            }
            "topic" => {
                let id = self.new_topic(chat, rest)?;
                say(&format!("topic {chat} {id}"));
                self.push_last(chat, true);
            }
            "talk" => {
                let topic = word.parse().ok()?;
                let id = self.add(chat, text.to_owned(), false, None, now());
                self.letter(chat, id)?.talk.topic = topic;
                say(&format!("said {chat} {id}"));
                self.push_last(chat, true);
            }
            // Усе повідомлення приховане: на знімку видно лише пляму.
            "hidden" => {
                let id = self.add(chat, rest.to_owned(), false, None, now());
                let length = i32::try_from(rest.encode_utf16().count()).ok()?;
                let hidden = types::MessageEntitySpoiler { offset: 0, length };
                self.letter(chat, id)?.talk.entities = Some(vec![hidden.into()]);
                say(&format!("said {chat} {id}"));
                self.push_last(chat, true);
            }
            // Усе повідомлення — посилання: адреса, а тоді текст.
            "linked" => {
                let id = self.add(chat, text.to_owned(), false, None, now());
                let length = i32::try_from(text.encode_utf16().count()).ok()?;
                let url = word.to_owned();
                let link = types::MessageEntityTextUrl {
                    offset: 0,
                    length,
                    url,
                };
                self.letter(chat, id)?.talk.entities = Some(vec![link.into()]);
                say(&format!("said {chat} {id}"));
                self.push_last(chat, true);
            }
            // Публічний канал, у якому нас немає.
            "stranger" => {
                self.settle(chat, text, false, 5, now().saturating_sub(DAY));
                let talk = &mut self.chat(chat)?.talk;
                talk.away = true;
                talk.name = Some(word.to_owned());
            }
            // Папку змінив інший пристрій: тут перше слово — її номер.
            "folder" => {
                let id = i32::try_from(chat).ok()?;
                let chats = text.split(' ').filter_map(|id| id.parse().ok());
                let filter = Self::filter(id, word, chats.collect())?;
                self.put_filter(id, Some(filter.clone()));
                let filter = Some(filter);
                self.push_updates(vec![types::UpdateDialogFilter { id, filter }.into()]);
            }
            "drafted" => {
                let topic = word.parse().ok()?;
                let draft = types::DraftMessage {
                    message: text.to_owned(),
                    date: now(),
                    ..blank(&[&[0; 4], &String::new().to_bytes(), &[0; 4]])?
                };
                let draft: enums::DraftMessage = draft.into();
                let talk = &mut self.chat(chat)?.talk;
                talk.drafts.insert(topic, draft.clone());
                let update = types::UpdateDraftMessage {
                    peer: peer(chat),
                    top_msg_id: (topic != 0).then_some(topic),
                    saved_peer_id: None,
                    draft,
                };
                self.push_updates(vec![update.into()]);
            }
            "types" => {
                let topic: i32 = rest.parse().ok()?;
                let action = enums::SendMessageAction::SendMessageTypingAction;
                let top_msg_id = (topic != 0).then_some(topic);
                let update = if is_channel(chat) {
                    types::UpdateChannelUserTyping {
                        channel_id: channel_id(chat),
                        top_msg_id,
                        from_id: peer(5),
                        action,
                    }
                    .into()
                } else {
                    types::UpdateUserTyping {
                        user_id: chat,
                        top_msg_id,
                        action,
                    }
                    .into()
                };
                self.push_updates(vec![update]);
            }
            "pin" => {
                self.pin(chat, rest.parse().ok()?, true)?;
                self.push_last(chat, true);
            }
            _ => return None,
        }
        Some(())
    }

    /// Тема й повідомлення, на яке відповідь. Відповідь на саму тему — лише «у цю тему».
    pub(super) fn addressed(
        &self,
        chat: i64,
        reply: Option<&enums::InputReplyTo>,
    ) -> (i32, Option<i32>) {
        let Some(enums::InputReplyTo::Message(to)) = reply else {
            return (0, None);
        };
        let id = to.reply_to_msg_id;
        let mut topics = self.chats.iter().filter(|c| c.id == chat);
        if topics.any(|c| c.talk.topics.iter().any(|t| t.id == id)) {
            return (id, None);
        }
        let origin = self.letters.iter().find(|l| l.chat == chat && l.id == id);
        let topic = origin.map_or(0, |l| l.talk.topic);
        (to.top_msg_id.unwrap_or(topic), Some(id))
    }

    /// Фрагмент, на який відповідають; `None` — такого в повідомленні немає, і лист не береться,
    /// як і в справжнього сервера.
    pub(super) fn quoted(
        &self,
        chat: i64,
        reply: Option<&enums::InputReplyTo>,
    ) -> Option<Option<(String, i32)>> {
        let Some(enums::InputReplyTo::Message(to)) = reply else {
            return Some(None);
        };
        let Some(text) = &to.quote_text else {
            return Some(None);
        };
        let mut letters = self.letters.iter();
        let origin = letters.find(|l| l.chat == chat && l.id == to.reply_to_msg_id)?;
        let at = to.quote_offset.unwrap_or(0);
        let from = usize::try_from(at).ok()?;
        let units: Vec<u16> = origin.text.encode_utf16().skip(from).collect();
        let plain = text.trim() == text && text.encode_utf16().count() <= 1024;
        if !plain || !String::from_utf16_lossy(&units).starts_with(text.as_str()) {
            return None;
        }
        say(&format!("quoted {chat} {} {at} {text}", to.reply_to_msg_id));
        Some(Some((text.clone(), at)))
    }

    /// Слово Telegram.
    pub fn notice(&mut self, text: &str) {
        let update = types::UpdateServiceNotification {
            popup: true,
            invert_media: false,
            inbox_date: None,
            r#type: "TEST".to_owned(),
            message: text.to_owned(),
            media: enums::MessageMedia::Empty,
            entities: Vec::new(),
        };
        self.push_updates(vec![update.into()]);
    }

    pub(super) fn filter(id: i32, title: &str, chats: Vec<i64>) -> Option<enums::DialogFilter> {
        let input = |chat: &i64| {
            let access_hash = hash(*chat);
            Some(if is_channel(*chat) {
                let channel_id = channel_id(*chat);
                types::InputPeerChannel {
                    channel_id,
                    access_hash: hash(channel_id),
                }
                .into()
            } else if *chat < 0 {
                let chat_id = chat.checked_neg()?;
                types::InputPeerChat { chat_id }.into()
            } else {
                let user_id = *chat;
                types::InputPeerUser {
                    user_id,
                    access_hash,
                }
                .into()
            })
        };
        let title: enums::TextWithEntities = types::TextWithEntities {
            text: title.to_owned(),
            entities: Vec::new(),
        }
        .into();
        let none = Vec::<enums::InputPeer>::new().to_bytes();
        let raw = [
            &[0; 4][..],
            &id.to_le_bytes(),
            &title.to_bytes(),
            &none,
            &none,
            &none,
        ];
        let mut filter: types::DialogFilter = blank(&raw)?;
        filter.include_peers = chats.iter().filter_map(input).collect();
        Some(filter.into())
    }

    pub(super) fn put_filter(&mut self, id: i32, filter: Option<enums::DialogFilter>) {
        let place = self.folders.iter().position(|(known, _)| *known == id);
        match (place, filter) {
            (Some(place), Some(filter)) => {
                if let Some(slot) = self.folders.get_mut(place) {
                    slot.1 = filter;
                }
            }
            (Some(place), None) => {
                self.folders.remove(place);
            }
            (None, Some(filter)) => self.folders.push((id, filter)),
            (None, None) => {}
        }
    }

    /// Тема починається зі службового повідомлення, і його номер — її номер.
    fn new_topic(&mut self, chat: i64, title: &str) -> Option<i32> {
        self.chat(chat).filter(|chat| chat.talk.forum)?;
        let action = types::MessageActionTopicCreate {
            title_missing: false,
            title: title.to_owned(),
            icon_color: 0x6f_b9f0,
            icon_emoji_id: None,
        };
        let id = self.act(chat, 0, action.into())?;
        self.letter(chat, id)?.talk.topic = id;
        self.chat(chat)?.talk.topics.push(Topic {
            id,
            title: title.to_owned(),
            closed: false,
            pinned: false,
            read_in: id,
        });
        Some(id)
    }

    pub(super) fn act(
        &mut self,
        chat: i64,
        topic: i32,
        action: enums::MessageAction,
    ) -> Option<i32> {
        let id = self.add(chat, String::new(), true, None, now());
        let talk = &mut self.letter(chat, id)?.talk;
        (talk.topic, talk.action) = (topic, Some(action));
        Some(id)
    }

    fn pin(&mut self, chat: i64, id: i32, on: bool) -> Option<()> {
        self.letter(chat, id)?.talk.pinned = on;
        self.happen(chat, What::Pinned { chat, id, on });
        Some(())
    }

    /// Оформлення, тема й автор пересланого.
    pub(super) fn dress(&self, raw: &mut types::Message, letter: &Letter) -> Option<()> {
        let talk = &letter.talk;
        raw.entities.clone_from(&talk.entities);
        raw.pinned = talk.pinned;
        if let Some(from) = talk.from {
            let mut header: types::MessageFwdHeader = blank(&[&[0; 8]])?;
            header.from_id = Some(peer(from));
            header.date = letter.date;
            raw.fwd_from = Some(header.into());
        }
        if talk.topic > GENERAL {
            let mut header: types::MessageReplyHeader = blank(&[&[0; 4]])?;
            header.forum_topic = true;
            header.reply_to_msg_id = Some(letter.reply.unwrap_or(talk.topic));
            header.reply_to_top_id = letter.reply.map(|_| talk.topic);
            raw.reply_to = Some(header.into());
        }
        if let (Some(enums::MessageReplyHeader::Header(to)), Some((text, at))) =
            (&mut raw.reply_to, &talk.quote)
        {
            to.quote = true;
            to.quote_text = Some(text.clone());
            to.quote_offset = Some(*at);
        }
        Some(())
    }

    /// Службове повідомлення.
    pub(super) fn service(&self, letter: &Letter) -> Option<enums::Message> {
        let action = letter.talk.action.as_ref()?;
        let mut raw: types::MessageService = blank(&[
            &[0; 4],
            &letter.id.to_le_bytes(),
            &peer(letter.chat).to_bytes(),
            &letter.date.to_le_bytes(),
            &action.to_bytes(),
        ])?;
        raw.out = letter.out;
        raw.from_id = Some(peer(self.me));
        if letter.talk.topic > GENERAL && letter.talk.topic != letter.id {
            let mut header: types::MessageReplyHeader = blank(&[&[0; 4]])?;
            header.forum_topic = true;
            header.reply_to_msg_id = Some(letter.talk.topic);
            raw.reply_to = Some(header.into());
        } else if let Some(reply) = letter.reply {
            let mut header: types::MessageReplyHeader = blank(&[&[0; 4]])?;
            header.reply_to_msg_id = Some(reply);
            raw.reply_to = Some(header.into());
        }
        Some(raw.into())
    }

    pub(super) fn talk_update(what: &What, pts: i32) -> Option<enums::Update> {
        let pts_count = 1;
        Some(match *what {
            What::Pinned { chat, id, on } if is_channel(chat) => {
                types::UpdatePinnedChannelMessages {
                    pinned: on,
                    channel_id: channel_id(chat),
                    messages: vec![id],
                    pts,
                    pts_count,
                }
                .into()
            }
            What::Pinned { chat, id, on } => types::UpdatePinnedMessages {
                pinned: on,
                peer: peer(chat),
                messages: vec![id],
                pts,
                pts_count,
            }
            .into(),
            What::Moved { chat, folder_id } => types::UpdateFolderPeers {
                folder_peers: vec![
                    types::FolderPeer {
                        peer: peer(chat),
                        folder_id,
                    }
                    .into(),
                ],
                pts,
                pts_count,
            }
            .into(),
            _ => return None,
        })
    }

    pub(super) fn talk(&mut self, body: &[u8]) -> Option<(&'static str, Answer)> {
        self.on(
            "folders",
            body,
            |world, _: functions::messages::GetDialogFilters| {
                let filters = world.folders.iter().map(|(_, filter)| filter.clone());
                let filters = types::messages::DialogFilters {
                    tags_enabled: world.acts.tags,
                    filters: filters.collect(),
                };
                Some(enums::messages::DialogFilters::Filters(filters).to_bytes())
            },
        )
        .or_else(|| self.on("folder", body, Self::update_filter))
        .or_else(|| {
            self.on(
                "folder-order",
                body,
                |world, r: functions::messages::UpdateDialogFiltersOrder| {
                    say(&format!("folder-order {:?}", r.order));
                    let place = |id: &i32| r.order.iter().position(|known| known == id);
                    world.folders.sort_by_key(|(id, _)| place(id));
                    Some(true.to_bytes())
                },
            )
        })
        .or_else(|| {
            self.on(
                "topics",
                body,
                |world, r: functions::messages::GetForumTopics| {
                    let chat = number(&r.peer)?;
                    say(&format!("asked topics {chat} {}", r.offset_topic));
                    let limit = usize::try_from(r.limit).ok()?;
                    world.topics(chat, |all| {
                        let passed = all.iter().position(|id| *id == r.offset_topic);
                        let from = passed.map_or(0, |place| place.saturating_add(1));
                        all.into_iter().skip(from).take(limit).collect()
                    })
                },
            )
        })
        .or_else(|| {
            self.on(
                "topics",
                body,
                |world, r: functions::messages::GetForumTopicsById| {
                    let chat = number(&r.peer)?;
                    say(&format!("asked topic {chat} {:?}", r.topics));
                    world.topics(chat, |all| {
                        all.into_iter().filter(|id| r.topics.contains(id)).collect()
                    })
                },
            )
        })
        .or_else(|| {
            self.on(
                "history",
                body,
                |world, r: functions::messages::GetReplies| {
                    let chat = number(&r.peer)?;
                    let place = (r.offset_id, r.add_offset, r.limit);
                    let place = world.dated(chat, r.offset_date, place);
                    world.page(chat, r.msg_id, place)
                },
            )
        })
        .or_else(|| {
            self.on(
                "read",
                body,
                |world, r: functions::messages::ReadDiscussion| {
                    let chat = number(&r.peer)?;
                    say(&format!("read {chat}/{} {}", r.msg_id, r.read_max_id));
                    world.topic(chat, r.msg_id)?.read_in = r.read_max_id;
                    Some(true.to_bytes())
                },
            )
        })
        .or_else(|| self.on("topic", body, Self::create_topic))
        .or_else(|| self.on("topic", body, Self::edit_topic))
        .or_else(|| {
            self.on(
                "topic",
                body,
                |world, r: functions::messages::UpdatePinnedForumTopic| {
                    let chat = number(&r.peer)?;
                    world.topic(chat, r.topic_id)?.pinned = r.pinned;
                    say(&format!("topic-pinned {chat} {} {}", r.topic_id, r.pinned));
                    let update = types::UpdatePinnedForumTopic {
                        pinned: r.pinned,
                        peer: peer(chat),
                        topic_id: r.topic_id,
                    };
                    Some(world.updates(vec![update.into()]).to_bytes())
                },
            )
        })
        .or_else(|| {
            self.on(
                "topic",
                body,
                |world, r: functions::messages::DeleteTopicHistory| {
                    let chat = number(&r.peer)?;
                    let inside = |l: &&Letter| l.chat == chat && l.talk.topic == r.top_msg_id;
                    let ids: Vec<i32> = world.letters.iter().filter(inside).map(|l| l.id).collect();
                    for id in &ids {
                        world.remove(chat, *id)?;
                    }
                    let topics = &mut world.chat(chat)?.talk.topics;
                    topics.retain(|topic| topic.id != r.top_msg_id);
                    say(&format!("topic-gone {chat} {}", r.top_msg_id));
                    let count = i32::try_from(ids.len()).ok()?;
                    Some(affected(world.flow(chat).pts(), count))
                },
            )
        })
        .or_else(|| self.place_in_list(body))
        .or_else(|| self.pinned_or_found(body))
    }

    /// Закріплення чату, архів, чернетки, приєднання.
    fn place_in_list(&mut self, body: &[u8]) -> Option<(&'static str, Answer)> {
        self.on("draft", body, |world, r: functions::messages::SaveDraft| {
            let chat = number(&r.peer)?;
            let (topic, _) = world.addressed(chat, r.reply_to.as_ref());
            say(&format!("draft {chat} {topic} {}", r.message));
            let mut draft: types::DraftMessage =
                blank(&[&[0; 4], &r.message.to_bytes(), &now().to_le_bytes()])?;
            draft.entities = r.entities;
            draft.reply_to = r.reply_to;
            let drafts = &mut world.chat(chat)?.talk.drafts;
            drafts.insert(topic, draft.into());
            Some(true.to_bytes())
        })
        .or_else(|| {
            self.on(
                "pin-chat",
                body,
                |world, r: functions::messages::ToggleDialogPin| {
                    let chat = dialog_peer(&r.peer)?;
                    world.chat(chat)?.pinned = r.pinned;
                    say(&format!("chat-pinned {chat} {}", r.pinned));
                    Some(true.to_bytes())
                },
            )
        })
        .or_else(|| {
            self.on(
                "pin-order",
                body,
                |_, r: functions::messages::ReorderPinnedDialogs| {
                    let order: Option<Vec<i64>> = r.order.iter().map(dialog_peer).collect();
                    say(&format!("chat-order {} {:?}", r.folder_id, order?));
                    Some(true.to_bytes())
                },
            )
        })
        .or_else(|| {
            self.on(
                "archive",
                body,
                |world, r: functions::folders::EditPeerFolders| {
                    let mut updates = Vec::new();
                    for enums::InputFolderPeer::Peer(moved) in &r.folder_peers {
                        let (chat, folder_id) = (number(&moved.peer)?, moved.folder_id);
                        world.chat(chat)?.talk.archived = folder_id == 1;
                        say(&format!("moved {chat} {folder_id}"));
                        // Ця подія — у спільному потоці, хай навіть чат — канал.
                        let what = What::Moved { chat, folder_id };
                        world.common.log.push(Event { date: now(), what });
                        updates.push(world.last_update(world.me)?);
                    }
                    Some(world.updates(updates).to_bytes())
                },
            )
        })
        .or_else(|| {
            self.on(
                "join",
                body,
                |world, r: functions::channels::JoinChannel| {
                    let done = types::messages::ChatInviteJoinResultOk {
                        updates: world.moved_in(channel_number(&r.channel)?, false)?,
                    };
                    Some(enums::messages::ChatInviteJoinResult::Ok(done).to_bytes())
                },
            )
        })
        .or_else(|| {
            self.on(
                "leave",
                body,
                |world, r: functions::channels::LeaveChannel| {
                    let done = world.moved_in(channel_number(&r.channel)?, true)?;
                    Some(done.to_bytes())
                },
            )
        })
    }

    pub(super) fn moved_in(&mut self, chat: i64, away: bool) -> Option<enums::Updates> {
        self.chat(chat)?.talk.away = away;
        say(&format!("{} {chat}", if away { "left" } else { "joined" }));
        let channel_id = channel_id(chat);
        Some(self.updates(vec![types::UpdateChannel { channel_id }.into()]))
    }

    /// Закріплені повідомлення, пересилання й пошук.
    fn pinned_or_found(&mut self, body: &[u8]) -> Option<(&'static str, Answer)> {
        self.on(
            "pin",
            body,
            |world, r: functions::messages::UpdatePinnedMessage| {
                let chat = number(&r.peer)?;
                world.pin(chat, r.id, !r.unpin)?;
                say(&format!("pinned {chat} {} {} {}", r.id, !r.unpin, r.silent));
                let update = world.last_update(chat)?;
                Some(world.updates(vec![update]).to_bytes())
            },
        )
        .or_else(|| {
            self.on(
                "pin",
                body,
                |world, r: functions::messages::UnpinAllMessages| {
                    let chat = number(&r.peer)?;
                    let pinned = |l: &&Letter| l.chat == chat && l.talk.pinned;
                    let ids: Vec<i32> = world.letters.iter().filter(pinned).map(|l| l.id).collect();
                    for id in &ids {
                        world.pin(chat, *id, false)?;
                    }
                    say(&format!("unpinned {chat} {}", ids.len()));
                    let count = i32::try_from(ids.len()).ok()?;
                    Some(affected(world.flow(chat).pts(), count))
                },
            )
        })
        .or_else(|| self.on("forward", body, Self::forward))
        .or_else(|| {
            self.on("search", body, |world, r: functions::messages::Search| {
                let chat = number(&r.peer)?;
                let pinned = matches!(r.filter, enums::MessagesFilter::InputMessagesFilterPinned);
                let from = r.from_id.as_ref().and_then(number);
                let (after, before) = (r.min_date, r.max_date);
                let tags = r.saved_reaction.map_or(0, |tags| tags.len());
                if from.is_some() || after != 0 || before != 0 || tags != 0 {
                    let from = from.unwrap_or(0);
                    say(&format!(
                        "asked quest {chat} {from} {after} {before} {tags} {}",
                        r.q
                    ));
                } else if !pinned {
                    say(&format!("asked search {chat} {}", r.q));
                }
                let topic = r.top_msg_id.unwrap_or(0);
                let fits = |l: &Letter| {
                    l.chat == chat
                        && (topic == 0 || l.talk.topic.max(GENERAL) == topic)
                        && l.date >= after
                        && (before == 0 || l.date <= before)
                        && if pinned {
                            l.talk.pinned
                        } else {
                            l.text.contains(&r.q)
                        }
                };
                world.matching(fits, r.offset_id, r.limit)
            })
        })
        .or_else(|| {
            self.on(
                "search",
                body,
                |world, r: functions::messages::SearchGlobal| {
                    say(&format!("asked search 0 {}", r.q));
                    let fits = |l: &Letter| l.text.contains(&r.q);
                    world.matching(fits, r.offset_id, r.limit)
                },
            )
        })
        .or_else(|| {
            self.on("names", body, |world, r: functions::contacts::Search| {
                say(&format!("asked names {}", r.q));
                let named = |chat: &&Chat| {
                    let name = chat.talk.name.as_deref();
                    name.is_some_and(|name| name.contains(&r.q)) || chat.title.contains(&r.q)
                };
                let strangers = world.chats.iter().filter(|chat| chat.talk.away);
                let found = types::contacts::Found {
                    my_results: Vec::new(),
                    results: strangers.filter(named).map(|chat| peer(chat.id)).collect(),
                    chats: world.groups(),
                    users: world.users(),
                };
                Some(enums::contacts::Found::Found(found).to_bytes())
            })
        })
        .or_else(|| {
            self.on(
                "contacts",
                body,
                |world, _: functions::contacts::GetContacts| {
                    let all = types::contacts::Contacts {
                        contacts: Vec::new(),
                        saved_count: 0,
                        users: world.users(),
                    };
                    Some(enums::contacts::Contacts::Contacts(all).to_bytes())
                },
            )
        })
    }

    fn update_filter(&mut self, r: functions::messages::UpdateDialogFilter) -> Option<Vec<u8>> {
        match &r.filter {
            Some(enums::DialogFilter::Filter(filter)) => {
                let enums::TextWithEntities::Entities(title) = &filter.title;
                let chats: Option<Vec<i64>> = filter.include_peers.iter().map(number).collect();
                say(&format!("folder {} {:?} {}", r.id, chats?, title.text));
            }
            Some(_) => return None,
            None => say(&format!("folder-gone {}", r.id)),
        }
        self.put_filter(r.id, r.filter);
        Some(true.to_bytes())
    }

    /// Обговорення допису: тема групи, у якій тем немає.
    pub(super) fn thread(&mut self, chat: i64, id: i32) -> Option<()> {
        self.chat(chat)?.talk.topics.push(Topic {
            id,
            title: String::new(),
            closed: false,
            pinned: false,
            read_in: id,
        });
        Some(())
    }

    fn topic(&mut self, chat: i64, id: i32) -> Option<&mut Topic> {
        let topics = &mut self.chat(chat)?.talk.topics;
        topics.iter_mut().find(|topic| topic.id == id)
    }

    fn create_topic(&mut self, r: functions::messages::CreateForumTopic) -> Option<Vec<u8>> {
        let chat = number(&r.peer)?;
        let id = self.new_topic(chat, &r.title)?;
        say(&format!("topic {chat} {id} {}", r.title));
        let random_id = r.random_id;
        let named = types::UpdateMessageId { id, random_id }.into();
        let new = self.last_update(chat)?;
        Some(self.updates(vec![named, new]).to_bytes())
    }

    fn edit_topic(&mut self, r: functions::messages::EditForumTopic) -> Option<Vec<u8>> {
        let chat = number(&r.peer)?;
        let topic = self.topic(chat, r.topic_id)?;
        if let Some(title) = &r.title {
            topic.title.clone_from(title);
        }
        topic.closed = r.closed.unwrap_or(topic.closed);
        say(&format!(
            "topic-edited {chat} {} {} {}",
            topic.id, topic.closed, topic.title
        ));
        let action = types::MessageActionTopicEdit {
            title: r.title,
            icon_emoji_id: r.icon_emoji_id,
            closed: r.closed,
            hidden: r.hidden,
        };
        self.act(chat, r.topic_id, action.into())?;
        let new = self.last_update(chat)?;
        Some(self.updates(vec![new]).to_bytes())
    }

    /// Теми групи; `pick` вибирає з упорядкованих.
    fn topics(&self, chat: i64, pick: impl FnOnce(Vec<i32>) -> Vec<i32>) -> Option<Vec<u8>> {
        let group = self.chats.iter().find(|c| c.id == chat)?;
        let own = |id: i32| {
            let letters = self.letters.iter().filter(move |l| l.chat == chat);
            letters.filter(move |l| l.talk.topic.max(GENERAL) == id)
        };
        let top = |id: i32| own(id).max_by_key(|l| l.id);
        let mut order: Vec<&Topic> = group.talk.topics.iter().collect();
        order.sort_by_key(|t| std::cmp::Reverse((t.pinned, top(t.id).map(|l| l.id))));
        let count = i32::try_from(order.len()).ok()?;
        let shown = pick(order.iter().map(|topic| topic.id).collect());
        let topic = |t: &&&Topic| {
            let unread = own(t.id).filter(|l| !l.out && l.id > t.read_in).count();
            let topic = types::ForumTopic {
                my: true,
                closed: t.closed,
                pinned: t.pinned,
                short: false,
                hidden: false,
                title_missing: false,
                id: t.id,
                date: now(),
                peer: peer(chat),
                title: t.title.clone(),
                icon_color: 0x6f_b9f0,
                icon_emoji_id: None,
                top_message: top(t.id)?.id,
                read_inbox_max_id: t.read_in,
                read_outbox_max_id: 0,
                unread_count: i32::try_from(unread).ok()?,
                unread_mentions_count: 0,
                unread_reactions_count: 0,
                unread_poll_votes_count: 0,
                from_id: peer(self.me),
                notify_settings: settings()?,
                draft: group.talk.drafts.get(&t.id).cloned(),
            };
            Some(enums::ForumTopic::Topic(topic))
        };
        let picked = order.iter().filter(|t| shown.contains(&t.id));
        let picked: Vec<_> = picked.collect();
        let topics = types::messages::ForumTopics {
            order_by_create_date: false,
            top_icons: None,
            count,
            topics: picked.iter().filter_map(topic).collect(),
            messages: shown
                .iter()
                .filter_map(|id| self.raw(chat, top(*id)?.id))
                .collect(),
            chats: self.groups(),
            users: self.users(),
            pts: group.flow.pts(),
        };
        Some(enums::messages::ForumTopics::Topics(topics).to_bytes())
    }

    fn forward(&mut self, r: functions::messages::ForwardMessages) -> Option<Vec<u8>> {
        let (from, to) = (number(&r.from_peer)?, number(&r.to_peer)?);
        let topic = r.top_msg_id.unwrap_or(0);
        let mut updates = Vec::new();
        for (id, random_id) in r.id.iter().zip(&r.random_id) {
            let source = self.letter(from, *id)?;
            let (text, entities) = (source.text.clone(), source.talk.entities.clone());
            let author = if source.out { self.me } else { from };
            let new = match self.randoms.get(random_id) {
                Some((_, new)) => *new,
                None => self.add(to, text, true, None, now()),
            };
            let talk = &mut self.letter(to, new)?.talk;
            (talk.topic, talk.entities) = (topic, entities);
            talk.from = (!r.drop_author).then_some(author);
            self.randoms.insert(*random_id, (to, new));
            say(&format!("forwarded {from} {id} {to}/{topic} {new}"));
            let (id, random_id) = (new, *random_id);
            updates.push(types::UpdateMessageId { id, random_id }.into());
            updates.push(self.last_update(to)?);
        }
        Some(self.updates(updates).to_bytes())
    }

    /// Повідомлення, які підійшли, від найновішого.
    pub(super) fn matching(
        &self,
        fits: impl Fn(&Letter) -> bool,
        before: i32,
        limit: i32,
    ) -> Option<Vec<u8>> {
        let mut found: Vec<&Letter> = self.letters.iter().filter(|l| fits(l)).collect();
        found.sort_by_key(|l| std::cmp::Reverse((l.date, l.id)));
        let count = i32::try_from(found.len()).ok()?;
        let passed = found.iter().position(|l| l.id == before);
        let from = passed.map_or(0, |place| place.saturating_add(1));
        let page = found.into_iter().skip(from);
        let page: Vec<&Letter> = page.take(usize::try_from(limit).ok()?).collect();
        let page = types::messages::MessagesSlice {
            inexact: false,
            count,
            next_rate: page.last().map(|l| l.date),
            offset_id_offset: None,
            search_flood: None,
            messages: page.iter().filter_map(|l| self.raw(l.chat, l.id)).collect(),
            topics: Vec::new(),
            chats: self.groups(),
            users: self.users(),
        };
        Some(enums::messages::Messages::Slice(page).to_bytes())
    }
}
