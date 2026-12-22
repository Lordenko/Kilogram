//! Оновлення від сервера в будь-якому порядку й з будь-якими `pts`, `qts` і `seq`: жодної паніки, а
//! стан — лише той, з якого сервер далі дає різницю. Поля беруться просто з байтів: цілого об'єкта TL
//! фазер сам не склав би; його ж розбір — ціль `tl_objects`.
#![no_main]

use grammers_session::types::UpdatesState;
use grammers_session::updates::{MessageBoxes, PrematureEndReason, UpdatesLike};
use grammers_tl_types::{Deserializable, enums, types};
use libfuzzer_sys::fuzz_target;

struct Input<'a>(&'a [u8]);

impl Input<'_> {
    fn byte(&mut self) -> Option<u8> {
        let (first, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(*first)
    }

    /// Байт — близьке число: далекі майже ніколи не лягають підряд. Кожне восьме — справжній i32.
    fn number(&mut self) -> Option<i32> {
        let small = self.byte()?;
        if small % 8 != 0 {
            return Some(i32::from(small) - 32);
        }
        let (bytes, rest) = self.0.split_first_chunk::<4>()?;
        self.0 = rest;
        Some(i32::from_le_bytes(*bytes))
    }

    fn update(&mut self) -> Option<enums::Update> {
        let kind = self.byte()?;
        let channel_id = i64::from(kind >> 4);
        let (pts, pts_count) = (self.number()?, self.number()?);
        let messages = Vec::new();
        // «Звичайні» види сервер надсилає не про канали, але покладатись на це не можна.
        let peer = if channel_id == 0 {
            enums::Peer::User(types::PeerUser { user_id: 1 })
        } else {
            types::PeerChannel { channel_id }.into()
        };
        let empty = |peer| types::MessageEmpty {
            id: 1,
            peer_id: Some(peer),
        };
        Some(match kind % 9 {
            0 => types::UpdateDeleteMessages {
                messages,
                pts,
                pts_count,
            }
            .into(),
            1 => types::UpdateDeleteChannelMessages {
                channel_id,
                messages,
                pts,
                pts_count,
            }
            .into(),
            2 => types::UpdateChannelTooLong {
                channel_id,
                pts: (pts_count > 0).then_some(pts),
                last_msg_date: None,
                last_msg_id: None,
            }
            .into(),
            3 => types::UpdateNewMessage {
                message: empty(peer).into(),
                pts,
                pts_count,
            }
            .into(),
            4 => types::UpdateEditMessage {
                message: empty(peer).into(),
                pts,
                pts_count,
            }
            .into(),
            5 => types::UpdateReadHistoryInbox {
                folder_id: None,
                peer,
                top_msg_id: None,
                max_id: 1,
                still_unread_count: 0,
                pts,
                pts_count,
            }
            .into(),
            6 => types::UpdateReadHistoryOutbox {
                peer,
                max_id: 1,
                pts,
                pts_count,
            }
            .into(),
            7 => types::UpdatePinnedMessages {
                pinned: true,
                peer,
                messages,
                pts,
                pts_count,
            }
            .into(),
            _ => types::UpdateNewEncryptedMessage {
                message: types::EncryptedMessageService {
                    random_id: 0,
                    chat_id: 1,
                    date: 1,
                    bytes: Vec::new(),
                }
                .into(),
                qts: pts,
            }
            .into(),
        })
    }

    fn updates(&mut self) -> Option<Vec<enums::Update>> {
        let count = self.byte()? % 4;
        (0..count).map(|_| self.update()).collect()
    }

    fn state(&mut self) -> Option<types::updates::State> {
        Some(types::updates::State {
            pts: self.number()?,
            qts: self.number()?,
            date: self.number()?,
            seq: self.number()?,
            unread_count: 0,
        })
    }

    fn step(&mut self, boxes: &mut MessageBoxes) -> Option<()> {
        let (users, chats) = (Vec::new(), Vec::new());
        match self.byte()? % 6 {
            0 => {
                let (updates, date, seq) = (self.updates()?, self.number()?, self.number()?);
                let all = types::Updates {
                    updates,
                    users,
                    chats,
                    date,
                    seq,
                };
                let _ = boxes.process_updates(UpdatesLike::Updates(all.into()));
            }
            1 => drop(boxes.process_updates(UpdatesLike::ConnectionClosed)),
            2 if boxes.get_difference().is_some() => {
                let state = self.state()?;
                let (more, other_updates) = (self.byte()? % 2 == 0, self.updates()?);
                let (new_messages, new_encrypted_messages) = (Vec::new(), Vec::new());
                let topics = None;
                boxes.apply_difference(if more {
                    types::updates::DifferenceSlice {
                        new_messages,
                        new_encrypted_messages,
                        other_updates,
                        chats,
                        users,
                        topics,
                        intermediate_state: state.into(),
                    }
                    .into()
                } else {
                    types::updates::Difference {
                        new_messages,
                        new_encrypted_messages,
                        other_updates,
                        chats,
                        users,
                        topics,
                        state: state.into(),
                    }
                    .into()
                });
            }
            3 if boxes.get_channel_difference().is_some() => {
                let difference = types::updates::ChannelDifference {
                    r#final: self.byte()? % 2 == 0,
                    pts: self.number()?,
                    timeout: Some(self.number()?),
                    new_messages: Vec::new(),
                    other_updates: self.updates()?,
                    chats,
                    users,
                    topics: None,
                };
                boxes.apply_channel_difference(difference.into());
            }
            4 => boxes.end_channel_difference(PrematureEndReason::TemporaryServerIssues),
            _ => drop(boxes.check_deadlines()),
        }
        Some(())
    }
}

fuzz_target!(|bytes: &[u8]| {
    // Різниця каналу з байтів сервера як є: `channelDifferenceTooLong` несе цілий діалог.
    if let Ok(difference) = enums::updates::ChannelDifference::from_bytes(bytes) {
        let mut boxes = MessageBoxes::load(UpdatesState {
            pts: 1,
            ..UpdatesState::default()
        });
        boxes.try_set_channel_state(1, 1);
        boxes.apply_channel_difference(difference);
    }
    let mut input = Input(bytes);
    let mut boxes = MessageBoxes::new();
    if let Some(state) = input.state() {
        boxes.set_state(state);
    }
    while input.step(&mut boxes).is_some() {}
    // Збережене мусить завантажуватись таким самим.
    let saved = boxes.session_state();
    assert_eq!(MessageBoxes::load(saved.clone()).session_state(), saved);
});
