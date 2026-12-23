// Copyright 2020 - developers of the `grammers` project.
//
// Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
// https://www.apache.org/licenses/LICENSE-2.0> or the MIT license
// <LICENSE-MIT or https://opensource.org/licenses/MIT>, at your
// option. This file may not be copied, modified, or distributed
// except according to those terms.

use grammers_crypto::ObfuscatedCipher;

use super::{Error, Tagged, Transport, UnpackedOffset};
use crate::DequeBuffer;

/// Obfuscation layer for other MTProto transport protocols.
///
/// This was made by Telegram to avoid ISP blocks.
/// This is needed to connect to the Telegram servers
/// using websockets or when conecting to MTProto proxies.
///
/// This wrapper encrypts the data using AES-256-CTR with a randomly
/// generated key that is then sent at the beginning of the connection.
///
/// Obfuscated transport can only be used with "tagged" transports, which
/// provide a way to get the obfuscated tag that is used in the encryption.
///
/// See [Transport Obfuscation](https://core.telegram.org/mtproto/mtproto-transports#transport-obfuscation)
/// for more information.
pub struct Obfuscated<T: Transport + Tagged> {
    inner: T,
    head: Option<[u8; 64]>,
    decrypt_tail: usize,
    cipher: ObfuscatedCipher,
}

/// Кому й куди: MTProxy розшифровує заголовок сам і за номером датацентру знає, куди везти далі.
#[derive(Clone, Copy)]
pub struct Proxy<'a> {
    pub secret: &'a [u8; 16],
    /// Як в обміні ключами: 10 000 + номер — тестовий.
    pub dc: i16,
}

const FORBIDDEN_FIRST_INTS: [[u8; 4]; 7] = [
    *b"HEAD",                 // HTTP HEAD
    *b"POST",                 // HTTP POST
    *b"GET ",                 // HTTP GET
    *b"OPTI",                 // HTTP OPTIONS
    [0x16, 0x03, 0x01, 0x02], // TLS handshake
    [0xdd, 0xdd, 0xdd, 0xdd], // Padded Intermediate
    [0xee, 0xee, 0xee, 0xee], // Intermediate
];

impl<T: Transport + Tagged> Obfuscated<T> {
    fn generate_keys(inner: &mut T, proxy: Option<Proxy<'_>>) -> ([u8; 64], ObfuscatedCipher) {
        let mut init = [0; 64];

        while init[4..8] == [0; 4] // Full
            || init[0] == 0xef // Abridged
            || FORBIDDEN_FIRST_INTS.iter().any(|start| start == &init[..4])
        {
            getrandom::fill(&mut init).unwrap();
        }

        init[56..60].copy_from_slice(&inner.init_tag());

        if let Some(proxy) = proxy {
            init[60..62].copy_from_slice(&proxy.dc.to_le_bytes());
        }

        let mut cipher = match proxy {
            Some(proxy) => ObfuscatedCipher::with_secret(&init, proxy.secret),
            None => ObfuscatedCipher::new(&init),
        };

        let mut encrypted_init = init.to_vec();
        cipher.encrypt(&mut encrypted_init);
        init[56..64].copy_from_slice(&encrypted_init[56..64]);

        (init, cipher)
    }

    pub fn new(inner: T) -> Self {
        Self::build(inner, None)
    }

    pub fn through(inner: T, proxy: Proxy<'_>) -> Self {
        Self::build(inner, Some(proxy))
    }

    fn build(mut inner: T, proxy: Option<Proxy<'_>>) -> Self {
        let (init, cipher) = Self::generate_keys(&mut inner, proxy);

        Self {
            inner,
            head: Some(init),
            decrypt_tail: 0,
            cipher,
        }
    }
}

impl<T: Transport + Tagged> Transport for Obfuscated<T> {
    fn pack(&mut self, buffer: &mut DequeBuffer<u8>) {
        self.inner.pack(buffer);
        self.cipher.encrypt(buffer.as_mut());
        if let Some(head) = self.head.take() {
            buffer.extend_front(&head);
        }
    }

    fn unpack(&mut self, buffer: &mut [u8]) -> Result<UnpackedOffset, Error> {
        let len = buffer.len();
        // Коротшим буфер стає, лише коли з нього забрали не те, що сказано: далі потік не прочитати.
        let Some(fresh) = buffer.get_mut(self.decrypt_tail..) else {
            return Err(Error::BadLen { got: 0 });
        };
        self.cipher.decrypt(fresh);
        self.decrypt_tail = len;

        match self.inner.unpack(buffer) {
            Ok(offset) => {
                self.decrypt_tail -= offset.next_offset;
                Ok(offset)
            }
            Err(e) => Err(e),
        }
    }
}
