//! Секретний чат зсередини: розшифроване писав співрозмовник, тож там може бути що завгодно, ще й
//! у будь-якому порядку. Жодної паніки; номери — лише вперед; збережений стан читається таким
//! самим. Шифр тут зайвий: усе, що не нашим ключем, відкидає він.
#![no_main]

use std::cell::OnceCell;

use grammers_crypto::dh::TELEGRAM_PRIME;
use kg_crypto::{CryptoError, Entropy};
use kg_e2e::chat::{Chat, Context, Effect};
use kg_e2e::{Group, SharedKey};
use kg_secmem::Arena;
use libfuzzer_sys::fuzz_target;

/// Той самий вхід — той самий хід.
struct Counter(u8);

impl Entropy for Counter {
    fn fill(&mut self, out: &mut [u8]) -> Result<(), CryptoError> {
        for byte in out {
            self.0 = self.0.wrapping_mul(29).wrapping_add(71);
            *byte = self.0;
        }
        Ok(())
    }
}

thread_local! {
    // Перевірка простого числа — десяті частки секунди: раз на процес.
    static WORLD: OnceCell<(Arena, Group)> = const { OnceCell::new() };
}

/// Номери в пакеті фазер сам не вгадає: перші чотири байти кажуть, наскільки вони далекі від
/// очікуваних, а решта — це вже тіло. `decryptedMessageLayer` ‖ 16 випадкових байтів.
fn packet(chat: &Chat, body: &[u8]) -> Option<Vec<u8>> {
    let ([raw, layer, seen, ahead], body) = body.split_first_chunk::<4>()?;
    if raw % 4 == 0 {
        return Some(body.to_vec());
    }
    let number = i32::try_from(chat.expects())
        .ok()?
        .wrapping_add(i32::from(*ahead % 4));
    let mut out = 0x1be3_1789_u32.to_le_bytes().to_vec();
    out.push(16);
    out.extend([7; 16]);
    out.extend([0; 3]);
    out.extend((i32::from(*layer % 8) + 140).to_le_bytes());
    out.extend((i32::from(*seen % 4) * 2).to_le_bytes());
    out.extend(number.wrapping_mul(2).wrapping_add(1).to_le_bytes());
    out.extend(body);
    Some(out)
}

fuzz_target!(|bytes: &[u8]| {
    WORLD.with(|world| {
        let (arena, group) = world.get_or_init(|| {
            let group = Group::new(1, &TELEGRAM_PRIME, 3).unwrap();
            (Arena::new(256 * 1024).unwrap(), group)
        });
        // Стан із бази: його пише ядро, але зіпсований рядок не сміє спинити решту.
        let _ = Chat::load(bytes, group, arena);
        let key = SharedKey::from_bytes(arena, &[0x5a; 256]).unwrap();
        let mut chat = Chat::new(key, false, 1);
        let mut entropy = Counter(1);
        let mut early = Vec::new();
        for part in bytes.split(|byte| *byte == 0xfd).take(12) {
            let mut context = Context {
                group,
                arena,
                entropy: &mut entropy,
                now: 2,
            };
            let before = chat.expects();
            // Не за номером віддають назад тоді, коли черга дійшла.
            let next = early.iter().position(|(number, _)| *number == before);
            let body = match next {
                Some(at) => early.swap_remove(at).1,
                None => match packet(&chat, part) {
                    Some(body) => body,
                    None => continue,
                },
            };
            let Ok(effects) = chat.resume(&mut context, &body) else {
                continue;
            };
            assert!(chat.expects() >= before);
            for effect in effects {
                if let Effect::Early(number, body) = effect {
                    assert!(number > before);
                    early.push((number, body));
                }
            }
            let saved = chat.save(arena).unwrap();
            let again = Chat::load(saved.expose(), group, arena).unwrap();
            assert_eq!(again.holds(), chat.holds());
            assert_eq!(again.expects(), chat.expects());
            assert!(again.save(arena).unwrap().expose() == saved.expose());
        }
    });
});
