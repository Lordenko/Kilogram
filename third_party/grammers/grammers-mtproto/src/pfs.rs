//! Прив'язка тимчасового ключа до постійного (<https://core.telegram.org/api/pfs>).
//!
//! Upstream шифрує весь трафік постійним ключем. Kilogram — тимчасовим: з ним заблоковане ядро
//! лишається на зв'язку без постійного ключа, а викрадений тимчасовий сам перестає діяти.

use grammers_crypto::{AuthKey, encrypt_data_v1};
use grammers_tl_types::{self as tl, Serializable};

/// Готовий запит `auth.bindTempAuthKey`, підписаний постійним ключем.
///
/// Підписати можна й наперед, доки постійний ключ ще є: сервер приймає прив'язку, коли `msg_id`
/// близький до його часу, а не коли її підписано. Діє лише в сесії, для якої підписана, і секретів
/// не містить.
#[derive(Clone)]
pub struct Binding {
    pub(crate) msg_id: i64,
    pub(crate) session_id: i64,
    pub(crate) request: Vec<u8>,
}

impl Binding {
    /// Підписує прив'язку `temporary` до `permanent`.
    ///
    /// `msg_id` — [`msg_id_at`] часу, коли її буде надіслано; `expires_at` — не пізніше
    /// за кінець строку, який просили в сервера разом із ключем, і не далі як за 36 годин.
    pub fn sign(
        permanent: &AuthKey,
        temporary: &AuthKey,
        session_id: i64,
        msg_id: i64,
        expires_at: i32,
    ) -> Self {
        let mut random = [0; 16 + 16];
        getrandom::fill(&mut random).expect("failed to generate a secure padding");
        let (random, padding) = random.split_at(16);
        let nonce = random_i64();
        let perm_auth_key_id = i64::from_le_bytes(permanent.key_id());

        let inner = tl::enums::BindAuthKeyInner::Inner(tl::types::BindAuthKeyInner {
            nonce,
            temp_auth_key_id: i64::from_le_bytes(temporary.key_id()),
            perm_auth_key_id,
            temp_session_id: session_id,
            expires_at,
        })
        .to_bytes();

        let mut plaintext = random.to_vec();
        plaintext.extend(msg_id.to_le_bytes());
        plaintext.extend(0i32.to_le_bytes()); // seqno
        plaintext.extend((inner.len() as i32).to_le_bytes());
        plaintext.extend(&inner);
        let padding = &padding[..plaintext.len().next_multiple_of(16) - plaintext.len()];

        let request = tl::functions::auth::BindTempAuthKey {
            perm_auth_key_id,
            nonce,
            expires_at,
            encrypted_message: encrypt_data_v1(&plaintext, padding, permanent),
        }
        .to_bytes();
        Self {
            msg_id,
            session_id,
            request,
        }
    }

    /// Час, на який підписано, — за годинником сервера, у секундах.
    pub fn sent_at(&self) -> i64 {
        self.msg_id >> 32
    }

    /// Сесія, для якої підписано.
    pub fn session_id(&self) -> i64 {
        self.session_id
    }
}

/// `msg_id` запиту, який буде надіслано в `time` — секундах за годинником сервера.
pub fn msg_id_at(time: i32) -> i64 {
    // Молодші біти випадкові, але кратні 4: так `msg_id` позначає запит клієнта.
    (i64::from(time) << 32) | (random_i64() & 0x3fff_fffc)
}

/// Випадкова сесія.
pub fn random_i64() -> i64 {
    let mut buffer = [0; 8];
    getrandom::fill(&mut buffer).expect("failed to generate a secure identifier");
    i64::from_le_bytes(buffer)
}
