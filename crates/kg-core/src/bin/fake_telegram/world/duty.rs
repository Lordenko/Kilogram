//! Реакції, опитування, відкладене, реклама, картка чату й боти вигаданого акаунта.

use super::*;

/// Чим вигаданий акаунт відповідає понад саме листування.
#[derive(Default)]
pub struct Duty {
    reactions: HashMap<(i64, i32), Vec<Reacted>>,
    polls: Vec<Poll>,
    later: Vec<Later>,
    ads: Vec<Ad>,
    managers: HashMap<i64, Manager>,
    /// Хто захистив чат: ми чи співрозмовник.
    guards: HashMap<i64, (bool, bool)>,
    connected: Option<functions::account::UpdateConnectedBot>,
    last_later: i32,
    pub premium: bool,
}

/// Чим чат відрізняється від звичайного.
#[derive(Default)]
pub struct ChatDuty {
    pub bot: bool,
    pub scam: bool,
}

struct Reacted {
    emoji: String,
    count: i32,
    mine: Option<i32>,
}

struct Poll {
    chat: i64,
    id: i32,
    raw: types::Poll,
    votes: Vec<i32>,
    mine: Vec<usize>,
}

struct Later {
    chat: i64,
    id: i32,
    date: i32,
    text: String,
    media: Option<Media>,
    album: Option<i64>,
}

struct Ad {
    /// 0 — для пошуку.
    chat: i64,
    random: Vec<u8>,
    url: String,
    text: String,
}

struct Manager {
    bot: i64,
    paused: bool,
}

fn text(text: &str) -> enums::TextWithEntities {
    types::TextWithEntities {
        text: text.to_owned(),
        entities: Vec::new(),
    }
    .into()
}

fn emoji(reaction: &enums::Reaction) -> Option<String> {
    match reaction {
        enums::Reaction::Emoji(reaction) => Some(reaction.emoticon.clone()),
        _ => None,
    }
}

fn document() -> enums::Document {
    types::DocumentEmpty { id: 1 }.into()
}

fn notify() -> Option<enums::PeerNotifySettings> {
    let raw: types::PeerNotifySettings = blank(&[&[0; 4]])?;
    Some(raw.into())
}

impl World {
    /// Рядок від того, хто керує.
    pub(super) fn duty_command(&mut self, command: &str, chat: i64, rest: &str) -> Option<()> {
        let (word, more) = rest.split_once(' ').unwrap_or((rest, ""));
        match command {
            // Відреагував хтось інший.
            "react" => {
                let id = word.parse().ok()?;
                self.letter(chat, id)?;
                self.reacted(chat, id, more, None);
                if self.letter(chat, id)?.out {
                    self.scenery.fresh.insert((chat, id));
                }
                let update = self.reactions_update(chat, id)?;
                self.push_updates(vec![update]);
            }
            // Те саме, але про це ядро дізнається, лише коли спитає.
            "react-miss" => {
                let id = word.parse().ok()?;
                self.letter(chat, id)?;
                self.reacted(chat, id, more, None);
            }
            // Питання й відповіді через `|`.
            "poll" => {
                let mut parts = rest.split('|');
                let question = parts.next()?;
                let id = self.add(chat, String::new(), false, None, now());
                let answers = parts.zip(1_u8..).map(|(answer, option)| {
                    types::PollAnswer {
                        text: text(answer),
                        option: vec![option],
                        media: None,
                        added_by: None,
                        date: None,
                    }
                    .into()
                });
                let raw = types::Poll {
                    id: i64::from(id).saturating_add(9000),
                    question: text(question),
                    answers: answers.collect(),
                    ..Self::empty_poll()?
                };
                self.keep_poll(chat, id, raw);
                say(&format!("said {chat} {id}"));
                self.push_last(chat, true);
            }
            // Адреса й текст; чат 0 — реклама в пошуку, а «адреса» — номер каналу.
            "ad" => {
                let random = format!("ad{}", self.duty.ads.len()).into_bytes();
                self.duty.ads.push(Ad {
                    chat,
                    random,
                    url: word.to_owned(),
                    text: more.to_owned(),
                });
            }
            // Бізнес-бот із публічним іменем.
            "bot" => {
                self.settle(chat, more, true, 1, now().saturating_sub(DAY));
                let bot = self.chat(chat)?;
                bot.talk.name = Some(word.to_owned());
                bot.duty.bot = true;
            }
            "scam" => self.chat(chat)?.duty.scam = true,
            "premium" => self.duty.premium = true,
            // Чатом керує бот; `off` — вже ні.
            "manage" => {
                match word.parse() {
                    Ok(bot) => {
                        let paused = false;
                        self.duty.managers.insert(chat, Manager { bot, paused });
                    }
                    Err(_) => {
                        self.duty.managers.remove(&chat);
                    }
                }
                self.settings_changed(chat)?;
            }
            // Співрозмовник захистив чат чи зняв свій захист. `guard` — це вже хмарний пароль.
            "shield" => {
                self.guard(chat, word == "on", false, None)?;
                self.push_last(chat, true);
            }
            // Співрозмовник просить зняти наш.
            "ask-guard" => {
                let action = types::MessageActionNoForwardsRequest {
                    expired: false,
                    prev_value: true,
                    new_value: false,
                };
                let id = self.act(chat, 0, action.into())?;
                self.letter(chat, id)?.out = false;
                say(&format!("said {chat} {id}"));
                self.push_last(chat, true);
            }
            _ => return None,
        }
        Some(())
    }

    fn empty_poll() -> Option<types::Poll> {
        let nothing = Vec::<enums::PollAnswer>::new().to_bytes();
        blank(&[&[0; 12], &text("").to_bytes(), &nothing, &[0; 8]])
    }

    fn keep_poll(&mut self, chat: i64, id: i32, raw: types::Poll) {
        let votes = vec![0; raw.answers.len()];
        self.duty.polls.push(Poll {
            chat,
            id,
            raw,
            votes,
            mine: Vec::new(),
        });
    }

    fn poll(&mut self, chat: i64, id: i32) -> Option<&mut Poll> {
        let polls = &mut self.duty.polls;
        polls.iter_mut().find(|p| p.chat == chat && p.id == id)
    }

    fn guard(&mut self, chat: i64, on: bool, ours: bool, request: Option<i32>) -> Option<()> {
        self.chat(chat)?;
        let guards = self.duty.guards.entry(chat).or_default();
        let was = guards.0 || guards.1;
        if !on && ours && request.is_none() && guards.1 && !guards.0 {
            // Чужого захисту самі не знімемо: співрозмовнику йде прохання.
            let action = types::MessageActionNoForwardsRequest {
                expired: false,
                prev_value: true,
                new_value: false,
            };
            self.act(chat, 0, action.into())?;
            return Some(());
        }
        *(if ours { &mut guards.0 } else { &mut guards.1 }) = on;
        let action = types::MessageActionNoForwardsToggle {
            prev_value: was,
            new_value: on,
        };
        let id = self.act(chat, 0, action.into())?;
        let letter = self.letter(chat, id)?;
        (letter.out, letter.reply) = (ours, request);
        Some(())
    }

    pub(super) fn reacted(&mut self, chat: i64, id: i32, emoji: &str, mine: Option<i32>) {
        let all = self.duty.reactions.entry((chat, id)).or_default();
        match all.iter_mut().find(|one| one.emoji == emoji) {
            Some(one) => {
                one.count = one.count.saturating_add(1);
                one.mine = one.mine.or(mine);
            }
            None => all.push(Reacted {
                emoji: emoji.to_owned(),
                count: 1,
                mine,
            }),
        }
    }

    fn reactions(&self, chat: i64, id: i32) -> Option<enums::MessageReactions> {
        let all = self.duty.reactions.get(&(chat, id))?;
        let none = Vec::<enums::ReactionCount>::new().to_bytes();
        let mut raw: types::MessageReactions = blank(&[&[0; 4], &none])?;
        let results = all.iter().map(|one| {
            let emoticon = one.emoji.clone();
            types::ReactionCount {
                chosen_order: one.mine,
                reaction: types::ReactionEmoji { emoticon }.into(),
                count: one.count,
            }
            .into()
        });
        raw.results = results.collect();
        raw.can_see_list = true;
        // Хто й чим відреагував, коли власник цього ще не бачив.
        if self.scenery.fresh.contains(&(chat, id)) {
            raw.recent_reactions = Some(self.who_reacted(chat, id)?);
        }
        Some(raw.into())
    }

    /// Хто відреагував: усі — «Оля», крім власника.
    pub(super) fn who_reacted(
        &self,
        chat: i64,
        id: i32,
    ) -> Option<Vec<enums::MessagePeerReaction>> {
        let all = self.duty.reactions.get(&(chat, id))?.iter();
        let one = |one: &Reacted| -> enums::MessagePeerReaction {
            let (my, emoticon) = (one.mine.is_some(), one.emoji.clone());
            types::MessagePeerReaction {
                big: false,
                unread: !my,
                my,
                peer_id: peer(if my { self.me } else { 5 }),
                date: now(),
                reaction: types::ReactionEmoji { emoticon }.into(),
            }
            .into()
        };
        Some(all.map(one).collect())
    }

    pub(super) fn reactions_update(&self, chat: i64, id: i32) -> Option<enums::Update> {
        let update = types::UpdateMessageReactions {
            peer: peer(chat),
            msg_id: id,
            top_msg_id: None,
            saved_peer_id: None,
            reactions: self.reactions(chat, id)?,
        };
        Some(update.into())
    }

    fn results(poll: &Poll) -> Option<enums::PollResults> {
        let shown = !poll.mine.is_empty() || poll.raw.closed;
        let mut raw: types::PollResults = blank(&[&[0; 4]])?;
        raw.total_voters = Some(poll.votes.iter().sum());
        let voters = poll.votes.iter().zip(&poll.raw.answers).enumerate();
        let voters = voters.filter_map(|(n, (count, answer))| {
            let enums::PollAnswer::Answer(answer) = answer else {
                return None;
            };
            let mut voters: types::PollAnswerVoters = blank(&[&[0; 4], &answer.option.to_bytes()])?;
            voters.chosen = poll.mine.contains(&n);
            voters.voters = Some(*count);
            voters.recent_voters = Some(Vec::new());
            Some(voters.into())
        });
        raw.results = shown.then(|| voters.collect());
        Some(raw.into())
    }

    /// Реакції й опитування повідомлення.
    pub(super) fn adorn(&self, raw: &mut types::Message, letter: &Letter) -> Option<()> {
        raw.reactions = self.reactions(letter.chat, letter.id);
        let mut polls = self.duty.polls.iter();
        if let Some(poll) = polls.find(|p| p.chat == letter.chat && p.id == letter.id) {
            let media = types::MessageMediaPoll {
                poll: poll.raw.clone().into(),
                results: Self::results(poll)?,
                attached_media: None,
            };
            raw.media = Some(media.into());
        }
        Some(())
    }

    fn postponed(&self, later: &Later) -> Option<enums::Message> {
        let mut raw: types::Message = blank(&[
            &[0; 8],
            &later.id.to_le_bytes(),
            &peer(later.chat).to_bytes(),
            &later.date.to_le_bytes(),
            &later.text.to_bytes(),
        ])?;
        raw.out = true;
        raw.from_id = Some(peer(self.me));
        raw.from_scheduled = true;
        raw.media = later.media.and_then(|media| self.files.show(media));
        raw.grouped_id = later.album;
        Some(raw.into())
    }

    /// Файл, який просили надіслати згодом: що сказати про нього самому й іншим пристроям.
    pub(super) fn postpone(
        &mut self,
        request: &Sent<'_>,
        media: Option<Media>,
        album: Option<i64>,
        date: i32,
    ) -> Option<Vec<enums::Update>> {
        let chat = number(request.peer)?;
        self.duty.last_later = self.duty.last_later.saturating_add(1);
        let later = Later {
            chat,
            id: self.duty.last_later,
            date,
            text: request.text.to_owned(),
            media,
            album,
        };
        say(&format!("postponed {chat} {} {}", later.id, later.text));
        let (id, random_id) = (later.id, request.random_id);
        let message = self.postponed(&later)?;
        self.duty.later.push(later);
        Some(vec![
            types::UpdateMessageId { id, random_id }.into(),
            types::UpdateNewScheduledMessage { message }.into(),
        ])
    }

    /// Час настав: відкладене стає повідомленням. `online` — людина з'явилась у мережі.
    pub fn deliver_later(&mut self, online: Option<i64>) {
        let now = now();
        let due = |later: &Later| later.date <= now || online == Some(later.chat);
        let ids: Vec<_> = self.duty.later.iter().filter(|later| due(later)).collect();
        let ids: Vec<_> = ids.iter().map(|later| (later.chat, later.id)).collect();
        for (chat, id) in ids {
            if let Some((updates, sent)) = self.send_postponed(chat, id) {
                say(&format!("in-time {chat} {sent}"));
                self.push_updates(updates);
            }
        }
    }

    fn send_postponed(&mut self, chat: i64, id: i32) -> Option<(Vec<enums::Update>, i32)> {
        let mut all = self.duty.later.iter();
        let later = all.find(|later| later.chat == chat && later.id == id)?;
        let (text, media, album) = (later.text.clone(), later.media, later.album);
        let gone = self.later_gone(chat, &[id]);
        let sent = self.add(chat, text, true, None, now());
        let letter = self.letter(chat, sent)?;
        (letter.media, letter.album) = (media, album);
        let new = self.last_update(chat)?;
        Some((vec![gone, new], sent))
    }

    fn chat_settings(&self, chat: i64) -> Option<enums::PeerSettings> {
        let mut raw: types::PeerSettings = blank(&[&[0; 4]])?;
        if let Some(manager) = self.duty.managers.get(&chat) {
            raw.business_bot_id = Some(manager.bot);
            raw.business_bot_manage_url = Some("https://t.me/helper_bot?start=manage".to_owned());
            raw.business_bot_paused = manager.paused;
            raw.business_bot_can_reply = true;
        }
        Some(raw.into())
    }

    fn settings_changed(&mut self, chat: i64) -> Option<()> {
        let settings = self.chat_settings(chat)?;
        let peer = peer(chat);
        self.push_updates(vec![types::UpdatePeerSettings { peer, settings }.into()]);
        Some(())
    }

    fn has_later(&self, chat: i64) -> bool {
        self.duty.later.iter().any(|later| later.chat == chat)
    }

    fn later_gone(&mut self, chat: i64, ids: &[i32]) -> enums::Update {
        let later = &mut self.duty.later;
        later.retain(|later| later.chat != chat || !ids.contains(&later.id));
        types::UpdateDeleteScheduledMessages {
            peer: peer(chat),
            messages: ids.to_vec(),
            sent_messages: None,
        }
        .into()
    }

    /// Чого звичайні «надіслати» й «редагувати» не бачать: відкладене й опитування. `None` — це
    /// не воно.
    pub(super) fn aside(&mut self, body: &[u8]) -> Option<(&'static str, Answer)> {
        if let Some(r) = parse::<functions::messages::SendMessage>(body)
            && let Some(date) = r.schedule_date
        {
            return self
                .on(
                    "later",
                    body,
                    |world, r: functions::messages::SendMessage| {
                        let chat = number(&r.peer)?;
                        world.duty.last_later = world.duty.last_later.saturating_add(1);
                        let later = Later {
                            chat,
                            id: world.duty.last_later,
                            date: r.schedule_date?,
                            text: r.message,
                            media: None,
                            album: None,
                        };
                        say(&format!("postponed {chat} {} {}", later.id, later.text));
                        let message = world.postponed(&later)?;
                        let (id, random_id) = (later.id, r.random_id);
                        world.duty.later.push(later);
                        let named = types::UpdateMessageId { id, random_id }.into();
                        let new = types::UpdateNewScheduledMessage { message }.into();
                        Some(world.updates(vec![named, new]).to_bytes())
                    },
                )
                .filter(|_| date > 0);
        }
        if let Some(r) = parse::<functions::messages::EditMessage>(body) {
            if r.schedule_date.is_some() {
                return self.on(
                    "later",
                    body,
                    |world, r: functions::messages::EditMessage| {
                        let chat = number(&r.peer)?;
                        let later = &mut world.duty.later;
                        let place = later.iter().position(|l| l.chat == chat && l.id == r.id)?;
                        later.get_mut(place)?.date = r.schedule_date?;
                        say(&format!("moved-later {chat} {} {}", r.id, r.schedule_date?));
                        let message = world.postponed(world.duty.later.get(place)?)?;
                        let new = types::UpdateNewScheduledMessage { message }.into();
                        Some(world.updates(vec![new]).to_bytes())
                    },
                );
            }
            if matches!(r.media, Some(enums::InputMedia::Poll(_))) {
                return self.on(
                    "close-poll",
                    body,
                    |world, r: functions::messages::EditMessage| {
                        let chat = number(&r.peer)?;
                        let Some(enums::InputMedia::Poll(media)) = r.media else {
                            return None;
                        };
                        let enums::Poll::Poll(sent) = media.poll;
                        let poll = world.poll(chat, r.id)?;
                        // Закрити можна лише те саме опитування.
                        if sent.id != poll.raw.id || !sent.closed {
                            return None;
                        }
                        poll.raw.closed = true;
                        say(&format!("closed-poll {chat} {}", r.id));
                        let id = r.id;
                        world.happen(chat, What::Edited { chat, id });
                        let update = world.last_update(chat)?;
                        Some(world.updates(vec![update]).to_bytes())
                    },
                );
            }
        }
        if let Some(r) = parse::<functions::messages::SendMedia>(body)
            && matches!(r.media, enums::InputMedia::Poll(_))
        {
            return self.on("send", body, |world, r: functions::messages::SendMedia| {
                let chat = number(&r.peer)?;
                let enums::InputMedia::Poll(media) = r.media else {
                    return None;
                };
                let enums::Poll::Poll(sent) = media.poll;
                let id = world.add(chat, String::new(), true, None, now());
                let answers = sent.answers.iter().zip(1_u8..).filter_map(|(answer, n)| {
                    let enums::PollAnswer::InputPollAnswer(answer) = answer else {
                        return None;
                    };
                    let answer = types::PollAnswer {
                        text: answer.text.clone(),
                        option: vec![n],
                        media: None,
                        added_by: None,
                        date: None,
                    };
                    Some(answer.into())
                });
                let raw = types::Poll {
                    id: i64::from(id).saturating_add(9000),
                    answers: answers.collect(),
                    creator: true,
                    ..sent
                };
                let enums::TextWithEntities::Entities(question) = &raw.question;
                say(&format!(
                    "polled {chat} {id} {} {} {:?}",
                    question.text,
                    raw.answers.len(),
                    media.correct_answers
                ));
                world.keep_poll(chat, id, raw);
                let named = types::UpdateMessageId {
                    id,
                    random_id: r.random_id,
                };
                let new = world.last_update(chat)?;
                Some(world.updates(vec![named.into(), new]).to_bytes())
            });
        }
        None
    }

    pub(super) fn duty(&mut self, body: &[u8]) -> Option<(&'static str, Answer)> {
        self.marks_and_votes(body)
            .or_else(|| self.scheduled(body))
            .or_else(|| self.cards(body))
            .or_else(|| self.bots(body))
            .or_else(|| self.sponsored(body))
    }

    fn marks_and_votes(&mut self, body: &[u8]) -> Option<(&'static str, Answer)> {
        self.on(
            "reactions",
            body,
            |_, _: functions::messages::GetAvailableReactions| {
                let all = [("👍", false), ("❤", false), ("🔥", false), ("🐳", true)];
                let all = all.map(|(emoji, premium)| {
                    types::AvailableReaction {
                        inactive: false,
                        premium,
                        reaction: emoji.to_owned(),
                        title: emoji.to_owned(),
                        static_icon: document(),
                        appear_animation: document(),
                        select_animation: document(),
                        activate_animation: document(),
                        effect_animation: document(),
                        around_animation: None,
                        center_icon: None,
                    }
                    .into()
                });
                let reactions = all.to_vec();
                let all = types::messages::AvailableReactions { hash: 1, reactions };
                Some(enums::messages::AvailableReactions::Reactions(all).to_bytes())
            },
        )
        .or_else(|| {
            self.on(
                "react",
                body,
                |world, r: functions::messages::SendReaction| {
                    let (chat, id) = (number(&r.peer)?, r.msg_id);
                    world.letter(chat, id)?;
                    let new: Option<Vec<String>> = r.reaction.iter().flatten().map(emoji).collect();
                    let new = new?;
                    say(&format!("reacted {chat} {id} {}", new.join(",")));
                    let all = world.duty.reactions.entry((chat, id)).or_default();
                    for one in all.iter_mut().filter(|one| one.mine.is_some()) {
                        one.mine = None;
                        one.count = one.count.saturating_sub(1);
                    }
                    all.retain(|one| one.count > 0);
                    for (emoji, order) in new.iter().zip(0..) {
                        world.reacted(chat, id, emoji, Some(order));
                    }
                    let update = world.reactions_update(chat, id)?;
                    Some(world.updates(vec![update]).to_bytes())
                },
            )
        })
        .or_else(|| {
            self.on(
                "ask-reactions",
                body,
                |world, r: functions::messages::GetMessagesReactions| {
                    let chat = number(&r.peer)?;
                    say(&format!("asked reactions {chat} {:?}", r.id));
                    let updates =
                        r.id.iter()
                            .filter_map(|id| world.reactions_update(chat, *id));
                    let updates = updates.collect();
                    Some(world.updates(updates).to_bytes())
                },
            )
        })
        .or_else(|| {
            self.on("vote", body, |world, r: functions::messages::SendVote| {
                let chat = number(&r.peer)?;
                say(&format!("voted {chat} {} {:?}", r.msg_id, r.options));
                let poll = world.poll(chat, r.msg_id)?;
                for n in std::mem::take(&mut poll.mine) {
                    let votes = poll.votes.get_mut(n)?;
                    *votes = votes.saturating_sub(1);
                }
                for option in &r.options {
                    let named = |answer: &enums::PollAnswer| match answer {
                        enums::PollAnswer::Answer(answer) => answer.option == *option,
                        enums::PollAnswer::InputPollAnswer(_) => false,
                    };
                    let n = poll.raw.answers.iter().position(named)?;
                    let votes = poll.votes.get_mut(n)?;
                    *votes = votes.saturating_add(1);
                    poll.mine.push(n);
                }
                let update = types::UpdateMessagePoll {
                    peer: None,
                    msg_id: None,
                    top_msg_id: None,
                    poll_id: poll.raw.id,
                    poll: Some(poll.raw.clone().into()),
                    results: Self::results(poll)?,
                };
                Some(world.updates(vec![update.into()]).to_bytes())
            })
        })
    }

    fn scheduled(&mut self, body: &[u8]) -> Option<(&'static str, Answer)> {
        self.on(
            "later",
            body,
            |world, r: functions::messages::GetScheduledHistory| {
                let chat = number(&r.peer)?;
                say(&format!("asked later {chat}"));
                let own = world.duty.later.iter().filter(|later| later.chat == chat);
                let messages = types::messages::Messages {
                    messages: own.filter_map(|later| world.postponed(later)).collect(),
                    topics: Vec::new(),
                    chats: world.groups(),
                    users: world.users(),
                };
                Some(enums::messages::Messages::Messages(messages).to_bytes())
            },
        )
        .or_else(|| {
            self.on(
                "later",
                body,
                |world, r: functions::messages::SendScheduledMessages| {
                    let chat = number(&r.peer)?;
                    let id = *r.id.first()?;
                    let mut all = world.duty.later.iter();
                    let text = all.find(|l| l.chat == chat && l.id == id)?.text.clone();
                    let (updates, sent) = world.send_postponed(chat, id)?;
                    say(&format!("sent {chat} {sent} {text}"));
                    Some(world.updates(updates).to_bytes())
                },
            )
        })
        .or_else(|| {
            self.on(
                "later",
                body,
                |world, r: functions::messages::DeleteScheduledMessages| {
                    let chat = number(&r.peer)?;
                    say(&format!("dropped-later {chat} {:?}", r.id));
                    let gone = world.later_gone(chat, &r.id);
                    Some(world.updates(vec![gone]).to_bytes())
                },
            )
        })
    }

    /// Повні відомості й захист.
    fn cards(&mut self, body: &[u8]) -> Option<(&'static str, Answer)> {
        self.on("full", body, |world, r: functions::users::GetFullUser| {
            let enums::InputUser::User(asked) = &r.id else {
                return None;
            };
            let chat = asked.user_id;
            let mut full: types::UserFull = blank(&[
                &[0; 8],
                &chat.to_le_bytes(),
                &world.chat_settings(chat)?.to_bytes(),
                &notify()?.to_bytes(),
                &[0; 4],
            ])?;
            full.about = Some(format!("Про {chat}"));
            let guards = world.duty.guards.get(&chat).copied().unwrap_or_default();
            (full.noforwards_my_enabled, full.noforwards_peer_enabled) = guards;
            full.has_scheduled = world.has_later(chat);
            full.unofficial_security_risk = world.chats.iter().any(|c| c.id == chat && c.duty.scam);
            world.dress_card(&mut full);
            world.arm_card(&mut full);
            let full = types::users::UserFull {
                full_user: full.into(),
                chats: Vec::new(),
                users: world.users(),
            };
            Some(enums::users::UserFull::Full(full).to_bytes())
        })
        .or_else(|| {
            self.on(
                "full",
                body,
                |world, r: functions::channels::GetFullChannel| {
                    let chat = channel_number(&r.channel)?;
                    let photo: enums::Photo = types::PhotoEmpty { id: 0 }.into();
                    let mut full: types::ChannelFull = blank(&[
                        &[0; 8],
                        &channel_id(chat).to_le_bytes(),
                        &format!("Про {chat}").to_bytes(),
                        &[0; 12],
                        &photo.to_bytes(),
                        &notify()?.to_bytes(),
                        &Vec::<enums::BotInfo>::new().to_bytes(),
                        &[0; 4],
                    ])?;
                    full.participants_count = Some(1200);
                    full.online_count = world.crowd(chat);
                    let all = types::ChatReactionsAll {
                        allow_custom: false,
                    };
                    full.available_reactions = Some(all.into());
                    full.has_scheduled = world.has_later(chat);
                    let full = types::messages::ChatFull {
                        full_chat: full.into(),
                        chats: world.groups(),
                        users: world.users(),
                    };
                    Some(enums::messages::ChatFull::Full(full).to_bytes())
                },
            )
        })
        .or_else(|| {
            self.on(
                "full",
                body,
                |world, r: functions::messages::GetFullChat| {
                    let all = types::ChatReactionsAll {
                        allow_custom: false,
                    };
                    let nobody = types::ChatParticipantsForbidden {
                        chat_id: r.chat_id,
                        self_participant: None,
                    };
                    let nobody: enums::ChatParticipants = nobody.into();
                    let mut full: types::ChatFull = blank(&[
                        &[0; 4],
                        &r.chat_id.to_le_bytes(),
                        &String::new().to_bytes(),
                        &nobody.to_bytes(),
                        &notify()?.to_bytes(),
                    ])?;
                    full.available_reactions = Some(all.into());
                    let full = types::messages::ChatFull {
                        full_chat: full.into(),
                        chats: world.groups(),
                        users: world.users(),
                    };
                    Some(enums::messages::ChatFull::Full(full).to_bytes())
                },
            )
        })
        .or_else(|| {
            self.on(
                "guard",
                body,
                |world, r: functions::messages::ToggleNoForwards| {
                    let chat = number(&r.peer)?;
                    let request = r.request_msg_id;
                    say(&format!("guarded {chat} {} {request:?}", r.enabled));
                    world.guard(chat, r.enabled, true, request)?;
                    let update = world.last_update(chat)?;
                    Some(world.updates(vec![update]).to_bytes())
                },
            )
        })
    }

    fn bots(&mut self, body: &[u8]) -> Option<(&'static str, Answer)> {
        self.on(
            "bot",
            body,
            |world, r: functions::account::ToggleConnectedBotPaused| {
                let chat = number(&r.peer)?;
                say(&format!("bot-paused {chat} {}", r.paused));
                world.duty.managers.get_mut(&chat)?.paused = r.paused;
                Some(true.to_bytes())
            },
        )
        .or_else(|| {
            self.on(
                "bot",
                body,
                |world, r: functions::account::DisablePeerConnectedBot| {
                    let chat = number(&r.peer)?;
                    say(&format!("bot-gone {chat}"));
                    world.duty.managers.remove(&chat)?;
                    Some(true.to_bytes())
                },
            )
        })
        .or_else(|| {
            self.on(
                "bots",
                body,
                |world, _: functions::account::GetConnectedBots| {
                    let bots = world.duty.connected.iter().filter_map(connected);
                    let all = types::account::ConnectedBots {
                        connected_bots: bots.collect(),
                        users: world.users(),
                    };
                    Some(enums::account::ConnectedBots::Bots(all).to_bytes())
                },
            )
        })
        .or_else(|| {
            self.on(
                "bots",
                body,
                |world, r: functions::account::UpdateConnectedBot| {
                    let bot = user_number(&r.bot)?;
                    let rights = r
                        .rights
                        .as_ref()
                        .map(|enums::BusinessBotRights::Rights(r)| r);
                    let reads = rights.is_some_and(|r| r.read_messages);
                    say(&format!("bot-connected {bot} {} {reads}", !r.deleted));
                    world.duty.connected = (!r.deleted).then_some(r);
                    Some(world.updates(Vec::new()).to_bytes())
                },
            )
        })
        .or_else(|| {
            self.on(
                "resolve",
                body,
                |world, r: functions::contacts::ResolveUsername| {
                    say(&format!("asked name {}", r.username));
                    let named = |chat: &&Chat| chat.talk.name.as_deref() == Some(&r.username);
                    let found = types::contacts::ResolvedPeer {
                        peer: peer(world.chats.iter().find(named)?.id),
                        chats: world.groups(),
                        users: world.users(),
                    };
                    Some(enums::contacts::ResolvedPeer::Peer(found).to_bytes())
                },
            )
        })
        .or_else(|| {
            self.on("start", body, |world, r: functions::messages::StartBot| {
                let chat = number(&r.peer)?;
                say(&format!("started {chat} {}", r.start_param));
                world.add(chat, "/start".to_owned(), true, None, now());
                let update = world.last_update(chat)?;
                Some(world.updates(vec![update]).to_bytes())
            })
        })
    }

    fn sponsored(&mut self, body: &[u8]) -> Option<(&'static str, Answer)> {
        self.on(
            "ads",
            body,
            |world, r: functions::messages::GetSponsoredMessages| {
                let chat = number(&r.peer)?;
                say(&format!("asked ads {chat}"));
                let own = world.duty.ads.iter().filter(|ad| ad.chat == chat);
                let ads: Vec<_> = own
                    .filter_map(|ad| {
                        let mut raw: types::SponsoredMessage = blank(&[
                            &[0; 4],
                            &ad.random.to_bytes(),
                            &ad.url.to_bytes(),
                            &"Спонсор".to_owned().to_bytes(),
                            &ad.text.to_bytes(),
                            &"Відкрити".to_owned().to_bytes(),
                        ])?;
                        raw.can_report = true;
                        raw.sponsor_info = Some("ТОВ Приклад".to_owned());
                        Some(raw.into())
                    })
                    .collect();
                if ads.is_empty() {
                    return Some(enums::messages::SponsoredMessages::Empty.to_bytes());
                }
                let found = types::messages::SponsoredMessages {
                    posts_between: None,
                    start_delay: None,
                    between_delay: None,
                    first_after_posts: None,
                    messages: ads,
                    chats: world.groups(),
                    users: world.users(),
                };
                Some(enums::messages::SponsoredMessages::Messages(found).to_bytes())
            },
        )
        .or_else(|| {
            self.on(
                "ads",
                body,
                |world, _: functions::contacts::GetSponsoredPeers| {
                    let paid = world.duty.ads.iter().filter(|ad| ad.chat == 0);
                    let peers = paid.filter_map(|ad| {
                        let found = types::SponsoredPeer {
                            random_id: ad.random.clone(),
                            peer: peer(ad.url.parse().ok()?),
                            sponsor_info: None,
                            additional_info: None,
                        };
                        Some(found.into())
                    });
                    let found = types::contacts::SponsoredPeers {
                        peers: peers.collect(),
                        chats: world.groups(),
                        users: world.users(),
                    };
                    Some(enums::contacts::SponsoredPeers::Peers(found).to_bytes())
                },
            )
        })
        .or_else(|| {
            self.on(
                "ad-seen",
                body,
                |_, r: functions::messages::ViewSponsoredMessage| {
                    say(&format!("ad-seen {}", String::from_utf8(r.random_id).ok()?));
                    Some(true.to_bytes())
                },
            )
        })
        .or_else(|| {
            self.on(
                "ad-clicked",
                body,
                |_, r: functions::messages::ClickSponsoredMessage| {
                    let ad = String::from_utf8(r.random_id).ok()?;
                    say(&format!("ad-clicked {ad} {}", r.media));
                    Some(true.to_bytes())
                },
            )
        })
        .or_else(|| {
            self.on(
                "ad-reported",
                body,
                |_, r: functions::messages::ReportSponsoredMessage| {
                    use enums::channels::SponsoredMessageReportResult as R;
                    let ad = String::from_utf8(r.random_id).ok()?;
                    say(&format!("ad-reported {ad} {:?}", r.option));
                    if !r.option.is_empty() {
                        return Some(R::Reported.to_bytes());
                    }
                    let option = |text: &str, option| {
                        types::SponsoredMessageReportOption {
                            text: text.to_owned(),
                            option: vec![option],
                        }
                        .into()
                    };
                    let choose = types::channels::SponsoredMessageReportResultChooseOption {
                        title: "Що не так?".to_owned(),
                        options: vec![option("Спам", 7), option("Обман", 8)],
                    };
                    Some(R::ChooseOption(choose).to_bytes())
                },
            )
        })
    }
}

fn user_number(user: &enums::InputUser) -> Option<i64> {
    match user {
        enums::InputUser::User(user) => {
            (user.access_hash == hash(user.user_id)).then_some(user.user_id)
        }
        _ => None,
    }
}

fn connected(request: &functions::account::UpdateConnectedBot) -> Option<enums::ConnectedBot> {
    let enums::InputBusinessBotRecipients::Recipients(who) = &request.recipients;
    let people = |all: &Option<Vec<enums::InputUser>>| {
        all.as_ref()
            .map(|all| all.iter().filter_map(user_number).collect())
    };
    let bot = types::ConnectedBot {
        bot_id: user_number(&request.bot)?,
        recipients: types::BusinessBotRecipients {
            existing_chats: who.existing_chats,
            new_chats: who.new_chats,
            contacts: who.contacts,
            non_contacts: who.non_contacts,
            exclude_selected: who.exclude_selected,
            users: people(&who.users),
            exclude_users: people(&who.exclude_users),
        }
        .into(),
        rights: request.rights.clone()?,
        device: Some("Linux".to_owned()),
        date: Some(now()),
        location: Some("Київ".to_owned()),
    };
    Some(bot.into())
}
