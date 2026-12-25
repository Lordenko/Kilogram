//! Закриті розмови, які UI ще тримає в пам'яті, щоб повернутись у них першим же кадром.
//!
//! Стерте не має лишатись і там (`ARCHITECTURE.md` §1.16). Переліку UI не каже: ядро й так знає, які
//! розмови закрило останніми, а про ту, за якою більше не стежить, каже «забудь». Тож тримати
//! нестежене UI не може. Самого тексту закритих розмов ядро не шле (інваріант 17): змінилось — копію
//! геть, а відкриється розмова вже з бази.

use std::collections::BTreeSet;

use kg_ipc::{ToUi, WarmNews};
use kg_store::StoreError;
use kg_store::chats::{Chats, Room, Touched};

use super::talk::place;
use super::{Book, GONE_MAX, Open, channel_number, is_secret};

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
        let changed = origins(touched, room.chat, last);
        let shown = first..=last;
        // Уривок стертого чи зміненого стоїть і у відповідях на нього.
        let gone = |id: &i64| touched.gone.contains(&(room.chat, *id));
        if changed.iter().any(|id| shown.contains(id) && !gone(id))
            || !db.answers(room.chat, &shown, &changed)?.is_empty()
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

/// Повідомлення чату, чийого тексту вже немає або він інший, до `last`: на новіші в показаному ще
/// ніхто не відповідав. Своє, що дійшло, лише змінило номер.
pub(super) fn origins(touched: &Touched, chat: i64, last: i64) -> BTreeSet<i64> {
    let changed = touched.messages.iter().filter(|(_, was)| **was == 0);
    let all = changed.map(|(place, _)| place).chain(&touched.gone);
    let own = all.filter(|(c, id)| *c == chat && (1..=last).contains(id));
    own.map(|(_, id)| *id).collect()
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

impl Open {
    /// Від найстарішого до найновішого, що може бути в UI: показане цього разу й минулого.
    fn reach(&self) -> (i64, i64) {
        match self.before {
            Some((first, last)) if self.last == 0 => (first, last),
            Some((first, last)) => (first.min(self.first), last.max(self.last)),
            None => (self.first, self.last),
        }
    }
}

impl Book {
    /// Розмову на екрані закривають: далі за нею стежимо як за закритою.
    pub(super) fn hold(&mut self) -> Option<ToUi> {
        let open = self.open.take()?;
        // Секретного чату UI після закриття не тримає (інваріант 16).
        if is_secret(open.room.chat) {
            return None;
        }
        self.held.push(Held {
            asked: open.asked,
            room: open.room,
            shown: open.reach(),
        });
        (self.held.len() > HELD_MAX).then(|| forget(self.held.remove(0).asked))
    }

    /// Розмову відкривають: копія далі — справа відповіді. Повертає, що з неї вже показано: піти з
    /// розмови можуть і раніше, ніж відповідь дійде, і тоді в UI лишиться саме це.
    pub(super) fn unhold(&mut self, asked: Room) -> Option<(i64, i64)> {
        let again = |open: &mut Open| open.asked.is_same(asked);
        if let Some(open) = self.open.take_if(again) {
            return Some(open.reach());
        }
        let at = self
            .held
            .iter()
            .position(|held| held.asked.is_same(asked))?;
        Some(self.held.remove(at).shown)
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
