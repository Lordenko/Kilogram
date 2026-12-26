//! Адреса з чужого повідомлення чи реклами: жодної паніки. Браузеру дістається лише сайт, і без
//! питання — лише той, чий хост справді такий, яким його бачить людина.
#![no_main]

// Лише сам розбір: решта `kg-core` тягнула б сюди сховище й платформу.
#[path = "../../crates/kg-core/src/chats/links.rs"]
mod links;

use libfuzzer_sys::fuzz_target;
use links::Target;

/// Хост, як його розуміє браузер: незалежно від `links`.
fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or("", |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#', '\\']).next().unwrap_or("");
    let host = authority.rsplit('@').next().unwrap_or("");
    host.split(':').next().unwrap_or("")
}

fuzz_target!(|bytes: &[u8]| {
    let Ok(url) = std::str::from_utf8(bytes) else {
        return;
    };
    match links::target(url) {
        Target::Site(site) => {
            let scheme = site.split("://").next().unwrap().to_ascii_lowercase();
            assert!(scheme == "https" || scheme == "http");
            assert!(site.len() <= url.len() + "https://".len());
            assert!(!site.contains(|c: char| c.is_control() || c.is_whitespace() || c == '\\'));
            assert!(!host(&site).is_empty());
            if links::is_plain(&site) {
                assert!(host(&site).is_ascii());
            }
            if links::is_own(&site) {
                let host = host(&site).trim_end_matches('.').to_ascii_lowercase();
                let owned = ["telegram.org", "telegra.ph", "legra.ph", "graph.org"];
                let more = [
                    "telegram.me",
                    "telegram.dog",
                    "t.me",
                    "fragment.com",
                    "telesco.pe",
                ];
                assert!(owned.iter().chain(&more).any(|own| host.ends_with(own)));
            }
        }
        Target::Name {
            name,
            topic,
            post,
            start,
        } => {
            let known = |c: char| c.is_ascii_alphanumeric() || c == '_';
            assert!(name.len() <= 32 && name.chars().all(known));
            assert!(start.len() <= 64 && start.chars().all(|c| known(c) || c == '-'));
            assert!(topic >= 0 && post >= 0);
        }
        Target::Private {
            channel,
            topic,
            post,
        } => assert!(channel > 0 && topic >= 0 && post > 0),
        Target::Folder(slug) | Target::Invite(slug) => {
            let known = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
            assert!((1..=128).contains(&slug.len()) && slug.chars().all(known));
        }
        Target::Unsupported | Target::Bad => {}
    }
});
