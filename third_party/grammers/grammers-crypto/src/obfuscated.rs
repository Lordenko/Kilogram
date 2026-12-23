// Copyright 2020 - developers of the `grammers` project.
//
// Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
// https://www.apache.org/licenses/LICENSE-2.0> or the MIT license
// <LICENSE-MIT or https://opensource.org/licenses/MIT>, at your
// option. This file may not be copied, modified, or distributed
// except according to those terms.

#[allow(deprecated)] // see https://github.com/RustCrypto/block-ciphers/issues/509
use aes::cipher::{KeyIvInit, StreamCipher};

/// This implements the AES-256-CTR cipher used by Telegram to encrypt data
/// when using the obfuscated transport.
///
/// It is not intended to be used directly.
pub struct ObfuscatedCipher {
    rx: ctr::Ctr128BE<aes::Aes256>,
    tx: ctr::Ctr128BE<aes::Aes256>,
}

impl ObfuscatedCipher {
    pub fn new(init: &[u8; 64]) -> Self {
        Self::with(init, |key| key)
    }

    /// Те саме для MTProxy: без його секрету ключів не вивести.
    pub fn with_secret(init: &[u8; 64], secret: &[u8; 16]) -> Self {
        Self::with(init, |key| crate::sha256!(key, secret))
    }

    fn with(init: &[u8; 64], fix: impl Fn([u8; 32]) -> [u8; 32]) -> Self {
        let cipher = |init: &[u8; 64]| {
            let key: [u8; 32] = init[8..40].try_into().unwrap();
            let iv: [u8; 16] = init[40..56].try_into().unwrap();
            ctr::Ctr128BE::<aes::Aes256>::new(&fix(key).into(), &iv.into())
        };
        let mut reversed = *init;
        reversed.reverse();
        Self {
            rx: cipher(&reversed),
            tx: cipher(init),
        }
    }

    /// Другий бік того самого з'єднання: чим пише один, тим читає інший.
    pub fn other_side(self) -> Self {
        Self {
            rx: self.tx,
            tx: self.rx,
        }
    }

    pub fn encrypt(&mut self, buffer: &mut [u8]) {
        self.tx.apply_keystream(buffer);
    }

    pub fn decrypt(&mut self, buffer: &mut [u8]) {
        self.rx.apply_keystream(buffer);
    }
}
