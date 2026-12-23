// Copyright 2020 - developers of the `grammers` project.
//
// Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
// https://www.apache.org/licenses/LICENSE-2.0> or the MIT license
// <LICENSE-MIT or https://opensource.org/licenses/MIT>, at your
// option. This file may not be copied, modified, or distributed
// except according to those terms.

mod tcp;
mod tls;

pub use tcp::NetStream;

/// Represents the way to reach a server. Для MTProxy це адреса проксі, а не датацентру: який саме
/// датацентр, каже транспорт (`grammers_mtproto::transport::Proxy`).
#[derive(Clone)]
pub enum ServerAddr {
    /// Socket address for direct connection.
    Tcp { address: std::net::SocketAddr },
    /// Проксі, з'єднання з яким має виглядати як TLS до сайту `domain`.
    Tls {
        address: std::net::SocketAddr,
        secret: [u8; 16],
        domain: Vec<u8>,
        /// На скільки секунд годинник сервера випереджає наш.
        offset: i32,
    },
}
