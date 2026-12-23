//! Формат зовні: що читається, що відхиляється й з яким місцем.

#![allow(clippy::panic)]

use kg_theme::words::{self, CONTRASTS, PAINTS, SCREENS, WIDGETS};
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
            ",\n\"tokens\": {\"light\": {\n\"list_bgg\": \"#ffffff\"}}",
            "/tokens/light/list_bgg",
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
                r#"{{"type":"pad","left":60,"right":60,"child":{{"type":"row","gap":40,"children":[{BADGES},{TITLE}]}}}}"#
            ),
            "within 260 px of width",
        ),
        (
            format!(
                r#"{{"type":"column","children":[{{"type":"avatar","size":60}},{{"type":"row","children":[{BADGES},{TITLE}]}}]}}"#
            ),
            "within list.row_height (62 px)",
        ),
        (
            format!(r#"{{"type":"pad","flex":1,"child":{TITLE}}}"#),
            "flex only inside",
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

    // Прозоре рахується разом із тим, що під ним.
    let (_, text) = first(r##", "tokens": {"light": {"list_name": "#00000020"}}"##);
    assert!(text.contains("#00000020"), "{text}");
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
    let fresh = kg_theme::dart(&standard().expect("the standard design"));
    assert!(
        squeeze(&saved) == squeeze(&fresh),
        "run: python3 scripts/design.py"
    );
}
