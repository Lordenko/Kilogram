//! Тримач вікна між клієнтом і композитором, які кажуть будь-що (`kg-platform-linux/src/window`):
//! жодної паніки, а після наказу «закрити» від клієнта на екрані не лишається нічого.
#![no_main]

use kg_platform_linux::window_talk;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|script: &[u8]| window_talk(script));
