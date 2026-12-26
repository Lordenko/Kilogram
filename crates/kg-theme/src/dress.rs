//! Чат у темі чи шпалерах (`ARCHITECTURE.md` §1.20).
//!
//! Кольори теми й шпалер приходять від сервера, а то й від співрозмовника, тож вірити їм не більше,
//! ніж файлу дизайну (інваріант 14): беремо їх за основу, а все, що на них лежить, підсуваємо до
//! читного. Інакше співрозмовник сховав би час, позначки чи сам текст.

use crate::color::Color;
use crate::words::slot_keys;

/// Тло чату.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Back {
    /// Кольори, RGB: від жодного до чотирьох.
    pub colors: Vec<u32>,
    /// Сила візерунка від −100 до 100; від'ємна — світлий на темному, 0 — візерунка немає.
    pub depth: i32,
    /// Поверх лежить фото: під текстом може бути будь-що.
    pub photo: bool,
}

/// Текст, який мусить читатись, і решта: підписи, позначки, іконки.
const TEXT: f64 = 4.5;
const MARK: f64 = 3.0;
/// Наскільки видно тло реакції поверх бульбашки.
const HINT: u32 = 0x24;
/// Плашка дати над чатом.
const PILL: u32 = 0x7f;
/// Тло під світлим візерунком темніше за названий колір настільки.
const NIGHT: f64 = 0.82;

/// Кольори однієї теми (`words::slot_keys`) у чаті з таким акцентом, своєю бульбашкою й тлом.
/// `None` — це не палітра.
pub fn dress(
    colors: &[i32],
    accent: Option<u32>,
    bubble: &[u32],
    back: Option<&Back>,
) -> Option<Vec<i32>> {
    let keys: Vec<String> = slot_keys().collect();
    let colors: Vec<Color> = colors
        .iter()
        .map(|cell| Color(cell.cast_unsigned()))
        .collect();
    if keys.len() != colors.len() {
        return None;
    }
    let mut paints = Paints { keys, colors };
    if let Some(accent) = accent.map(solid) {
        paints.side("in", accent)?;
        let own = blend(bubble).unwrap_or_else(|| {
            let plain = paints.get("bubble_bg_in").unwrap_or(Color::WHITE);
            plain.towards(accent, 0.2)
        });
        paints.set("bubble_bg_out", own)?;
        let text = paints.get("bubble_text_out")?;
        let text = readable(text, &[own], TEXT);
        paints.set("bubble_text_out", text)?;
        let quiet = readable(text.towards(own, 0.4), &[own], MARK);
        paints.set("bubble_date_out", quiet)?;
        paints.set("bubble_state_out", quiet)?;
        let mono = readable(accent, &[own], TEXT);
        paints.set("bubble_mono_out", mono)?;
        paints.side("out", accent)?;
    }
    if let Some(back) = back {
        paints.hang(back)?;
    }
    Some(
        paints
            .colors
            .iter()
            .map(|color| color.0.cast_signed())
            .collect(),
    )
}

struct Paints {
    keys: Vec<String>,
    colors: Vec<Color>,
}

impl Paints {
    fn get(&self, key: &str) -> Option<Color> {
        let slot = self.keys.iter().position(|name| name == key)?;
        self.colors.get(slot).copied()
    }

    fn set(&mut self, key: &str, color: Color) -> Option<()> {
        let slot = self.keys.iter().position(|name| name == key)?;
        *self.colors.get_mut(slot)? = color;
        Some(())
    }

    /// Усе кольорове в бульбашці цього боку — з акценту.
    fn side(&mut self, side: &str, accent: Color) -> Option<()> {
        let ground = self.get(&format!("bubble_bg_{side}"))?;
        let word = readable(accent, &[ground], TEXT);
        let shape = readable(accent, &[ground], MARK);
        let icon = readable(ground, &[shape], MARK);
        let hint = Color(word.0 & 0x00ff_ffff | HINT << 24);
        let number = readable(word, &[hint.over(ground).color()], MARK);
        for (role, color) in [
            ("link", word),
            ("service", word),
            ("quote_line", shape),
            ("file_bg", shape),
            ("file_fg", icon),
            ("wave", ground.towards(shape, 0.35)),
            ("wave_active", shape),
            ("reaction_bg", hint),
            ("reaction_fg", number),
            ("reaction_mine_bg", shape),
            ("reaction_mine_fg", icon),
        ] {
            self.set(&format!("bubble_{role}_{side}"), color)?;
        }
        Some(())
    }

    /// Нове тло і все, що лежить просто на ньому.
    fn hang(&mut self, back: &Back) -> Option<()> {
        let night = back.depth < 0;
        let colors = back.colors.iter().map(|color| {
            let color = solid(*color);
            if night {
                color.towards(Color::BLACK, NIGHT)
            } else {
                color
            }
        });
        let colors: Vec<Color> = colors.take(BACKS.len()).collect();
        if !colors.is_empty() {
            // Менше кольорів, ніж місць, — ті самі по колу: скільки їх справді, знає той, хто малює.
            for (role, color) in BACKS.into_iter().zip(colors.iter().cycle()) {
                self.set(role, *color)?;
            }
        }
        let line = if night { Color::WHITE } else { Color::BLACK };
        let seen = back.depth.unsigned_abs().min(100).saturating_mul(255) / 100;
        self.set("chat_pattern", Color(line.0 & 0x00ff_ffff | seen << 24))?;

        let mut grounds = Vec::new();
        for role in BACKS {
            grounds.push(self.get(role)?);
        }
        let middle = blend(&grounds.iter().map(|color| color.0).collect::<Vec<_>>())?;
        let pill = middle.towards(Color::BLACK, 0.5);
        if back.photo {
            grounds.extend([Color::BLACK, Color::WHITE]);
        }
        for bar in ["service", "keyboard"] {
            self.set(
                &format!("{bar}_bg"),
                Color(pill.0 & 0x00ff_ffff | PILL << 24),
            )?;
            self.set(&format!("{bar}_fg"), Color::WHITE)?;
        }
        for bar in ["service", "keyboard", "unread_bar", "to_end"] {
            self.lift(&format!("{bar}_bg"), &format!("{bar}_fg"), &grounds)?;
        }
        Some(())
    }

    /// Плашка над чужим тлом густішає, доки напис на ній не читається над будь-яким із `grounds`.
    fn lift(&mut self, under: &str, over: &str, grounds: &[Color]) -> Option<()> {
        const STEPS: u32 = 16;
        let (plate, text) = (self.get(under)?, self.get(over)?);
        let full = Color(plate.0 | 0xff00_0000);
        let steps = (0..=STEPS).map(|step| plate.towards(full, share(step, STEPS)));
        let on = |plate: Color| {
            let seen = grounds
                .iter()
                .map(move |ground| plate.over(*ground).color());
            seen.collect::<Vec<_>>()
        };
        let found = steps
            .into_iter()
            .find(|plate| reads(text, &on(*plate), MARK));
        let plate = found.unwrap_or(full);
        self.set(under, plate)?;
        self.set(over, readable(text, &on(plate), MARK))
    }
}

const BACKS: [&str; 4] = ["chat_bg_1", "chat_bg_2", "chat_bg_3", "chat_bg_4"];

const fn solid(rgb: u32) -> Color {
    Color(rgb | 0xff00_0000)
}

fn share(step: u32, steps: u32) -> f64 {
    f64::from(step) / f64::from(steps)
}

/// Середній колір; `None` — жодного.
fn blend(colors: &[u32]) -> Option<Color> {
    let mut mixed = None;
    for (color, count) in colors.iter().map(|color| solid(*color)).zip(1_u32..) {
        mixed = Some(mixed.map_or(color, |mixed: Color| {
            mixed.towards(color, 1.0 / f64::from(count))
        }));
    }
    mixed
}

fn reads(color: Color, grounds: &[Color], least: f64) -> bool {
    grounds
        .iter()
        .all(|ground| color.over(*ground).contrast(ground.over(*ground)) >= least)
}

/// Найближчий до `from` колір, який видно на кожному з `grounds`: у бік білого чи чорного.
fn readable(from: Color, grounds: &[Color], least: f64) -> Color {
    const STEPS: u32 = 32;
    let ends = [Color::WHITE, Color::BLACK];
    let near = (0..=STEPS)
        .flat_map(|step| ends.map(|end| from.towards(end, share(step, STEPS))))
        .find(|color| reads(*color, grounds, least));
    near.unwrap_or_else(|| {
        let worst = |end: Color| {
            let seen = grounds
                .iter()
                .map(|ground| end.over(*ground).contrast(ground.over(*ground)));
            seen.fold(f64::INFINITY, f64::min)
        };
        if worst(Color::WHITE) >= worst(Color::BLACK) {
            Color::WHITE
        } else {
            Color::BLACK
        }
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use crate::design::standard;

    /// Пари, які в чаті мусять читатись: зверху, знизу, скільки.
    fn pairs() -> Vec<(String, String, f64)> {
        let mut all = Vec::new();
        for side in ["in", "out"] {
            let bubble = format!("bubble_bg_{side}");
            for (role, least) in [
                ("text", TEXT),
                ("link", TEXT),
                ("service", TEXT),
                ("mono", 1.9),
                ("date", 1.9),
                ("state", 1.9),
                ("quote_line", 1.9),
                ("file_bg", 1.9),
                ("wave_active", 1.9),
            ] {
                all.push((format!("bubble_{role}_{side}"), bubble.clone(), least));
            }
            for (over, under) in [
                ("file_fg", "file_bg"),
                ("reaction_mine_fg", "reaction_mine_bg"),
            ] {
                let name = |role| format!("bubble_{role}_{side}");
                all.push((name(over), name(under), 1.9));
            }
        }
        all
    }

    fn palettes() -> [Vec<i32>; 2] {
        let design = standard().unwrap();
        [design.light, design.dark]
            .map(|palette| palette.colors.iter().map(|c| c.0.cast_signed()).collect())
    }

    /// Хоч би що назвав співрозмовник, текст, час і позначки видно.
    #[test]
    fn whatever_the_colours_everything_reads() {
        let extremes = [
            0, 0xff_ffff, 0x80_8080, 0xff_0000, 0x00_ff00, 0x00_00ff, 0xff_ff00, 0x77_7777,
        ];
        for base in palettes() {
            for accent in extremes {
                for one in extremes {
                    let bubble = [one, accent, one];
                    let bubble = &bubble[..usize::from(one != 0) * 3];
                    for (depth, photo) in [(0, false), (100, false), (-50, false), (0, true)] {
                        let back = Back {
                            colors: vec![one, accent],
                            depth,
                            photo,
                        };
                        let all = dress(&base, Some(accent), bubble, Some(&back)).unwrap();
                        look(&all, &back, &format!("{accent:x} {one:x} {depth} {photo}"));
                    }
                }
            }
        }
    }

    fn look(cells: &[i32], back: &Back, about: &str) {
        let paints = Paints {
            keys: slot_keys().collect(),
            colors: cells.iter().map(|c| Color(c.cast_unsigned())).collect(),
        };
        let get = |key: &str| paints.get(key).unwrap();
        for (over, under, least) in pairs() {
            let ground = get(&under);
            assert!(ground.is_opaque());
            let seen = get(&over).over(ground).contrast(ground.over(ground));
            assert!(seen >= least, "{about}: {over} over {under}: {seen}");
        }
        let mut grounds = BACKS.map(get).to_vec();
        if back.photo {
            grounds.extend([Color::BLACK, Color::WHITE]);
        }
        for bar in ["service", "keyboard", "unread_bar", "to_end"] {
            let (under, over) = (get(&format!("{bar}_bg")), get(&format!("{bar}_fg")));
            for ground in &grounds {
                let plate = under.over(*ground).color();
                let seen = over.over(plate).contrast(plate.over(plate));
                assert!(seen >= 1.9, "{about}: {bar} over {ground}: {seen}");
            }
        }
    }

    #[test]
    fn nothing_worn_changes_nothing() {
        let [light, _] = palettes();
        assert_eq!(dress(&light, None, &[], None).unwrap(), light);
        assert!(dress(&light[1..], None, &[], None).is_none());
    }

    #[test]
    fn a_dark_pattern_lies_on_a_dark_ground() {
        let [_, dark] = palettes();
        let back = Back {
            colors: vec![0xff_ffff],
            depth: -40,
            photo: false,
        };
        let cells = dress(&dark, None, &[], Some(&back)).unwrap();
        let key = |key: &str| {
            let slot = slot_keys().position(|name| name == key).unwrap();
            cells[slot].cast_unsigned()
        };
        assert_eq!(key("chat_pattern"), 0x66ff_ffff);
        assert_eq!(key("chat_bg_1"), 0xff2e_2e2e);
        assert_eq!(key("chat_bg_1"), key("chat_bg_4"));
    }
}
