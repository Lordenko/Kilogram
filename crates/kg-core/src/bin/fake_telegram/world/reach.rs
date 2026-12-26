//! Боти з кнопками, inline-боти, картки, місця, контакти, коментарі, запрошення й «Збережене»
//! вигаданого акаунта.

use std::collections::BTreeMap;

use super::*;

/// Ключ запиту до inline-бота й кнопки входу: ядро мусить повернути саме їх.
const QUERY: i64 = 77;
const LOGIN: i32 = 7;
const SHARE: i32 = 9;

/// Чим повідомлення відрізняється від простого тексту.
#[derive(Default)]
struct LetterReach {
    markup: Option<enums::ReplyMarkup>,
    /// Картка, місце чи контакт.
    media: Option<enums::MessageMedia>,
    /// Обговорення допису: група й повідомлення в ній.
    comments: Option<(i64, i32)>,
    via: i64,
    /// Звідки це збережено.
    kept: i64,
}

#[derive(Default)]
pub struct Reach {
    letters: BTreeMap<(i64, i32), LetterReach>,
    /// Боти, які відповідають просто в полі, і що там написати.
    hints: BTreeMap<i64, String>,
    commands: BTreeMap<i64, Vec<enums::BotCommand>>,
    /// Запрошення: чат і чи пускають лише після схвалення.
    invites: BTreeMap<String, (i64, bool)>,
    /// Обкладинка наступних карток.
    cover: Option<Media>,
    /// Картинка будь-якої карти.
    map: Vec<u8>,
    /// Групи з темами, показані одним чатом.
    pub flat: HashSet<i64>,
}

fn key(text: &str, r#type: enums::InlineButtonType) -> enums::KeyboardInlineButton {
    types::KeyboardInlineButton {
        style: None,
        text: text.to_owned(),
        r#type,
    }
    .into()
}

fn under(rows: Vec<Vec<enums::KeyboardInlineButton>>) -> enums::ReplyMarkup {
    let row = |buttons| types::KeyboardInlineButtonRow { buttons }.into();
    types::ReplyInlineMarkup {
        force_reply: false,
        rows: rows.into_iter().map(row).collect(),
    }
    .into()
}

/// Усе, що бот кладе під повідомлення: дані, хмарний пароль, адреса, вхід, копія, оплата.
fn buttons(friend: i64) -> enums::ReplyMarkup {
    let data = |data: &str, requires_password| types::InlineButtonTypeCallback {
        requires_password,
        data: data.as_bytes().to_vec(),
    };
    let url = "https://example.org/page".to_owned();
    let login = types::InlineButtonTypeUrlAuth {
        fwd_text: None,
        url: "https://example.org/login".to_owned(),
        button_id: LOGIN,
    };
    let copy_text = "KG-42".to_owned();
    under(vec![
        vec![
            key("Записатись", data("yes", false).into()),
            key("Передати", data("transfer", true).into()),
        ],
        vec![
            key("Сайт", types::InlineButtonTypeUrl { url }.into()),
            key("Увійти", login.into()),
        ],
        vec![
            key("Код", types::InlineButtonTypeCopy { copy_text }.into()),
            key(
                "Лікар",
                types::InlineButtonTypeUserProfile { user_id: friend }.into(),
            ),
            key("Сплатити", enums::InlineButtonType::Buy),
        ],
    ])
}

fn keyboard() -> enums::ReplyMarkup {
    let key = |text: &str, r#type| {
        types::KeyboardButton {
            style: None,
            text: text.to_owned(),
            r#type,
        }
        .into()
    };
    let group = types::RequestPeerTypeChat {
        creator: false,
        bot_participant: false,
        has_username: None,
        forum: None,
        user_admin_rights: None,
        bot_admin_rights: None,
    };
    let share = types::ButtonTypeRequestPeer {
        button_id: SHARE,
        peer_type: group.into(),
        max_quantity: 1,
    };
    let rows = vec![
        vec![
            key("Зранку", enums::ButtonType::Default),
            key("Увечері", enums::ButtonType::Default),
        ],
        vec![
            key("Мій номер", enums::ButtonType::RequestPhone),
            key("Де я", enums::ButtonType::RequestGeoLocation),
            key("Група", share.into()),
        ],
    ];
    let row = |buttons| types::KeyboardButtonRow { buttons }.into();
    types::ReplyKeyboardMarkup {
        resize: true,
        single_use: false,
        selective: false,
        persistent: false,
        force_reply: false,
        rows: rows.into_iter().map(row).collect(),
        placeholder: Some("Коли вам зручно?".to_owned()),
    }
    .into()
}

fn place(lat: f64, long: f64, title: &str) -> enums::MessageMedia {
    let geo = types::GeoPoint {
        long,
        lat,
        access_hash: 1,
        accuracy_radius: None,
    }
    .into();
    if title.is_empty() {
        return types::MessageMediaGeo { geo }.into();
    }
    types::MessageMediaVenue {
        geo,
        title: title.to_owned(),
        address: "вул. Перевірочна, 1".to_owned(),
        provider: String::new(),
        venue_id: String::new(),
        venue_type: String::new(),
    }
    .into()
}

impl World {
    /// Чуже повідомлення, яке несе щось, крім тексту.
    fn bring(&mut self, chat: i64, text: &str, what: LetterReach) -> Option<i32> {
        self.chat(chat)?;
        let id = self.add(chat, text.to_owned(), false, None, now());
        self.reach.letters.insert((chat, id), what);
        say(&format!("said {chat} {id}"));
        self.push_last(chat, true);
        Some(id)
    }

    /// Рядок від того, хто керує.
    pub(super) fn reach_command(&mut self, command: &str, first: &str, rest: &str) -> Option<()> {
        let chat = first.parse().unwrap_or(0);
        let (word, text) = rest.split_once(' ').unwrap_or((rest, ""));
        let mut what = LetterReach::default();
        match command {
            "buttons" => {
                what.markup = Some(buttons(5));
                self.bring(chat, rest, what)?;
            }
            "keyboard" => {
                what.markup = Some(keyboard());
                self.bring(chat, rest, what)?;
            }
            "keyboard-gone" => {
                let hide = types::ReplyKeyboardHide { selective: false };
                what.markup = Some(hide.into());
                self.bring(chat, rest, what)?;
            }
            // Обкладинка: датацентр, сторони й шлях, як у фото.
            "cover" => self.reach.cover = Some(self.files.put(&format!("{first} {rest}"), None)?),
            "card" => {
                what.media = self.card(word, text);
                self.bring(chat, &format!("дивись {word}"), what)?;
            }
            "map" => self.reach.map = std::fs::read(first).ok()?,
            "place" => {
                let mut words = rest.splitn(3, ' ');
                let (lat, long) = (words.next()?.parse().ok()?, words.next()?.parse().ok()?);
                what.media = Some(place(lat, long, words.next().unwrap_or_default()));
                self.bring(chat, "", what)?;
            }
            "contact" => {
                let (phone, name) = text.split_once(' ')?;
                let contact = types::MessageMediaContact {
                    phone_number: phone.to_owned(),
                    first_name: name.to_owned(),
                    last_name: String::new(),
                    vcard: String::new(),
                    user_id: word.parse().ok()?,
                };
                what.media = Some(contact.into());
                self.bring(chat, "", what)?;
            }
            // Допис, під яким обговорення в групі: копія допису там — її початок.
            "discussed" => {
                let group = word.parse().ok()?;
                let id = self.add(group, text.to_owned(), false, None, now());
                self.thread(group, id)?;
                self.letter(group, id)?.talk.topic = id;
                let said = self.add(group, "Перший коментар".to_owned(), false, None, now());
                self.letter(group, said)?.talk.topic = id;
                what.comments = Some((group, id));
                self.bring(chat, text, what)?;
            }
            "commands" => {
                let all = rest.split(' ').filter_map(|one| {
                    let (command, about) = one.split_once('=')?;
                    let command = types::BotCommand {
                        ephemeral: false,
                        command: command.to_owned(),
                        description: about.replace('_', " "),
                    };
                    Some(command.into())
                });
                self.reach.commands.insert(chat, all.collect());
            }
            "inline-bot" => {
                self.reach.hints.insert(chat, rest.to_owned());
            }
            "invitation" => {
                let to = word.parse().ok()?;
                let asks = text == "request";
                self.reach.invites.insert(first.to_owned(), (to, asks));
            }
            // «Збережене»: чат із самим собою. Далі — звідки й що.
            "keep" => {
                let me = self.me;
                if self.chat(me).is_none() {
                    self.settle(me, "Збережене", true, 1, now().saturating_sub(DAY));
                    let id = self.top(me)?.id;
                    let kept = LetterReach {
                        kept: me,
                        ..LetterReach::default()
                    };
                    self.reach.letters.insert((me, id), kept);
                }
                what.kept = chat;
                let id = self.add(me, rest.to_owned(), true, None, now());
                self.reach.letters.insert((me, id), what);
                say(&format!("said {me} {id}"));
                self.push_last(me, true);
            }
            _ => return None,
        }
        Some(())
    }

    /// Картка: сайт — хост адреси.
    fn card(&self, url: &str, title: &str) -> Option<enums::MessageMedia> {
        let site = url.split("://").nth(1)?.split('/').next()?;
        let photo = self.reach.cover.and_then(|cover| self.files.show(cover));
        let photo = match photo {
            Some(enums::MessageMedia::Photo(shown)) => shown.photo,
            _ => None,
        };
        let page = types::WebPage {
            has_large_media: photo.is_some(),
            video_cover_photo: false,
            id: 42,
            url: url.to_owned(),
            display_url: url.trim_start_matches("https://").to_owned(),
            hash: 1,
            r#type: Some("article".to_owned()),
            site_name: Some(site.to_owned()),
            title: Some(title.to_owned()),
            description: Some("Опис, який дав сервер Telegram, а не сам сайт.".to_owned()),
            photo,
            embed_url: None,
            embed_type: None,
            embed_width: None,
            embed_height: None,
            duration: None,
            author: None,
            document: None,
            cached_page: None,
            attributes: None,
        };
        Some(
            types::MessageMediaWebPage {
                force_large_media: true,
                force_small_media: false,
                manual: false,
                safe: false,
                webpage: page.into(),
            }
            .into(),
        )
    }

    /// Кнопки, картка й решта — на саме повідомлення.
    pub(super) fn arm(&self, raw: &mut types::Message, letter: &Letter) -> Option<()> {
        // Обговорення — не тема: групи з темами тут немає.
        let forum = self
            .chats
            .iter()
            .any(|c| c.id == letter.chat && c.talk.forum);
        if let Some(enums::MessageReplyHeader::Header(to)) = &mut raw.reply_to
            && !forum
        {
            to.forum_topic = false;
        }
        let Some(own) = self.reach.letters.get(&(letter.chat, letter.id)) else {
            return Some(());
        };
        raw.reply_markup.clone_from(&own.markup);
        if let Some(media) = &own.media {
            raw.media = Some(media.clone());
        }
        raw.via_bot_id = Some(own.via).filter(|via| *via != 0);
        raw.saved_peer_id = (own.kept != 0).then(|| peer(own.kept));
        if let Some((group, topic)) = own.comments {
            let inside = |l: &&Letter| l.chat == group && l.talk.topic == topic && l.id != topic;
            let count = self.letters.iter().filter(inside).count();
            let last = self.letters.iter().filter(inside).map(|l| l.id).max();
            let replies = types::MessageReplies {
                comments: true,
                replies: i32::try_from(count).ok()?,
                replies_pts: 1,
                recent_repliers: None,
                channel_id: Some(channel_id(group)),
                max_id: last,
                read_max_id: None,
            };
            raw.replies = Some(replies.into());
        }
        Some(())
    }

    /// Те, з чого видно, що бот відповідає й просто в полі.
    pub(super) fn arm_user(&self, user: &mut types::User) {
        user.bot_inline_placeholder = self.reach.hints.get(&user.id).cloned();
    }

    pub(super) fn arm_card(&self, full: &mut types::UserFull) {
        full.bot_info = self.reach.commands.get(&full.id).map(|commands| {
            types::BotInfo {
                has_preview_medias: false,
                user_id: Some(full.id),
                description: None,
                description_photo: None,
                description_document: None,
                commands: Some(commands.clone()),
                menu_button: Some(enums::BotMenuButton::Commands),
                privacy_policy_url: None,
                app_settings: None,
                verifier_settings: None,
            }
            .into()
        });
    }

    pub(super) fn reach(&mut self, body: &[u8]) -> Option<(&'static str, Answer)> {
        self.pressing(body)
            .or_else(|| self.inlining(body))
            .or_else(|| self.saying(body))
            .or_else(|| self.entering(body))
            .or_else(|| self.keeping(body))
    }

    /// Кнопки, вхід на сайт і вибраний чат.
    fn pressing(&mut self, body: &[u8]) -> Option<(&'static str, Answer)> {
        self.on(
            "press",
            body,
            |_, r: functions::messages::GetBotCallbackAnswer| {
                let data = String::from_utf8(r.data?).ok()?;
                say(&format!("pressed {} {} {data}", number(&r.peer)?, r.msg_id));
                let answer = types::messages::BotCallbackAnswer {
                    alert: false,
                    has_url: false,
                    native_ui: true,
                    message: Some("Вас записано".to_owned()),
                    url: None,
                    cache_time: 0,
                };
                Some(enums::messages::BotCallbackAnswer::Answer(answer).to_bytes())
            },
        )
        .or_else(|| {
            self.on(
                "login",
                body,
                |world, r: functions::messages::RequestUrlAuth| {
                    let (chat, button) = (number(&r.peer?)?, r.button_id?);
                    say(&format!("asked login {chat} {button}"));
                    let bot = world.users().into_iter().find(|user| user.id() == chat)?;
                    let asked = types::UrlAuthResultRequest {
                        request_write_access: true,
                        request_phone_number: true,
                        match_codes_first: false,
                        is_app: false,
                        request_wallet: false,
                        bot,
                        domain: "example.org".to_owned(),
                        browser: None,
                        platform: None,
                        ip: None,
                        region: None,
                        match_codes: None,
                        user_id_hint: None,
                        verified_app_name: None,
                        tc_session_id: None,
                        tc_client_id: None,
                    };
                    Some(enums::UrlAuthResult::Request(asked).to_bytes())
                },
            )
        })
        .or_else(|| {
            self.on("login", body, |_, r: functions::messages::AcceptUrlAuth| {
                let (chat, button) = (number(&r.peer?)?, r.button_id?);
                let (write, phone) = (r.write_allowed, r.share_phone_number);
                say(&format!("entered {chat} {button} {write} {phone}"));
                let url = Some("https://example.org/in?token=1".to_owned());
                let done = types::UrlAuthResultAccepted { url };
                Some(enums::UrlAuthResult::Accepted(done).to_bytes())
            })
        })
        .or_else(|| {
            self.on(
                "share",
                body,
                |world, r: functions::messages::SendBotRequestedPeer| {
                    let shared: Option<Vec<i64>> = r.requested_peers.iter().map(number).collect();
                    let (chat, button) = (number(&r.peer)?, r.button_id);
                    say(&format!("shared {chat} {button} {:?}", shared?));
                    Some(world.updates(Vec::new()).to_bytes())
                },
            )
        })
    }

    /// Питання до бота просто в полі.
    pub(super) fn inlined(&self, r: &functions::messages::GetInlineBotResults) -> Option<Vec<u8>> {
        let enums::InputUser::User(bot) = &r.bot else {
            return None;
        };
        self.reach.hints.get(&bot.user_id)?;
        let bot = bot.user_id;
        say(&format!("asked inline {bot} {:?} {:?}", r.query, r.offset));
        let from = if r.offset.is_empty() { 0 } else { 2 };
        let one = |n: i32| {
            let send_message = types::BotInlineMessageText {
                no_webpage: true,
                invert_media: false,
                message: format!("Знайдене {n}"),
                entities: None,
                reply_markup: None,
            };
            types::BotInlineResult {
                id: format!("r{n}"),
                r#type: "article".to_owned(),
                title: Some(format!("{} {n}", r.query)),
                description: Some("з відповіді бота".to_owned()),
                url: None,
                thumb: None,
                content: None,
                send_message: send_message.into(),
            }
            .into()
        };
        let found = types::messages::BotResults {
            gallery: false,
            query_id: QUERY,
            next_offset: r.offset.is_empty().then(|| "more".to_owned()),
            switch_pm: Some(
                types::InlineBotSwitchPm {
                    text: "Налаштувати".to_owned(),
                    start_param: "settings".to_owned(),
                }
                .into(),
            ),
            switch_webview: None,
            results: (from + 1..=from + 2).map(one).collect(),
            cache_time: 0,
            users: Vec::new(),
        };
        Some(enums::messages::BotResults::Results(found).to_bytes())
    }

    /// Вибране зі знайденого й боти, яких людина кликала останніми.
    fn inlining(&mut self, body: &[u8]) -> Option<(&'static str, Answer)> {
        self.on(
            "inline",
            body,
            |world, r: functions::messages::SendInlineBotResult| {
                let chat = number(&r.peer)?;
                (r.query_id == QUERY).then_some(())?;
                let text = format!("Знайдене {}", r.id.strip_prefix('r')?);
                let via = *world.reach.hints.keys().next()?;
                let what = LetterReach {
                    via,
                    ..LetterReach::default()
                };
                world.handed(chat, r.reply_to.as_ref(), r.random_id, &text, what)
            },
        )
        .or_else(|| {
            self.on(
                "inline",
                body,
                |world, _: functions::contacts::GetTopPeers| {
                    let peers = world.reach.hints.keys().map(|bot| {
                        let peer = peer(*bot);
                        types::TopPeer { peer, rating: 1.0 }.into()
                    });
                    let peers: Vec<enums::TopPeer> = peers.collect();
                    let category = types::TopPeerCategoryPeers {
                        category: enums::TopPeerCategory::BotsInline,
                        count: i32::try_from(peers.len()).ok()?,
                        peers,
                    };
                    let top = types::contacts::TopPeers {
                        categories: vec![category.into()],
                        chats: Vec::new(),
                        users: world.users(),
                    };
                    Some(enums::contacts::TopPeers::Peers(top).to_bytes())
                },
            )
        })
    }

    /// Своє повідомлення, яке несе щось, крім тексту.
    fn handed(
        &mut self,
        chat: i64,
        reply: Option<&enums::InputReplyTo>,
        random_id: i64,
        text: &str,
        what: LetterReach,
    ) -> Option<Vec<u8>> {
        let (topic, reply) = self.addressed(chat, reply);
        let id = self.add(chat, text.to_owned(), true, reply, now());
        self.letter(chat, id)?.talk.topic = topic;
        self.reach.letters.insert((chat, id), what);
        self.randoms.insert(random_id, (chat, id));
        say(&format!("handed {chat} {id} {text}"));
        let named = types::UpdateMessageId { id, random_id }.into();
        let new = self.last_update(chat)?;
        Some(self.updates(vec![named, new]).to_bytes())
    }

    /// Місце й контакт.
    fn saying(&mut self, body: &[u8]) -> Option<(&'static str, Answer)> {
        self.on("say", body, |world, r: functions::messages::SendMedia| {
            let (text, media) = match &r.media {
                enums::InputMedia::GeoPoint(at) => {
                    let enums::InputGeoPoint::Point(at) = &at.geo_point else {
                        return None;
                    };
                    let text = format!("{:.6} {:.6}", at.lat, at.long);
                    (text, place(at.lat, at.long, ""))
                }
                enums::InputMedia::Contact(of) => {
                    let contact = types::MessageMediaContact {
                        phone_number: of.phone_number.clone(),
                        first_name: of.first_name.clone(),
                        last_name: of.last_name.clone(),
                        vcard: String::new(),
                        user_id: 0,
                    };
                    (format!("+{}", of.phone_number), contact.into())
                }
                _ => return None,
            };
            let chat = number(&r.peer)?;
            say(&format!("shown {chat} {text}"));
            let what = LetterReach {
                media: Some(media),
                ..LetterReach::default()
            };
            world.handed(chat, r.reply_to.as_ref(), r.random_id, &r.message, what)
        })
        .or_else(|| {
            self.on(
                "befriend",
                body,
                |world, r: functions::contacts::AddContact| {
                    let enums::InputUser::User(user) = r.id else {
                        return None;
                    };
                    let shares = r.add_phone_privacy_exception;
                    say(&format!(
                        "befriended {} {} {shares}",
                        user.user_id, r.first_name
                    ));
                    Some(world.updates(Vec::new()).to_bytes())
                },
            )
        })
    }

    /// Запрошення й обговорення.
    fn entering(&mut self, body: &[u8]) -> Option<(&'static str, Answer)> {
        self.on(
            "check",
            body,
            |world, r: functions::messages::CheckChatInvite| {
                say(&format!("asked invitation {}", r.hash));
                let (chat, request_needed) = *world.reach.invites.get(&r.hash)?;
                let known = world.chats.iter().find(|c| c.id == chat)?;
                if !known.talk.away {
                    let mut chats = world.groups().into_iter();
                    let chat = chats.find(|group| group.id() == channel_id(chat))?;
                    let already = types::ChatInviteAlready { chat };
                    return Some(enums::ChatInvite::Already(already).to_bytes());
                }
                let friends = world.users().into_iter().filter(|user| user.id() == 5);
                let invite = types::ChatInvite {
                    channel: true,
                    broadcast: !known.writes,
                    public: false,
                    megagroup: known.writes,
                    request_needed,
                    verified: false,
                    scam: false,
                    fake: false,
                    can_refulfill_subscription: false,
                    title: known.title.clone(),
                    about: Some("Сюди кличуть за посиланням".to_owned()),
                    photo: types::PhotoEmpty { id: 0 }.into(),
                    participants_count: 42,
                    participants: Some(friends.collect()),
                    color: 1,
                    subscription_pricing: None,
                    subscription_form_id: None,
                    bot_verification: None,
                };
                Some(enums::ChatInvite::Invite(invite).to_bytes())
            },
        )
        .or_else(|| {
            let hash = parse::<functions::messages::ImportChatInvite>(body)?.hash;
            let (chat, asks) = *self.reach.invites.get(&hash)?;
            say(&format!("knocked {hash}"));
            if asks {
                return Some(("enter", refuse(400, "INVITE_REQUEST_SENT")));
            }
            let updates = self.moved_in(chat, false)?;
            let done = types::messages::ChatInviteJoinResultOk { updates };
            let done = enums::messages::ChatInviteJoinResult::Ok(done);
            Some(("enter", Ok(done.to_bytes())))
        })
        .or_else(|| {
            self.on(
                "discussion",
                body,
                |world, r: functions::messages::GetDiscussionMessage| {
                    let chat = number(&r.peer)?;
                    say(&format!("asked discussion {chat} {}", r.msg_id));
                    let post = world.reach.letters.get(&(chat, r.msg_id))?;
                    let (group, topic) = post.comments?;
                    let last = world.letters.iter();
                    let last = last.filter(|l| l.chat == group && l.talk.topic == topic);
                    let found = types::messages::DiscussionMessage {
                        messages: vec![world.raw(group, topic)?],
                        max_id: last.map(|l| l.id).max(),
                        read_inbox_max_id: Some(topic),
                        read_outbox_max_id: None,
                        unread_count: 1,
                        chats: world.groups(),
                        users: world.users(),
                    };
                    Some(enums::messages::DiscussionMessage::Message(found).to_bytes())
                },
            )
        })
        .or_else(|| {
            self.on(
                "flat",
                body,
                |world, r: functions::channels::ToggleViewForumAsMessages| {
                    let chat = channel_number(&r.channel)?;
                    say(&format!("flat {chat} {}", r.enabled));
                    if r.enabled {
                        world.reach.flat.insert(chat);
                    } else {
                        world.reach.flat.remove(&chat);
                    }
                    Some(world.updates(Vec::new()).to_bytes())
                },
            )
        })
        .or_else(|| {
            self.on(
                "order",
                body,
                |world, r: functions::messages::ReorderPinnedForumTopics| {
                    say(&format!("ordered {} {:?}", number(&r.peer)?, r.order));
                    Some(world.updates(Vec::new()).to_bytes())
                },
            )
        })
    }

    /// «Збережене», картинка карти й пошук серед відкритих дописів.
    fn keeping(&mut self, body: &[u8]) -> Option<(&'static str, Answer)> {
        self.on(
            "saved",
            body,
            |world, _: functions::messages::GetSavedDialogs| {
                say("asked saved");
                let mut last: BTreeMap<i64, i32> = BTreeMap::new();
                let kept = world.reach.letters.iter();
                for ((_, id), letter) in kept.filter(|(_, letter)| letter.kept != 0) {
                    last.insert(letter.kept, *id);
                }
                let mut last: Vec<(i64, i32)> = last.into_iter().collect();
                last.sort_by_key(|(_, id)| std::cmp::Reverse(*id));
                let me = world.me;
                let dialog = |(from, id): &(i64, i32)| {
                    types::SavedDialog {
                        pinned: false,
                        peer: peer(*from),
                        top_message: *id,
                    }
                    .into()
                };
                let found = types::messages::SavedDialogs {
                    dialogs: last.iter().map(dialog).collect(),
                    messages: last
                        .iter()
                        .filter_map(|(_, id)| world.raw(me, *id))
                        .collect(),
                    chats: world.groups(),
                    users: world.users(),
                };
                Some(enums::messages::SavedDialogs::Dialogs(found).to_bytes())
            },
        )
        .or_else(|| {
            self.on(
                "saved",
                body,
                |world, r: functions::messages::GetSavedHistory| {
                    let from = number(&r.peer)?;
                    say(&format!("asked saved {from}"));
                    let me = world.me;
                    let kept = world.reach.letters.iter();
                    let kept = kept.filter(|(_, letter)| letter.kept == from);
                    let ids: HashSet<i32> = kept.map(|((_, id), _)| *id).collect();
                    let fits = |l: &Letter| l.chat == me && ids.contains(&l.id);
                    world.matching(fits, r.offset_id, r.limit)
                },
            )
        })
        .or_else(|| {
            self.on(
                "saved",
                body,
                |_, _: functions::messages::GetSavedReactionTags| {
                    let emoticon = "🔥".to_owned();
                    let tag = types::SavedReactionTag {
                        reaction: types::ReactionEmoji { emoticon }.into(),
                        title: Some("Важливе".to_owned()),
                        count: 2,
                    };
                    let tags = types::messages::SavedReactionTags {
                        tags: vec![tag.into()],
                        hash: 1,
                    };
                    Some(enums::messages::SavedReactionTags::Tags(tags).to_bytes())
                },
            )
        })
        .or_else(|| {
            self.on(
                "posts",
                body,
                |world, r: functions::channels::SearchPosts| {
                    let tag = r.hashtag?;
                    let paid = r.allow_paid_stars.is_some();
                    say(&format!("asked posts {tag} {paid}"));
                    let tag = format!("#{tag}");
                    let away = |chat| world.chats.iter().any(|c| c.id == chat && c.talk.away);
                    let fits = |l: &Letter| away(l.chat) && l.text.contains(&tag);
                    world.matching(fits, r.offset_id, r.limit)
                },
            )
        })
        .or_else(|| {
            self.on("map", body, |world, r: functions::upload::GetWebFile| {
                let enums::InputWebFileLocation::InputWebFileGeoPointLocation(at) = r.location
                else {
                    return None;
                };
                let (w, h, bytes) = (at.w, at.h, &world.reach.map);
                say(&format!("asked map {w}x{h}"));
                let from = usize::try_from(r.offset).ok()?;
                let to = from.checked_add(usize::try_from(r.limit).ok()?)?;
                let part = bytes.get(from..to.min(bytes.len()))?;
                let file = types::upload::WebFile {
                    size: i32::try_from(bytes.len()).ok()?,
                    mime_type: "image/jpeg".to_owned(),
                    file_type: enums::storage::FileType::FileJpeg,
                    mtime: 1,
                    bytes: part.to_vec(),
                };
                (!bytes.is_empty()).then(|| enums::upload::WebFile::File(file).to_bytes())
            })
        })
    }
}
