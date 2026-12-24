//! Секретні чати на сервері: він лише переносить пакети. Що в них і в якому порядку — справа
//! [`Whisper`](crate::secret::Whisper), а тут запити й те, що означає відповідь на них.

use grammers_mtsender::RpcError;
use grammers_tl_types::{Deserializable, Serializable, enums, functions, types};
use kg_store::chats::{Change, SecretNews, secret_id, secret_number};

/// Випадкових байтів, які просимо в сервера до нового ключа.
const RANDOM: i32 = 256;

/// Що зробити.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum SecretWork {
    /// Дізнатись групу для нового ключа. Число — версія, яку вже маємо; 0 — жодної.
    Group(i32),
    /// Запросити людину.
    Request {
        chat: i64,
        user: i64,
        g_a: Vec<u8>,
    },
    /// Прийняти запрошення.
    Accept {
        chat: i64,
        g_b: Vec<u8>,
        key: i64,
    },
    /// Закрити чат; `for_all` — співрозмовник прибере й історію.
    Discard {
        chat: i64,
        for_all: bool,
    },
    Send(Parcel),
    /// Прочитано до повідомлення `upto`, а для сервера — до часу `date`.
    Read {
        chat: i64,
        upto: i32,
        date: i32,
    },
    /// Усе до цього `qts` уже в базі: серверу його більше не тримати.
    Received(i32),
}

/// Готовий пакет.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Parcel {
    pub(crate) chat: i64,
    /// Номер у чаті: сервер його не бачить, але за ним пакет упізнають тут.
    pub(crate) number: u32,
    pub(crate) random: i64,
    pub(crate) service: bool,
    pub(crate) bytes: Vec<u8>,
    /// Файл, який їде з ним: сирий `InputEncryptedFile`.
    pub(crate) file: Option<Vec<u8>>,
}

impl SecretWork {
    /// Чат, про який це.
    pub(super) const fn chat(&self) -> Option<i64> {
        match self {
            Self::Group(_) | Self::Received(_) => None,
            Self::Send(parcel) => Some(parcel.chat),
            Self::Request { chat, .. }
            | Self::Accept { chat, .. }
            | Self::Discard { chat, .. }
            | Self::Read { chat, .. } => Some(*chat),
        }
    }

    /// Чи заступає `old`, яке ще чекає. Пакет із тим самим номером — це вже новий вміст: старий
    /// людина видалила.
    pub(super) fn replaces(&self, old: &Self) -> bool {
        match (self, old) {
            (Self::Group(_), Self::Group(_)) | (Self::Received(_), Self::Received(_)) => true,
            (Self::Read { chat, .. }, Self::Read { chat: old, .. })
            | (Self::Request { chat, .. }, Self::Request { chat: old, .. })
            | (Self::Accept { chat, .. }, Self::Accept { chat: old, .. }) => chat == old,
            (Self::Send(new), Self::Send(old)) => (new.chat, new.number) == (old.chat, old.number),
            // Закритому чату нічого більше не треба.
            (Self::Discard { chat, .. }, old) => old.chat() == Some(*chat),
            _ => false,
        }
    }

    /// `hash` — право звертатись до чату чи людини за їхнім номером.
    pub(super) fn request(&self, hash: impl Fn(i64) -> Option<i64>) -> Option<Vec<u8>> {
        let peer = |chat| input(chat, hash(chat)?);
        Some(match self {
            Self::Group(version) => functions::messages::GetDhConfig {
                version: *version,
                random_length: RANDOM,
            }
            .to_bytes(),
            Self::Request { chat, user, g_a } => functions::messages::RequestEncryption {
                user_id: types::InputUser {
                    user_id: *user,
                    access_hash: hash(*user)?,
                }
                .into(),
                random_id: secret_id(*chat)?,
                g_a: g_a.clone(),
            }
            .to_bytes(),
            Self::Accept { chat, g_b, key } => functions::messages::AcceptEncryption {
                peer: peer(*chat)?,
                g_b: g_b.clone(),
                key_fingerprint: *key,
            }
            .to_bytes(),
            Self::Discard { chat, for_all } => functions::messages::DiscardEncryption {
                delete_history: *for_all,
                chat_id: secret_id(*chat)?,
            }
            .to_bytes(),
            Self::Send(parcel) if parcel.service => functions::messages::SendEncryptedService {
                peer: peer(parcel.chat)?,
                random_id: parcel.random,
                data: parcel.bytes.clone(),
            }
            .to_bytes(),
            Self::Send(parcel) => {
                let (peer, random_id, data) =
                    (peer(parcel.chat)?, parcel.random, parcel.bytes.clone());
                let silent = false;
                match &parcel.file {
                    Some(file) => functions::messages::SendEncryptedFile {
                        silent,
                        peer,
                        random_id,
                        data,
                        file: enums::InputEncryptedFile::from_bytes(file).ok()?,
                    }
                    .to_bytes(),
                    None => functions::messages::SendEncrypted {
                        silent,
                        peer,
                        random_id,
                        data,
                    }
                    .to_bytes(),
                }
            }
            Self::Read { chat, date, .. } => functions::messages::ReadEncryptedHistory {
                peer: peer(*chat)?,
                max_date: *date,
            }
            .to_bytes(),
            Self::Received(qts) => functions::messages::ReceivedQueue { max_qts: *qts }.to_bytes(),
        })
    }

    /// Що записати, коли сервер відповів. `None` — відповіді не розібрати.
    pub(super) fn done(&self, body: &[u8]) -> Option<Option<Change>> {
        use enums::messages::{DhConfig, SentEncryptedMessage as Sent};
        Some(Some(match self {
            Self::Group(version) => Change::Secret(match DhConfig::from_bytes(body).ok()? {
                DhConfig::Config(c) => SecretNews::Group {
                    version: c.version,
                    g: c.g,
                    p: c.p,
                    random: c.random,
                },
                DhConfig::NotModified(c) => SecretNews::Group {
                    version: *version,
                    g: 0,
                    p: Vec::new(),
                    random: c.random,
                },
            }),
            Self::Request { .. } | Self::Accept { .. } => {
                // Розбирає його той, хто й решту; тут — лише чи це воно.
                enums::EncryptedChat::from_bytes(body).ok()?;
                Change::Secret(SecretNews::Chat {
                    tl: body.to_vec(),
                    date: 0,
                })
            }
            Self::Send(parcel) => {
                // Прийнято однаково: удруге те саме число сервер не візьме.
                let (date, file) = match Sent::from_bytes(body) {
                    Ok(Sent::Message(sent)) => (sent.date, None),
                    Ok(Sent::SentEncryptedFile(sent)) => (sent.date, Some(sent.file.to_bytes())),
                    Err(_) => (0, None),
                };
                Change::Secret(parcel.sent(date, file))
            }
            Self::Read { chat, upto, .. } => Change::ReadTold {
                chat: *chat,
                upto: *upto,
            },
            Self::Discard { chat, .. } => Change::Secret(SecretNews::Left(*chat)),
            Self::Received(_) => return Some(None),
        }))
    }

    /// Що записати, коли сервер уже не має файла, на який посилається пакет.
    pub(super) fn lost(&self) -> Option<Change> {
        match self {
            Self::Send(Parcel {
                chat,
                number,
                file: Some(_),
                ..
            }) => {
                let (chat, number) = (*chat, *number);
                Some(Change::Secret(SecretNews::Lost { chat, number }))
            }
            _ => None,
        }
    }

    /// Що записати, коли сервер відмовив остаточно.
    pub(super) fn refused(&self, error: &RpcError) -> Option<Change> {
        const CLOSED: [&str; 4] = [
            "ENCRYPTION_DECLINED",
            "ENCRYPTION_ALREADY_DECLINED",
            "ENCRYPTION_ID_INVALID",
            "CHAT_ID_INVALID",
        ];
        let name = error.name.as_str();
        Some(Change::Secret(match self {
            Self::Accept { chat, .. } if name == "ENCRYPTION_ALREADY_ACCEPTED" => {
                SecretNews::Accepted(*chat)
            }
            Self::Request { chat, .. } | Self::Accept { chat, .. } => SecretNews::Gone(*chat),
            Self::Send(parcel) if name == "RANDOM_ID_DUPLICATE" => parcel.sent(0, None),
            Self::Send(parcel) if error.code == 403 || CLOSED.contains(&name) => {
                SecretNews::Gone(parcel.chat)
            }
            Self::Send(Parcel { chat, number, .. }) => {
                let (chat, number) = (*chat, *number);
                SecretNews::Refused { chat, number }
            }
            // Чату там уже немає — того й треба.
            Self::Discard { chat, .. } => SecretNews::Left(*chat),
            Self::Group(_) | Self::Read { .. } | Self::Received(_) => return None,
        }))
    }
}

impl Parcel {
    const fn sent(&self, date: i32, file: Option<Vec<u8>>) -> SecretNews {
        SecretNews::Sent {
            chat: self.chat,
            number: self.number,
            date,
            file,
        }
    }
}

pub(super) fn input(chat: i64, access_hash: i64) -> Option<enums::InputEncryptedChat> {
    let chat_id = secret_id(chat)?;
    let peer = types::InputEncryptedChat {
        chat_id,
        access_hash,
    };
    Some(peer.into())
}

/// Номер чату й право звертатись до нього, якщо сервер його назвав.
pub(super) fn hash(chat: &enums::EncryptedChat) -> Option<(i64, i64)> {
    use enums::EncryptedChat as C;
    let (id, hash) = match chat {
        C::Waiting(c) => (c.id, c.access_hash),
        C::Requested(c) => (c.id, c.access_hash),
        C::Chat(c) => (c.id, c.access_hash),
        C::Empty(_) | C::Discarded(_) => return None,
    };
    Some((secret_number(id), hash))
}

/// Черга новин: чат відкривається раніше за перше повідомлення в ньому, а закривається — після
/// останнього. Сервер шле їх упереміш.
pub(super) fn turn(update: &enums::Update) -> u8 {
    match update {
        enums::Update::Encryption(u) => match u.chat {
            enums::EncryptedChat::Discarded(_) => 2,
            _ => 0,
        },
        _ => 1,
    }
}

/// Оновлення про секретні чати; `None` — не про них.
pub(super) fn news(update: &enums::Update) -> Option<SecretNews> {
    Some(match update {
        enums::Update::Encryption(u) => SecretNews::Chat {
            tl: u.chat.to_bytes(),
            date: u.date,
        },
        enums::Update::NewEncryptedMessage(u) => SecretNews::Letter(u.message.to_bytes()),
        enums::Update::EncryptedMessagesRead(u) => SecretNews::Read {
            chat: secret_number(u.chat_id),
            upto: u.max_date,
            date: u.date,
        },
        _ => return None,
    })
}
