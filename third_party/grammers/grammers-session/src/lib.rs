// Copyright 2020 - developers of the `grammers` project.
//
// Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
// https://www.apache.org/licenses/LICENSE-2.0> or the MIT license
// <LICENSE-MIT or https://opensource.org/licenses/MIT>, at your
// option. This file may not be copied, modified, or distributed
// except according to those terms.

//! Стан оновлень: `pts`, `qts` і `seq` та пропуски в них.
//!
//! Від крейта upstream лишились [`updates::MessageBoxes`] і посилання на співрозмовників. Його
//! `Session` і сховища прибрано: ключі, адреси датацентрів і стан тримає `kg-store`, а в
//! upstream ключ авторизації лежав у структурі з `Debug` і `Clone`.

#![deny(unsafe_code)]

mod message_box;
mod peer;
pub mod types;
pub mod updates;
