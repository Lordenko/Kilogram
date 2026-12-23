//! Дзвінок очима сервера: відповідає одному з двох і переказує другому. Ключа він не знає.

use grammers_tl_types as tl;
use tl::enums::{PhoneCall, Update};
use tl::functions::{messages, phone};
use tl::{Deserializable, Identifiable, Serializable};

pub struct Exchange {
    pub id: (i64, i64),
    pub caller: i64,
    pub callee: i64,
}

impl Exchange {
    /// Відповідь на запит і те, що дізнається другий. `None` — це не про дзвінки.
    pub fn answer(&self, body: &[u8]) -> Option<(Vec<u8>, Option<Update>)> {
        let (id, rest) = body.split_first_chunk::<4>()?;
        let id = u32::from_le_bytes(*id);
        Some(if id == messages::GetDhConfig::CONSTRUCTOR_ID {
            let config = tl::types::messages::DhConfig {
                g: 3,
                p: grammers_crypto::dh::TELEGRAM_PRIME.to_vec(),
                version: 3,
                random: vec![7; 256],
            };
            let config = tl::enums::messages::DhConfig::Config(config);
            (config.to_bytes(), None)
        } else if id == phone::RequestCall::CONSTRUCTOR_ID {
            let request = phone::RequestCall::from_bytes(rest).unwrap();
            let asked = self.requested(request.video, request.g_a_hash);
            (step(self.waiting()), Some(update(asked)))
        } else if id == phone::AcceptCall::CONSTRUCTOR_ID {
            let request = phone::AcceptCall::from_bytes(rest).unwrap();
            let accepted = PhoneCall::Accepted(tl::types::PhoneCallAccepted {
                video: true,
                id: self.id.0,
                access_hash: self.id.1,
                date: 0,
                admin_id: self.caller,
                participant_id: self.callee,
                g_b: request.g_b,
                protocol: protocol(),
            });
            (step(self.waiting()), Some(update(accepted)))
        } else if id == phone::ConfirmCall::CONSTRUCTOR_ID {
            let request = phone::ConfirmCall::from_bytes(rest).unwrap();
            let ready = PhoneCall::Call(tl::types::PhoneCall {
                p2p_allowed: true,
                video: true,
                conference_supported: false,
                id: self.id.0,
                access_hash: self.id.1,
                date: 0,
                admin_id: self.caller,
                participant_id: self.callee,
                g_a_or_b: request.g_a,
                key_fingerprint: request.key_fingerprint,
                protocol: protocol(),
                connections: Vec::new(),
                start_date: 0,
                custom_parameters: None,
            });
            (step(ready.clone()), Some(update(ready)))
        } else if id == phone::SendSignalingData::CONSTRUCTOR_ID {
            let request = phone::SendSignalingData::from_bytes(rest).unwrap();
            let signal = tl::types::UpdatePhoneCallSignalingData {
                phone_call_id: self.id.0,
                data: request.data,
            };
            (true.to_bytes(), Some(signal.into()))
        } else if id == phone::DiscardCall::CONSTRUCTOR_ID {
            let request = phone::DiscardCall::from_bytes(rest).unwrap();
            let over = PhoneCall::Discarded(tl::types::PhoneCallDiscarded {
                need_rating: false,
                need_debug: false,
                video: request.video,
                id: self.id.0,
                reason: Some(request.reason),
                duration: Some(request.duration),
            });
            let nothing = tl::types::Updates {
                updates: Vec::new(),
                users: Vec::new(),
                chats: Vec::new(),
                date: 0,
                seq: 0,
            };
            let nothing: tl::enums::Updates = nothing.into();
            (nothing.to_bytes(), Some(update(over)))
        } else if id == phone::ReceivedCall::CONSTRUCTOR_ID {
            (true.to_bytes(), None)
        } else {
            return None;
        })
    }

    fn requested(&self, video: bool, g_a_hash: Vec<u8>) -> PhoneCall {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        PhoneCall::Requested(tl::types::PhoneCallRequested {
            video,
            id: self.id.0,
            access_hash: self.id.1,
            date: now.unwrap().as_secs().try_into().unwrap(),
            admin_id: self.caller,
            participant_id: self.callee,
            g_a_hash,
            protocol: protocol(),
        })
    }

    fn waiting(&self) -> PhoneCall {
        PhoneCall::Waiting(tl::types::PhoneCallWaiting {
            video: true,
            id: self.id.0,
            access_hash: self.id.1,
            date: 0,
            admin_id: self.caller,
            participant_id: self.callee,
            protocol: protocol(),
            receive_date: Some(1),
        })
    }
}

fn update(phone_call: PhoneCall) -> Update {
    tl::types::UpdatePhoneCall { phone_call }.into()
}

fn step(phone_call: PhoneCall) -> Vec<u8> {
    let users = Vec::new();
    let answer = tl::types::phone::PhoneCall { phone_call, users };
    tl::enums::phone::PhoneCall::Call(answer).to_bytes()
}

fn protocol() -> tl::enums::PhoneCallProtocol {
    tl::types::PhoneCallProtocol {
        udp_p2p: true,
        udp_reflector: true,
        min_layer: 65,
        max_layer: 92,
        library_versions: vec!["11.0.0".to_owned()],
    }
    .into()
}
