//! Набір для нейронки: один документ, за яким вона пише дизайн, і промпт, який копіює людина.
//!
//! Росте з тих самих таблиць, що й перевірка, тож обіцяє рівно те, що вона приймає. Даних
//! користувача тут немає й бути не може: єдине чуже — побажання, яке людина сама й написала.

use std::fmt::Write as _;

use crate::design::{Design, IMAGE, IMAGES_MAX, Palette};
use crate::words::{
    self, COMMON, COMPONENTS, Children, FONTS, Grows, Kind, PAINTS, Prop, SCREENS, Screen, TEXTS,
    Vary, WEIGHTS, WIDGETS,
};
use crate::{BUILT_IN, NONE, TEXT_MAX, json, standard};

/// Довше побажання — вже не побажання.
pub const WISH_MAX: usize = 2000;

/// Приклади: їх пише документ, а тест доводить, що кожен проходить перевірку.
pub const EXAMPLES: &[(&str, &str)] = &[
    (
        "Colours only: a warm light theme and a dark one without pure black",
        include_str!("../designs/examples/sand.json"),
    ),
    (
        "Layout: a dense chat list, square avatars, buttons of the message field on one side",
        include_str!("../designs/examples/compact.json"),
    ),
];

/// Документ цілком: у репозиторій і для тих, хто хоче прочитати.
pub fn kit() -> String {
    let mut text = String::with_capacity(48 << 10);
    let Some(standard) = standard() else {
        return text;
    };
    text.push_str(INTRO);
    limits(&mut text, &standard);
    colors(&mut text, &standard);
    texts(&mut text, &standard);
    components(&mut text, &standard);
    widgets(&mut text);
    screens(&mut text);
    images(&mut text);
    base(&mut text);
    examples(&mut text);
    text.push_str(OUTRO);
    text
}

/// Те, що людина вставляє нейронці: документ і її побажання.
pub fn prompt(wish: &str) -> String {
    let wish: String = wish
        .chars()
        .map(|c| if c == '\t' { ' ' } else { c })
        .filter(|c| *c == '\n' || !json::is_hidden(*c))
        .take(WISH_MAX)
        .collect();
    let wish = wish.trim();
    let wish = if wish.is_empty() {
        "Something calm and easy to read, clearly different from the standard design."
    } else {
        wish
    };
    format!("{}\n# The wish\n\n{wish}\n", kit())
}

/// Те, що людина вставляє нейронці у відповідь на відхилений дизайн.
pub fn retry(problems: &[crate::Problem]) -> String {
    let mut text = String::from(
        "The design was not accepted. Fix every problem below and answer with the whole file again, \
         as one JSON code block. A path such as /screens/chat_row/children/0 says where the problem is.\n\n",
    );
    for problem in problems {
        let _ = writeln!(text, "- {problem}");
    }
    text
}

/// Файл дизайну з відповіді нейронки: вона любить додати пояснення й огорожу Markdown. Блоків
/// може бути кілька — береться найдовший, де є ознака формату.
pub fn extract(answer: &str) -> &str {
    let mut best: Option<&str> = None;
    let mut rest = answer;
    while let Some((_, after)) = rest.split_once("```") {
        // Перший рядок огорожі — назва мови.
        let body = after.split_once('\n').map_or("", |(_, body)| body);
        let (block, next) = body.split_once("```").unwrap_or((body, ""));
        let longer = best.is_none_or(|best| block.len() > best.len());
        if longer && block.contains(MARK) {
            best = Some(block);
        }
        rest = next;
    }
    best.unwrap_or_else(|| {
        // Без огорожі: від першої дужки до останньої. Інакше — як є: про це скаже розбір.
        let inside = answer.find('{').zip(answer.rfind('}'));
        inside
            .and_then(|(from, to)| answer.get(from..=to))
            .unwrap_or(answer)
    })
    .trim()
}

/// Ключ, з якого файл дизайну видно серед іншого тексту.
const MARK: &str = "\"kilogram_design\"";

const INTRO: &str = r##"# Kilogram design, format 1

Kilogram is an unofficial messenger client. Its look is a JSON file: colours, text sizes, component
sizes and the layout of the chat screens. You write that file.

## How to answer

- Answer with **one JSON code block** and nothing the reader needs outside it.
- Write only what differs from the standard design. Everything you leave out comes from it.
- Use only the names listed below. There are no expressions, no own texts, no addresses, no own fonts.
- A screen is replaced as a whole: if you change one, write its complete tree.
- Check the rules of the section "What gets a design rejected" before you answer.

```json
{
  "kilogram_design": 1,
  "name": "Name of the design",
  "base": "standard",
  "tokens": {
    "light": {"window_bg": "#ffffff"},
    "dark": {"window_bg": "#17212b"},
    "font": "open_sans",
    "text": {"message": {"size": 14, "weight": "regular"}}
  },
  "components": {"bubble": {"radius": 12}},
  "screens": {}
}
```

Every section except `kilogram_design` and `name` is optional. `base` is `standard` or `contrast`: the
second is made for people who see poorly.

## What gets a design rejected

"##;

const OUTRO: &str = r#"
## Before you answer

1. Both themes are there: `light` and `dark` are changed together, or the untouched one still fits.
2. Text on every background you changed is readable: check `*_fg`, `*_text`, `*_name`, `*_title`.
3. Every screen you rewrote has all its required parts, each exactly once.
4. The answer is one JSON code block.
"#;

fn metric(design: &Design, component: &str, key: &str) -> f64 {
    let mut all = words::metrics().zip(&design.metrics);
    all.find(|((of, prop), _)| of.key == component && prop.key == key)
        .map_or(0.0, |(_, cell)| f64::from(*cell) / 100.0)
}

fn limits(text: &mut String, standard: &Design) {
    let _ = write!(
        text,
        "- **Contrast.** Message text, chat titles, the message field and the name of the recipient: \
         at least 4.5:1 with what is under them. Marks of a secret chat and of scam: at least 3:1. \
         Everything else: at least 1.9:1, and below 4.5:1 for text or 3:1 for icons you get a warning. \
         Text straight on a picture, an avatar or other text is rejected: put a `surface` between. \
         A role you did not name is moved to a readable shade by itself; a pair you named is not.\n\
         - **Solid backgrounds.** These cannot be transparent, because nothing is under them: {solid}.\n\
         - **Required parts** are visible in every state, exactly once, and nothing lies above them: \
         in a `stack` they are inside the last child.\n\
         - **Room.** Everything fits: the chat list is as wide as `window.list_width`, a chat may be \
         only 360 px wide and the window {window} px high. Gaps, paddings and the share by `flex` count. \
         The standard `chat_row` fills its {row} px, so a lower `list.row_height` needs your own \
         `chat_row` with a smaller avatar and paddings: see the example \"Compact\".\n\
         - **Unknown size.** A part marked \"own size\" takes what it needs: no `size` and no `flex` around \
         it. A part marked \"grows\" needs `flex` along that direction.\n\
         - **Long text** in a row needs `flex`: 1.\n\
         - **Size of the file:** {kib} KiB without pictures, 16 levels, 200 widgets on a screen, 1000 in the file.\n",
        solid = words::SOLID.join(", "),
        window = words::WINDOW_HEIGHT,
        row = metric(standard, "list", "row_height"),
        kib = TEXT_MAX >> 10,
    );
}

fn colors(text: &mut String, standard: &Design) {
    text.push_str(
        "\n## Colours: `tokens.light` and `tokens.dark`\n\n\
         A value is `#RRGGBB`, `#RRGGBBAA` or the name of another role. Roles with `_over` and `_active` \
         are the same thing under the pointer and in the open row; `_in` and `_out` are messages of others \
         and your own. In a layout such a role is written without the ending: `list_name`, `bubble_text`.\n\n\
         | Role | What it is | Light | Dark |\n|---|---|---|---|\n",
    );
    for paint in PAINTS {
        let slot = words::paint_at(paint.key).map_or(0, words::slot_of);
        for (at, tail) in paint.vary.tails().iter().enumerate() {
            let slot = slot.saturating_add(at);
            let color = |palette: &Palette| {
                let color = palette.colors.get(slot);
                color.map_or_else(String::new, ToString::to_string)
            };
            let about = match (paint.vary, at) {
                (Vary::Row | Vary::Side, 1..) => "",
                _ => paint.about,
            };
            let _ = writeln!(
                text,
                "| `{}{tail}` | {about} | {} | {} |",
                paint.key,
                color(&standard.light),
                color(&standard.dark),
            );
        }
    }
}

fn texts(text: &mut String, standard: &Design) {
    let fonts: Vec<_> = FONTS
        .iter()
        .map(|(key, name)| format!("`{key}` ({name})"))
        .collect();
    let weights: Vec<_> = WEIGHTS.iter().map(|(key, _)| format!("`{key}`")).collect();
    let _ = write!(
        text,
        "\n## Texts: `tokens.font` and `tokens.text`\n\nFonts: {}. Weights: {}.\n\n\
         | Role | What it is | Size | Weight |\n|---|---|---|---|\n",
        fonts.join(", "),
        weights.join(", "),
    );
    for (role, (size, weight)) in TEXTS.iter().zip(&standard.texts) {
        let weight = WEIGHTS.iter().find(|(_, number)| number == weight);
        let _ = writeln!(
            text,
            "| `{}` | {} | {}, from {} to 28 | {} |",
            role.key,
            role.about,
            f64::from(*size) / 100.0,
            role.min,
            weight.map_or("", |(key, _)| key),
        );
    }
}

fn components(text: &mut String, standard: &Design) {
    text.push_str(
        "\n## Sizes: `components`\n\nPixels, unless said otherwise.\n\n\
         | Component | Property | What it is | Values | Standard |\n|---|---|---|---|---|\n",
    );
    for ((component, prop), cell) in words::metrics().zip(&standard.metrics) {
        let now = match prop.kind {
            _ if *cell == NONE => "none".to_owned(),
            Kind::Flag => (*cell != 0).to_string(),
            Kind::Choice(names) => {
                let name = usize::try_from(*cell).ok().and_then(|at| names.get(at));
                name.map_or_else(String::new, |name| (*name).to_owned())
            }
            _ => (f64::from(*cell) / 100.0).to_string(),
        };
        let _ = writeln!(
            text,
            "| `{}` | `{}` | {} | {} | {now} |",
            component.key,
            prop.key,
            prop.about,
            kind(prop),
        );
    }
    debug_assert!(!COMPONENTS.is_empty());
}

fn widgets(text: &mut String) {
    text.push_str(
        "\n## Layout: `screens`\n\nA screen is a tree. Every node is an object with `type`; a node with one \
         child has `child`, a node with many has `children`. Any node may also have:\n\n",
    );
    for prop in COMMON {
        let _ = writeln!(text, "- `{}` — {}: {}", prop.key, prop.about, kind(prop));
    }
    text.push_str("\n| Widget | Inside | What it is | Properties |\n|---|---|---|---|\n");
    for widget in WIDGETS {
        let props: Vec<_> = widget
            .props
            .iter()
            .map(|prop| {
                let star = if prop.needed { "*" } else { "" };
                format!("`{}`{star} ({})", prop.key, kind(prop))
            })
            .collect();
        let inside = match widget.children {
            Children::None => "nothing",
            Children::One => "`child`",
            Children::Many => "`children`",
        };
        let _ = writeln!(
            text,
            "| `{}` | {inside} | {} | {} |",
            widget.key,
            widget.about,
            props.join(", "),
        );
    }
    let icons: Vec<_> = words::free_icons().collect();
    let _ = write!(
        text,
        "\nA property with * is required. Icons: {}.\n",
        icons.join(", ")
    );
}

fn screens(text: &mut String) {
    text.push_str(
        "\n### Screens and their parts\n\nA part is a node with only `type` and the common properties: \
         what is inside it draws the application.\n",
    );
    for screen in SCREENS {
        let _ = write!(
            text,
            "\n#### `{}` — {}\n\nLies on `{}`.\n\n",
            screen.key, screen.about, screen.under,
        );
        for part in screen.parts {
            let grows = match part.grows {
                Grows::No => "",
                Grows::Wide => "; grows in width",
                Grows::Tall => "; grows in height",
                Grows::Both => "; grows both ways",
            };
            let own = if part.height <= 0.0 && !matches!(part.grows, Grows::Tall | Grows::Both) {
                "; own size in height"
            } else {
                ""
            };
            let must = if part.required { " **required**" } else { "" };
            let _ = writeln!(text, "- `{}`{must} — {}{grows}{own}", part.key, part.about);
        }
        for field in screen.fields {
            let must = if field.vital { " **required**" } else { "" };
            let _ = writeln!(text, "- text `{}`{must} — {}", field.key, field.about);
        }
        for (key, about) in screen.actions {
            let must = if screen.needs.contains(key) {
                " **required**"
            } else {
                ""
            };
            let _ = writeln!(text, "- button `{key}`{must} — {about}");
        }
        conditions(text, screen);
    }
}

fn images(text: &mut String) {
    let _ = write!(
        text,
        "\n## Pictures: `images`\n\nOptional, and most designs need none: a picture is written into the \
         file itself. `images` is an object: the key is a name of a-z, 0-9 and _, the value is a PNG or \
         JPEG as base64, never an address. Put that name where a \"name from `images`\" is expected. \
         At most {IMAGES_MAX} pictures, {} KiB and {} pixels together, a side up to {}. Use one only if \
         you can write its real bytes: `\"images\": {{\"paper\": \"iVBORw0KGgo…\"}}`.\n",
        IMAGE.bytes >> 10,
        IMAGE.pixels,
        IMAGE.side,
    );
}

fn conditions(text: &mut String, screen: &Screen) {
    if !screen.flags.is_empty() {
        let flags: Vec<_> = screen
            .flags
            .iter()
            .map(|(key, about)| format!("`{key}` ({about})"))
            .collect();
        let _ = writeln!(text, "- conditions: {}", flags.join(", "));
    }
}

/// Розкладка стандартного дизайну дослівно: змінювати готове легше, ніж писати з нуля.
fn base(text: &mut String) {
    let file = BUILT_IN.first().map_or("", |(_, file)| *file);
    if let Some((_, screens)) = file.split_once("\n  \"screens\": ") {
        let screens = screens.trim_end().trim_end_matches('}').trim_end();
        let _ = write!(
            text,
            "\n### The standard layout\n\n```json\n{screens}\n```\n"
        );
    }
}

fn examples(text: &mut String) {
    text.push_str("\n## Examples\n");
    for (about, file) in EXAMPLES {
        let _ = write!(text, "\n{about}:\n\n```json\n{}\n```\n", file.trim_end());
    }
}

/// Які значення приймає властивість.
fn kind(prop: &Prop) -> String {
    match prop.kind {
        Kind::Number(min, max) => format!("{min}–{max}"),
        Kind::Flag => "true or false".to_owned(),
        Kind::Choice(names) => names.join(", "),
        Kind::Paint => "colour role".to_owned(),
        Kind::Text => "text role".to_owned(),
        Kind::Icon => "icon".to_owned(),
        Kind::Image => "name from `images`".to_owned(),
        Kind::Field => "text of the screen".to_owned(),
        Kind::Condition => "condition of the screen".to_owned(),
        Kind::Action => "button of the screen".to_owned(),
    }
}
