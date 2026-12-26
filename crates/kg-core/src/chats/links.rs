//! Куди веде посилання. Адреса — недовірена (інваріант 10): її вигадав той, хто писав.
//!
//! Свого в застосунку небагато: публічне ім'я, допис, бот із параметром, папка й запрошення. Решту
//! `t.me` (набори стікерів, проксі, рахунки) ця версія не вміє й чесно каже про це, а не відкриває
//! навмання.

use kg_ipc::{LINE_MAX, URL_MAX};

/// Хости самого Telegram: рекламу з адресою на них відкривають без питання
/// (`api/sponsored-messages`).
const OWN_HOSTS: [&str; 9] = [
    "telegram.org",
    "telegram.me",
    "telegram.dog",
    "t.me",
    "telegra.ph",
    "te.legra.ph",
    "graph.org",
    "fragment.com",
    "telesco.pe",
];
/// Хости, чиї посилання ведуть у сам застосунок.
const APP_HOSTS: [&str; 3] = ["t.me", "telegram.me", "telegram.dog"];

/// Найдовше запрошення: Telegram дає 16–22 знаки, запас — на зміни в ньому.
const INVITE_MAX: usize = 64;

/// Куди веде адреса.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Target {
    /// Сайт: сама адреса, вже зі схемою.
    Site(String),
    /// Публічне ім'я.
    Name {
        name: String,
        topic: i32,
        post: i32,
        /// Параметр бота.
        start: String,
    },
    /// Допис у каналі без імені: номер каналу без префікса.
    Private { channel: i64, topic: i32, post: i32 },
    /// Запрошення в чат без імені: те, що стоїть після «+».
    Invite(String),
    /// Запрошення в папку: його ім'я.
    Folder(String),
    /// Своє, але ще не вміємо.
    Unsupported,
    /// Не адреса.
    Bad,
}

/// Адреса, розрізана на частини.
struct Parts<'a> {
    scheme: &'a str,
    /// Перед хостом є ім'я: «paypal.com@evil.example».
    named: bool,
    host: String,
    path: &'a str,
    query: &'a str,
}

/// Схема спереду, якщо вона є: `example.org:80` — це хост.
fn scheme(url: &str) -> Option<(&str, &str)> {
    let (scheme, rest) = url.split_once("://")?;
    let known = |c: char| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.');
    (scheme.starts_with(|c: char| c.is_ascii_alphabetic()) && scheme.chars().all(known))
        .then_some((scheme, rest))
}

/// Невидимі знаки напрямку: з ними адреса на екрані читається не так, як її зрозуміє браузер.
const fn turns(c: char) -> bool {
    matches!(
        c,
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

/// `None` — браузер зрозумів би цю адресу не так, як ми, тож і довіряти хосту не можна.
fn parts(url: &str) -> Option<Parts<'_>> {
    let odd = |c: char| c.is_control() || c.is_whitespace() || c == '\\' || turns(c);
    if url.is_empty() || url.len() > URL_MAX || url.contains(odd) {
        return None;
    }
    let (scheme, rest) = scheme(url)?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, rest) = rest.split_at_checked(end)?;
    let rest = rest.split('#').next().unwrap_or_default();
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    // «t.me@evil.example» веде на evil.example.
    let named = authority.contains('@');
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = host.split_once(':').map_or(host, |(host, _)| host);
    // Лише латинські: «K» — знак кельвіна — став би звичайною «k», і чужа літера зникла б із очей.
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    (!host.is_empty()).then_some(Parts {
        scheme,
        named,
        host,
        path,
        query,
    })
}

fn under(host: &str, all: &[&str]) -> bool {
    let ends = |own: &&str| {
        host.strip_suffix(*own)
            .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
    };
    all.iter().any(ends)
}

/// Чи належить адреса Telegram: лише такі рекламі можна відкрити без питання.
pub(super) fn is_own(url: &str) -> bool {
    parts(url).is_some_and(|parts| {
        let web =
            parts.scheme.eq_ignore_ascii_case("https") || parts.scheme.eq_ignore_ascii_case("http");
        parts.scheme.eq_ignore_ascii_case("tg") || (web && under(&parts.host, &OWN_HOSTS))
    })
}

/// Куди саме веде адреса: це людина читає перед згодою. `None` — браузер зрозумів би її інакше.
pub(super) fn host(url: &str) -> Option<String> {
    let host = parts(url)?.host;
    (host.contains('.') && host.len() <= LINE_MAX).then_some(host)
}

/// Чи можна відкрити видиму в тексті адресу, не показуючи її ще раз. Хост не з латинських літер
/// буває схожим на чужий, а з іменем перед ним людина прочитає за хост саме ім'я: про такі питаємо
/// завжди (`AUDIT.md` S130).
pub(super) fn is_plain(url: &str) -> bool {
    parts(url).is_some_and(|parts| {
        !parts.named
            && parts.host.is_ascii()
            && !parts.host.split('.').any(|part| part.starts_with("xn--"))
    })
}

fn is_name(name: &str) -> bool {
    (4..=32).contains(&name.len())
        && name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn number(text: &str) -> Option<i32> {
    let digits = !text.is_empty() && text.bytes().all(|c| c.is_ascii_digit());
    digits
        .then(|| text.parse().ok())
        .flatten()
        .filter(|n| *n > 0)
}

fn value<'a>(query: &'a str, key: &str) -> Option<&'a str> {
    query.split('&').find_map(|pair| {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        (name == key).then_some(value)
    })
}

/// Параметр бота: інших символів у ньому не буває (`api/links`).
fn start(query: &str) -> Option<String> {
    let Some(param) = value(query, "start") else {
        return Some(String::new());
    };
    let known = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-');
    (param.len() <= 64 && param.chars().all(known)).then(|| param.to_owned())
}

/// Дії, яких ще не вміємо: відкрити замість них сам чат було б неправдою.
fn is_more(query: &str) -> bool {
    const MORE: [&str; 15] = [
        "startapp",
        "startgroup",
        "startchannel",
        "startattach",
        "attach",
        "admin",
        "videochat",
        "livestream",
        "voicechat",
        "game",
        "story",
        "boost",
        "direct",
        "gift",
        "album",
    ];
    MORE.iter().any(|key| value(query, key).is_some())
}

/// Ім'я й те, що за ним: `name`, `name/допис`, `name/тема/допис`.
fn named(name: &str, rest: &[&str], query: &str) -> Target {
    let thread = value(query, "thread").and_then(number).unwrap_or(0);
    let places = match rest {
        [] => Some((thread, 0)),
        [post] => number(post).map(|post| (thread, post)),
        [topic, post] => number(topic).zip(number(post)),
        _ => None,
    };
    match (places, start(query)) {
        (Some((topic, post)), Some(start)) if is_name(name) && !is_more(query) => Target::Name {
            name: name.to_owned(),
            topic,
            post,
            start,
        },
        _ => Target::Unsupported,
    }
}

fn private(channel: &str, rest: &[&str], query: &str) -> Target {
    let thread = value(query, "thread").and_then(number).unwrap_or(0);
    let places = match rest {
        [post] => number(post).map(|post| (thread, post)),
        [topic, post] => number(topic).zip(number(post)),
        _ => None,
    };
    let channel = channel.parse().ok().filter(|channel| *channel > 0);
    match channel.zip(places) {
        Some((channel, (topic, post))) => Target::Private {
            channel,
            topic,
            post,
        },
        None => Target::Unsupported,
    }
}

/// Запрошення. Телефон після «+» — теж посилання, але на людину, а не на чат.
fn invite(hash: &str) -> Target {
    let known = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-');
    let phone = hash.chars().all(|c| c.is_ascii_digit());
    if (1..=INVITE_MAX).contains(&hash.len()) && hash.chars().all(known) && !phone {
        Target::Invite(hash.to_owned())
    } else {
        Target::Unsupported
    }
}

fn web(parts: &Parts<'_>) -> Target {
    let mut path: Vec<&str> = parts
        .path
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    // «name.t.me» — те саме, що «t.me/name».
    if let Some((name, host)) = parts.host.split_once('.')
        && APP_HOSTS.contains(&host)
        && name != "www"
    {
        return named(name, &path, parts.query);
    }
    // Перегляд каналу в браузері.
    if path.first() == Some(&"s") && path.len() > 1 {
        path.remove(0);
    }
    match path.as_slice() {
        ["c", channel, rest @ ..] => private(channel, rest, parts.query),
        ["joinchat", hash] => invite(hash),
        [name] if name.starts_with('+') => invite(name.trim_start_matches('+')),
        [word, slug] if word.eq_ignore_ascii_case("addlist") => folder(slug),
        [name, rest @ ..] if !is_reserved(name) => named(name, rest, parts.query),
        _ => Target::Unsupported,
    }
}

/// Запрошення в папку (`api/links`).
fn folder(slug: &str) -> Target {
    let known = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-');
    if (1..=128).contains(&slug.len()) && slug.chars().all(known) {
        Target::Folder(slug.to_owned())
    } else {
        Target::Unsupported
    }
}

/// Слова, які схожі на імена, але ними не є (`api/links`).
fn is_reserved(name: &str) -> bool {
    const RESERVED: [&str; 24] = [
        "addstickers",
        "addemoji",
        "addtheme",
        "addlist",
        "addstyle",
        "joinchat",
        "share",
        "proxy",
        "socks",
        "login",
        "confirmphone",
        "setlanguage",
        "contact",
        "invoice",
        "giftcode",
        "boost",
        "call",
        "auction",
        "nft",
        "stargift",
        "newbot",
        "oauth",
        "path",
        "iv",
    ];
    RESERVED.iter().any(|word| name.eq_ignore_ascii_case(word))
}

fn app(parts: &Parts<'_>) -> Target {
    let get = |key| value(parts.query, key);
    match parts.host.as_str() {
        "resolve" => match (get("domain"), get("post"), get("appname")) {
            (Some(name), None, None) => named(name, &[], parts.query),
            (Some(name), Some(post), None) => named(name, &[post], parts.query),
            _ => Target::Unsupported,
        },
        "addlist" => get("slug").map_or(Target::Unsupported, folder),
        "privatepost" => match (get("channel"), get("post")) {
            (Some(channel), Some(post)) => private(channel, &[post], parts.query),
            _ => Target::Unsupported,
        },
        "join" => get("invite").map_or(Target::Unsupported, invite),
        _ => Target::Unsupported,
    }
}

pub(super) fn target(url: &str) -> Target {
    let url = url.trim();
    // Без схеми — сайт. Простішого `http` не вгадуємо: шифроване або нічого.
    let whole;
    let url = if scheme(url).is_some() {
        url
    } else {
        // «a@b.example» — пошта, а «mailto:» — справа не браузера.
        let host = url.split(['/', '?', '#']).next().unwrap_or_default();
        if host.contains('@') {
            return Target::Bad;
        }
        whole = format!("https://{url}");
        &whole
    };
    let Some(parts) = parts(url) else {
        return Target::Bad;
    };
    match parts.scheme.to_ascii_lowercase().as_str() {
        "http" | "https" if under(&parts.host, &APP_HOSTS) => web(&parts),
        "http" | "https" if parts.host.contains('.') => Target::Site(url.to_owned()),
        "tg" => app(&parts),
        _ => Target::Bad,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(name: &str, topic: i32, post: i32, start: &str) -> Target {
        Target::Name {
            name: name.into(),
            topic,
            post,
            start: start.into(),
        }
    }

    #[test]
    fn an_address_that_only_looks_right_is_never_plain() {
        for url in ["https://example.org/a?b=c", "http://example.org:80/"] {
            assert!(is_plain(url), "{url}");
        }
        for url in [
            "https://www.paypal.com@evil.example/login",
            "https://a:b@evil.example/",
            "https://ex\u{430}mple.org/",
            "https://ban\u{212A}.example/",
            "https://xn--exmple-4nf.org/",
        ] {
            assert!(!is_plain(url), "{url}");
        }
        // Знак напрямку показав би адресу навпаки: такої не відкриваємо зовсім.
        for turn in ['\u{202E}', '\u{2066}', '\u{200F}', '\u{061C}'] {
            let url = format!("https://evil.example/{turn}gro.elpmaxe");
            assert_eq!(target(&url), Target::Bad, "{turn:?}");
        }
    }

    #[test]
    fn telegram_links_open_here() {
        let cases = [
            ("https://t.me/some_channel", name("some_channel", 0, 0, "")),
            (
                "t.me/some_channel/12?single",
                name("some_channel", 0, 12, ""),
            ),
            (
                "https://t.me/s/some_channel/12",
                name("some_channel", 0, 12, ""),
            ),
            (
                "https://telegram.me/group_x/5/12",
                name("group_x", 5, 12, ""),
            ),
            (
                "https://t.me/group_x/12?thread=5",
                name("group_x", 5, 12, ""),
            ),
            (
                "https://some_channel.t.me/12",
                name("some_channel", 0, 12, ""),
            ),
            (
                "https://T.ME/some_bot?start=a-B_1",
                name("some_bot", 0, 0, "a-B_1"),
            ),
            (
                "tg://resolve?domain=some_bot&start=x",
                name("some_bot", 0, 0, "x"),
            ),
            (
                "tg://resolve?domain=group_x&post=12&thread=5",
                name("group_x", 5, 12, ""),
            ),
        ];
        for (url, wanted) in cases {
            assert_eq!(target(url), wanted, "{url}");
        }
        let post = Target::Private {
            channel: 123,
            topic: 0,
            post: 9,
        };
        assert_eq!(target("https://t.me/c/123/9"), post);
        assert_eq!(target("tg://privatepost?channel=123&post=9"), post);
        let folder = Target::Folder("aB-1_c".to_owned());
        assert_eq!(target("https://t.me/addlist/aB-1_c"), folder);
        assert_eq!(target("tg://addlist?slug=aB-1_c"), folder);
        for url in ["https://t.me/addlist/", "tg://addlist?slug=%D0%B0"] {
            assert_eq!(target(url), Target::Unsupported, "{url}");
        }
    }

    #[test]
    fn an_invitation_is_known_by_what_is_after_the_plus() {
        for url in [
            "https://t.me/+AbC_d-1",
            "t.me/joinchat/AbC_d-1",
            "https://telegram.me/+AbC_d-1?x=1",
            "tg://join?invite=AbC_d-1",
        ] {
            assert_eq!(target(url), Target::Invite("AbC_d-1".into()), "{url}");
        }
    }

    #[test]
    fn a_site_is_named_by_where_it_leads() {
        let host = |url| host(url).unwrap();
        assert_eq!(host("https://a@evil.example/telegram.org"), "evil.example");
        assert_eq!(host("https://Shop.Example:443/?x"), "shop.example");
        assert!(super::host("https://evil.example\\@t.me").is_none());
    }

    #[test]
    fn what_we_cannot_do_is_not_pretended() {
        for url in [
            "https://t.me/+380501234567",
            "https://t.me/+",
            "https://t.me/+AbC%2FdEf",
            "https://t.me/joinchat",
            "tg://join",
            "https://t.me/addstickers/Name",
            "https://t.me/proxy?server=a&port=1&secret=b",
            "https://t.me/some_bot?startgroup=x",
            "https://t.me/some_bot/app?startapp=1",
            "https://t.me/some_bot?start=%D0%B0",
            "https://t.me/c/123",
            "https://t.me/",
            "tg://proxy?server=a",
        ] {
            assert_eq!(target(url), Target::Unsupported, "{url}");
        }
    }

    #[test]
    fn a_site_is_the_one_the_browser_opens() {
        assert_eq!(
            target("example.org/a"),
            Target::Site("https://example.org/a".into())
        );
        let evil = "https://t.me@evil.example/x";
        assert_eq!(target(evil), Target::Site(evil.into()));
        assert!(!is_own(evil));
        // Браузер вважає «\» за «/»: для нас хост тут один, а для нього інший.
        for url in [
            "https://evil.example\\@t.me/x",
            "https://t.me /x",
            "javascript://t.me/%0aalert(1)",
            "file:///etc/passwd",
            "mailto:a@b.example",
            "https://localhost/x",
            "",
        ] {
            assert_eq!(target(url), Target::Bad, "{url}");
        }
    }

    #[test]
    fn only_telegram_is_opened_without_asking() {
        for url in [
            "https://telegram.org/faq",
            "https://t.me/x",
            "https://te.legra.ph/a",
            "https://telegra.ph/a",
            "https://promote.telegram.org",
            "https://fragment.com:443/x",
            "tg://resolve?domain=x",
        ] {
            assert!(is_own(url), "{url}");
        }
        for url in [
            "https://nottelegram.org",
            "https://telegram.org.evil.example",
            "https://evil.example/t.me",
            "https://evil.example?t.me",
            "ftp://t.me/x",
        ] {
            assert!(!is_own(url), "{url}");
        }
        assert!(is_plain("https://example.org/шлях"));
        // «а» тут кирилична.
        assert!(!is_plain("https://p\u{430}ypal.example"));
        assert!(!is_plain("https://xn--pypal-4ve.example"));
    }
}
