// Copyright 2020 - developers of the `grammers` project.
//
// Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
// https://www.apache.org/licenses/LICENSE-2.0> or the MIT license
// <LICENSE-MIT or https://opensource.org/licenses/MIT>, at your
// option. This file may not be copied, modified, or distributed
// except according to those terms.

mod tcp;

pub use tcp::NetStream;

/// Represents the way to reach a server. Проксі (SOCKS5, MTProxy) — фаза 3.
#[derive(Debug, Clone)]
pub enum ServerAddr {
    /// Socket address for direct connection.
    Tcp { address: std::net::SocketAddr },
}
