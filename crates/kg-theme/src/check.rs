//! Перевірки змісту: дизайн, який пройшов розбір, ще може сховати обов'язкове, не поміститись у
//! вікно чи злити текст із тлом (інваріант 14, `ARCHITECTURE.md` §9.2).
//!
//! Кожна умова показу перебирається в усіх поєднаннях, тож «рівно один і завжди видимий» — доведено,
//! а не вгадано. Розміри — оцінка знизу: точну ширину тексту знає лише Flutter. Чого оцінити не
//! можна (скільки рядків у попередженні), тому дизайн не задає ні розміру, ні частки.
//!
//! Перевірка завжди доходить до кінця або каже про помилку: «знайшли досить і далі не дивились» —
//! не «дизайн годиться».

use crate::NONE;
use crate::color::Color;
use crate::design::{Branch, Design, PROBLEMS_ENOUGH, Palette, What};
use crate::problem::Problem;
use crate::words::{
    self, CONTRASTS, Field, Grade, Grows, Height, PAINTS, Part, SCREENS, SOLID, Screen, TEXTS,
    Vary, WIDGETS,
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
/// Дрібніше за це назви чату вже не прочитати.
const VITAL_TEXT: f64 = 12.0;
/// Скільки місця мусить лишитись списку й повідомленням, чату поруч зі списком і вмісту бульбашки.
const LIST_HEIGHT: f64 = 120.0;
const CHAT_WIDTH: f64 = 360.0;
const CONTENT_WIDTH: f64 = 100.0;
const FOLDERS_WIDTH: f64 = 48.0;
/// Проміжок між аватаром і бульбашкою: `message_bubble.dart`.
const AVATAR_GAP: f64 = 7.0;
/// Різних тел під одним місцем: кожен напівпрозорий шар їх подвоює.
const GROUNDS_MOST: usize = 32;

pub fn check(design: &Design, problems: &mut Vec<Problem>) {
    let mut checker = Checker {
        design,
        problems,
        faults: None,
    };
    for (theme, palette) in [("light", &design.light), ("dark", &design.dark)] {
        checker.solid(theme, palette);
        checker.pairs(theme, palette);
    }
    for (screen, tree) in SCREENS.iter().zip(&design.screens) {
        checker.screen(screen, tree);
    }
}

/// Кольори теми, яких одне на одному не розгледіти.
pub fn faults(design: &Design, dark: bool) -> Vec<Fault> {
    let mut checker = Checker {
        design,
        problems: &mut Vec::new(),
        faults: Some(Vec::new()),
    };
    let (theme, palette) = if dark {
        ("dark", &design.dark)
    } else {
        ("light", &design.light)
    };
    checker.pairs(theme, palette);
    for (screen, tree) in SCREENS.iter().zip(&design.screens) {
        checker.painted(screen, tree, theme, palette);
    }
    checker.faults.unwrap_or_default()
}

/// Кольору `over` на `ground` не видно.
pub struct Fault {
    pub over: usize,
    pub ground: Ground,
    /// Менше — помилка.
    pub least: f64,
    /// Менше — попередження.
    pub good: f64,
    /// Чого бракує, словами.
    pub pair: String,
}

struct Checker<'a> {
    design: &'a Design,
    problems: &'a mut Vec<Problem>,
    /// Замість помилок про контраст — їхній перелік для `adapt`.
    faults: Option<Vec<Fault>>,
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

/// Чи знаємо, скільки місця вузлові треба.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
enum Known {
    /// Так: `Need` каже найменше.
    #[default]
    Yes,
    /// Візьме, скільки дадуть.
    Grows,
    /// Стільки, скільки в ньому зараз: задати чи поділити — сховати.
    Content,
}

/// Скільки місця займає вузол щонайменше.
#[derive(Clone, Copy, Default)]
struct Need {
    width: f64,
    height: f64,
    wide: Known,
    tall: Known,
}

/// Чи забирає вузол усе місце, яке дадуть: у рядку чи стовпці такому потрібна частка.
#[derive(Clone, Copy, Default)]
struct Greed {
    wide: bool,
    tall: bool,
}

impl Checker<'_> {
    fn error(&mut self, tree: &Branch, expected: &str, got: &str) {
        self.add(Problem::error(&tree.pointer, tree.line, expected, got));
    }

    /// Та сама помилка в іншому стані нічого не додає.
    fn add(&mut self, problem: Problem) {
        let alike = self
            .problems
            .iter()
            .filter(|old| old.warning == problem.warning);
        if alike.count() < PROBLEMS_ENOUGH && !self.problems.contains(&problem) {
            self.problems.push(problem);
        }
    }

    /// Помилок уже стільки, що далі шукати нема чого. Попередження сюди не рахуються: інакше
    /// чотири сотні порад закрили б собою помилку.
    fn enough(&self) -> bool {
        self.problems.iter().filter(|old| !old.warning).count() >= PROBLEMS_ENOUGH
    }

    fn metric(&self, component: &str, key: &str) -> f64 {
        let at = words::metrics().position(|(c, prop)| c.key == component && prop.key == key);
        at.and_then(|at| self.design.metrics.get(at))
            .map_or(0.0, |cell| pixels(*cell))
    }

    fn text_height(&self, role: Option<usize>) -> f64 {
        let size = role.and_then(|role| self.design.texts.get(role));
        size.map_or(0.0, |(size, _)| pixels(*size) * LINE)
    }

    /// Найменше для вбудованого віджета: частина його розмірів — у самому дизайні.
    fn least(&self, part: &Part) -> (f64, f64) {
        let header = || self.metric("window", "header_height");
        let (width, height) = match part.key {
            "list_pane" => (self.metric("window", "list_width"), 0.0),
            "chat_pane" => (CHAT_WIDTH, 0.0),
            "list_header" | "chat_header" => (0.0, header()),
            "chat_list" | "messages" => (0.0, LIST_HEIGHT),
            "composer" => (0.0, self.metric("composer", "min_height")),
            "message_field" => (0.0, self.metric("composer", "min_height")),
            "content" => {
                let sides = 2.0 * self.metric("bubble", "padding_x");
                (CONTENT_WIDTH + sides, 0.0)
            }
            "preview" => (0.0, self.text_height(words::text_at("list_text"))),
            "status" => (0.0, self.text_height(words::text_at("header_status"))),
            _ => (0.0, 0.0),
        };
        (part.width.max(width), part.height.max(height))
    }

    fn screen(&mut self, screen: &'static Screen, tree: &Branch) {
        let greed = self.greed(screen, tree);
        if greed.tall && matches!(screen.height, Height::Free(_)) {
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
            if self.enough() {
                return;
            }
            self.presence(screen, tree, state, used);
            self.fits(screen, tree, state, used);
        }

        for (theme, palette) in [("light", &self.design.light), ("dark", &self.design.dark)] {
            self.painted(screen, tree, theme, palette);
        }
    }

    fn painted(
        &mut self,
        screen: &'static Screen,
        tree: &Branch,
        theme: &'static str,
        palette: &Palette,
    ) {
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
            let under = self.grounds(&light, screen.under);
            self.colors(screen, tree, &light, &under);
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

    /// Вміщається в найвужче вікно й у висоту, яку дає вікно або сам дизайн.
    fn fits(&mut self, screen: &'static Screen, tree: &Branch, state: State, used: usize) {
        let need = self.need(screen, tree, state);
        let (width, of) = match screen.key {
            // Поруч вони стоять, лише коли вікно вміщає обох.
            "main" => {
                let list = self.metric("window", "list_width") + FOLDERS_WIDTH;
                let of = " (window.list_width, folders and window.chat_min_width)";
                (list + self.metric("window", "chat_min_width"), of)
            }
            // Вужчим за вікно, у якому видно лише його, список не буває.
            "list" | "list_header" | "chat_row" => {
                let list = self.metric("window", "list_width").min(CHAT_WIDTH);
                let inset = self.metric("list", "row_inset");
                if screen.key == "chat_row" {
                    let of = " (window.list_width without list.row_inset)";
                    (list - 2.0 * inset, of)
                } else {
                    (list, " (window.list_width)")
                }
            }
            // Найвужча: у групі, де поруч аватар, і у вікні, де видно лише чат.
            "bubble" => {
                let bubble = |key| self.metric("bubble", key);
                let left = CHAT_WIDTH
                    - bubble("margin_near")
                    - bubble("margin_far")
                    - bubble("avatar")
                    - AVATAR_GAP;
                let of = " (a chat 360 px wide without bubble.margin_near, margin_far and avatar)";
                (left.min(bubble("max_width")), of)
            }
            _ => (screen.width, ""),
        };
        let (height, what) = match screen.height {
            Height::Free(most) => (most, "height".to_owned()),
            Height::Window => (
                words::WINDOW_HEIGHT,
                "height of the smallest window".to_owned(),
            ),
            Height::Metric(component, key) => {
                (self.metric(component, key), format!("{component}.{key}"))
            }
        };
        let when = |need: f64| format!("at least {} ({})", need.ceil(), state.name(screen, used));
        if need.width > width {
            let expected = format!("everything within {width} px of width{of}");
            self.error(tree, &expected, &when(need.width));
        }
        if need.height > height {
            let expected = format!("everything within {height} px of {what}");
            self.error(tree, &expected, &when(need.height));
        }
    }

    fn need(&mut self, screen: &'static Screen, tree: &Branch, state: State) -> Need {
        if !state.shows(tree) {
            return Need::default();
        }
        if let What::Part(at) = tree.what {
            return screen
                .parts
                .get(at)
                .map_or_else(Need::default, |part| self.part(part));
        }
        let get = |widget: &str, key: &str| tree.cell(widget, key).map(pixels);
        let needs: Vec<(&Branch, Need)> = tree
            .children
            .iter()
            .filter(|child| state.shows(child))
            .map(|child| (child, self.need(screen, child, state)))
            .collect();
        for (child, need) in &needs {
            let along = if tree.is("column") {
                need.tall
            } else {
                need.wide
            };
            if child.flex > 0 && along == Known::Content {
                let expected = "no \"flex\" here: it takes as much as it has inside";
                self.error(child, expected, "a share of the free space");
            }
        }
        // Найбільше з дітей: так рахують усі, крім напрямку рядка й стовпця.
        let most = needs.iter().fold(Need::default(), |most, (_, need)| Need {
            width: most.width.max(need.width),
            height: most.height.max(need.height),
            wide: most.wide.max(need.wide),
            tall: most.tall.max(need.tall),
        });
        if tree.is("row") {
            let each = needs.iter().map(|(child, need)| (*child, need.width));
            return Need {
                width: line_up(each, get("row", "gap")),
                wide: together(needs.iter().map(|(child, need)| (*child, need.wide))),
                ..most
            };
        }
        if tree.is("column") {
            let each = needs.iter().map(|(child, need)| (*child, need.height));
            return Need {
                height: line_up(each, get("column", "gap")),
                tall: together(needs.iter().map(|(child, need)| (*child, need.tall))),
                ..most
            };
        }
        if tree.is("pad") {
            let side = |key| get("pad", key).unwrap_or(0.0);
            return Need {
                width: most.width + side("left") + side("right"),
                height: most.height + side("top") + side("bottom"),
                ..most
            };
        }
        if tree.is("size") {
            return self.sized(tree, most);
        }
        if tree.is("text") {
            let role = tree.cell("text", "style");
            let height = self.text_height(role.and_then(|at| usize::try_from(at).ok()));
            let field = field_of(screen, tree);
            if field.is_some_and(|field| field.vital) && height < VITAL_TEXT * LINE {
                let expected = format!("a text role of at least {VITAL_TEXT} px here");
                self.error(tree, &expected, "a smaller one");
            }
            return Need {
                width: field.map_or(0.0, |_| TEXT_WIDTH),
                height: height * get("text", "lines").unwrap_or(1.0),
                ..Need::default()
            };
        }
        let area = |width: f64, height: f64| Need {
            width,
            height,
            ..Need::default()
        };
        if tree.is("icon") {
            let side = get("icon", "size").unwrap_or(ICON);
            return area(side, side);
        }
        if tree.is("avatar") {
            let side = get("avatar", "size").unwrap_or(ICON);
            return area(side, side);
        }
        if tree.is("button") || tree.is("image") {
            let side = |key| get("button", key).or_else(|| get("image", key));
            return area(
                side("width").unwrap_or(BUTTON),
                side("height").unwrap_or(BUTTON),
            );
        }
        most
    }

    fn part(&self, part: &Part) -> Need {
        let (width, height) = self.least(part);
        let known = |least: f64, grows: bool, other: Known| {
            if grows {
                Known::Grows
            } else if least > 0.0 {
                Known::Yes
            } else {
                other
            }
        };
        let (wide, tall) = spread(part);
        // Ширина необов'язкового без мінімуму — таки нуль: зараз його може не бути.
        let own = if part.required {
            Known::Content
        } else {
            Known::Yes
        };
        Need {
            width,
            height,
            wide: known(part.width, wide, own),
            tall: known(part.height, tall, Known::Content),
        }
    }

    /// `size`: менше за вміст не можна — він вилазить на сусідів, а невідоме не можна й поготів.
    fn sized(&mut self, tree: &Branch, inside: Need) -> Need {
        let get = |key: &str| tree.cell("size", key).map(pixels);
        let (width, height) = (get("width"), get("height"));
        for (side, set, known) in [
            ("width", width, inside.wide),
            ("height", height, inside.tall),
        ] {
            if set.is_some() && known != Known::Yes {
                let expected = format!("no fixed {side} here: what is inside has its own");
                self.error(tree, &expected, &format!("a fixed {side}"));
            }
        }
        let small = |set: Option<f64>, least: f64| set.is_some_and(|set| set + 0.5 < least);
        if small(width, inside.width) || small(height, inside.height) {
            let (width, height) = (inside.width.ceil(), inside.height.ceil());
            let expected = format!("at least {width} × {height} px");
            self.error(tree, &expected, "less: something in it would be cut");
        }
        let known = |set: Option<f64>, known: Known| {
            if set.is_some() { Known::Yes } else { known }
        };
        Need {
            width: width.unwrap_or(inside.width),
            height: height.unwrap_or(inside.height),
            wide: known(width, inside.wide),
            tall: known(height, inside.tall),
        }
    }

    /// Хто забирає все місце, а частки не має, — той витіснив би сусідів за край.
    fn greed(&mut self, screen: &'static Screen, tree: &Branch) -> Greed {
        let (row, column) = (tree.is("row"), tree.is("column"));
        let greeds: Vec<Greed> = tree
            .children
            .iter()
            .map(|child| match self.greed(screen, child) {
                // Просто в рядку чи стовпці лінія лягає впоперек: про це каже `across`.
                _ if (row || column) && child.is("line") => Greed::default(),
                greed => greed,
            })
            .collect();
        let any = Greed {
            wide: greeds.iter().any(|greed| greed.wide),
            tall: greeds.iter().any(|greed| greed.tall),
        };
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
                let (wide, tall) = screen.parts.get(at).map_or((false, false), spread);
                Greed { wide, tall }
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
            What::Widget(_) if tree.is("line") => Greed {
                wide: true,
                tall: false,
            },
            What::Widget(_) if tree.is("text") => Greed {
                wide: field_of(screen, tree).is_some_and(|field| field.long),
                tall: false,
            },
            What::Widget(_) => any,
        }
    }

    /// Крізь тло, під яким нічого немає, було б видно невідомо що.
    fn solid(&mut self, theme: &'static str, palette: &Palette) {
        for paint in SOLID {
            for look in looks(paint) {
                let light = Light {
                    theme,
                    palette,
                    look: *look,
                };
                let (slot, color) = light.slot_named(paint);
                if !color.is_opaque() {
                    let key = words::slot_keys().nth(slot).unwrap_or_default();
                    let line = palette.lines.get(slot).copied().unwrap_or(0);
                    self.add(Problem::error(
                        &format!("/tokens/{theme}/{key}"),
                        line,
                        "a colour without transparency: there is nothing under it",
                        &color.to_string(),
                    ));
                }
            }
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
                let under = self.grounds(&light, pair.under);
                self.contrast(&light, pair.over, pair.grade, &under);
            }
        }
    }

    /// Тло з роллю: напівпрозоре — разом із тим, на чому воно лежить.
    fn grounds(&self, light: &Light<'_>, paint: &str) -> Vec<Ground> {
        let (slot, color) = light.slot_named(paint);
        let slot = Some(slot);
        if color.is_opaque() || SOLID.contains(&paint) {
            return vec![Ground {
                ends: [color; 2],
                slot,
            }];
        }
        let mut under: Vec<Ground> = words::lies_on(paint)
            .iter()
            .flat_map(|paint| self.grounds(light, paint))
            .collect();
        if under.is_empty() {
            under.push(Ground::ANY);
        }
        if words::lies_on(paint).contains(&"chat_bg_1") {
            let at = words::metrics().position(|(c, prop)| c.key == "chat" && prop.key == "image");
            let image = at.and_then(|at| self.design.metrics.get(at));
            if let Some(image) = image.and_then(|at| self.image(*at, &under)) {
                let shown = self.metric("chat", "image_opacity");
                under = vec![image.mixed(&under, shown)];
            }
        }
        under
            .into_iter()
            .map(|ground| ground.under(color, slot))
            .collect()
    }

    /// Кольори дерева: під кожним вузлом — те, що там справді може бути.
    fn colors(
        &mut self,
        screen: &'static Screen,
        tree: &Branch,
        light: &Light<'_>,
        under: &[Ground],
    ) {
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
                ground = self.after(child, light, &ground);
                if ground.len() > GROUNDS_MOST {
                    let expected = "fewer see-through layers on top of each other";
                    self.error(child, expected, "too many to check every combination");
                    return;
                }
            }
        }
    }

    /// Тло дітей вузла.
    fn ground(&self, tree: &Branch, light: &Light<'_>, under: &[Ground]) -> Vec<Ground> {
        let mut ground = under.to_vec();
        if let Some(paint) = tree.cell("surface", "color").and_then(paint_key) {
            let (slot, color) = light.slot_named(paint);
            for ground in &mut ground {
                *ground = ground.under(color, Some(slot));
            }
        }
        // Картинка — над кольором, як у CSS.
        let picture = tree.cell("surface", "image");
        if let Some(picture) = picture.and_then(|at| self.image(at, &ground)) {
            ground = vec![picture];
        }
        // У заокругленому куті вміст лежить уже на тлі батька.
        if !clears_corners(tree) {
            merge(&mut ground, under);
        }
        ground
    }

    /// Усе, що побачить під собою шар, покладений на цей вузол: де він закрив тло, а де ні.
    fn after(&self, tree: &Branch, light: &Light<'_>, under: &[Ground]) -> Vec<Ground> {
        let mut all = under.to_vec();
        let mut ground = self.ground(tree, light, under);
        if tree.is("surface") {
            merge(&mut all, &ground);
        }
        if let Some(at) = tree.cell("image", "name") {
            let picture = self.image(at, under);
            merge(&mut all, picture.as_slice());
        }
        // Літери, фото й іконки: якого кольору буде саме це місце, не знає ніхто.
        let drawn = matches!(tree.what, What::Part(_))
            || ["text", "icon", "button", "avatar"]
                .iter()
                .any(|widget| tree.is(widget));
        if drawn {
            merge(&mut all, &[Ground::ANY]);
        }
        for child in &tree.children {
            let seen = self.after(child, light, &ground);
            merge(&mut all, &seen);
            if tree.is("stack") {
                ground = seen;
            }
        }
        // Далі рахувати нема чого: про надлишок скаже `colors`.
        all.truncate(GROUNDS_MOST.saturating_add(1));
        all
    }

    /// Зображення дизайну; крізь прозоре видно й те, що під ним.
    fn image(&self, at: i32, under: &[Ground]) -> Option<Ground> {
        let image = self.design.images.get(usize::try_from(at).ok()?)?;
        let behind = under.iter().flat_map(|ground| ground.ends);
        let behind = behind.filter(|_| !image.opaque);
        let ends = behind.fold(image.ends, |[dark, light], color| {
            let bright = |color: Color| color.over(color).luminance();
            [
                if bright(color) < bright(dark) {
                    color
                } else {
                    dark
                },
                if bright(color) > bright(light) {
                    color
                } else {
                    light
                },
            ]
        });
        Some(Ground { ends, slot: None })
    }

    fn contrast(&mut self, light: &Light<'_>, over: &str, grade: Grade, under: &[Ground]) {
        let (over_slot, top) = light.slot_named(over);
        // Найгірше тло.
        let worst = under
            .iter()
            .map(|ground| (ground.contrast(top), ground))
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
        let line = |slot: usize| light.palette.lines.get(slot).copied().unwrap_or(0);
        let (over_line, under_line) = (line(over_slot), ground.slot.map_or(0, line));
        let warning = seen >= least;
        // Чого файл не міняв, те прийшло з основи: радити про нього нема кому.
        if warning && over_line == 0 && under_line == 0 {
            return;
        }
        let key = |slot: usize| words::slot_keys().nth(slot).unwrap_or_default();
        let below = match (ground.slot, ground.ends) {
            (Some(slot), [color, other]) if color == other => format!("{} {color}", key(slot)),
            (Some(slot), _) => format!("{} over a picture", key(slot)),
            (None, _) => "the picture, text or icon under it; put a surface between".to_owned(),
        };
        let at = format!("/tokens/{}/{}", light.theme, key(over_slot));
        let expected = format!("contrast at least {good}:1 with {below}");
        if let Some(faults) = &mut self.faults {
            if !warning && faults.len() < PROBLEMS_ENOUGH {
                faults.push(Fault {
                    over: over_slot,
                    ground: *ground,
                    least,
                    good,
                    pair: expected,
                });
            }
            return;
        }
        let got = format!("{top} with {seen:.2}:1");
        let line = if over_line == 0 {
            under_line
        } else {
            over_line
        };
        self.add(if warning {
            Problem::warning(&at, line, &expected, &got)
        } else {
            Problem::error(&at, line, &expected, &got)
        });
    }
}

/// Колір, на якому лежить інший, і його роль.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Ground {
    /// Найтемніше й найсвітліше, що там буває, обидва непрозорі. Різні — це картинка: на ній є й
    /// усе між ними.
    ends: [Color; 2],
    pub slot: Option<usize>,
}

impl Ground {
    /// Чужа картинка: будь-що.
    const ANY: Self = Self {
        ends: [Color::BLACK, Color::WHITE],
        slot: None,
    };

    /// Це саме тло, накрите кольором.
    fn under(self, top: Color, slot: Option<usize>) -> Self {
        Self {
            ends: self.ends.map(|end| top.over(end).color()),
            slot,
        }
    }

    /// Картинка, крізь яку видно `under`: від найтемнішої суміші до найсвітлішої.
    fn mixed(self, under: &[Self], shown: f64) -> Self {
        let behind = under.iter().flat_map(|ground| ground.ends);
        let mixed = behind.flat_map(|below| self.ends.map(|end| below.towards(end, shown)));
        let bright = |color: &Color| color.over(*color).luminance();
        let by = |one: &Color, two: &Color| bright(one).total_cmp(&bright(two));
        let ends = mixed.clone().min_by(by).zip(mixed.max_by(by));
        Self {
            ends: ends.map_or(self.ends, |(dark, light)| [dark, light]),
            slot: None,
        }
    }

    /// Те саме місце, якби тло було непрозорим кольором `color`.
    pub fn painted(self, color: Color) -> Self {
        Self {
            ends: [color; 2],
            ..self
        }
    }

    pub fn contrast(self, top: Color) -> f64 {
        let seen = self.ends.map(|end| {
            let (above, below) = (top.over(end), end.over(end));
            (above.contrast(below), above.luminance() - below.luminance())
        });
        let [(dark, over_dark), (light, over_light)] = seen;
        let [one, two] = self.ends;
        // На темному кінці колір світліший за тло, на світлому — темніший: десь посередині їх не
        // розрізнити.
        if one != two && over_dark * over_light <= 0.0 {
            return 1.0;
        }
        dark.min(light)
    }
}

/// Додає лише нове.
fn merge(all: &mut Vec<Ground>, more: &[Ground]) {
    for ground in more {
        if !all.contains(ground) {
            all.push(*ground);
        }
    }
}

/// Скільки треба вздовж рядка чи стовпця, щоб кожен отримав своє. `flex` ділить вільне за
/// частками, тож малій частці великого вмісту треба багато вільного.
fn line_up<'a>(children: impl Iterator<Item = (&'a Branch, f64)> + Clone, gap: Option<f64>) -> f64 {
    let shares: f64 = children.clone().map(|(child, _)| pixels(child.flex)).sum();
    let (mut fixed, mut free, mut count) = (0.0, 0.0_f64, 0.0);
    for (child, least) in children {
        count += 1.0;
        if child.flex > 0 {
            free = free.max(least * shares / pixels(child.flex));
        } else if child.is("gap") {
            fixed += child.cell("gap", "size").map_or(0.0, pixels);
        } else if child.is("line") {
            fixed += 1.0;
        } else {
            fixed += least;
        }
    }
    fixed + free + gap.unwrap_or(0.0) * f64::max(count - 1.0, 0.0)
}

/// Чи відомий розмір уздовж рядка чи стовпця: той, хто росте, віддає місце решті.
fn together<'a>(children: impl Iterator<Item = (&'a Branch, Known)> + Clone) -> Known {
    let grows = |(child, known): (&Branch, Known)| child.flex > 0 && known == Known::Grows;
    if children.clone().any(grows) {
        Known::Grows
    } else {
        children.map(|(_, known)| known).max().unwrap_or_default()
    }
}

/// Чи не дістає вміст поверхні до її заокруглених кутів.
fn clears_corners(tree: &Branch) -> bool {
    let radius = tree.cell("surface", "radius").map_or(0.0, pixels);
    if radius <= 0.0 {
        return true;
    }
    let inside = tree.children.first().filter(|child| child.is("pad"));
    let Some(inside) = inside else {
        return false;
    };
    let least = |one, two| {
        let side = |key| inside.cell("pad", key).map_or(0.0, pixels);
        f64::min(side(one), side(two))
    };
    let (x, y) = (least("left", "right"), least("top", "bottom"));
    let (x, y) = (f64::max(radius - x, 0.0), f64::max(radius - y, 0.0));
    x * x + y * y <= radius * radius
}

/// Росте вшир і вгору.
fn spread(part: &Part) -> (bool, bool) {
    (
        matches!(part.grows, Grows::Wide | Grows::Both),
        matches!(part.grows, Grows::Tall | Grows::Both),
    )
}

/// Тема й стан, у яких дивимось на екран.
struct Light<'a> {
    theme: &'static str,
    palette: &'a Palette,
    /// Стан рядка списку й чия бульбашка.
    look: (usize, usize),
}

impl Light<'_> {
    /// Номер місця й колір ролі в цьому стані.
    fn slot_named(&self, paint: &str) -> (usize, Color) {
        let at = words::paint_at(paint).unwrap_or_default();
        let shift = match PAINTS.get(at).map(|paint| paint.vary) {
            Some(Vary::Row) => self.look.0,
            Some(Vary::Side) => self.look.1,
            _ => 0,
        };
        let slot = words::slot_of(at).saturating_add(shift);
        let color = self.palette.colors.get(slot).copied();
        (slot, color.unwrap_or(Color::BLACK))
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
