//! Об'єкти TL, які пише сервер і, через нього, інші користувачі: жодної паніки, а розібране
//! кодується назад і розбирається так само.
#![no_main]

use grammers_tl_types::{Deserializable, Serializable, enums};
use libfuzzer_sys::fuzz_target;

fn read<T: Deserializable + Serializable>(bytes: &[u8]) {
    if let Ok(value) = T::from_bytes(bytes) {
        let again = value.to_bytes();
        // Рядок не в UTF-8 читається із замінами, тож порівнюємо другий і третій записи.
        let value = T::from_bytes(&again).ok().map(|x| x.to_bytes());
        assert_eq!(value, Some(again));
    }
}

fuzz_target!(|bytes: &[u8]| {
    let Some((what, bytes)) = bytes.split_first() else {
        return;
    };
    match what % 14 {
        0 => read::<enums::Updates>(bytes),
        1 => read::<enums::Message>(bytes),
        2 => read::<enums::RichText>(bytes),
        3 => read::<enums::auth::Authorization>(bytes),
        4 => read::<enums::Config>(bytes),
        5 => read::<enums::updates::Difference>(bytes),
        6 => read::<enums::EncryptedChat>(bytes),
        7 => read::<enums::EncryptedMessage>(bytes),
        8 => read::<enums::messages::ForumTopics>(bytes),
        9 => read::<enums::messages::DialogFilters>(bytes),
        10 => read::<enums::DialogFilter>(bytes),
        11 => read::<enums::contacts::Found>(bytes),
        12 => read::<enums::contacts::Contacts>(bytes),
        _ => read::<enums::messages::Messages>(bytes),
    }
});
