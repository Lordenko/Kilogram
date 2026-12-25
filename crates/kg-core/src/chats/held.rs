//! Закриті розмови, які UI ще тримає в пам'яті, щоб повернутись у них першим же кадром.
//!
//! Стерте не має лишатись і там (`ARCHITECTURE.md` §1.16). Переліку UI не каже: ядро й так знає, які
//! розмови закрило останніми, а про ту, за якою більше не стежить, каже «забудь». Тож тримати
//! нестежене UI не може. Самого тексту закритих розмов ядро не шле (інваріант 17): змінилось — копію
//! геть, а відкриється розмова вже з бази.

use kg_ipc::{ToUi, WarmNews};
use kg_store::StoreError;
use kg_store::chats::{Chats, Room, Touched};

use super::talk::place;
use super::{Book, GONE_MAX, channel_number, is_secret};

/// UI тримає до десяти (`KeptChats.most`); решта — запас на розмови, які промайнули.
pub(super) const HELD_MAX: usize = 16;

/// Розмова, яку закрили.
pub(super) struct Held {
    /// Під яким номером її знає UI: групу з темами він міг відкрити й без теми.
    asked: Room,
    room: Room,
    /// Найстаріше й найновіше з показаних.
    shown: (i64, i64),
}

impl Held {
    /// Чи копія вже не та: повідомлення з неї змінили або самої розмови немає. Нове за її кінцем і
    /// видалене копії не псують: перше прийде з відповіддю, про друге сказано номерами.
    fn is_wrong(&self, db: &Chats<'_>, touched: &Touched) -> Result<bool, StoreError> {
        let (room, (first, last)) = (self.room, self.shown);
        if forgot(touched, room.chat) {
            return Ok(true);
        }
        let mut messages = touched.messages.iter();
        // Своє, що дійшло, лише змінило номер.
        if messages
            .any(|((c, id), was)| *c == room.chat && *was == 0 && (first..=last).contains(id))
        {
            return Ok(true);
        }
        let turned = touched.topics.contains(&room.chat);
        if room.topic != 0 && turned && db.topic(room)?.is_none() {
            return Ok(true);
        }
        Ok((turned || touched.headers.contains(&room.chat)) && place(db, room)?.is_none())
    }
}

/// Чи забуто всю історію чату.
pub(super) fn forgot(touched: &Touched, chat: i64) -> bool {
    let common = channel_number(1).is_none_or(|first| chat > first);
    touched.forgotten.contains(&Some(chat)) || (common && touched.forgotten.contains(&None))
}

pub(super) const fn forget(room: Room) -> ToUi {
    let Room { chat, topic } = room;
    ToUi::Warm(WarmNews::Forget { chat, topic })
}

impl Book {
    /// Розмову на екрані закривають: далі за нею стежимо як за закритою.
    pub(super) fn hold(&mut self) -> Option<ToUi> {
        let open = self.open.take()?;
        // Секретного чату UI після закриття не тримає (інваріант 16).
        if is_secret(open.room.chat) {
            return None;
        }
        self.held.retain(|held| held.asked != open.asked);
        self.held.push(Held {
            asked: open.asked,
            room: open.room,
            shown: (open.first, open.last),
        });
        (self.held.len() > HELD_MAX).then(|| forget(self.held.remove(0).asked))
    }

    /// Розмову відкривають: копія далі — справа відповіді.
    pub(super) fn unhold(&mut self, asked: Room) {
        self.held.retain(|held| held.asked != asked);
    }

    /// Що сталось із закритими розмовами. База відмовила — копію теж геть: чи вона ще та, не
    /// дізнатись. Сказане чекає в `owed`: решта відповіді може й не вийти.
    pub(super) fn look_at_held(&mut self, db: &Chats<'_>, touched: &Touched) {
        let mut tell = Vec::new();
        let mut kept = Vec::new();
        for held in std::mem::take(&mut self.held) {
            if held.is_wrong(db, touched).unwrap_or(true) {
                tell.push(forget(held.asked));
            } else {
                kept.push(held);
            }
        }
        self.held = kept;
        let mut chats: Vec<i64> = self.held.iter().map(|held| held.room.chat).collect();
        chats.sort_unstable();
        chats.dedup();
        for chat in chats {
            let gone = touched.gone.range((chat, i64::MIN)..=(chat, i64::MAX));
            let ids: Vec<i64> = gone.map(|(_, id)| *id).collect();
            for ids in ids.chunks(GONE_MAX) {
                let ids = ids.to_vec();
                tell.push(ToUi::Gone { chat, ids });
            }
        }
        self.owed.extend(tell);
    }
}
