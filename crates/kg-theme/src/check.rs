//! Перевірки змісту: дизайн, який пройшов розбір, ще може сховати обов'язкове, не поміститись у
//! вікно чи злити текст із тлом (інваріант 14, `ARCHITECTURE.md` §9.2).
//!
//! Кожна умова показу перебирається в усіх поєднаннях, тож «рівно один і завжди видимий» — доведено,
//! а не вгадано. Розміри — оцінка знизу: точну ширину тексту знає лише Flutter.

use crate::NONE;
use crate::color::Color;
use crate::design::{Branch, Design, PROBLEMS_ENOUGH, Palette, What};
use crate::problem::Problem;
use crate::words::{
    self, CONTRASTS, Field, Grade, Grows, Height, PAINTS, Part, SCREENS, Screen, TEXTS, Vary,
    WIDGETS,
};

/// Текст, який стискається, менше за це вже не прочитати.
const TEXT_WIDTH: f64 = 36.0;
/// Рядок тексту до його розміру.
const LINE: f64 = 1.3;
/// Номер `stretch` серед значень `align`.
const STRETCH: i32 = 3;
/// Стан рядка «відкритий» у `Vary::Row`.
const ACTIVE: usize = 2;
/// Без розміру іконка й кнопка мають свій.
const ICON: f64 = 20.0;
const BUTTON: f64 = 40.0;

pub fn check(design: &Design, problems: &mut Vec<Problem>) {
    let mut checker = Checker { design, problems };
    for (theme, palette) in [("light", &design.light), ("dark", &design.dark)] {
        checker.pairs(theme, palette);
    }
    for (screen, tree) in SCREENS.iter().zip(&design.screens) {
        checker.screen(screen, tree);
    }
}

struct Checker<'a> {
    design: &'a Design,
    problems: &'a mut Vec<Problem>,
}

/// Одне поєднання умов: біт — номер у `Screen::flags`.
#[derive(Clone, Copy)]
struct State(usize);

impl State {
    const fn has(self, flag: usize) -> bool {
        self.0 >> flag & 1 == 1
    }

    fn shows(self, tree: &Branch) -> bool {
        tree.show_if.is_none_or(|flag| self.has(flag))
            && !tree.hide_if.is_some_and(|flag| self.has(flag))
    }

    /// `is_secret, not is_group` — лише умови, від яких щось залежить.
    fn name(self, screen: &Screen, used: usize) -> String {
        let flags = screen.flags.iter().enumerate();
        let named: Vec<_> = flags
            .filter(|(at, _)| used >> at & 1 == 1)
            .map(|(at, (key, _))| {
                if self.has(at) {
                    (*key).to_owned()
                } else {
                    format!("not {key}")
                }
            })
            .collect();
        if named.is_empty() {
            "always".to_owned()
        } else {
            named.join(", ")
        }
    }
}

/// Скільки місця займає вузол щонайменше.
#[derive(Clone, Copy, Default)]
struct Size {
    width: f64,
    height: f64,
}

/// Чи забирає вузол усе місце, яке дадуть: у рядку чи стовпці такому потрібна частка.
#[derive(Clone, Copy, Default)]
struct Greed {
    wide: bool,
    tall: bool,
}

impl Checker<'_> {
    fn error(&mut self, tree: &Branch, expected: &str, got: &str) {
        let problem = Problem::error(&tree.pointer, tree.line, expected, got);
        // Та сама помилка в іншому стані нічого не додає.
        if !self.problems.contains(&problem) {
            self.problems.push(problem);
        }
    }

    fn metric(&self, component: &str, key: &str) -> f64 {
        let at = words::metrics().position(|(c, prop)| c.key == component && prop.key == key);
        at.and_then(|at| self.design.metrics.get(at))
            .map_or(0.0, |cell| pixels(*cell))
    }

    fn screen(&mut self, screen: &'static Screen, tree: &Branch) {
        let greed = self.greed(screen, tree);
        if greed.tall && matches!(screen.height, Height::Free) {
            let expected = "a height that follows the content: no flex in the outer column";
            self.error(tree, expected, "a widget that takes all the height");
        }
        self.covered(screen, tree, false);

        let mut used = 0_usize;
        walk(tree, &mut |tree| {
            for flag in [tree.show_if, tree.hide_if].into_iter().flatten() {
                used |= 1 << flag;
            }
        });
        let states = 1_usize << screen.flags.len();
        for state in (0..states).filter(|state| state & !used == 0).map(State) {
            if self.problems.len() >= PROBLEMS_ENOUGH {
                return;
            }
            self.presence(screen, tree, state, used);
            self.fits(screen, tree, state, used);
        }

        for (theme, palette) in [("light", &self.design.light), ("dark", &self.design.dark)] {
            // Стани, які міняють кольори: рядок списку, чия бульбашка.
            let looks: &[(usize, usize)] = match screen.key {
                "chat_row" => &[(0, 0), (1, 0), (2, 0)],
                "bubble" => &[(0, 0), (0, 1)],
                _ => &[(0, 0)],
            };
            for look in looks {
                let light = Light {
                    theme,
                    palette,
                    look: *look,
                };
                let under = light.slot_named(screen.under);
                self.colors(screen, tree, &light, &[under]);
            }
        }
    }

    /// Обов'язкове видно рівно раз, решту — не більше: два поля вводу не мали б сенсу.
    fn presence(&mut self, screen: &'static Screen, tree: &Branch, state: State, used: usize) {
        let mut shown = Vec::new();
        visible(tree, state, &mut |tree| shown.push(tree));
        let when = || state.name(screen, used);
        for (at, part) in screen.parts.iter().enumerate() {
            let mut found = shown.iter().filter(|tree| tree.what == What::Part(at));
            let (first, second) = (found.next(), found.next());
            if let Some(second) = second {
                let expected = format!("one \"{}\" at a time", part.key);
                self.error(second, &expected, &format!("two ({})", when()));
            } else if first.is_none() && part.required {
                let expected = format!("\"{}\" always visible: {}", part.key, part.about);
                self.error(tree, &expected, &format!("none ({})", when()));
            }
        }
        for (at, field) in screen
            .fields
            .iter()
            .enumerate()
            .filter(|(_, field)| field.vital)
        {
            let at = i32::try_from(at).ok();
            if !shown.iter().any(|tree| tree.cell("text", "field") == at) {
                let expected = format!("a text with \"{}\" always visible", field.key);
                self.error(tree, &expected, &format!("none ({})", when()));
            }
        }
        for need in screen.needs {
            let at = screen.actions.iter().position(|(key, _)| key == need);
            let at = at.and_then(|at| i32::try_from(at).ok());
            if !shown.iter().any(|tree| tree.cell("button", "action") == at) {
                let expected = format!("a button with \"{need}\" always visible");
                self.error(tree, &expected, &format!("none ({})", when()));
            }
        }
    }

    /// Обов'язкове не лежить під іншим шаром.
    fn covered(&mut self, screen: &'static Screen, tree: &Branch, under: bool) {
        if under && let Some(name) = vital(screen, tree) {
            let expected = format!("{name} in the last child of the stack");
            self.error(tree, &expected, "another widget above it");
        }
        let last = tree.children.len().saturating_sub(1);
        for (at, child) in tree.children.iter().enumerate() {
            self.covered(screen, child, under || (tree.is("stack") && at < last));
        }
    }

    /// Вміщається в найвужче вікно й у висоту, яку сам дизайн і задав.
    fn fits(&mut self, screen: &'static Screen, tree: &Branch, state: State, used: usize) {
        let size = self.size(screen, tree, state);
        if screen.width > 0.0 && size.width > screen.width {
            let expected = format!("everything within {} px of width", screen.width);
            let got = format!(
                "at least {} ({})",
                size.width.ceil(),
                state.name(screen, used)
            );
            self.error(tree, &expected, &got);
        }
        if let Height::Metric(component, key) = screen.height {
            let height = self.metric(component, key);
            if size.height > height {
                let expected = format!("everything within {component}.{key} ({height} px)");
                let got = format!(
                    "at least {} ({})",
                    size.height.ceil(),
                    state.name(screen, used)
                );
                self.error(tree, &expected, &got);
            }
        }
    }

    fn size(&mut self, screen: &'static Screen, tree: &Branch, state: State) -> Size {
        if !state.shows(tree) {
            return Size::default();
        }
        if let What::Part(at) = tree.what {
            return screen
                .parts
                .get(at)
                .map_or_else(Size::default, |part| Size {
                    width: part.width,
                    height: part.height,
                });
        }
        let get = |widget: &str, key: &str| tree.cell(widget, key).map(pixels);
        let sizes: Vec<Size> = tree
            .children
            .iter()
            .filter(|child| state.shows(child))
            .map(|child| self.size(screen, child, state))
            .collect();
        let widest = sizes.iter().map(|size| size.width).fold(0.0, f64::max);
        let tallest = sizes.iter().map(|size| size.height).fold(0.0, f64::max);
        #[allow(clippy::cast_precision_loss)]
        let gaps = |gap: Option<f64>| gap.unwrap_or(0.0) * sizes.len().saturating_sub(1) as f64;
        if tree.is("row") {
            return Size {
                width: sizes.iter().map(|size| size.width).sum::<f64>() + gaps(get("row", "gap")),
                height: tallest,
            };
        }
        if tree.is("column") {
            let gaps = gaps(get("column", "gap"));
            return Size {
                width: widest,
                height: sizes.iter().map(|size| size.height).sum::<f64>() + gaps,
            };
        }
        if tree.is("pad") {
            let side = |key| get("pad", key).unwrap_or(0.0);
            return Size {
                width: widest + side("left") + side("right"),
                height: tallest + side("top") + side("bottom"),
            };
        }
        if tree.is("size") {
            let (width, height) = (get("size", "width"), get("size", "height"));
            let small = width.is_some_and(|width| width + 0.5 < widest)
                || height.is_some_and(|height| height + 0.5 < tallest);
            if small && inner(screen, tree) {
                let expected = format!("at least {} × {} px", widest.ceil(), tallest.ceil());
                self.error(tree, &expected, "less: something in it would be cut");
            }
            return Size {
                width: width.unwrap_or(widest),
                height: height.unwrap_or(tallest),
            };
        }
        if tree.is("text") {
            let role = tree
                .cell("text", "style")
                .and_then(|at| usize::try_from(at).ok());
            let size = role.and_then(|role| self.design.texts.get(role));
            let field = field_of(screen, tree);
            return Size {
                width: field.map_or(0.0, |_| TEXT_WIDTH),
                height: size.map_or(0.0, |(size, _)| pixels(*size) * LINE)
                    * get("text", "lines").unwrap_or(1.0),
            };
        }
        let square = |side: f64| Size {
            width: side,
            height: side,
        };
        if tree.is("icon") {
            return square(get("icon", "size").unwrap_or(ICON));
        }
        if tree.is("avatar") {
            return square(get("avatar", "size").unwrap_or(ICON));
        }
        if tree.is("button") || tree.is("image") {
            let side = |key| get("button", key).or_else(|| get("image", key));
            return Size {
                width: side("width").unwrap_or(BUTTON),
                height: side("height").unwrap_or(BUTTON),
            };
        }
        Size {
            width: widest,
            height: tallest,
        }
    }

    /// Хто забирає все місце, а частки не має, — той витіснив би сусідів за край.
    fn greed(&mut self, screen: &'static Screen, tree: &Branch) -> Greed {
        let greeds: Vec<Greed> = tree
            .children
            .iter()
            .map(|child| self.greed(screen, child))
            .collect();
        let any = Greed {
            wide: greeds.iter().any(|greed| greed.wide),
            tall: greeds.iter().any(|greed| greed.tall),
        };
        let (row, column) = (tree.is("row"), tree.is("column"));
        for (child, greed) in tree.children.iter().zip(&greeds) {
            if child.flex > 0 && !row && !column {
                self.error(child, "flex only inside a row or a column", "flex");
            }
            if child.flex == 0 && (row && greed.wide || column && greed.tall) {
                let expected = "\"flex\": 1 here, so that neighbours keep their place";
                self.error(child, expected, "a widget that takes all the space");
            }
        }
        let flexible = tree.children.iter().any(|child| child.flex > 0);
        let stretch = |widget| tree.cell(widget, "align") == Some(STRETCH);
        let across = stretch("row")
            || stretch("column")
            || tree.children.iter().any(|child| child.is("line"));
        match tree.what {
            What::Part(at) => {
                let grows = screen.parts.get(at).map_or(Grows::No, |part| part.grows);
                Greed {
                    wide: matches!(grows, Grows::Wide | Grows::Both),
                    tall: matches!(grows, Grows::Tall | Grows::Both),
                }
            }
            // Лінія й `stretch` ідуть упоперек до краю: без межі Flutter такого не розкладе.
            What::Widget(_) if row => Greed {
                wide: any.wide || flexible,
                tall: any.tall || across,
            },
            What::Widget(_) if column => Greed {
                wide: any.wide || across,
                tall: any.tall || flexible,
            },
            What::Widget(_) if tree.is("size") => Greed {
                wide: any.wide && tree.cell("size", "width").is_none(),
                tall: any.tall && tree.cell("size", "height").is_none(),
            },
            What::Widget(_) if tree.is("text") => Greed {
                wide: field_of(screen, tree).is_some_and(|field| field.long),
                tall: false,
            },
            What::Widget(_) => any,
        }
    }

    /// Кольори, якими малює сам Dart.
    fn pairs(&mut self, theme: &'static str, palette: &Palette) {
        for pair in CONTRASTS {
            for look in looks(pair.over).max(looks(pair.under)) {
                let light = Light {
                    theme,
                    palette,
                    look: *look,
                };
                self.contrast(
                    &light,
                    pair.over,
                    pair.grade,
                    &[light.slot_named(pair.under)],
                );
            }
        }
    }

    /// Кольори дерева: під кожним вузлом — те, що там справді може бути.
    fn colors(&mut self, screen: &Screen, tree: &Branch, light: &Light<'_>, under: &[Ground]) {
        if let What::Part(at) = tree.what {
            for (paint, grade) in screen.parts.get(at).map_or(&[][..], |part| part.paints) {
                self.contrast(light, paint, *grade, under);
            }
            return;
        }
        let paint = |widget| tree.cell(widget, "color").and_then(paint_key);
        if let Some(paint) = paint("text") {
            let vital = field_of(screen, tree).is_some_and(|field| field.vital);
            let grade = if vital { Grade::Text } else { Grade::Soft };
            self.contrast(light, paint, grade, under);
        }
        for widget in ["icon", "button"] {
            if let Some(paint) = paint(widget) {
                self.contrast(light, paint, Grade::Shape, under);
            }
        }
        let mut ground = self.ground(tree, light, under);
        for child in &tree.children {
            self.colors(screen, child, light, &ground);
            if tree.is("stack") {
                // Наступний шар лежить і на цьому, і повз нього.
                let mut painted = Vec::new();
                self.painted(child, light, under, &mut painted);
                ground.extend(painted);
            }
        }
    }

    /// Тло дітей вузла.
    fn ground(&self, tree: &Branch, light: &Light<'_>, under: &[Ground]) -> Vec<Ground> {
        let mut ground = under.to_vec();
        if let Some(ends) = self.image(tree, "surface", "image") {
            ground = ends.map(|color| Ground { color, slot: None }).to_vec();
        }
        if let Some(paint) = tree.cell("surface", "color").and_then(paint_key) {
            let top = light.slot_named(paint);
            for ground in &mut ground {
                *ground = Ground {
                    color: top.color.over(ground.color).color(),
                    slot: top.slot,
                };
            }
        }
        ground
    }

    /// Усе, чим вузол може закрити тло наступному шару.
    fn painted(&self, tree: &Branch, light: &Light<'_>, under: &[Ground], all: &mut Vec<Ground>) {
        let ground = self.ground(tree, light, under);
        if tree.is("surface") {
            all.extend(&ground);
        }
        if let Some(ends) = self.image(tree, "image", "name") {
            all.extend(ends.map(|color| Ground { color, slot: None }));
        }
        for child in &tree.children {
            self.painted(child, light, &ground, all);
        }
    }

    fn image(&self, tree: &Branch, widget: &str, key: &str) -> Option<[Color; 2]> {
        let at = usize::try_from(tree.cell(widget, key)?).ok()?;
        self.design.images.get(at).map(|image| image.ends)
    }

    fn contrast(&mut self, light: &Light<'_>, over: &str, grade: Grade, under: &[Ground]) {
        let top = light.slot_named(over);
        // Найгірше тло.
        let worst = under
            .iter()
            .map(|ground| {
                (
                    top.color
                        .over(ground.color)
                        .contrast(ground.color.over(ground.color)),
                    ground,
                )
            })
            .min_by(|(one, _), (two, _)| one.total_cmp(two));
        let Some((seen, ground)) = worst else {
            return;
        };
        // Відкритий рядок — уже виділений: зразок сам лишає там 2.9:1.
        let grade = match grade {
            Grade::Text if light.look.0 == ACTIVE => Grade::Soft,
            Grade::Mark if light.look.0 == ACTIVE => Grade::Shape,
            grade => grade,
        };
        let (least, good) = match grade {
            Grade::Text => (4.5, 4.5),
            Grade::Mark => (3.0, 3.0),
            Grade::Soft => (1.9, 4.5),
            Grade::Shape => (1.9, 3.0),
        };
        if seen >= good {
            return;
        }
        let line = |ground: &Ground| {
            ground
                .slot
                .and_then(|slot| light.palette.lines.get(slot).copied())
        };
        let (over_line, under_line) = (line(&top).unwrap_or(0), line(ground).unwrap_or(0));
        let warning = seen >= least;
        // Чого файл не міняв, те прийшло з основи: радити про нього нема кому.
        if warning && over_line == 0 && under_line == 0 {
            return;
        }
        let key = |ground: &Ground| {
            let slot = ground.slot.and_then(|slot| words::slot_keys().nth(slot));
            slot.unwrap_or_else(|| "the picture".to_owned())
        };
        let at = format!("/tokens/{}/{}", light.theme, key(&top));
        let expected = format!(
            "contrast at least {good}:1 with {} {}",
            key(ground),
            ground.color
        );
        let got = format!("{} with {:.2}:1", top.color, seen);
        let line = if over_line == 0 {
            under_line
        } else {
            over_line
        };
        let problem = if warning {
            Problem::warning(&at, line, &expected, &got)
        } else {
            Problem::error(&at, line, &expected, &got)
        };
        if !self.problems.contains(&problem) {
            self.problems.push(problem);
        }
    }
}

/// Колір, на якому лежить інший, і його роль.
#[derive(Clone, Copy)]
struct Ground {
    /// Непрозорий.
    color: Color,
    slot: Option<usize>,
}

/// Тема й стан, у яких дивимось на екран.
struct Light<'a> {
    theme: &'static str,
    palette: &'a Palette,
    /// Стан рядка списку й чия бульбашка.
    look: (usize, usize),
}

impl Light<'_> {
    fn slot_named(&self, paint: &str) -> Ground {
        let at = words::paint_at(paint).unwrap_or_default();
        let shift = match PAINTS.get(at).map(|paint| paint.vary) {
            Some(Vary::Row) => self.look.0,
            Some(Vary::Side) => self.look.1,
            _ => 0,
        };
        let slot = words::slot_of(at).saturating_add(shift);
        let color = self.palette.colors.get(slot).copied();
        Ground {
            color: color.unwrap_or(Color::BLACK),
            slot: Some(slot),
        }
    }
}

fn looks(paint: &str) -> &'static [(usize, usize)] {
    match words::paint_at(paint)
        .and_then(|at| PAINTS.get(at))
        .map(|paint| paint.vary)
    {
        Some(Vary::Row) => &[(0, 0), (1, 0), (2, 0)],
        Some(Vary::Side) => &[(0, 0), (0, 1)],
        _ => &[(0, 0)],
    }
}

fn paint_key(at: i32) -> Option<&'static str> {
    let at = usize::try_from(at).ok()?;
    PAINTS.get(at).map(|paint| paint.key)
}

fn field_of(screen: &Screen, tree: &Branch) -> Option<&'static Field> {
    let at = usize::try_from(tree.cell("text", "field")?).ok()?;
    screen.fields.get(at)
}

/// Назва обов'язкового, яке показує цей вузол.
fn vital(screen: &Screen, tree: &Branch) -> Option<String> {
    let part = |at: usize| screen.parts.get(at).filter(|part: &&Part| part.required);
    if let What::Part(at) = tree.what {
        return part(at).map(|part| format!("\"{}\"", part.key));
    }
    let action = tree
        .cell("button", "action")
        .and_then(|at| usize::try_from(at).ok());
    let action = action
        .and_then(|at| screen.actions.get(at))
        .map(|(key, _)| *key);
    if let Some(key) = action.filter(|key| screen.needs.contains(key)) {
        return Some(format!("the button with \"{key}\""));
    }
    let field = field_of(screen, tree).filter(|field| field.vital);
    field.map(|field| format!("the text with \"{}\"", field.key))
}

/// Чи є у вузлі щось обов'язкове.
fn inner(screen: &Screen, tree: &Branch) -> bool {
    vital(screen, tree).is_some() || tree.children.iter().any(|child| inner(screen, child))
}

fn walk<'a>(tree: &'a Branch, visit: &mut impl FnMut(&'a Branch)) {
    visit(tree);
    for child in &tree.children {
        walk(child, visit);
    }
}

fn visible<'a>(tree: &'a Branch, state: State, visit: &mut impl FnMut(&'a Branch)) {
    if state.shows(tree) {
        visit(tree);
        for child in &tree.children {
            visible(child, state, visit);
        }
    }
}

/// Число дизайну в пікселях.
fn pixels(cell: i32) -> f64 {
    if cell == NONE {
        0.0
    } else {
        f64::from(cell) / 100.0
    }
}

// Перебір станів — 2^n: більше прапорців означало б секунди на перевірку.
const _: () = {
    let mut at = 0;
    while at < SCREENS.len() {
        // Індекс — у межах: це час компіляції.
        #[allow(clippy::indexing_slicing)]
        let screen = &SCREENS[at];
        assert!(screen.flags.len() <= 10, "too many flags in a screen");
        at += 1;
    }
    assert!(!WIDGETS.is_empty() && !TEXTS.is_empty());
};
