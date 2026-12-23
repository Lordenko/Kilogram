//! Дизайн із командного рядка: перевірити файл, вивести схему чи Dart.
//!
//! Інструмент розробника й автора дизайну: у пакет застосунку не входить і до ядра не звертається.
#![forbid(unsafe_code)]

use std::io::Write as _;
use std::process::ExitCode;

const USAGE: &str = "usage: kg-design check <file> | kit | schema | dart";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let (text, code) = match args.as_slice() {
        ["check", path] => check(path),
        ["kit"] => (kg_theme::kit(), ExitCode::SUCCESS),
        ["schema"] => (kg_theme::schema(), ExitCode::SUCCESS),
        ["dart"] => match (kg_theme::standard(), kg_theme::lock()) {
            (Some(standard), Some(lock)) => (kg_theme::dart(&standard, &lock), ExitCode::SUCCESS),
            _ => {
                let files = [include_str!("../../designs/standard.json"), kg_theme::LOCK];
                let problems = files.map(|file| lines(&kg_theme::read(file).1));
                (problems.concat(), ExitCode::FAILURE)
            }
        },
        _ => (USAGE.to_owned(), ExitCode::from(2)),
    };
    // Закритий канал (`| head`) — не помилка дизайну.
    let _ = writeln!(std::io::stdout(), "{}", text.trim_end());
    code
}

fn check(path: &str) -> (String, ExitCode) {
    let Ok(text) = std::fs::read_to_string(path) else {
        return (
            "cannot read the file as UTF-8".to_owned(),
            ExitCode::from(2),
        );
    };
    let (design, problems) = kg_theme::read(&text);
    match design {
        Some(design) => (
            format!("{}ok: {}", lines(&problems), design.name),
            ExitCode::SUCCESS,
        ),
        None => (lines(&problems), ExitCode::FAILURE),
    }
}

fn lines(problems: &[kg_theme::Problem]) -> String {
    problems
        .iter()
        .map(|problem| format!("{problem}\n"))
        .collect()
}
