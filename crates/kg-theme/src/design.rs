//! Дизайн із файла: розбір за словником, накладання на основу, розв'язання кольорів.

use kg_media::Limits;

use crate::adapt::adapt;
use crate::color::Color;
use crate::json::{self, Node, Value};
use crate::near::nearest;
use crate::problem::{Problem, step};
use crate::words::{
    self, COMMON, COMPONENTS, Children, FONTS, Kind, PAINTS, Prop, SCREENS, Screen, TEXTS, Vary,
    WEIGHTS, WIDGETS,
};
use crate::{FILE_MAX, NONE, TEXT_MAX, base64, check};

/// Версія формату.
const VERSION: f64 = 1.0;
/// Вбудовані дизайни: назва для `base` і файл.
pub const BUILT_IN: &[(&str, &str)] = &[
    ("standard", include_str!("../designs/standard.json")),
    // Доступність (F113): WCAG тримає кожна пара, без жодного попередження.
    ("contrast", include_str!("../designs/contrast.json")),
];

const NAME_MAX: usize = 64;
/// Скільки помилок показуємо: більше не вміщається ні на екран, ні в запит до нейронки.
const PROBLEMS_MAX: usize = 40;
/// Після стількох далі не шукаємо: файл однаково писати заново, а ворожий забрав би хвилини.
pub const PROBLEMS_ENOUGH: usize = 400;
const DEPTH_MAX: usize = 16;
const NODES_SCREEN_MAX: usize = 200;
const NODES_MAX: usize = 1000;
pub(crate) const IMAGES_MAX: usize = 8;
const TEXT_SIZE_MAX: f64 = 28.0;

/// Зображення дизайну не більші за фото Telegram, і всі разом — не більші за одне таке: пікселі
/// кожного лежать у пам'яті вікна, доки дизайн діє.
pub(crate) const IMAGE: Limits = Limits {
    bytes: 730 << 10,
    side: 2560,
    pixels: 2560 * 2560,
};

/// Перевірений дизайн: далі його лише кодують і малюють.
#[derive(Clone, Debug)]
pub struct Design {
    pub name: String,
    pub light: Palette,
    pub dark: Palette,
    /// Номер у `FONTS`.
    pub font: usize,
    /// Розмір, помножений на 100, і насиченість — за `TEXTS`.
    pub texts: Vec<(i32, i32)>,
    /// За `words::metrics`; числа помножені на 100.
    pub metrics: Vec<i32>,
    pub images: Vec<Image>,
    /// За `SCREENS`.
    pub screens: Vec<Branch>,
}

/// Кольори однієї теми.
#[derive(Clone, Debug)]
pub struct Palette {
    pub colors: Vec<Color>,
    /// Рядок файла, де колір задано; 0 — узятий з основи.
    pub lines: Vec<u32>,
    /// Чи назвав цю саму роль файл: інакше колір — з основи чи з ролі, за якою вона йде.
    pub named: Vec<bool>,
}

/// Зображення: файл уже перевірено декодером.
#[derive(Clone, Debug)]
pub struct Image {
    pub name: String,
    pub bytes: Vec<u8>,
    /// Найтемніший і найсвітліший піксель: найгірші випадки для тексту поверх.
    pub ends: [Color; 2],
    /// Прозорих пікселів немає.
    pub opaque: bool,
}

/// Вузол дерева.
#[derive(Clone, Debug)]
pub struct Branch {
    pub what: What,
    /// Частка вільного місця, помножена на 100.
    pub flex: i32,
    /// Номери у `Screen::flags`.
    pub show_if: Option<usize>,
    pub hide_if: Option<usize>,
    /// За `Widget::props`; `NONE` — не задано.
    pub cells: Vec<i32>,
    pub children: Vec<Self>,
    pub pointer: String,
    pub line: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// Номер у `WIDGETS`.
    Widget(usize),
    /// Номер у `Screen::parts`.
    Part(usize),
}

impl Branch {
    /// Властивість віджета; `None` — не задана або віджет інший.
    pub fn cell(&self, widget: &str, key: &str) -> Option<i32> {
        let What::Widget(at) = self.what else {
            return None;
        };
        let widget = WIDGETS.get(at).filter(|found| found.key == widget)?;
        let at = widget.props.iter().position(|prop| prop.key == key)?;
        self.cells.get(at).copied().filter(|cell| *cell != NONE)
    }

    /// Рядки основи людина не писала й у своєму файлі не знайде.
    fn forget_lines(&mut self) {
        self.line = 0;
        for child in &mut self.children {
            child.forget_lines();
        }
    }

    pub fn is(&self, widget: &str) -> bool {
        matches!(self.what, What::Widget(at) if WIDGETS.get(at).is_some_and(|found| found.key == widget))
    }
}

/// Дизайн, із якого починається застосунок. `None` не буває: це доводить тест.
pub fn standard() -> Option<Design> {
    read(BUILT_IN.first()?.1).0
}

/// Вигляд екрана блокування: свій, щоб різниця з чатами була задумом, і один на всі профілі та
/// теми (`ARCHITECTURE.md` §1.11). Не в [`BUILT_IN`]: основою для чужого дизайну він не буває.
pub const LOCK: &str = include_str!("../designs/lock.json");

/// Він же, розібраний. `None` не буває: це доводить тест.
pub fn lock() -> Option<Design> {
    read(LOCK).0
}

/// Розбирає й перевіряє. Дизайн є лише тоді, коли серед проблем самі попередження.
pub fn read(text: &str) -> (Option<Design>, Vec<Problem>) {
    let mut reader = Reader::default();
    let design = reader
        .file(text)
        .map(|draft| draft.finish(&mut reader))
        .filter(|_| !reader.failed())
        .flatten();
    let design = design.map(|mut design| {
        adapt(&mut design, &mut reader.problems);
        check::check(&design, &mut reader.problems);
        design
    });
    let failed = reader.failed();
    let mut problems = reader.problems;
    // Помилки — наперед: за попередженнями їх не було б видно.
    problems.sort_by_key(|problem| problem.warning);
    if problems.len() > PROBLEMS_MAX {
        let more = problems.len().saturating_sub(PROBLEMS_MAX);
        problems.truncate(PROBLEMS_MAX);
        problems.push(Problem {
            warning: !failed,
            ..Problem::error("", 0, "fewer problems", &format!("{more} more"))
        });
    }
    (design.filter(|_| !failed), problems)
}

/// Колір, як його записано.
#[derive(Clone, Copy, Debug)]
enum Shade {
    Color(Color),
    /// Такий самий, як в іншої ролі.
    Same(usize),
}

/// Те, що назвав файл; решта — `None`.
#[derive(Clone, Default)]
struct Draft {
    name: String,
    /// Світла й темна: колір і рядок файла.
    themes: [Vec<Option<(Shade, u32)>>; 2],
    font: Option<usize>,
    texts: Vec<(Option<i32>, Option<i32>)>,
    metrics: Vec<Option<i32>>,
    images: Vec<Image>,
    screens: Vec<Option<Branch>>,
}

const THEMES: [&str; 2] = ["light", "dark"];

#[derive(Default)]
struct Reader {
    problems: Vec<Problem>,
    /// Вузлів у файлі.
    nodes: usize,
}

/// Де ми в дереві екрана.
#[derive(Clone, Copy)]
struct Place<'a> {
    screen: &'static Screen,
    images: &'a [Image],
    depth: usize,
}

impl Reader {
    fn failed(&self) -> bool {
        self.problems.iter().any(|problem| !problem.warning)
    }

    fn add(&mut self, problem: Problem) {
        if self.problems.len() < PROBLEMS_ENOUGH {
            self.problems.push(problem);
        }
    }

    fn wrong(&mut self, at: &str, node: &Node, expected: &str) {
        let problem = Problem::error(at, node.line, expected, &node.seen());
        self.add(problem);
    }

    /// Невідома назва: з підказкою, якщо схожа є.
    fn unknown<'a>(
        &mut self,
        at: &str,
        line: u32,
        what: &str,
        word: &str,
        known: impl Iterator<Item = &'a str> + Clone,
    ) {
        /// Довший перелік не читають: він є в наборі для нейронки.
        const LISTED: usize = 16;
        if self.problems.len() >= PROBLEMS_ENOUGH {
            return;
        }
        let expected = match nearest(word, known.clone()) {
            Some(near) => format!("{what}; did you mean \"{near}\"?"),
            None if known.clone().count() <= LISTED => {
                format!("{what}: {}", known.collect::<Vec<_>>().join(", "))
            }
            None => what.to_owned(),
        };
        let got = format!("\"{}\"", json::shorten(word));
        self.problems
            .push(Problem::error(at, line, &expected, &got));
    }

    fn map<'a>(&mut self, at: &str, node: &'a Node) -> &'a [(String, Node)] {
        if let Value::Map(entries) = &node.value {
            entries
        } else {
            self.wrong(at, node, "an object");
            &[]
        }
    }

    fn text<'a>(&mut self, at: &str, node: &'a Node, expected: &str) -> Option<&'a str> {
        if let Value::Text(text) = &node.value {
            Some(text)
        } else {
            self.wrong(at, node, expected);
            None
        }
    }

    /// Число в межах, помножене на 100.
    fn number(&mut self, at: &str, node: &Node, min: f64, max: f64) -> Option<i32> {
        match node.value {
            Value::Number(number) if (min..=max).contains(&number) => {
                // Межі словника — сотні: у `i32` вміщається з запасом.
                #[allow(clippy::cast_possible_truncation)]
                Some((number * 100.0).round() as i32)
            }
            _ => {
                self.wrong(at, node, &format!("a number from {min} to {max}"));
                None
            }
        }
    }

    /// Назва з переліку: її номер.
    fn choice<'a>(
        &mut self,
        at: &str,
        node: &Node,
        what: &str,
        known: impl Iterator<Item = &'a str> + Clone,
    ) -> Option<usize> {
        let word = self.text(at, node, what)?;
        let found = known.clone().position(|name| name == word);
        if found.is_none() {
            self.unknown(at, node.line, what, word, known);
        }
        found
    }

    fn file(&mut self, text: &str) -> Option<Draft> {
        if text.len() > FILE_MAX {
            let expected = format!("a file up to {} KiB", FILE_MAX >> 10);
            let problem = Problem::error("", 0, &expected, &format!("{} bytes", text.len()));
            self.add(problem);
            return None;
        }
        let root = match json::parse(text) {
            Ok(root) => root,
            Err(problem) => {
                self.add(problem);
                return None;
            }
        };
        self.version(&root)?;
        let mut draft = match root.get("base") {
            // Без основи — лише вбудовані: у них є все.
            None if BUILT_IN.iter().any(|(_, built)| *built == text) => Draft::empty(),
            None => self.base(BUILT_IN.first()?.1)?,
            Some(node) => {
                let names = BUILT_IN.iter().map(|(name, _)| *name);
                let at = self.choice("/base", node, "a built-in design", names)?;
                self.base(BUILT_IN.get(at)?.1)?
            }
        };
        for (key, node) in self.map("", &root) {
            if !SECTIONS.contains(&key.as_str()) {
                let at = step("", key);
                self.unknown(&at, node.line, "a section", key, SECTIONS.into_iter());
            }
        }
        self.name(&root, &mut draft);
        // Зображення — раніше за тих, хто на них посилається.
        if let Some(node) = root.get("images") {
            let spent = self.images(node, &mut draft);
            if text.len().saturating_sub(spent) > TEXT_MAX {
                self.too_long(text.len().saturating_sub(spent));
            }
        } else if text.len() > TEXT_MAX {
            self.too_long(text.len());
        }
        if let Some(node) = root.get("tokens") {
            self.tokens(node, &mut draft);
        }
        if let Some(node) = root.get("components") {
            self.components(node, &mut draft);
        }
        if let Some(node) = root.get("screens") {
            self.screens(node, &mut draft);
        }
        Some(draft)
    }

    fn too_long(&mut self, bytes: usize) {
        let expected = format!("a file up to {} KiB without images", TEXT_MAX >> 10);
        let problem = Problem::error("", 0, &expected, &format!("{bytes} bytes"));
        self.add(problem);
    }

    fn version(&mut self, root: &Node) -> Option<()> {
        let at = "/kilogram_design";
        match root.get("kilogram_design") {
            Some(node) if node.value == Value::Number(VERSION) => return Some(()),
            // Новіший формат читати навмання не беремось: зникле без сліду гірше за відмову.
            Some(node) => self.wrong(at, node, "format version 1"),
            None if matches!(root.value, Value::Map(_)) => {
                let problem = Problem::error(at, root.line, "format version 1", "nothing");
                self.add(problem);
            }
            None => self.wrong("", root, "an object with \"kilogram_design\": 1"),
        }
        None
    }

    fn base(&mut self, text: &str) -> Option<Draft> {
        let mut draft = Self::default().file(text)?;
        for (_, line) in draft.themes.iter_mut().flatten().flatten() {
            *line = 0;
        }
        for tree in draft.screens.iter_mut().flatten() {
            tree.forget_lines();
        }
        draft.name.clear();
        Some(draft)
    }

    fn name(&mut self, root: &Node, draft: &mut Draft) {
        let at = "/name";
        let expected = format!("a name up to {NAME_MAX} characters, without invisible ones");
        let Some(node) = root.get("name") else {
            let problem = Problem::error(at, root.line, &expected, "nothing");
            self.add(problem);
            return;
        };
        let Some(name) = self.text(at, node, &expected) else {
            return;
        };
        let name = name.trim();
        if name.is_empty() || name.chars().count() > NAME_MAX || name.chars().any(json::is_hidden) {
            self.wrong(at, node, &expected);
        } else {
            name.clone_into(&mut draft.name);
        }
    }

    /// Повертає, скільки байтів файла зайняли зображення.
    fn images(&mut self, node: &Node, draft: &mut Draft) -> usize {
        let mut spent = 0_usize;
        let mut left = IMAGE;
        for (name, node) in self.map("/images", node) {
            let at = step("/images", name);
            if draft.images.len() >= IMAGES_MAX {
                self.wrong(&at, node, &format!("at most {IMAGES_MAX} images"));
                break;
            }
            let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_';
            if name.is_empty() || name.len() > NAME_MAX || !name.chars().all(plain) {
                self.wrong(&at, node, "a name of a-z, 0-9 and _");
                continue;
            }
            let expected = "a PNG or JPEG as base64";
            let Some(text) = self.text(&at, node, expected) else {
                continue;
            };
            spent = spent.saturating_add(text.len());
            let body = text
                .strip_prefix("data:")
                .and_then(|text| text.split_once(";base64,"))
                .map_or(text, |(_, body)| body);
            let Some(file) = base64::decode(body) else {
                self.wrong(&at, node, expected);
                continue;
            };
            let Some(bytes) = left.bytes.checked_sub(file.len()) else {
                let expected = format!("images up to {} KiB together", IMAGE.bytes >> 10);
                self.wrong(&at, node, &expected);
                break;
            };
            left.bytes = bytes;
            match kg_media::decode(
                &file,
                &Limits {
                    bytes: IMAGE.bytes,
                    ..left
                },
            ) {
                Ok(picture) => {
                    let (width, height) = (picture.width().into(), picture.height().into());
                    let pixels = u64::saturating_mul(width, height);
                    left.pixels = left.pixels.saturating_sub(pixels);
                    draft.images.push(Image {
                        name: name.clone(),
                        ends: ends(picture.rgba()),
                        opaque: picture
                            .rgba()
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .all(|p| p[3] == 0xff),
                        bytes: file,
                    });
                }
                Err(error) => {
                    let expected = format!(
                        "a PNG or JPEG up to {0} px, all together up to {0} by {0}",
                        IMAGE.side
                    );
                    let problem = Problem::error(&at, node.line, &expected, &error.to_string());
                    self.add(problem);
                }
            }
        }
        spent
    }

    fn tokens(&mut self, node: &Node, draft: &mut Draft) {
        const KEYS: [&str; 4] = ["light", "dark", "font", "text"];
        let keys: Vec<String> = words::slot_keys().collect();
        for (key, node) in self.map("/tokens", node) {
            let at = step("/tokens", key);
            match key.as_str() {
                "light" => self.palette(&at, node, &keys, &mut draft.themes[0]),
                "dark" => self.palette(&at, node, &keys, &mut draft.themes[1]),
                "font" => {
                    let names = FONTS.iter().map(|(name, _)| *name);
                    let font = self.choice(&at, node, "a font", names);
                    draft.font = font.or(draft.font);
                }
                "text" => self.texts(&at, node, draft),
                _ => self.unknown(&at, node.line, "a group of tokens", key, KEYS.into_iter()),
            }
        }
    }

    fn palette(
        &mut self,
        at: &str,
        node: &Node,
        keys: &[String],
        theme: &mut [Option<(Shade, u32)>],
    ) {
        for (key, node) in self.map(at, node) {
            let at = step(at, key);
            let Some(slot) = keys.iter().position(|name| name == key) else {
                // Роль без кінцівки — найчастіша помилка: у дереві її пишуть саме так.
                let vary = words::paint_at(key).and_then(|paint| PAINTS.get(paint));
                if let Some(paint) = vary.filter(|paint| paint.vary == Vary::Side) {
                    let expected = format!("{0}_in and {0}_out", paint.key);
                    let got = format!("\"{key}\"");
                    self.problems
                        .push(Problem::error(&at, node.line, &expected, &got));
                } else {
                    // Не помилка: решті дизайну вигадана роль не заважає, а в новішій версії вона
                    // могла й бути.
                    let near = nearest(key, keys.iter().map(String::as_str));
                    let hint =
                        near.map_or_else(String::new, |near| format!("; did you mean \"{near}\"?"));
                    self.add(Problem::warning(
                        &at,
                        node.line,
                        &format!("a colour role{hint}"),
                        &format!("\"{}\", ignored", json::shorten(key)),
                    ));
                }
                continue;
            };
            let expected = "#RRGGBB, #RRGGBBAA or a colour role";
            let Some(text) = self.text(&at, node, expected) else {
                continue;
            };
            let shade = if text.starts_with('#') {
                Color::read(text).map(Shade::Color)
            } else {
                keys.iter().position(|name| name == text).map(Shade::Same)
            };
            match (shade, theme.get_mut(slot)) {
                (Some(shade), Some(place)) => *place = Some((shade, node.line)),
                _ if text.starts_with('#') => self.wrong(&at, node, expected),
                _ => {
                    let known = keys.iter().map(String::as_str);
                    self.unknown(&at, node.line, expected, text, known);
                }
            }
        }
    }

    fn texts(&mut self, at: &str, node: &Node, draft: &mut Draft) {
        for (key, node) in self.map(at, node) {
            let at = step(at, key);
            let Some(role) = words::text_at(key) else {
                let known = TEXTS.iter().map(|role| role.key);
                self.unknown(&at, node.line, "a text role", key, known);
                continue;
            };
            for (key, node) in self.map(&at, node) {
                let at = step(&at, key);
                let min = TEXTS.get(role).map_or(0.0, |role| role.min);
                let (size, weight) = match key.as_str() {
                    "size" => (self.number(&at, node, min, TEXT_SIZE_MAX), None),
                    "weight" => {
                        let names = WEIGHTS.iter().map(|(name, _)| *name);
                        let weight = self.choice(&at, node, "a weight", names);
                        let weight = weight.and_then(|weight| WEIGHTS.get(weight));
                        (None, weight.map(|(_, weight)| *weight))
                    }
                    _ => {
                        let known = ["size", "weight"].into_iter();
                        self.unknown(&at, node.line, "a property", key, known);
                        continue;
                    }
                };
                if let Some(style) = draft.texts.get_mut(role) {
                    style.0 = size.or(style.0);
                    style.1 = weight.or(style.1);
                }
            }
        }
    }

    fn components(&mut self, node: &Node, draft: &mut Draft) {
        let at = "/components";
        for (name, node) in self.map(at, node) {
            let at = step(at, name);
            let Some(component) = COMPONENTS.iter().find(|component| component.key == name) else {
                let known = COMPONENTS.iter().map(|component| component.key);
                self.unknown(&at, node.line, "a component", name, known);
                continue;
            };
            for (key, node) in self.map(&at, node) {
                let at = step(&at, key);
                let place = words::metrics()
                    .position(|(owner, prop)| owner.key == component.key && prop.key == key);
                let Some(place) = place else {
                    let known = component.props.iter().map(|prop| prop.key);
                    self.unknown(&at, node.line, "a property", key, known);
                    continue;
                };
                let Some((_, prop)) = words::metrics().nth(place) else {
                    continue;
                };
                let cell = self.cell(&at, node, prop, None, &draft.images);
                if let (Some(cell), Some(metric)) = (cell, draft.metrics.get_mut(place)) {
                    *metric = Some(cell);
                }
            }
        }
    }

    /// Значення властивості одним числом.
    fn cell(
        &mut self,
        at: &str,
        node: &Node,
        prop: &Prop,
        screen: Option<&'static Screen>,
        images: &[Image],
    ) -> Option<i32> {
        let found = match prop.kind {
            Kind::Number(min, max) => return self.number(at, node, min, max),
            Kind::Flag => match node.value {
                Value::Bool(flag) => Some(usize::from(flag)),
                _ => {
                    self.wrong(at, node, "true or false");
                    None
                }
            },
            Kind::Choice(names) => self.choice(at, node, "a value", names.iter().copied()),
            Kind::Paint => {
                let known = PAINTS.iter().map(|paint| paint.key);
                self.choice(at, node, "a colour role", known)
            }
            Kind::Text => {
                let known = TEXTS.iter().map(|role| role.key);
                self.choice(at, node, "a text role", known)
            }
            Kind::Icon => {
                if let Value::Text(name) = &node.value
                    && words::SIGNS.contains(&name.as_str())
                {
                    let expected = "another icon: only the application itself draws this one";
                    self.wrong(at, node, expected);
                    return None;
                }
                let known = words::free_icons();
                let free = self.choice(at, node, "an icon", known.clone())?;
                known.clone().nth(free).and_then(words::icon_at)
            }
            Kind::Image => {
                let known = images.iter().map(|image| image.name.as_str());
                self.choice(at, node, "a name from `images`", known)
            }
            Kind::Field => {
                let known = screen?.fields.iter().map(|field| field.key);
                self.choice(at, node, "a field of this screen", known)
            }
            Kind::Condition => {
                let known = screen?.flags.iter().map(|(key, _)| *key);
                self.choice(at, node, "a condition of this screen", known)
            }
            Kind::Action => {
                let known = screen?.actions.iter().map(|(key, _)| *key);
                self.choice(at, node, "an action of this screen", known)
            }
        };
        found.and_then(|found| i32::try_from(found).ok())
    }

    fn screens(&mut self, node: &Node, draft: &mut Draft) {
        let at = "/screens";
        for (key, node) in self.map(at, node) {
            let at = step(at, key);
            let Some(place) = words::screen_at(key) else {
                let known = SCREENS.iter().map(|screen| screen.key);
                self.unknown(&at, node.line, "a screen", key, known);
                continue;
            };
            let Some(screen) = SCREENS.get(place) else {
                continue;
            };
            let before = self.nodes;
            let place_in = Place {
                screen,
                images: &draft.images,
                depth: 1,
            };
            let tree = self.branch(&at, node, place_in);
            let nodes = self.nodes.saturating_sub(before);
            if nodes > NODES_SCREEN_MAX || self.nodes > NODES_MAX {
                let expected =
                    format!("at most {NODES_SCREEN_MAX} widgets here and {NODES_MAX} in all");
                let got = format!("{nodes} and {}", self.nodes);
                self.problems
                    .push(Problem::error(&at, node.line, &expected, &got));
            }
            if let (Some(tree), Some(place)) = (tree, draft.screens.get_mut(place)) {
                *place = Some(tree);
            }
        }
    }

    fn branch(&mut self, at: &str, node: &Node, place: Place<'_>) -> Option<Branch> {
        self.nodes = self.nodes.saturating_add(1);
        if place.depth > DEPTH_MAX {
            self.wrong(at, node, &format!("at most {DEPTH_MAX} nested widgets"));
            return None;
        }
        let entries = self.map(at, node);
        let Some(kind) = node.get("type") else {
            if matches!(node.value, Value::Map(_)) {
                let problem = Problem::error(at, node.line, "a widget with \"type\"", "no type");
                self.add(problem);
            }
            return None;
        };
        let parts = place.screen.parts.iter().map(|part| part.key);
        let known = WIDGETS.iter().map(|widget| widget.key).chain(parts);
        let kind = self.choice(&step(at, "type"), kind, "a widget of this screen", known)?;
        let widget = WIDGETS.get(kind);
        let what = widget.map_or_else(
            || What::Part(kind.saturating_sub(WIDGETS.len())),
            |_| What::Widget(kind),
        );
        let (props, children) = widget.map_or((&[][..], Children::None), |widget| {
            (widget.props, widget.children)
        });
        let mut branch = Branch {
            what,
            flex: 0,
            show_if: None,
            hide_if: None,
            cells: vec![NONE; props.len()],
            children: Vec::new(),
            pointer: at.to_owned(),
            line: node.line,
        };
        for (key, node) in entries {
            let at = step(at, key);
            if key == "type" {
                continue;
            }
            if let Some(slot) = props.iter().position(|prop| prop.key == key) {
                let prop = props.get(slot)?;
                let cell = self.cell(&at, node, prop, Some(place.screen), place.images);
                if let (Some(cell), Some(place)) = (cell, branch.cells.get_mut(slot)) {
                    *place = cell;
                }
            } else if let Some(prop) = COMMON.iter().find(|prop| prop.key == key) {
                let cell = self.cell(&at, node, prop, Some(place.screen), place.images);
                let flag = cell.and_then(|cell| usize::try_from(cell).ok());
                match key.as_str() {
                    "show_if" => branch.show_if = flag,
                    "hide_if" => branch.hide_if = flag,
                    _ => branch.flex = cell.unwrap_or_default(),
                }
            } else if key == "child" && children == Children::One {
                let child = self.branch(&at, node, place.deeper());
                branch.children.extend(child);
            } else if key == "children" && children == Children::Many {
                if let Value::List(items) = &node.value {
                    for (index, item) in items.iter().enumerate() {
                        let at = step(&at, &index.to_string());
                        let child = self.branch(&at, item, place.deeper());
                        branch.children.extend(child);
                    }
                } else {
                    self.wrong(&at, node, "a list of widgets");
                }
            } else {
                let inside = match children {
                    Children::None => None,
                    Children::One => Some("child"),
                    Children::Many => Some("children"),
                };
                let known = props
                    .iter()
                    .chain(COMMON)
                    .map(|prop| prop.key)
                    .chain(inside);
                self.unknown(&at, node.line, "a property of this widget", key, known);
            }
        }
        for prop in props.iter().filter(|prop| prop.needed) {
            if node.get(prop.key).is_none() {
                let expected = format!("\"{}\": {}", prop.key, prop.about);
                self.problems
                    .push(Problem::error(at, node.line, &expected, "nothing"));
            }
        }
        // Порожній рядок чи стовпець нічого не псує, а обгортка без дитини — забутий віджет.
        if children == Children::One && node.get("child").is_none() {
            self.add(Problem::error(
                at,
                node.line,
                "\"child\": a widget",
                "nothing",
            ));
        }
        Some(branch)
    }
}

const SECTIONS: [&str; 7] = [
    "kilogram_design",
    "name",
    "base",
    "tokens",
    "components",
    "images",
    "screens",
];

impl Place<'_> {
    const fn deeper(self) -> Self {
        Self {
            depth: self.depth.saturating_add(1),
            ..self
        }
    }
}

impl Draft {
    fn empty() -> Self {
        let slots = words::slots();
        Self {
            themes: [vec![None; slots], vec![None; slots]],
            texts: vec![(None, None); TEXTS.len()],
            metrics: vec![None; words::metrics().count()],
            screens: vec![None; SCREENS.len()],
            ..Self::default()
        }
    }

    /// `None` — чогось бракує: про це вже сказано.
    fn finish(self, reader: &mut Reader) -> Option<Design> {
        let mut palettes = Vec::with_capacity(THEMES.len());
        for (name, theme) in THEMES.iter().zip(&self.themes) {
            palettes.push(resolve(name, theme, reader));
        }
        let mut miss = |at: String| {
            let problem = Problem::error(&at, 0, "a value: this design has no base", "nothing");
            reader.add(problem);
        };
        let mut texts = Vec::with_capacity(TEXTS.len());
        for (role, style) in TEXTS.iter().zip(&self.texts) {
            match style {
                (Some(size), Some(weight)) => texts.push((*size, *weight)),
                _ => miss(format!("/tokens/text/{}", role.key)),
            }
        }
        let mut metrics = Vec::with_capacity(self.metrics.len());
        for ((component, prop), metric) in words::metrics().zip(&self.metrics) {
            match (metric, prop.kind) {
                (Some(metric), _) => metrics.push(*metric),
                (None, Kind::Image) => metrics.push(NONE),
                (None, _) => miss(format!("/components/{}/{}", component.key, prop.key)),
            }
        }
        let mut screens = Vec::with_capacity(SCREENS.len());
        for (screen, tree) in SCREENS.iter().zip(self.screens) {
            match tree {
                Some(tree) => screens.push(tree),
                None => miss(format!("/screens/{}", screen.key)),
            }
        }
        if self.font.is_none() {
            miss("/tokens/font".to_owned());
        }
        let mut palettes = palettes.into_iter();
        let (light, dark) = (palettes.next()?, palettes.next()?);
        Some(Design {
            name: self.name,
            light,
            dark,
            font: self.font?,
            texts,
            metrics,
            images: self.images,
            screens,
        })
    }
}

/// Доводить кожну роль до кольору.
fn resolve(theme: &str, shades: &[Option<(Shade, u32)>], reader: &mut Reader) -> Palette {
    let mut palette = Palette {
        colors: Vec::with_capacity(shades.len()),
        lines: Vec::with_capacity(shades.len()),
        named: Vec::with_capacity(shades.len()),
    };
    for (key, shade) in words::slot_keys().zip(shades) {
        let at = format!("/tokens/{theme}/{key}");
        let mut line = shade.map_or(0, |(_, line)| line);
        let mut next = *shade;
        // Довший за таблицю шлях — коло.
        let mut left = shades.len();
        let color = loop {
            match next {
                Some((Shade::Color(color), _)) => break Some(color),
                Some((Shade::Same(slot), _)) if left > 0 => {
                    left = left.saturating_sub(1);
                    next = shades.get(slot).copied().flatten();
                    // Змінене здалеку — теж змінене цим файлом.
                    line = line.max(next.map_or(0, |(_, line)| line));
                }
                _ => break None,
            }
        };
        if color.is_none() {
            let got = if next.is_some() {
                "a circle of roles"
            } else {
                "nothing"
            };
            let problem = Problem::error(&at, line, "a colour in the end", got);
            reader.add(problem);
        }
        palette.colors.push(color.unwrap_or(Color::BLACK));
        palette.lines.push(line);
        palette.named.push(shade.is_some_and(|(_, line)| line > 0));
    }
    palette
}

/// Найтемніший і найсвітліший піксель.
fn ends(rgba: &[u8]) -> [Color; 2] {
    let (mut dark, mut light) = (Color::WHITE, Color::BLACK);
    let bright = |color: Color| color.over(Color::BLACK).luminance();
    let (mut least, mut most) = (f64::MAX, f64::MIN);
    let mut last = None;
    for pixel in rgba.as_chunks::<4>().0 {
        // Однакові сусіди — майже вся площа малюнків.
        if last == Some(pixel) {
            continue;
        }
        last = Some(pixel);
        let [red, green, blue, _] = *pixel;
        let color = Color(u32::from_be_bytes([0xff, red, green, blue]));
        let light_now = bright(color);
        if light_now < least {
            (least, dark) = (light_now, color);
        }
        if light_now > most {
            (most, light) = (light_now, color);
        }
    }
    [dark, light]
}
