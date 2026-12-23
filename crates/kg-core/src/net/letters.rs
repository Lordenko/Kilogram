//! Листи секретних чатів, поки профіль заблоковано. Прочитати їх ядро не може: воно лише кладе їх
//! у скриньку, запечатану на ключ, якого в нього немає, і каже серверу, що забрало (`SECURITY.md`, «Вхідні,
//! поки заблоковано»).
//!
//! Про решту заблоковане ядро дізнається одне: чи є там щось для людини ([`stirs`]); далі
//! викидає, не розбираючи. Підтверджене сервер видаляє назавжди, тож спершу запис на диск, а тоді
//! [`Ask::Received`].

use grammers_session::updates::UpdatesLike;
use grammers_tl_types::{Deserializable, Serializable, enums, functions, types};
use kg_store::Letter;
use tokio::time::Instant;

use super::secret;

/// Різниця за різницею, а наш номер не росте: сервер відповідає не тим.
const SLICES: u32 = 100;

/// Що спитати.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Ask {
    State,
    /// Різниця від цього `pts`: хмарних чатів вона не мусить чіпати.
    Difference(i32),
    Received(i32),
}

pub(super) struct Letters {
    /// Останній лист, який уже в нас: записаний, у дорозі на диск чи в черзі.
    qts: i32,
    /// Час, від якого питати різницю.
    date: i32,
    /// Щось могли пропустити.
    behind: bool,
    /// Звідки питати різницю; `None` — ще не знаємо.
    pts: Option<i32>,
    slices: u32,
    /// Черга на запис.
    ready: Vec<Letter>,
    /// Останній номер того, що саме пишуть: партія в дорозі — одна.
    writing: Option<i32>,
    /// Записане, про яке сервер ще не знає.
    owed: Option<i32>,
    /// Раніше не питати.
    pub(super) after: Instant,
    /// Серед листів є справжній, а не службовий, і про нього ще не казали.
    stirred: bool,
}

impl Letters {
    /// `place` — `qts` і час, до яких усе вже в базі. Поки профіль закривався, могло прийти
    /// нове.
    pub(super) fn new((qts, date): (i32, i32), after: Instant) -> Self {
        Self {
            qts,
            date,
            behind: true,
            pts: None,
            slices: 0,
            ready: Vec::new(),
            writing: None,
            owed: None,
            after,
            stirred: false,
        }
    }

    /// З'єднання нове: про пропущене сервер сам не скаже.
    pub(super) const fn reconnected(&mut self) {
        self.behind = true;
        self.pts = None;
        self.slices = 0;
    }

    /// Партія на запис, якщо попередня вже на диску.
    pub(super) fn batch(&mut self) -> Option<Vec<Letter>> {
        if self.writing.is_some() || self.ready.is_empty() {
            return None;
        }
        self.writing = Some(self.ready.iter().map(|l| l.qts).max().unwrap_or(0));
        Some(std::mem::take(&mut self.ready))
    }

    /// Чи прийшов відтоді, як питали, лист, про який варто сказати.
    pub(super) const fn take_stir(&mut self) -> bool {
        std::mem::replace(&mut self.stirred, false)
    }

    /// Партія на диску.
    pub(super) fn kept(&mut self) {
        // Новини без номера підтверджувати нічим.
        let qts = self.writing.take().filter(|qts| *qts > 0);
        self.owed = qts.or(self.owed);
    }

    /// Наступний запит; `None` — слухати.
    pub(super) fn next(&self, now: Instant) -> Option<(Ask, Vec<u8>)> {
        if self.after > now {
            return None;
        }
        if let Some(max_qts) = self.owed {
            let body = functions::messages::ReceivedQueue { max_qts }.to_bytes();
            return Some((Ask::Received(max_qts), body));
        }
        if !self.behind {
            return None;
        }
        let Some(pts) = self.pts else {
            return Some((Ask::State, functions::updates::GetState {}.to_bytes()));
        };
        let body = functions::updates::GetDifference {
            pts,
            pts_limit: None,
            pts_total_limit: None,
            date: self.date,
            qts: self.qts,
            qts_limit: None,
        };
        Some((Ask::Difference(pts), body.to_bytes()))
    }

    /// Відповідь сервера. `false` — далі так не піде: листи дочекаються розблокування.
    pub(super) fn answered(&mut self, ask: Ask, body: &[u8]) -> bool {
        match ask {
            Ask::Received(qts) => {
                self.owed = self.owed.filter(|owed| *owed != qts);
                true
            }
            Ask::State => {
                let Ok(enums::updates::State::State(state)) =
                    enums::updates::State::from_bytes(body)
                else {
                    return false;
                };
                // Пропущене запрошення чи «прочитано» сервер назве й після розблокування: у базі
                // лишився старий час. Без нас зникло б лише підтверджене.
                self.behind = state.qts > self.qts;
                self.pts = Some(state.pts);
                true
            }
            Ask::Difference(_) => match enums::updates::Difference::from_bytes(body) {
                Ok(difference) => self.difference(difference),
                Err(_) => false,
            },
        }
    }

    fn difference(&mut self, difference: enums::updates::Difference) -> bool {
        use enums::updates::Difference;
        let (letters, updates, state) = match difference {
            Difference::Empty(d) => {
                self.date = d.date;
                self.behind = false;
                return true;
            }
            Difference::Difference(d) => {
                self.behind = false;
                (d.new_encrypted_messages, d.other_updates, d.state)
            }
            Difference::Slice(d) => {
                self.slices = self.slices.saturating_add(1);
                if self.slices > SLICES {
                    return false;
                }
                let state = d.intermediate_state;
                (d.new_encrypted_messages, d.other_updates, state)
            }
            Difference::TooLong(_) => return false,
        };
        let enums::updates::State::State(types::updates::State { pts, qts, date, .. }) = state;
        self.pts = Some(pts);
        self.date = date;
        // Номерів окремих листів різниця не каже, а записані вони будуть разом.
        self.qts = self.qts.max(qts);
        let update = |message| {
            types::UpdateNewEncryptedMessage {
                message,
                qts: self.qts,
            }
            .into()
        };
        let mut all: Vec<_> = letters.into_iter().map(update).collect();
        all.extend(updates);
        self.put(all);
        true
    }

    /// Те, що прийшло саме.
    pub(super) fn heard(&mut self, updates: Vec<UpdatesLike>) {
        for updates in updates {
            let updates = match updates {
                UpdatesLike::Updates(enums::Updates::UpdateShort(u)) => vec![u.update],
                UpdatesLike::Updates(enums::Updates::Updates(u)) => u.updates,
                UpdatesLike::Updates(enums::Updates::Combined(u)) => u.updates,
                UpdatesLike::Updates(enums::Updates::TooLong)
                | UpdatesLike::ConnectionClosed
                | UpdatesLike::MalformedUpdates => {
                    self.reconnected();
                    continue;
                }
                // Хмарні чати й відповіді на запити, яких заблоковане ядро не шле.
                _ => continue,
            };
            let mut fresh = Vec::new();
            for update in updates {
                if let enums::Update::NewEncryptedMessage(u) = &update {
                    if u.qts <= self.qts {
                        continue;
                    }
                    if self.behind || u.qts != self.qts.saturating_add(1) {
                        // Пропуск: різниця поверне й цей лист, і ті, що перед ним.
                        self.reconnected();
                        continue;
                    }
                    self.qts = u.qts;
                }
                fresh.push(update);
            }
            self.put(fresh);
        }
    }

    fn put(&mut self, mut updates: Vec<enums::Update>) {
        updates.sort_by_key(secret::turn);
        self.stirred |= updates.iter().any(|update| {
            matches!(update, enums::Update::NewEncryptedMessage(u)
                if matches!(u.message, enums::EncryptedMessage::Message(_)))
        });
        self.ready.extend(updates.iter().filter_map(|update| {
            let news = secret::news(update)?;
            let qts = match update {
                enums::Update::NewEncryptedMessage(u) => u.qts,
                _ => 0,
            };
            Some(Letter { qts, news })
        }));
    }
}

/// Чи є серед оновлень хмарне повідомлення, про яке варто сказати й заблокованому; `true` — зі
/// звуком. Лише особисті й ті, де звертаються до власника: які групи й канали вимкнено, знає
/// база, а тримати цей перелік у заблокованому ядрі — це список чатів людини в його пам'яті
/// (інваріант 3). З повідомлення читаються лише прапорці й рід чату.
pub(super) fn stirs(updates: &[UpdatesLike]) -> Option<bool> {
    let many = updates.iter().filter_map(|updates| match updates {
        UpdatesLike::Updates(updates) => Some(updates),
        _ => None,
    });
    let loud = many.filter_map(|updates| match updates {
        enums::Updates::UpdateShortMessage(m) => (!m.out).then_some(!m.silent),
        enums::Updates::UpdateShortChatMessage(m) => (!m.out && m.mentioned).then_some(!m.silent),
        enums::Updates::UpdateShort(u) => stir(&u.update),
        enums::Updates::Updates(u) => u.updates.iter().filter_map(stir).max(),
        enums::Updates::Combined(u) => u.updates.iter().filter_map(stir).max(),
        enums::Updates::UpdateShortSentMessage(_) | enums::Updates::TooLong => None,
    });
    loud.max()
}

fn stir(update: &enums::Update) -> Option<bool> {
    let message = match update {
        enums::Update::NewMessage(u) => &u.message,
        enums::Update::NewChannelMessage(u) => &u.message,
        _ => return None,
    };
    let (out, silent, mentioned, peer) = match message {
        enums::Message::Empty(_) => return None,
        enums::Message::Message(m) => (m.out, m.silent, m.mentioned, &m.peer_id),
        enums::Message::Service(m) => (m.out, m.silent, m.mentioned, &m.peer_id),
    };
    let ours = mentioned || matches!(peer, enums::Peer::User(_));
    (!out && ours).then_some(!silent)
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod tests {
    use kg_store::chats::SecretNews;

    use super::*;

    fn message(qts: i32) -> enums::Update {
        let message = types::EncryptedMessageService {
            random_id: i64::from(qts),
            chat_id: 1,
            date: 5,
            bytes: vec![7; 24],
        };
        let message = message.into();
        types::UpdateNewEncryptedMessage { message, qts }.into()
    }

    fn invite() -> enums::Update {
        let chat = types::EncryptedChatDiscarded {
            history_deleted: false,
            id: 9,
        };
        let chat = chat.into();
        types::UpdateEncryption { chat, date: 4 }.into()
    }

    fn pushed(updates: Vec<enums::Update>) -> Vec<UpdatesLike> {
        let updates = types::Updates {
            updates,
            users: Vec::new(),
            chats: Vec::new(),
            date: 6,
            seq: 0,
        };
        vec![UpdatesLike::Updates(updates.into())]
    }

    fn state(pts: i32, qts: i32) -> enums::updates::State {
        types::updates::State {
            pts,
            qts,
            date: 100,
            seq: 0,
            unread_count: 0,
        }
        .into()
    }

    fn slice(qts: i32, last: bool) -> Vec<u8> {
        let enums::Update::NewEncryptedMessage(new) = message(qts) else {
            unreachable!()
        };
        let new_encrypted_messages = vec![new.message];
        let difference: enums::updates::Difference = if last {
            types::updates::Difference {
                topics: None,
                new_messages: Vec::new(),
                new_encrypted_messages,
                other_updates: vec![invite()],
                chats: Vec::new(),
                users: Vec::new(),
                state: state(50, qts),
            }
            .into()
        } else {
            types::updates::DifferenceSlice {
                topics: None,
                new_messages: Vec::new(),
                new_encrypted_messages,
                other_updates: Vec::new(),
                chats: Vec::new(),
                users: Vec::new(),
                intermediate_state: state(45, qts),
            }
            .into()
        };
        difference.to_bytes()
    }

    fn asks(letters: &Letters) -> Option<Ask> {
        letters.next(Instant::now()).map(|(ask, _)| ask)
    }

    /// Листи від 3 включно вже в базі, і сервер нічого нового не має.
    fn quiet() -> Letters {
        let mut letters = Letters::new((3, 90), Instant::now());
        assert_eq!(asks(&letters), Some(Ask::State));
        assert!(letters.answered(Ask::State, &state(40, 3).to_bytes()));
        assert_eq!(asks(&letters), None);
        letters
    }

    fn numbers(batch: Option<Vec<Letter>>) -> Vec<i32> {
        batch.unwrap().iter().map(|l| l.qts).collect()
    }

    #[test]
    fn a_letter_is_confirmed_only_when_kept() {
        let mut letters = quiet();
        letters.heard(pushed(vec![invite(), message(4)]));
        // Чат закривається після останнього листа в ньому.
        let batch = letters.batch().unwrap();
        assert!(batch[0].qts == 4 && matches!(batch[1].news, SecretNews::Chat { .. }));
        assert_eq!(asks(&letters), None);
        // Поки пишеться одна партія, друга чекає.
        letters.heard(pushed(vec![message(5), message(6), message(5)]));
        assert!(letters.batch().is_none());
        letters.kept();
        assert_eq!(asks(&letters), Some(Ask::Received(4)));
        assert_eq!(numbers(letters.batch()), [5, 6]);
        assert!(letters.answered(Ask::Received(4), &[]));
        assert_eq!(asks(&letters), None);
        letters.kept();
        assert_eq!(asks(&letters), Some(Ask::Received(6)));
        // Новинам без номера сервер підтвердження не чекає.
        assert!(letters.answered(Ask::Received(6), &[]));
        letters.heard(pushed(vec![invite()]));
        assert_eq!(numbers(letters.batch()), [0]);
        letters.kept();
        assert_eq!(asks(&letters), None);
    }

    #[test]
    fn a_gap_is_filled_from_the_difference() {
        let mut letters = quiet();
        letters.heard(pushed(vec![message(6)]));
        assert!(letters.batch().is_none());
        assert_eq!(asks(&letters), Some(Ask::State));
        assert!(letters.answered(Ask::State, &state(40, 6).to_bytes()));
        assert_eq!(asks(&letters), Some(Ask::Difference(40)));
        assert!(letters.answered(Ask::Difference(40), &slice(5, false)));
        assert_eq!(asks(&letters), Some(Ask::Difference(45)));
        assert!(letters.answered(Ask::Difference(45), &slice(6, true)));
        assert_eq!(asks(&letters), None);
        assert_eq!(numbers(letters.batch()), [5, 6, 0]);
        letters.heard(pushed(vec![message(7)]));
        letters.kept();
        assert_eq!(numbers(letters.batch()), [7]);
        // Обрив: що було далі, невідомо.
        letters.reconnected();
        letters.kept();
        assert_eq!(asks(&letters), Some(Ask::Received(7)));
        assert!(letters.answered(Ask::Received(7), &[]));
        assert_eq!(asks(&letters), Some(Ask::State));
    }

    /// Сервер, що відповідає не тим, не зациклює заблоковане ядро.
    #[test]
    fn nonsense_from_the_server_ends_the_watch() {
        let mut letters = quiet();
        assert!(!letters.answered(Ask::State, &[1, 2, 3]));
        assert!(!letters.answered(Ask::Difference(40), &[]));
        let long = types::updates::DifferenceTooLong { pts: 9 };
        let long = enums::updates::Difference::from(long).to_bytes();
        assert!(!letters.answered(Ask::Difference(40), &long));
        letters.reconnected();
        let all = (0..=SLICES).all(|_| letters.answered(Ask::Difference(45), &slice(4, false)));
        assert!(!all);
    }

    /// Повідомлення в чаті цього роду; `edit` дописує прапорці.
    fn cloud(peer: enums::Peer, edit: impl Fn(&mut types::Message)) -> Vec<UpdatesLike> {
        let head = [&[0; 8][..], &9_i32.to_le_bytes(), &peer.to_bytes()];
        let tail = [&100_i32.to_le_bytes()[..], &String::new().to_bytes()];
        let bytes = [head.concat(), tail.concat()].concat();
        let mut message = types::Message::from_bytes(&bytes).unwrap();
        edit(&mut message);
        let (message, pts, pts_count) = (message.into(), 1, 1);
        let new = types::UpdateNewMessage {
            message,
            pts,
            pts_count,
        };
        pushed(vec![new.into()])
    }

    #[test]
    fn a_locked_core_tells_only_what_is_for_the_owner() {
        let person = || types::PeerUser { user_id: 5 }.into();
        let group = || types::PeerChat { chat_id: 6 }.into();
        assert_eq!(stirs(&cloud(person(), |_| {})), Some(true));
        assert_eq!(stirs(&cloud(person(), |m| m.silent = true)), Some(false));
        assert_eq!(stirs(&cloud(person(), |m| m.out = true)), None);
        // Чи вимкнена група, заблоковане ядро не знає.
        assert_eq!(stirs(&cloud(group(), |_| {})), None);
        assert_eq!(stirs(&cloud(group(), |m| m.mentioned = true)), Some(true));
        assert_eq!(stirs(&pushed(vec![invite(), message(4)])), None);
    }
}
