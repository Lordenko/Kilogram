//! Транспорт для MTProxy: [`Intermediate`](super::Intermediate) із випадковим доважком, щоб пакети
//! не впізнавали за довжиною
//! (<https://core.telegram.org/mtproto/mtproto-transports#padded-intermediate>). Написано нами.

use super::{Error, Tagged, Transport, UnpackedOffset};
use crate::DequeBuffer;

/// Найдовший доважок.
const PADDING_MAX: usize = 15;
/// Коротшого повідомлення MTProto не буває: номер ключа, `msg_id` і довжина. Менше — це код помилки.
const MESSAGE_MIN: usize = 20;
/// Номер ключа й `msg_key` перед зашифрованим.
const SEALED_HEAD: usize = 24;

pub struct Padded {
    init: bool,
}

#[allow(clippy::new_without_default)]
impl Padded {
    const TAG: [u8; 4] = [0xdd; 4];

    pub fn new() -> Self {
        Self { init: false }
    }
}

impl Transport for Padded {
    fn pack(&mut self, buffer: &mut DequeBuffer<u8>) {
        assert_eq!(buffer.len() % 4, 0);
        let mut padding = [0; PADDING_MAX + 1];
        getrandom::fill(&mut padding).unwrap();
        let [size, padding @ ..] = padding;
        buffer.extend_back(&padding[..usize::from(size) % (PADDING_MAX + 1)]);
        buffer.extend_front(&(buffer.len() as i32).to_le_bytes());
        if !self.init {
            buffer.extend_front(&Self::TAG);
            self.init = true;
        }
    }

    fn unpack(&mut self, buffer: &mut [u8]) -> Result<UnpackedOffset, Error> {
        let Some((head, rest)) = buffer.split_first_chunk() else {
            return Err(Error::MissingBytes);
        };
        let got = i32::from_le_bytes(*head);
        let len = match usize::try_from(got) {
            Ok(len) if len >= 4 => len,
            _ => return Err(Error::BadLen { got }),
        };
        let Some(packet) = rest.get(..len) else {
            return Err(Error::MissingBytes);
        };
        let message = message_len(packet)?;
        Ok(UnpackedOffset {
            data_range: 4..4 + message,
            next_offset: 4 + len,
        })
    }
}

/// Де в пакеті кінчається повідомлення й починається доважок.
fn message_len(packet: &[u8]) -> Result<usize, Error> {
    let bad = Error::BadLen {
        got: i32::try_from(packet.len()).unwrap_or(i32::MAX),
    };
    if packet.len() < MESSAGE_MIN {
        let status = packet
            .first_chunk()
            .map_or(0, |code| i32::from_le_bytes(*code));
        return Err(Error::BadStatus {
            status: status.unsigned_abs(),
        });
    }
    if packet[..8] != [0; 8] {
        // Зашифроване — цілими блоками AES.
        return match packet.len().checked_sub(SEALED_HEAD) {
            Some(sealed) => Ok(SEALED_HEAD + sealed / 16 * 16),
            None => Err(bad),
        };
    }
    let body = packet[16..]
        .first_chunk()
        .map_or(0, |len| u32::from_le_bytes(*len));
    match usize::try_from(body)
        .ok()
        .and_then(|body| body.checked_add(MESSAGE_MIN))
    {
        Some(message) if message <= packet.len() => Ok(message),
        _ => Err(bad),
    }
}

impl Tagged for Padded {
    fn init_tag(&mut self) -> [u8; 4] {
        self.init = true;
        Self::TAG
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(transport: &mut Padded, message: &[u8]) -> Vec<u8> {
        let mut buffer = DequeBuffer::with_capacity(message.len(), 0);
        buffer.extend_back(message);
        transport.pack(&mut buffer);
        buffer[..].to_vec()
    }

    fn plain(body: usize) -> Vec<u8> {
        let mut message = vec![0; 16];
        message.extend((body as u32).to_le_bytes());
        message.extend((0..body).map(|n| n as u8));
        message
    }

    #[test]
    fn padding_is_cut_off_whatever_its_size() {
        let mut transport = Padded::new();
        transport.init_tag();
        let mut sizes = std::collections::HashSet::new();
        for round in 0..400_usize {
            let message = if round.is_multiple_of(2) {
                vec![7; 24 + 16 * (1 + round % 9)]
            } else {
                plain(4 * (1 + round % 9))
            };
            let mut sent = pack(&mut transport, &message);
            sizes.insert(sent.len() - 4 - message.len());
            let got = transport.unpack(&mut sent).unwrap();
            assert_eq!(&sent[got.data_range], message);
            assert_eq!(got.next_offset, sent.len());
        }
        assert_eq!(sizes, (0..=PADDING_MAX).collect());
    }

    #[test]
    fn a_part_of_a_packet_waits_for_the_rest() {
        let mut transport = Padded::new();
        transport.init_tag();
        let sent = pack(&mut transport, &plain(40));
        for len in 0..sent.len() {
            let got = transport.unpack(&mut sent[..len].to_vec());
            assert_eq!(got, Err(Error::MissingBytes), "{len}");
        }
    }

    #[test]
    fn a_status_is_told_with_and_without_padding() {
        for padding in 0..=PADDING_MAX {
            let mut packet = ((4 + padding) as i32).to_le_bytes().to_vec();
            packet.extend((-404_i32).to_le_bytes());
            packet.extend(vec![9; padding]);
            let got = Padded::new().unpack(&mut packet);
            assert_eq!(got, Err(Error::BadStatus { status: 404 }), "{padding}");
        }
    }

    #[test]
    fn lengths_that_lie_are_refused() {
        for (len, body) in [(-1, 0), (3, 0), (24, 5), (24, u32::MAX)] {
            let mut packet = i32::to_le_bytes(len).to_vec();
            packet.extend([0; 16]);
            packet.extend(body.to_le_bytes());
            packet.extend([0; 4]);
            let got = Padded::new().unpack(&mut packet);
            assert_eq!(got, Err(Error::BadLen { got: len }));
        }
        // 20–23 байти з номером ключа: ні повідомлення, ні помилки.
        let mut packet = 22_i32.to_le_bytes().to_vec();
        packet.extend([1; 22]);
        assert_eq!(
            Padded::new().unpack(&mut packet),
            Err(Error::BadLen { got: 22 })
        );
    }
}
