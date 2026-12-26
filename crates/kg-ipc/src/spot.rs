//! Точка на карті з того, що людина набрала чи вставила: координати або посилання карт.
//!
//! Де людина зараз, застосунок не питає ні в системи, ні в мережі: місце називає вона сама. Тож
//! розбір потрібен і екрану — показати, що саме зрозуміли, — і ядру.

use crate::is_on_earth;

/// Довшого не буває: посилання карт — до кількох сотень символів.
const SPOT_MAX: usize = 1024;
/// Чим карти називають точку в адресі.
const KEYS: [&str; 7] = [
    "q",
    "query",
    "ll",
    "center",
    "destination",
    "sll",
    "markers",
];

/// Градуси → мільйонні частки. Без дробового типу: «50.45» має лишитись саме 50.45.
fn degrees(text: &str) -> Option<i32> {
    let (minus, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let (whole, part) = digits.split_once('.').unwrap_or((digits, ""));
    let known = |text: &str| text.bytes().all(|c| c.is_ascii_digit());
    if whole.is_empty() || whole.len() > 3 || !known(whole) || !known(part) {
        return None;
    }
    let part: String = part.chars().chain("000000".chars()).take(6).collect();
    let all: i32 = whole.parse::<i32>().ok()?.checked_mul(1_000_000)?;
    let all = all.checked_add(part.parse().ok()?)?;
    if minus { all.checked_neg() } else { Some(all) }
}

/// Два числа поспіль: «50.45, 30.52», «50.45 30.52», «50.45/30.52».
fn pair(text: &str) -> Option<(i32, i32)> {
    let odd = |c: char| matches!(c, ',' | ';' | '/' | '|') || c.is_whitespace();
    let mut parts = text.split(odd).filter(|part| !part.is_empty());
    let spot = (degrees(parts.next()?)?, degrees(parts.next()?)?);
    is_on_earth(spot.0, spot.1).then_some(spot)
}

/// Те, що в адресі закодовано: кома й пробіл.
fn plain(text: &str) -> String {
    let text = text.replace("%2C", ",").replace("%2c", ",");
    text.replace("%20", " ").replace('+', " ")
}

fn after<'a>(text: &'a str, mark: &str) -> Option<&'a str> {
    text.split_once(mark).map(|(_, rest)| rest)
}

fn linked(url: &str) -> Option<(i32, i32)> {
    let (address, fragment) = url.split_once('#').unwrap_or((url, ""));
    let query = after(address, "?").unwrap_or_default();
    let value = |key: &str| {
        let mut all = query.split('&').filter_map(|part| part.split_once('='));
        all.find_map(|(name, value)| (name == key).then(|| plain(value)))
    };
    // Мітка точніша за те, на що дивиться карта, тож вона перша.
    if let (Some(lat), Some(long)) = (value("mlat"), value("mlon")) {
        return pair(&format!("{lat} {long}"));
    }
    if let Some((lat, long)) = after(address, "!3d").and_then(|rest| rest.split_once("!4d")) {
        let long = long.split(['!', '?', '/']).next().unwrap_or_default();
        return pair(&format!("{lat} {long}"));
    }
    if let Some(spot) = KEYS.iter().find_map(|key| pair(&value(key)?)) {
        return Some(spot);
    }
    if let Some(spot) = after(address, "/@").and_then(pair) {
        return Some(spot);
    }
    let map = after(fragment, "map=")?;
    pair(map.split_once('/')?.1.split('&').next()?)
}

/// Широта й довгота в мільйонних частках градуса; `None` — точки тут не видно. Дробове число — з
/// крапкою: «50,45, 30,52» читається двояко.
#[must_use]
pub fn read_spot(text: &str) -> Option<(i32, i32)> {
    let text = text.trim();
    if text.len() > SPOT_MAX {
        return None;
    }
    if let Some(rest) = text.strip_prefix("geo:") {
        return pair(rest.split([';', '?']).next()?);
    }
    if text.contains("://") {
        return linked(text);
    }
    // Крім двох чисел, нічого: «Київ 50.45 30.52» хай людина прочитає ще раз.
    let count = text.split([',', ';', ' ']).filter(|part| !part.is_empty());
    (count.count() == 2).then(|| pair(text)).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    const KYIV: Option<(i32, i32)> = Some((50_450_100, 30_523_400));

    #[test]
    fn a_place_is_read_from_numbers_and_from_links_of_maps() {
        for text in [
            "50.4501, 30.5234",
            " 50.4501 30.5234 ",
            "50.450100;30.523400",
            "geo:50.4501,30.5234?z=16",
            "geo:50.4501,30.5234;u=35",
            "https://www.google.com/maps/@50.4501,30.5234,15z",
            "https://www.google.com/maps/place/X/@1,2,17z/data=!3m1!4b1!4m6!8m2!3d50.4501!4d30.5234",
            "https://maps.google.com/?q=50.4501,30.5234",
            "https://www.google.com/maps/search/?api=1&query=50.4501%2C30.5234",
            "https://www.openstreetmap.org/?mlat=50.4501&mlon=30.5234#map=1/2/3",
            "https://www.openstreetmap.org/#map=16/50.4501/30.5234",
            "https://maps.apple.com/?ll=50.4501,30.5234&z=5",
        ] {
            assert_eq!(read_spot(text), KYIV, "{text}");
        }
        assert_eq!(read_spot("-33.9, +18.4"), Some((-33_900_000, 18_400_000)));
        assert_eq!(read_spot("-0.5, 0"), Some((-500_000, 0)));
        // Далі мільйонних точності немає ні в кого.
        assert_eq!(read_spot("1.23456789 2"), Some((1_234_567, 2_000_000)));
    }

    #[test]
    fn what_is_not_a_place_is_not_guessed() {
        for text in [
            "",
            "Київ",
            "Київ 50.45 30.52",
            "50.45",
            "50,45, 30,52",
            "91, 0",
            "0 181",
            "1e5 2",
            "--1 2",
            "1. 2 3",
            "https://maps.google.com/?q=Kyiv",
            "https://example.org/",
            "https://example.org/#map=",
            "geo:",
            "٥٠ 30",
        ] {
            assert_eq!(read_spot(text), None, "{text}");
        }
        assert_eq!(read_spot(&"1".repeat(5000)), None);
    }
}
