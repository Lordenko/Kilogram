// Copyright 2020 - developers of the `grammers` project.
//
// Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
// https://www.apache.org/licenses/LICENSE-2.0> or the MIT license
// <LICENSE-MIT or https://opensource.org/licenses/MIT>, at your
// option. This file may not be copied, modified, or distributed
// except according to those terms.

//! This library serves to abstract the connection to Telegram's servers.
//!
//! The [`Sender`] is the base building block that manages a single network
//! connection, the transport state, and the MTP state, as well as taking
//! care of buffering messages before sending them off in a single container.
//!
//! Пулу з'єднань з upstream (`SenderPool`) тут немає: він тримав ключі у відкритій структурі
//! `Session`, губив оновлення, коли канал повний, і вирішував сам, коли з'єднуватись. Усім цим
//! керує `kg-core`.

#![deny(unsafe_code)]

mod errors;
mod net;
mod sender;

pub use errors::{InvocationError, ReadError, RpcError};
pub use net::ServerAddr;
pub use sender::{RawResult, Sender};
