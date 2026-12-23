//! Один транспорт на обидві дороги: до датацентру — як досі, через MTProxy — замаскований. Вибирають
//! його під час роботи, а тип з'єднання лишається той самий. Написано нами.

use super::{Error, Intermediate, Obfuscated, Padded, Proxy, Transport, UnpackedOffset};
use crate::DequeBuffer;

pub enum Wire {
    Direct(Intermediate),
    /// Проксі зі звичайним секретом: пакети без доважка.
    Proxied(Box<Obfuscated<Intermediate>>),
    /// Секрет просить ховати довжини.
    Padded(Box<Obfuscated<Padded>>),
}

impl Wire {
    pub fn direct() -> Self {
        Self::Direct(Intermediate::new())
    }

    pub fn proxied(proxy: Proxy<'_>, padded: bool) -> Self {
        if padded {
            Self::Padded(Box::new(Obfuscated::through(Padded::new(), proxy)))
        } else {
            Self::Proxied(Box::new(Obfuscated::through(Intermediate::new(), proxy)))
        }
    }
}

impl Transport for Wire {
    fn pack(&mut self, buffer: &mut DequeBuffer<u8>) {
        match self {
            Self::Direct(wire) => wire.pack(buffer),
            Self::Proxied(wire) => wire.pack(buffer),
            Self::Padded(wire) => wire.pack(buffer),
        }
    }

    fn unpack(&mut self, buffer: &mut [u8]) -> Result<UnpackedOffset, Error> {
        match self {
            Self::Direct(wire) => wire.unpack(buffer),
            Self::Proxied(wire) => wire.unpack(buffer),
            Self::Padded(wire) => wire.unpack(buffer),
        }
    }
}

#[cfg(test)]
mod tests {
    use grammers_crypto::ObfuscatedCipher;

    use super::*;

    const SECRET: [u8; 16] = [3; 16];

    /// Чого чекає сам проксі: `mtproto-proxy.c`, `tcp_rpcs_compact_parse_execute`.
    #[test]
    fn the_proxy_reads_the_tag_and_the_datacenter() {
        for (padded, tag) in [(false, 0xee), (true, 0xdd)] {
            for dc in [2_i16, 10_002] {
                let proxy = Proxy {
                    secret: &SECRET,
                    dc,
                };
                let mut wire = Wire::proxied(proxy, padded);
                let mut sent = DequeBuffer::with_capacity(64, 0);
                sent.extend_back(&[5; 40]);
                wire.pack(&mut sent);
                let mut sent = sent[..].to_vec();
                let head: [u8; 64] = sent[..64].try_into().unwrap();
                let mut proxy = ObfuscatedCipher::with_secret(&head, &SECRET).other_side();
                proxy.decrypt(&mut sent);
                assert_eq!(&sent[56..60], [tag; 4]);
                assert_eq!(i16::from_le_bytes([sent[60], sent[61]]), dc);
                let len = u32::from_le_bytes(sent[64..68].try_into().unwrap()) as usize;
                assert_eq!(sent.len(), 68 + len);
                assert_eq!(&sent[68..108], [5; 40]);

                // Відповідь, що прийшла по байту: розшифроване вдруге не чіпаємо.
                let mut answer = 40_u32.to_le_bytes().to_vec();
                answer.extend([6; 40]);
                answer.extend(40_u32.to_le_bytes());
                answer.extend([7; 40]);
                proxy.encrypt(&mut answer);
                let (mut buffer, mut got) = (Vec::new(), Vec::new());
                for byte in answer {
                    buffer.push(byte);
                    match wire.unpack(&mut buffer) {
                        Ok(packet) => {
                            got.push(buffer[packet.data_range].to_vec());
                            buffer.drain(..packet.next_offset);
                        }
                        Err(error) => assert_eq!(error, Error::MissingBytes),
                    }
                }
                assert_eq!(got, [vec![6; 40], vec![7; 40]]);
            }
        }
    }

    #[test]
    fn without_the_secret_nothing_is_read() {
        let proxy = Proxy {
            secret: &SECRET,
            dc: 2,
        };
        let mut sent = DequeBuffer::with_capacity(64, 0);
        sent.extend_back(&[5; 40]);
        Wire::proxied(proxy, true).pack(&mut sent);
        let mut sent = sent[..].to_vec();
        let head: [u8; 64] = sent[..64].try_into().unwrap();
        ObfuscatedCipher::with_secret(&head, &[4; 16])
            .other_side()
            .decrypt(&mut sent);
        assert_ne!(&sent[56..60], [0xdd; 4]);
    }
}
