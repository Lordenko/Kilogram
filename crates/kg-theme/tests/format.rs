//! Формат зовні: що читається, що відхиляється й з яким місцем.

#![allow(clippy::panic)]

use kg_theme::words::{self, CONTRASTS, Grade, PAINTS, SCREENS, Vary, WIDGETS};
use kg_theme::{Problem, encode, read, standard};

/// Дизайн із розділами `body` поверх стандартного.
fn with(body: &str) -> String {
    format!("{{\"kilogram_design\": 1, \"name\": \"T\"{body}}}")
}

fn problems(body: &str) -> Vec<Problem> {
    let (design, problems) = read(&with(body));
    assert_eq!(
        design.is_none(),
        problems.iter().any(|problem| !problem.warning),
        "{problems:?}"
    );
    problems
}

/// Перша помилка: місце й що побачено.
fn first(body: &str) -> (String, String) {
    let Some(problem) = problems(body).into_iter().next() else {
        panic!("no problem in {body}");
    };
    assert!(!problem.warning, "{problem}");
    (problem.pointer.clone(), problem.to_string())
}

/// Екран `chat_row` із цим деревом.
fn row(tree: &str) -> String {
    format!(", \"screens\": {{\"chat_row\": {tree}}}")
}

const TITLE: &str =
    r#"{"type":"text","field":"title","style":"list_name","color":"list_name","flex":1}"#;
const BADGES: &str = r#"{"type":"secret_badge"},{"type":"peer_badges"}"#;

#[test]
fn the_standard_design_is_valid_and_complete() {
    let design = standard().expect("the standard design");
    assert_eq!(design.light.colors.len(), words::slots());
    assert_eq!(design.screens.len(), SCREENS.len());
    assert!(encode(&design).len() > 2 * words::slots());
}

#[test]
fn an_empty_change_is_the_standard_design() {
    let (design, problems) = read(&with(""));
    assert_eq!(problems, []);
    assert_eq!(
        encode(&design.expect("a design")),
        encode(&standard().expect("the standard design")),
    );
}

#[test]
fn a_change_reaches_everything_that_refers_to_it() {
    let (design, problems) = read(&with(
        r##", "tokens": {"light": {"window_bg": "#fffff0"}}, "components": {"bubble": {"radius": 4.5}}"##,
    ));
    let design = design.unwrap_or_else(|| panic!("{problems:?}"));
    let slot = |key: &str| words::slot_keys().position(|name| name == key).expect(key);
    for key in [
        "window_bg",
        "list_bg",
        "header_bg",
        "bubble_bg_in",
        "composer_bg",
    ] {
        let color = design.light.colors.get(slot(key)).expect(key);
        assert_eq!(color.to_string(), "#fffff0", "{key}");
        assert_ne!(design.dark.colors.get(slot(key)), Some(color), "{key}");
    }
    let radius = words::metrics().position(|(c, prop)| c.key == "bubble" && prop.key == "radius");
    assert_eq!(design.metrics.get(radius.expect("a radius")), Some(&450));
}

#[test]
fn a_problem_says_where_it_is() {
    for (body, pointer, says) in [
        (", \"tokenz\": {}", "/tokenz", "did you mean \"tokens\"?"),
        (
            ",\n\"components\": {\"list\": {\n\"row_heigth\": 60}}",
            "/components/list/row_heigth",
            "(line 3)",
        ),
        (
            r#", "tokens": {"light": {"list_bg": "blue"}}"#,
            "/tokens/light/list_bg",
            "got \"blue\"",
        ),
        (
            r##", "tokens": {"light": {"list_bg": "#12345"}}"##,
            "/tokens/light/list_bg",
            "#RRGGBB",
        ),
        (
            r##", "tokens": {"dark": {"bubble_bg": "#123456"}}"##,
            "/tokens/dark/bubble_bg",
            "bubble_bg_in and bubble_bg_out",
        ),
        (
            r#", "tokens": {"light": {"line": "shadow", "shadow": "line"}}"#,
            "/tokens/light/line",
            "a circle of roles",
        ),
        (
            r#", "tokens": {"text": {"message": {"size": 6}}}"#,
            "/tokens/text/message/size",
            "a number from 12 to 28, got 6",
        ),
        (
            r#", "components": {"bubble": {"tail": "yes"}}"#,
            "/components/bubble/tail",
            "true or false",
        ),
        (
            r#", "components": {"chat": {"image": "paper"}}"#,
            "/components/chat/image",
            "a name from `images`",
        ),
        (
            r#", "images": {"paper": "https://example.org/a.png"}"#,
            "/images/paper",
            "base64",
        ),
        (
            r#", "images": {"paper": "aGVsbG8="}"#,
            "/images/paper",
            "unknown image format",
        ),
        (
            r#", "base": "mine""#,
            "/base",
            "a built-in design: standard",
        ),
    ] {
        let (at, text) = first(body);
        assert_eq!(at, pointer, "{text}");
        assert!(text.contains(says), "{text} — {says}");
    }
}

#[test]
fn a_broken_file_says_the_line() {
    for (text, says) in [
        (
            "",
            "/ (line 1): expected a JSON value, got the end of the file",
        ),
        ("[]", "\"kilogram_design\": 1"),
        (
            "{\"kilogram_design\": 2, \"name\": \"T\"}",
            "format version 1, got 2",
        ),
        (
            "{\"kilogram_design\": 1,\n\"name\": \"T\",\n\"name\": \"U\"}",
            "(line 3): expected each key once",
        ),
        (
            "{\"kilogram_design\": 1\n\"name\": \"T\"}",
            "(line 2): expected `,` or `}`",
        ),
        ("{\"kilogram_design\": 01}", "a number"),
        (
            "{\"kilogram_design\": 1, \"name\": \"a\u{202e}b\"}",
            "without invisible ones",
        ),
        ("{\"kilogram_design\": 1}", "a name up to 64"),
    ] {
        let (design, problems) = read(text);
        assert!(design.is_none(), "{text}");
        let first = problems.first().expect("a problem").to_string();
        assert!(first.contains(says), "{first} — {says}");
    }
    // Поблажки, без яких нейронки не проходять із першого разу.
    let (design, problems) = read(&with(", /* note */ \"tokens\": {}, // end\n"));
    assert!(design.is_some(), "{problems:?}");
}

#[test]
fn what_must_be_seen_cannot_be_hidden() {
    let good = format!(r#"{{"type":"row","children":[{BADGES},{TITLE}]}}"#);
    assert_eq!(problems(&row(&good)), []);
    for (tree, says) in [
        (
            format!(r#"{{"type":"row","children":[{TITLE},{{"type":"peer_badges"}}]}}"#),
            "\"secret_badge\" always visible",
        ),
        (
            format!(r#"{{"type":"row","children":[{BADGES}]}}"#),
            "a text with \"title\" always visible",
        ),
        (
            format!(
                r#"{{"type":"row","children":[{TITLE},{{"type":"peer_badges"}},{{"type":"secret_badge","show_if":"is_group"}}]}}"#
            ),
            "none (not is_group)",
        ),
        (
            format!(
                r#"{{"type":"row","children":[{TITLE},{{"type":"row","hide_if":"is_muted","children":[{BADGES}]}}]}}"#
            ),
            "none (is_muted)",
        ),
        (
            format!(r#"{{"type":"row","children":[{TITLE},{BADGES},{{"type":"secret_badge"}}]}}"#),
            "one \"secret_badge\" at a time",
        ),
        (
            format!(r#"{{"type":"stack","children":[{good},{{"type":"avatar","size":46}}]}}"#),
            "another widget above it",
        ),
        (
            format!(
                r#"{{"type":"row","children":[{TITLE},{{"type":"peer_badges"}},{{"type":"size","width":2,"child":{{"type":"secret_badge"}}}}]}}"#
            ),
            "would be cut",
        ),
    ] {
        let found = problems(&row(&tree));
        let text: Vec<_> = found.iter().map(ToString::to_string).collect();
        assert!(
            text.iter().any(|text| text.contains(says)),
            "{text:#?} — {says}"
        );
    }
    // Дві умови, що доповнюють одна одну, — той самий віджет завжди один.
    let either = format!(
        r#"{{"type":"row","children":[{TITLE},{{"type":"peer_badges"}},{{"type":"secret_badge","show_if":"is_open"}},{{"type":"secret_badge","hide_if":"is_open"}}]}}"#
    );
    assert_eq!(problems(&row(&either)), []);
}

#[test]
fn a_tree_must_fit() {
    let long = TITLE.replace(",\"flex\":1", "");
    for (tree, says) in [
        (
            format!(r#"{{"type":"row","children":[{BADGES},{long}]}}"#),
            "\"flex\": 1 here",
        ),
        (
            format!(
                r#"{{"type":"pad","left":64,"right":64,"child":{{"type":"row","gap":64,"children":[{BADGES},{TITLE}]}}}}"#
            ),
            "within 310 px of width",
        ),
        (
            format!(
                r#"{{"type":"column","children":[{{"type":"avatar","size":60}},{{"type":"row","children":[{BADGES},{TITLE}]}}]}}"#
            ),
            "within 62 px of list.row_height",
        ),
        (
            format!(r#"{{"type":"pad","flex":1,"child":{TITLE}}}"#),
            "flex only inside",
        ),
        // Проміжки теж займають місце.
        (
            format!(
                r#"{{"type":"row","children":[{0},{0},{0},{0},{BADGES},{TITLE}]}}"#,
                r#"{"type":"gap","size":64}"#
            ),
            "within 310 px of width",
        ),
        // Частка ділить вільне, а не гарантує своє.
        (
            format!(
                r#"{{"type":"row","children":[{BADGES},{},{{"type":"gap","flex":10}}]}}"#,
                TITLE.replace("\"flex\":1", "\"flex\":0.01")
            ),
            "within 310 px of width",
        ),
        // Лінія, яка не просто в рядку, лягає вшир.
        (
            format!(
                r#"{{"type":"row","children":[{BADGES},{TITLE},{{"type":"pad","left":1,"child":{{"type":"line","color":"line"}}}}]}}"#
            ),
            "\"flex\": 1 here",
        ),
        // Необов'язкове, більше за своє місце, лягло б на сусідів.
        (
            format!(
                r#"{{"type":"row","children":[{BADGES},{TITLE},{{"type":"size","width":4,"child":{{"type":"avatar","size":46}}}}]}}"#
            ),
            "would be cut",
        ),
    ] {
        let found = problems(&row(&tree));
        let text: Vec<_> = found.iter().map(ToString::to_string).collect();
        assert!(
            text.iter().any(|text| text.contains(says)),
            "{text:#?} — {says}"
        );
    }
    let (_, text) = first(
        r#", "screens": {"bubble": {"type":"column","children":[{"type":"content"},{"type":"gap","size":1,"flex":1}]}}"#,
    );
    assert!(text.contains("a height that follows the content"), "{text}");
    let (_, text) = first(
        r#", "screens": {"composer": {"type":"row","align":"stretch","children":[{"type":"message_field","flex":1},{"type":"send_button"}]}}"#,
    );
    assert!(text.contains("a height that follows the content"), "{text}");
}

/// Перша помилка, у якій є `says`.
#[track_caller]
fn says(body: &str, says: &str) {
    let found = problems(body);
    let text: Vec<_> = found
        .iter()
        .filter(|problem| !problem.warning)
        .map(ToString::to_string)
        .collect();
    assert!(
        text.iter().any(|text| text.contains(says)),
        "{text:#?} — {says}"
    );
}

#[test]
fn nothing_squeezes_what_must_be_seen() {
    let list = |tree: &str| format!(", \"screens\": {{\"list\": {{{tree}}}}}");
    let column = r#""type":"column","align":"stretch","children":"#;
    // Скільки займе попередження, наперед не знає ніхто: ні розміру, ні частки йому не задати.
    let rest = r#"{"type":"list_header"},{"type":"chat_list","flex":1}"#;
    says(
        &list(&format!(
            r#"{column}[{{"type":"size","height":0,"child":{{"type":"notices"}}}},{rest}]"#
        )),
        "no fixed height here",
    );
    says(
        &list(&format!(
            r#"{column}[{{"type":"notices","flex":0.01}},{rest}]"#
        )),
        "no \"flex\" here",
    );
    says(
        &list(&format!(
            r#"{column}[{{"type":"list_header"}},{{"type":"notices"}},{{"type":"size","height":0,"child":{{"type":"chat_list"}}}}]"#
        )),
        "no fixed height here",
    );
    says(
        &list(&format!(
            r#"{column}[{{"type":"list_header"}},{{"type":"notices"}},{{"type":"chat_list","flex":0.01}},{{"type":"gap","flex":10}}]"#
        )),
        "height of the smallest window",
    );
    // А поділити місце там, де всередині є кому рости, можна.
    let found = problems(&list(&format!(
        r#"{column}[{{"type":"list_header"}},{{"type":"column","flex":1,"align":"stretch","children":[{{"type":"notices"}},{{"type":"chat_list","flex":1}}]}}]"#
    )));
    assert_eq!(found, []);

    let boxes = |side: &str, size: u32| {
        format!(r#"{{"type":"size","{side}":{size},"child":{{"type":"gap"}}}}"#)
    };
    let (tall, wide) = (boxes("height", 200), boxes("width", 600));
    says(
        &format!(
            r#", "screens": {{"chat": {{{column}[{{"type":"chat_header"}},{{"type":"strips"}},{tall},{tall},{{"type":"messages","flex":1}},{{"type":"composer"}}]}}}}"#
        ),
        "height of the smallest window",
    );
    says(
        &format!(
            r#", "screens": {{"main": {{"type":"row","align":"stretch","children":[{{"type":"list_pane"}},{wide},{{"type":"chat_pane","flex":1}}]}}}}"#
        ),
        "px of width (window.list_width",
    );
    says(
        &format!(
            r#", "screens": {{"bubble": {{"type":"row","children":[{wide},{{"type":"content","flex":1}}]}}}}"#
        ),
        "px of width (a chat 360 px wide",
    );
    // Поля бульбашки — теж місце.
    says(
        r#", "components": {"bubble": {"margin_near": 60, "margin_far": 200, "avatar": 48}}"#,
        "px of width (a chat 360 px wide",
    );
    // Дерево — з основи: рядка в цьому файлі воно не має.
    let (at, text) = first(r#", "components": {"bubble": {"margin_far": 200, "avatar": 48}}"#);
    assert!(at == "/screens/bubble" && !text.contains("(line"), "{text}");
    // І відступи рядка в списку.
    says(
        r#", "components": {"window": {"list_width": 260}, "list": {"row_inset": 10}}"#,
        "within 240 px of width",
    );
    // Без частки текст у рядку не переноситься, а шапка не розкладається зовсім.
    says(
        r#", "screens": {"bubble": {"type":"row","children":[{"type":"content"}]}}"#,
        "\"flex\": 1 here",
    );
    says(
        &format!(
            r#", "screens": {{"chat": {{{column}[{{"type":"row","children":[{{"type":"chat_header"}}]}},{{"type":"strips"}},{{"type":"messages","flex":1}},{{"type":"composer"}}]}}}}"#
        ),
        "\"flex\": 1 here",
    );
    // Більший кегль — вищий рядок.
    says(
        r#", "tokens": {"text": {"list_text": {"size": 28}}}"#,
        "within 62 px of list.row_height",
    );
    says(
        r#", "screens": {"list_header": {"type":"row","children":[{"type":"button","action":"open_menu","color":"icon_fg"},{"type":"search_field","flex":1}]}}"#,
        "a button with \"lock\" always visible",
    );
    let small = TITLE.replace("\"style\":\"list_name\"", "\"style\":\"badge\"");
    says(
        &row(&format!(
            r#"{{"type":"row","children":[{BADGES},{small}]}}"#
        )),
        "at least 12 px",
    );
}

/// Дизайн, у якому порад більше, ніж межа на помилки: сірі іконки на тлах обох тем.
fn many_warnings(composer: &str) -> String {
    const UNDER: &[&str] = &[
        "window_bg",
        "header_bg",
        "composer_bg",
        "search_bg",
        "search_bg_active",
        "chat_bg_1",
        "chat_bg_2",
        "chat_bg_3",
        "chat_bg_4",
    ];
    // Лише ті, що й сірими не помилка: не тло й не те, що мусить читатись.
    let strict = |key: &str| {
        CONTRASTS.iter().any(|pair| {
            pair.over == key
                && (!UNDER.contains(&pair.under) || matches!(pair.grade, Grade::Text | Grade::Mark))
        })
    };
    let over: Vec<_> = PAINTS
        .iter()
        .filter(|paint| paint.vary == Vary::One && !paint.key.contains("_bg"))
        .map(|paint| paint.key)
        .filter(|key| !UNDER.contains(key) && !strict(key))
        .collect();
    let all = |color: &str| {
        let colors: Vec<_> = over
            .iter()
            .map(|key| format!("\"{key}\": \"{color}\""))
            .collect();
        colors.join(",")
    };
    let (light, dark) = (all("#a0a0a0"), all("#5c5c5c"));
    let mut icons = over.iter().flat_map(|over| {
        UNDER.iter().map(move |under| {
            format!(
                r#"{{"type":"surface","color":"{under}","child":{{"type":"icon","name":"group","color":"{over}","size":8}}}}"#
            )
        })
    });
    let title =
        r#"{"type":"text","field":"title","style":"header_title","color":"header_title","flex":1}"#;
    let screens = [
        (
            "main",
            r#"{"type":"row","align":"stretch","children":[{"type":"list_pane"},{"type":"chat_pane","flex":1}]}"#.to_owned(),
        ),
        (
            "list",
            r#"{"type":"column","align":"stretch","children":[{"type":"list_header"},{"type":"notices"},{"type":"chat_list","flex":1}]}"#.to_owned(),
        ),
        (
            "list_header",
            r#"{"type":"row","children":[{"type":"button","action":"open_menu","color":"window_fg"},{"type":"button","action":"lock","color":"window_fg"}]}"#.to_owned(),
        ),
        (
            "chat",
            r#"{"type":"column","align":"stretch","children":[{"type":"chat_header"},{"type":"strips"},{"type":"messages","flex":1},{"type":"composer"}]}"#.to_owned(),
        ),
        (
            "chat_header",
            format!(r#"{{"type":"row","children":[{{"type":"back"}},{BADGES},{title},{{"type":"chat_menu"}}]}}"#),
        ),
    ]
    .map(|(key, tree)| {
        let layers: Vec<_> = icons.by_ref().take(90).collect();
        format!(
            r#""{key}": {{"type":"stack","children":[{},{{"type":"surface","color":"window_bg","child":{tree}}}]}}"#,
            layers.join(",")
        )
    });
    format!(
        r#", "tokens": {{"light": {{{light},{}}}, "dark": {{{dark}}}}}, "screens": {{{}, "composer": {composer}}}"#,
        // Стандартний фон чату у світлій темі для сірого затемний.
        [1, 2, 3, 4]
            .map(|at| format!("\"chat_bg_{at}\": \"#ffffff\""))
            .join(","),
        screens.join(",")
    )
}

/// Поради не закривають собою помилку, а завелике дерево не з'їдає хвилин.
#[test]
fn a_check_never_stops_half_way() {
    let fine =
        r#"{"type":"row","children":[{"type":"message_field","flex":1},{"type":"send_button"}]}"#;
    let found = problems(&many_warnings(fine));
    let more = found.last().expect("many problems").to_string();
    assert!(found.iter().all(|problem| problem.warning), "{found:#?}");
    assert!(more.contains("got 360 more"), "{more}");
    says(
        &many_warnings(r#"{"type":"row","children":[{"type":"send_button"}]}"#),
        "\"message_field\" always visible",
    );

    // Кожен шар удвоює кількість тел: перелічити всі не можна, тож так не можна й робити.
    let mut tree = format!(r#"{{"type":"row","children":[{BADGES},{TITLE}]}}"#);
    let layer =
        |color: &str| format!(r#"{{"type":"surface","color":"{color}","child":{{"type":"gap"}}}}"#);
    let see_through = [
        "line",
        "shadow",
        "layer_bg",
        "select",
        "scroll_bar",
        "media_bg",
        "service_bg",
    ];
    for _ in 0..8 {
        let layers: Vec<_> = see_through.iter().map(|color| layer(color)).collect();
        tree = format!(
            r#"{{"type":"stack","children":[{},{tree}]}}"#,
            layers.join(",")
        );
    }
    let start = std::time::Instant::now();
    says(&row(&tree), "fewer see-through layers");
    assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
}

#[test]
fn text_must_differ_from_what_is_under_it() {
    let (at, text) = first(r##", "tokens": {"light": {"bubble_text_in": "#eeeeee"}}"##);
    assert_eq!(at, "/tokens/light/bubble_text_in");
    assert!(text.contains("at least 4.5:1 with bubble_bg_in"), "{text}");

    // Нічого обов'язкового — лише порада.
    let found = problems(r##", "tokens": {"light": {"list_date": "#aaaaaa"}}"##);
    assert!(
        !found.is_empty() && found.iter().all(|problem| problem.warning),
        "{found:?}"
    );

    // Тло, яке поклало саме дерево.
    let tree = format!(
        r#"{{"type":"surface","color":"window_fg","child":{{"type":"row","children":[{BADGES},{TITLE}]}}}}"#
    );
    let (at, text) = first(&row(&tree));
    assert!(
        at.ends_with("/list_name") && text.contains("with window_fg"),
        "{text}"
    );

    // Тло, під яким уже нічого немає, прозорим не буває.
    says(
        r##", "tokens": {"light": {"bubble_bg_in": "#ffffff00", "chat_bg_1": "#000000"}}"##,
        "without transparency",
    );
    says(
        r##", "tokens": {"dark": {"list_bg_active": "#2b527880"}}"##,
        "without transparency",
    );
    // А решта рахується разом із ним.
    says(
        r##", "tokens": {"light": {"search_bg": "#99999901", "placeholder_fg": "#ffffff"}}"##,
        "with search_bg",
    );
    // Позначки шахраїв — вбудовані, але тло під ними кладе дерево.
    let hidden = format!(
        r#"{{"type":"row","children":[{{"type":"secret_badge"}},{{"type":"surface","color":"list_scam","child":{{"type":"peer_badges"}}}},{TITLE}]}}"#
    );
    says(&row(&hidden), "with list_scam");
    // Прямо на фото чи на літерах — невідомо на чому.
    says(
        r#", "screens": {"chat_header": {"type":"stack","children":[{"type":"status"},{"type":"row","children":[{"type":"back"},{"type":"secret_badge"},{"type":"peer_badges"},{"type":"text","field":"title","style":"header_title","color":"header_title","flex":1},{"type":"chat_menu"}]}]}}"#,
        "put a surface between",
    );

    // Прозоре рахується разом із тим, що під ним.
    let (_, text) = first(r##", "tokens": {"light": {"list_name": "#00000020"}}"##);
    assert!(text.contains("#00000020"), "{text}");
}

/// Нейронка називає не всі ролі, що лежать на зміненому тлі.
#[test]
fn a_colour_nobody_named_is_moved_to_a_readable_one() {
    let slot = |name: &str| words::slot_keys().position(|key| key == name).unwrap();
    // `service_fg` іде за `accent_fg`, а тло під ним — з основи.
    let body = r##", "tokens": {"dark": {"accent_fg": "#121018", "accent_bg": "#b48ead"}}"##;
    let (design, problems) = read(&with(body));
    let design = design.expect("a design");
    assert!(problems.iter().all(|problem| problem.warning));
    let moved = |name: &str| {
        let at = format!("/tokens/dark/{name}");
        let found = problems.iter().find(|problem| problem.pointer == at);
        found.map(ToString::to_string).unwrap_or_default()
    };
    assert!(moved("service_fg").contains("#121018 from the base, changed to"));
    let named = design.dark.colors[slot("accent_fg")];
    assert_eq!(named.to_string(), "#121018");
    let service = design.dark.colors[slot("service_fg")];
    let under = design.dark.colors[slot("service_bg")];
    let seen = |color: kg_theme::Color| color.over(kg_theme::Color::BLACK);
    assert!(seen(service).contrast(seen(under)) >= 4.5);

    // Назване — слово автора: не читається, то й не приймається, а в помилці — його колір.
    let (at, text) =
        first(r##", "tokens": {"dark": {"service_fg": "#121018", "service_bg": "#1e2c3b"}}"##);
    assert!(
        at.ends_with("service_fg") && text.contains("#121018"),
        "{text}"
    );
    // Головного тла за текстом не міняємо.
    says(
        r##", "tokens": {"light": {"window_fg": "#ffffff"}}"##,
        "with window_bg #ffffff",
    );
    // Вигадана роль дизайну не псує.
    let found = problems_of(r##", "tokens": {"light": {"list_bgg": "#ffffff"}}"##);
    assert!(found.contains("did you mean \"list_bg\"?, got \"list_bgg\", ignored"));
}

fn problems_of(body: &str) -> String {
    let all = problems(body);
    all.iter().map(ToString::to_string).collect()
}

/// На картинці є не лише найтемніше й найсвітліше, а й усе між ними.
#[test]
fn a_picture_is_every_colour_in_it() {
    // Чорний піксель, сірий #757575 і білий; два прозорі.
    let gray = "iVBORw0KGgoAAAANSUhEUgAAAAMAAAABCAYAAAAb4BS0AAAAEklEQVR4nGNgYGD4X1pa+h8EACGOB1pIN+tyAAAAAElFTkSuQmCC";
    let clear = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAYAAAD0In+KAAAAC0lEQVR4nGNggAIAAAkAAftSuKkAAAAASUVORK5CYII=";
    let body = |image: &str, color: &str| {
        format!(
            r##", "tokens": {{"light": {{"list_name": "{color}"}}}}, "images": {{"paper": "{image}"}}, "screens": {{"chat_row": {{"type":"surface","image":"paper","child":{{"type":"row","children":[{{"type":"surface","color":"list_bg","child":{{"type":"secret_badge"}}}},{{"type":"surface","color":"list_bg","child":{{"type":"peer_badges"}}}},{TITLE}]}}}}}}"##
        )
    };
    says(&body(gray, "#757575"), "the picture");
    says(&body(gray, "#000000"), "the picture");
    // Крізь прозоре видно біле тло списку: чорне на ньому читається, а біле ні.
    says(&body(clear, "#ffffff"), "the picture");
    // Колір тієї самої поверхні — під картинкою, а не над нею.
    let both = body(gray, "#000000").replace(
        r#""type":"surface","image""#,
        r#""type":"surface","color":"list_bg","image""#,
    );
    assert!(both.contains(r#""color":"list_bg","image""#));
    says(&both, "the picture");
}

/// Чорна картинка впівсили на білому — сіра, і сірого напису на ній не видно, хоч він і читався б
/// на кожному з них.
#[test]
fn a_faint_picture_is_mixed_with_what_is_under_it() {
    let black = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAAC0lEQVR4nGNgAAIAAAUAAXpeqz8AAAAASUVORK5CYII=";
    let body = |opacity: f64| {
        format!(
            r##", "tokens": {{"light": {{"chat_bg_1": "#ffffff", "chat_bg_2": "#ffffff", "chat_bg_3": "#ffffff", "chat_bg_4": "#ffffff", "service_bg": "#00000000", "service_fg": "#808080"}}}}, "components": {{"chat": {{"image": "ink", "image_opacity": {opacity}}}}}, "images": {{"ink": "{black}"}}"##
        )
    };
    let blamed = |opacity: f64| problems_of(&body(opacity)).contains("/tokens/light/service_fg");
    assert!(blamed(0.5) && !problems(&body(0.0)).iter().any(|p| !p.warning));
}

/// Знаки захисту й справжності малює лише застосунок: дизайн поставив би їх біля будь-кого.
#[test]
fn signs_of_trust_are_not_drawn_by_a_design() {
    for sign in ["lock", "unlock", "verified_star", "verified_check"] {
        let icon = format!(r#"{{"type":"icon","name":"{sign}","color":"list_name","size":12}}"#);
        says(
            &row(&format!(
                r#"{{"type":"row","children":[{BADGES},{TITLE},{icon}]}}"#
            )),
            "only the application itself draws this one",
        );
        let kit = kg_theme::kit();
        let icons = kit.lines().find(|line| line.contains("Icons: "));
        assert!(
            !icons
                .unwrap()
                .replace('.', ",")
                .contains(&format!(" {sign},"))
        );
    }
}

/// Кут поверхні її кольору не має: позначка в ньому лежить на тлі батька.
#[test]
fn a_rounded_corner_shows_what_is_under_the_surface() {
    let body = |inside: &str| {
        row(&format!(
            r#"{{"type":"surface","color":"list_name","radius":20,"child":{inside}}}"#
        ))
    };
    let white = r#""type":"text","field":"title","style":"list_name","color":"list_bg","flex":1"#;
    let line = |around: &str| {
        let badges = r#"{"type":"surface","color":"list_bg","child":{"type":"secret_badge"}},{"type":"surface","color":"list_bg","child":{"type":"peer_badges"}}"#;
        let line = format!(r#"{{"type":"row","children":[{badges},{{{white}}}]}}"#);
        body(&around.replace("LINE", &line))
    };
    says(&line("LINE"), "list_bg");
    let deep = r#"{"type":"pad","left":8,"right":8,"top":8,"bottom":8,"child":LINE}"#;
    let found = problems(&line(deep));
    assert!(found.iter().all(|problem| problem.warning), "{found:?}");
}

#[test]
fn a_foreign_key_is_shown_short_and_plain() {
    let (at, text) = first(&format!(
        ", \"tokens\": {{\"text\": {{\"a\\u202eb{}\": {{}}}}}}",
        "x".repeat(500)
    ));
    assert!(!text.contains('\u{202e}') && at.len() < 100, "{text}");
}

#[test]
fn limits_hold() {
    let deep = |levels: usize| {
        let open = r#"{"type":"pad","child":"#.repeat(levels);
        format!("{open}{}{}", r#"{"type":"gap"}"#, "}".repeat(levels))
    };
    let text = problems(&row(&deep(20)));
    assert!(
        text.iter().any(|p| p.to_string().contains("16 nested")),
        "{text:?}"
    );
    let (design, found) = read(&"[".repeat(100_000));
    assert!(design.is_none() && found.len() == 1, "{found:?}");

    let many = vec![r#"{"type":"gap","size":0}"#; 300].join(",");
    let text = problems(&row(&format!(
        r#"{{"type":"row","children":[{BADGES},{TITLE},{many}]}}"#
    )));
    assert!(
        text.iter()
            .any(|p| p.to_string().contains("at most 200 widgets")),
        "{text:?}"
    );

    let bad: Vec<_> = (0..500).map(|n| format!("\"k{n}\": 1")).collect();
    let found = problems(&format!(", \"components\": {{{}}}", bad.join(",")));
    assert!(found.len() <= 41, "{}", found.len());

    let (design, _) = read(&with(&format!(
        ", \"tokens\": {{}} // {}",
        "x".repeat(300_000)
    )));
    assert!(design.is_none());
}

/// Кожне зображення — у межах, а разом — удвічі більше пам'яті, ніж дизайнові можна.
#[test]
fn pictures_share_one_limit() {
    let file = include_str!("../../../fuzz/seeds/design/two_large_pictures.json");
    let (design, problems) = read(file);
    assert!(design.is_none());
    let found: Vec<_> = problems.iter().map(|p| p.pointer.as_str()).collect();
    assert_eq!(found, ["/images/two"], "{problems:?}");
}

#[test]
fn the_vocabulary_is_consistent() {
    let slots: Vec<_> = words::slot_keys().collect();
    let mut unique = slots.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), slots.len());

    let plain = |text: &str| !text.contains(['"', '\\']) && !text.chars().any(char::is_control);
    let known = |paint: &str| PAINTS.iter().any(|found| found.key == paint);
    for pair in CONTRASTS {
        assert!(known(pair.over) && known(pair.under), "{pair:?}");
    }
    for paint in PAINTS {
        assert!(plain(paint.about), "{paint:?}");
    }
    for screen in SCREENS {
        assert!(known(screen.under) && plain(screen.about), "{}", screen.key);
        for part in screen.parts {
            assert!(
                !WIDGETS.iter().any(|widget| widget.key == part.key),
                "{}",
                part.key
            );
            assert!(part.paints.iter().all(|(paint, _)| known(paint)) && plain(part.about));
        }
        for need in screen.needs {
            assert!(screen.actions.iter().any(|(key, _)| key == need), "{need}");
        }
    }
}

/// Дужки й лапки схеми збігаються: це читає той самий розбирач, що й дизайн.
#[test]
fn the_schema_is_json() {
    let schema = kg_theme::schema();
    let (_, problems) = read(&schema);
    let first = problems.first().expect("not a design").to_string();
    assert!(first.contains("kilogram_design"), "{first}");
}

/// Dart у git — той самий, що дали б таблиці. Пробіли й кінцеві коми — справа `dart format`.
#[test]
fn generated_dart_is_fresh() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../app/lib/src/design/generated.dart"
    );
    let saved = std::fs::read_to_string(path).expect("generated.dart");
    let squeeze = |text: &str| -> String {
        let text: String = text.chars().filter(|c| !c.is_whitespace()).collect();
        text.replace(",]", "]")
            .replace(",}", "}")
            .replace(",;", ";")
    };
    let fresh = kg_theme::dart(
        &standard().expect("the standard design"),
        &kg_theme::lock().expect("the look of the lock screen"),
    );
    assert!(
        squeeze(&saved) == squeeze(&fresh),
        "run: python3 scripts/design.py"
    );
}
