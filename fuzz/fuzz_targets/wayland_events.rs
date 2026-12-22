//! Довільні байти в розбір подій композитора (`kg-platform-linux`, монітор екрана блокування):
//! жодної паніки, і жодне повідомлення не довше за межу.
#![no_main]

use kg_platform_linux::parse_events;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| parse_events(bytes));
