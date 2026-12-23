//! Набір для нейронки: що він обіцяє, те й приймається.

#![allow(clippy::panic)]

use kg_theme::{
    BUILT_IN, EXAMPLES, LOCK, Problem, WISH_MAX, extract, kit, prompt, read, retry, words,
};

fn errors(problems: &[Problem]) -> Vec<String> {
    let errors = problems.iter().filter(|problem| !problem.warning);
    errors.map(ToString::to_string).collect()
}

#[test]
fn examples_are_accepted() {
    for (about, file) in EXAMPLES {
        let (design, problems) = read(file);
        assert!(design.is_some(), "{about}: {:?}", errors(&problems));
        assert!(kit().contains(file.trim_end()), "{about}");
    }
}

/// Дизайн для тих, хто погано бачить, тримає WCAG усюди, а не лише там, де без цього помилка.
#[test]
fn the_contrast_design_has_no_warnings() {
    let (_, file) = BUILT_IN
        .iter()
        .find(|(name, _)| *name == "contrast")
        .expect("a contrast design");
    let (design, problems) = read(file);
    assert!(design.is_some());
    assert_eq!(problems, []);
}

/// Екран блокування дивиться й той, хто не може змінити вигляд: до пароля вибору немає. І чужий
/// дизайн не бере його за основу.
#[test]
fn the_lock_screen_has_no_warnings_and_is_nobodys_base() {
    let (design, problems) = read(LOCK);
    assert!(design.is_some());
    assert_eq!(problems, []);
    assert!(BUILT_IN.iter().all(|(name, _)| *name != "lock"));
}

/// Чого немає в документі, того нейронка не знає, а чого немає в таблицях, того не вигадає.
#[test]
fn the_kit_names_everything() {
    let kit = kit();
    let mut keys: Vec<String> = words::slot_keys().collect();
    keys.extend(words::WIDGETS.iter().map(|widget| widget.key.to_owned()));
    keys.extend(words::TEXTS.iter().map(|role| role.key.to_owned()));
    keys.extend(words::metrics().map(|(_, prop)| prop.key.to_owned()));
    for screen in words::SCREENS {
        keys.push(screen.key.to_owned());
        keys.extend(screen.parts.iter().map(|part| part.key.to_owned()));
        keys.extend(screen.fields.iter().map(|field| field.key.to_owned()));
        keys.extend(screen.actions.iter().map(|(key, _)| (*key).to_owned()));
        keys.extend(screen.flags.iter().map(|(key, _)| (*key).to_owned()));
    }
    keys.push("images".to_owned());
    for key in keys {
        assert!(kit.contains(&format!("`{key}`")), "{key}");
    }
    // Нейронки з коротким вікном теж мають його прочитати разом із відповіддю.
    assert!(kit.len() < 60_000, "{}", kit.len());
}

#[test]
fn an_answer_is_found_among_the_words() {
    const FILE: &str = "{\"kilogram_design\": 1, \"name\": \"T\"}";
    for answer in [
        FILE.to_owned(),
        format!("\n  {FILE}\n"),
        format!("Here it is:\n```json\n{FILE}\n```\nEnjoy! }}"),
        format!("```\n{FILE}\n```"),
        format!("Was:\n```json\n{{\"a\": 1}}\n```\nNow:\n```json\n{FILE}\n```"),
        format!("Sure! {FILE} That is all."),
        // Відповідь обірвалась на кінці огорожі.
        format!("```json\n{FILE}"),
    ] {
        assert_eq!(extract(&answer), FILE, "{answer}");
        assert!(read(extract(&answer)).0.is_some(), "{answer}");
    }
    for (answer, found) in [
        ("", ""),
        ("no design", "no design"),
        ("} {", "} {"),
        ("```", "```"),
    ] {
        assert_eq!(extract(answer), found);
        assert!(!errors(&read(extract(answer)).1).is_empty(), "{answer}");
    }
}

#[test]
fn a_wish_is_only_text() {
    let long = prompt(&"щ".repeat(WISH_MAX * 2));
    assert_eq!(long.matches('щ').count(), WISH_MAX);
    let clean = prompt("dark\u{202e}\u{0}\nand\tgreen");
    assert!(clean.ends_with("# The wish\n\ndark\nand green\n"));
    // Без побажання — теж готовий промпт.
    assert!(prompt("  \n").contains("# The wish\n\nSomething"));
}

#[test]
fn a_refusal_goes_back_with_places() {
    let (_, problems) =
        read(r#"{"kilogram_design": 1, "name": "T", "tokens": {"light": {"window_bg": "blue"}}}"#);
    let text = retry(&problems);
    assert!(
        text.contains("- /tokens/light/window_bg (line 1)"),
        "{text}"
    );
}

/// Документ у git — той самий, що вбудований у застосунок.
#[test]
fn the_kit_in_the_repository_is_fresh() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/design-kit.md");
    let saved = std::fs::read_to_string(path).expect("docs/design-kit.md");
    assert!(saved == kit(), "run: python3 scripts/design.py");
}
