//! Посилання на проксі пише хто завгодно. Прийняте мусить пережити запис і читання, а ім'я й сайт —
//! не містити нічого, що змінило б чуже повідомлення чи запит DNS.
#![no_main]

use grammers_mtproto::transport::{DOMAIN_MAX, Disguise, ProxyLink};
use kg_platform_linux::dns;
use libfuzzer_sys::fuzz_target;

fn check(link: &ProxyLink) {
    assert!(ProxyLink::parse(&link.to_link()).as_ref() == Some(link));
    assert!(link.host.len() <= 253 && link.port != 0);
    assert!(link.site().iter().all(u8::is_ascii_graphic) && link.site().len() <= DOMAIN_MAX);
    assert_eq!(link.disguise() == Disguise::Tls, !link.site().is_empty());
    let _ = link.secret();
    if let Some(question) = dns::question(1, &link.host, dns::Kind::A) {
        assert!(question.len() <= 12 + 255 + 4);
    }
}

fuzz_target!(|text: &str| {
    if let Some(link) = ProxyLink::parse(text) {
        check(&link);
    }
    // Ціле посилання фазер склав би нескоро.
    let link = format!("tg://proxy?server=a.example&port=443&secret={text}");
    if let Some(link) = ProxyLink::parse(&link) {
        check(&link);
    }
    if let Some(link) = ProxyLink::new(text, 443, "000102030405060708090a0b0c0d0e0f") {
        check(&link);
    }
});
