//! Кольори, яких файл не називав, на тлі, яке він змінив.
//!
//! Ролей — сотні, і нейронка називає не всі: решта приходить з основи, а на новому тлі буває й
//! невидима. Відмовляти через неназване марно (`AUDIT.md` D6), тож його підсунуто до читного, а
//! людині про це сказано. Назване автором не міняється ніколи: не читається — помилка. Гарантій це
//! не послаблює, бо перевірка йде після й бачить уже остаточні кольори.

use crate::check::{Fault, faults};
use crate::color::Color;
use crate::design::{Design, Palette};
use crate::problem::Problem;
use crate::words;

/// Зміна одного кольору може зачепити сусідні пари. Не вийшло за стільки кроків — буде помилка.
const PASSES: usize = 6;

pub fn adapt(design: &mut Design, problems: &mut Vec<Problem>) {
    for (theme, dark) in [("light", false), ("dark", true)] {
        let mut changed: Vec<(usize, Color, String)> = Vec::new();
        for _ in 0..PASSES {
            let mut touched = Vec::new();
            for fault in faults(design, dark) {
                let palette = colors(design, dark);
                // Текст уже міняли, а на іншому тлі він знову не читається: черга тла.
                let again = changed.iter().any(|(slot, ..)| *slot == fault.over);
                let found = if again {
                    ground(palette, &fault).or_else(|| text(palette, &fault))
                } else {
                    text(palette, &fault).or_else(|| ground(palette, &fault))
                };
                let Some((slot, color)) = found else {
                    continue;
                };
                // Одна зміна на крок: решту пар із цим кольором перевірить наступний.
                let Some(place) = palette
                    .colors
                    .get_mut(slot)
                    .filter(|_| !touched.contains(&slot))
                else {
                    continue;
                };
                if !changed.iter().any(|(old, ..)| *old == slot) {
                    changed.push((slot, *place, fault.pair));
                }
                *place = color;
                touched.push(slot);
            }
            if touched.is_empty() {
                break;
            }
        }
        // Не вийшло — помилка мусить назвати той колір, який є у файлі чи в основі.
        for fault in faults(design, dark) {
            let palette = colors(design, dark);
            changed.retain(|(slot, old, _)| {
                let part = *slot == fault.over || Some(*slot) == fault.ground.slot;
                if let Some(place) = palette.colors.get_mut(*slot).filter(|_| part) {
                    *place = *old;
                }
                !part
            });
        }
        let palette = colors(design, dark);
        for (slot, old, pair) in changed {
            let key = words::slot_keys().nth(slot).unwrap_or_default();
            let new = palette.colors.get(slot).copied().unwrap_or(old);
            problems.push(Problem::warning(
                &format!("/tokens/{theme}/{key}"),
                0,
                &format!("a readable colour: {pair}"),
                &format!("{old} from the base, changed to {new}"),
            ));
        }
    }
}

const fn colors(design: &mut Design, dark: bool) -> &mut Palette {
    if dark {
        &mut design.dark
    } else {
        &mut design.light
    }
}

/// Колір із основи: `None` — його назвав автор.
fn free(palette: &Palette, slot: usize) -> Option<Color> {
    let named = palette.named.get(slot).copied().unwrap_or(true);
    palette.colors.get(slot).copied().filter(|_| !named)
}

/// Інший колір того, що зверху.
fn text(palette: &Palette, fault: &Fault) -> Option<(usize, Color)> {
    let old = free(palette, fault.over)?;
    let found = readable(old, fault, |color| fault.ground.contrast(color))?;
    Some((fault.over, found))
}

/// Інше тло. Те, на якому лежить усе, не міняємо: з ним попливла б решта кольорів.
fn ground(palette: &Palette, fault: &Fault) -> Option<(usize, Color)> {
    let under = fault.ground.slot.filter(|slot| {
        let key = words::slot_keys().nth(*slot).unwrap_or_default();
        !words::SOLID.iter().any(|solid| key.starts_with(solid))
    })?;
    let ground = free(palette, under).filter(|color| color.is_opaque())?;
    let top = palette.colors.get(fault.over).copied()?;
    let found = readable(ground, fault, |color| {
        fault.ground.painted(color).contrast(top)
    })?;
    Some((under, found))
}

/// Найближчий до `from` колір, який видно: у бік білого чи чорного.
fn readable(from: Color, fault: &Fault, contrast: impl Fn(Color) -> f64) -> Option<Color> {
    const STEPS: u32 = 32;
    let ends = [Color::WHITE, Color::BLACK];
    let near = (1..=STEPS)
        .flat_map(|step| ends.map(|end| from.towards(end, f64::from(step) / f64::from(STEPS))))
        .find(|color| contrast(*color) >= fault.good);
    // На картинці доброго не буває, а терпиме є.
    near.or_else(|| {
        let best = ends
            .into_iter()
            .max_by(|one, two| contrast(*one).total_cmp(&contrast(*two)));
        best.filter(|color| contrast(*color) >= fault.least)
    })
}
