//! Кольори екрана блокування (`ARCHITECTURE.md` §1.11).
//!
//! До пароля дизайну людини не прочитати, тож без її прохання тут стандартний. Захотіла свої
//! кольори — вони лежать на диску відкритими, і тому це **лише кольори** зі сталого переліку, в
//! записі сталої довжини: ні назви, ні картинок, ні розкладки. Файл міг підмінити будь-хто, хто
//! тримав диск у руках, тож перед показом — та сама перевірка, що й у дизайну: екран, на якому
//! поля пароля не видно, стає стандартним.

use crate::adapt::adapt;
use crate::check;
use crate::color::Color;
use crate::design::{Design, Palette, standard};
use crate::encode::encode;
use crate::words;

/// Чим малюється екран блокування. Перше — тло: його читає й ядро, щоб зафарбувати вікно, в якому
/// ще нікого (`kg_ipc::lock_ground`).
const ROLES: [&str; 26] = [
    "window_bg",
    "window_bg_over",
    "window_bg_ripple",
    "window_fg",
    "window_sub_fg",
    "window_bold_fg",
    "accent_bg",
    "accent_fg",
    "link_fg",
    "line",
    "good_fg",
    "danger_fg",
    "danger_bg_over",
    "button_bg",
    "button_bg_over",
    "button_fg",
    "button_light_bg_over",
    "icon_fg",
    "icon_fg_over",
    "disabled_fg",
    "input_line",
    "input_line_active",
    "placeholder_fg",
    "search_bg",
    "search_bg_active",
    "focus",
];

/// Перший байт запису.
const VERSION: u8 = 1;
/// Одна тема: кожен колір — альфа, червоний, зелений, синій.
const PALETTE: usize = 4 * ROLES.len();
/// Довжина запису: версія, світла тема, темна. Завжди одна.
pub const LOCK_LEN: usize = 1 + 2 * PALETTE;

/// Що світиться за гирею й написами: без контрасту з ними це стає просто тлом.
const GLOW: &str = "window_bg_over";
const OVER_GLOW: [(&str, f64); 3] = [
    ("window_bold_fg", 4.5),
    ("window_fg", 4.5),
    ("danger_fg", 3.0),
];
/// Тло поля пароля і те, що на ньому: у дизайні з ним звіряють лише підказку пошуку.
const FIELD: [&str; 2] = ["search_bg", "search_bg_active"];
const OVER_FIELD: [(&str, f64); 3] = [("window_fg", 4.5), ("link_fg", 3.0), ("window_sub_fg", 1.9)];

/// Кольори дизайну, який уже на екрані (`encode`), записом. `dark` — людина тримає одну тему попри
/// систему: вона й буде в обох місцях, бо її вибору до пароля теж не прочитати. Порожньо — вийшли б
/// самі стандартні або це не дизайн.
pub fn lock_colors(cells: &[i32], dark: Option<bool>) -> Vec<u8> {
    let record = |cells: &[i32], dark: Option<bool>| {
        // Спершу кольори світлої, за ними стільки ж темної.
        let theme = words::slot_keys().count();
        let mut bytes = Vec::with_capacity(LOCK_LEN);
        bytes.push(VERSION);
        for dark in [dark.unwrap_or(false), dark.unwrap_or(true)] {
            let palette = cells.get(if dark { theme } else { 0 }..)?;
            for role in ROLES {
                bytes.extend(palette.get(slot(role)?)?.to_be_bytes());
            }
        }
        Some(bytes)
    };
    let own = record(cells, dark);
    let plain = standard().and_then(|design| record(&encode(&design), None));
    own.filter(|own| Some(own) != plain.as_ref())
        .unwrap_or_default()
}

/// Стандартний дизайн у кольорах запису. `None` — це не запис або пароля з ним було б не видно.
pub fn lock_design(bytes: &[u8]) -> Option<Design> {
    let (version, bytes) = bytes.split_first()?;
    if *version != VERSION || bytes.len() != 2 * PALETTE {
        return None;
    }
    let mut design = standard()?;
    let (light, dark) = bytes.split_at_checked(PALETTE)?;
    for (palette, bytes) in [(&mut design.light, light), (&mut design.dark, dark)] {
        for (role, bytes) in ROLES.into_iter().zip(bytes.as_chunks::<4>().0) {
            paint(palette, role, Color(u32::from_be_bytes(*bytes)));
        }
        // У чатах поле лежить на шапці, а тут — на самому вікні.
        let ground = color(palette, "window_bg");
        paint(palette, "header_bg", ground);
        // Автора, чий вибір не можна чіпати, тут немає: дизайн він уже прийняв, а мета — читне.
        palette.named.fill(false);
    }
    let mut problems = Vec::new();
    adapt(&mut design, &mut problems);
    // Про змінене каже й `adapt`, але то лише поради.
    problems.clear();
    check::check(&design, &mut problems);
    if problems.iter().any(|problem| !problem.warning) {
        return None;
    }
    for palette in [&mut design.light, &mut design.dark] {
        let ground = color(palette, "window_bg");
        let glow = color(palette, GLOW).over(ground);
        let seen = |(role, least): (&str, f64)| {
            color(palette, role).over(glow.color()).contrast(glow) >= least
        };
        if !OVER_GLOW.into_iter().all(seen) {
            paint(palette, GLOW, ground);
        }
        for field in FIELD {
            let under = color(palette, field).over(ground);
            let seen = |(role, least): (&str, f64)| {
                color(palette, role).over(under.color()).contrast(under) >= least
            };
            if !OVER_FIELD.into_iter().all(seen) {
                paint(palette, field, ground);
                // Підказка читалась на полі, а не на вікні.
                let hint = color(palette, "window_sub_fg");
                paint(palette, "placeholder_fg", hint);
            }
        }
    }
    Some(design)
}

/// Місце ролі, що від стану не залежить. Усі тут є: це доводить тест.
fn slot(role: &str) -> Option<usize> {
    words::paint_at(role).map(words::slot_of)
}

fn color(palette: &Palette, role: &str) -> Color {
    let found = slot(role).and_then(|slot| palette.colors.get(slot));
    found.copied().unwrap_or(Color::BLACK)
}

fn paint(palette: &mut Palette, role: &str, color: Color) {
    if let Some(place) = slot(role).and_then(|slot| palette.colors.get_mut(slot)) {
        *place = color;
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, clippy::panic)]
mod tests {
    use super::*;
    use crate::{BUILT_IN, EXAMPLES, read};

    fn accepted() -> impl Iterator<Item = Design> {
        let files = BUILT_IN.iter().chain(EXAMPLES);
        files.map(|(name, text)| read(text).0.unwrap_or_else(|| panic!("{name}")))
    }

    fn all(design: &Design, role: &str) -> [Color; 2] {
        [&design.light, &design.dark].map(|palette| color(palette, role))
    }

    #[test]
    fn every_accepted_design_can_lend_its_colours() {
        for role in ROLES {
            assert!(slot(role).is_some(), "{role}");
        }
        for design in accepted() {
            for dark in [None, Some(false), Some(true)] {
                let bytes = lock_colors(&encode(&design), dark);
                if bytes.is_empty() {
                    // Самої лише розкладки екран блокування не бере: кольори ті самі.
                    let plain = standard().unwrap();
                    let same = |role| all(&design, role) == all(&plain, role);
                    assert!(dark.is_none() && ROLES.into_iter().all(same));
                    continue;
                }
                assert_eq!(bytes.len(), LOCK_LEN);
                let lock = lock_design(&bytes).unwrap_or_else(|| panic!("{}", design.name));
                let [light, night] = all(&design, "window_bg");
                let expected = match dark {
                    None => [light, night],
                    Some(false) => [light; 2],
                    Some(true) => [night; 2],
                };
                assert_eq!(all(&lock, "window_bg"), expected, "{}", design.name);
                // Лише кольори: усе інше — стандартне.
                let plain = standard().unwrap();
                assert_eq!((&lock.texts, &lock.metrics), (&plain.texts, &plain.metrics));
                assert!(lock.images.is_empty() && lock.name == plain.name);
            }
        }
    }

    /// У дизайні з полем звіряють лише підказку пошуку, а на екрані блокування в ньому — пароль.
    #[test]
    fn the_password_is_seen_in_its_field() {
        let mut design = standard().unwrap();
        let [black, white] = [Color::BLACK, Color(0xffff_ffff)];
        for field in FIELD {
            paint(&mut design.light, field, black);
        }
        paint(&mut design.light, "placeholder_fg", white);
        let lock = lock_design(&lock_colors(&encode(&design), None)).unwrap();
        for field in FIELD {
            let ground = all(&design, "window_bg")[0];
            assert_eq!(
                all(&lock, field),
                [ground, all(&design, field)[1]],
                "{field}"
            );
        }
        let [hint, _] = all(&lock, "placeholder_fg");
        assert_ne!(hint, white);
    }

    #[test]
    fn the_standard_colours_change_nothing() {
        let plain = standard().unwrap();
        for (dark, at) in [(false, 0), (true, 1)] {
            let lock = lock_design(&lock_colors(&encode(&plain), Some(dark))).unwrap();
            for role in ROLES {
                assert_eq!(all(&lock, role), [all(&plain, role)[at]; 2], "{role}");
            }
        }
        assert!(lock_colors(&[], None).is_empty());
    }

    #[test]
    fn a_strange_record_is_not_shown() {
        let good = lock_colors(&encode(&standard().unwrap()), Some(true));
        assert!(lock_design(&good).is_some());
        assert!(lock_design(&[]).is_none());
        assert!(lock_design(&good[1..]).is_none());
        assert!(lock_design(&[good.as_slice(), &[0]].concat()).is_none());
        let mut newer = good.clone();
        newer[0] = 2;
        assert!(lock_design(&newer).is_none());
        // Крізь тло було б видно невідомо що.
        let mut clear = good;
        clear[1] = 0x7f;
        assert!(lock_design(&clear).is_none());
    }

    #[test]
    fn the_password_is_seen_with_any_colours() {
        // Усе одного кольору: або розсунуто до читного, або відмова.
        for byte in [0, 0x40, 0x80, 0xc0, 0xff] {
            let mut bytes = vec![byte; LOCK_LEN];
            bytes[0] = VERSION;
            for color in bytes[1..].as_chunks_mut::<4>().0 {
                color[0] = 0xff;
            }
            let Some(design) = lock_design(&bytes) else {
                continue;
            };
            for palette in [&design.light, &design.dark] {
                let ground = color(palette, "window_bg");
                for (role, least) in OVER_GLOW {
                    let seen = color(palette, role).over(ground);
                    assert!(seen.contrast(ground.over(ground)) >= least, "{byte} {role}");
                }
            }
        }
        // Світло за гирею, у якому потонув би напис, гасне.
        let mut design = standard().unwrap();
        let text = color(&design.dark, "window_fg");
        paint(&mut design.dark, GLOW, text);
        let lock = lock_design(&lock_colors(&encode(&design), None)).unwrap();
        assert_eq!(color(&lock.dark, GLOW), color(&lock.dark, "window_bg"));
    }
}
