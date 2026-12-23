//! Dart-бік словника: переліки, а стандартний дизайн і вигляд екрана блокування — константами.
//!
//! Перший кадр, закриті екрани й тести Flutter не чекають мосту: дизайн уже в коді. Свіжість файла
//! стереже тест `generated_dart_is_fresh`.

use std::fmt::Write as _;

use crate::design::Design;
use crate::encode::encode;
use crate::words::{self, FONTS, ICONS, PAINTS, SCREENS, TEXTS, Vary, WIDGETS};

/// Текст `app/lib/src/design/generated.dart` до `dart format`.
pub fn dart(standard: &Design, lock: &Design) -> String {
    let mut out = String::from(
        "// Згенеровано з crates/kg-theme/src/words.rs і designs/, руками не правити:\n\
         // `python3 scripts/design.py`.\n\n\
         /// Від чого залежить колір: ні від чого, від стану рядка, від того, чия бульбашка.\n\
         enum Vary { one, row, side }\n\n",
    );
    let mut slot = 0_usize;
    let colors = PAINTS.iter().map(|paint| {
        let vary = match paint.vary {
            Vary::One => "one",
            Vary::Row => "row",
            Vary::Side => "side",
        };
        let line = (paint.key, paint.about, format!("({slot}, Vary.{vary})"));
        slot = slot.saturating_add(paint.vary.tails().len());
        line
    });
    members(
        &mut out,
        "Роль кольору.",
        "ColorRole",
        colors,
        "const ColorRole(this.slot, this.vary);\n/// Перше місце в таблиці.\nfinal int slot;\nfinal Vary vary;\n",
    );
    let _ = write!(
        out,
        "/// Кольорів у таблиці.\nconst int colorSlots = {};\n\n",
        words::slots()
    );
    let texts = TEXTS
        .iter()
        .map(|role| (role.key, role.about, String::new()));
    members(&mut out, "Роль тексту.", "TextRole", texts, "");
    let metrics: Vec<_> = words::metrics()
        .map(|(component, prop)| (format!("{}_{}", component.key, prop.key), prop.about))
        .collect();
    let metrics = metrics
        .iter()
        .map(|(key, about)| (key.as_str(), *about, String::new()));
    members(&mut out, "Властивість компонента.", "Metric", metrics, "");
    let icons = ICONS
        .iter()
        .map(|icon| (icon.key, "", format!("('{}')", icon.key)));
    members(
        &mut out,
        "Іконка: файл у `assets/icons/`.",
        "AppIcon",
        icons,
        "const AppIcon(this.asset);\nfinal String asset;\n",
    );
    let screens = SCREENS
        .iter()
        .map(|screen| (screen.key, screen.about, String::new()));
    members(&mut out, "Дерево дизайну.", "DesignScreen", screens, "");
    for (about, name, keys) in [
        ("Поле тексту.", "DesignField", words::fields()),
        ("Умова показу.", "DesignFlag", words::flags()),
        ("Дія кнопки.", "DesignAction", words::actions()),
    ] {
        members(
            &mut out,
            about,
            name,
            keys.into_iter().map(|key| (key, "", String::new())),
            "",
        );
    }
    let widgets = WIDGETS.iter().map(|widget| {
        (
            widget.key,
            widget.about,
            format!("({})", widget.props.len()),
        )
    });
    let parts = words::parts()
        .into_iter()
        .map(|key| (key, "", "(0)".to_owned()));
    members(
        &mut out,
        "Вузол дерева: спершу віджети формату, далі вбудовані.",
        "DesignNode",
        widgets.chain(parts),
        "const DesignNode(this.cells);\n/// Скільки властивостей у вузла.\nfinal int cells;\n",
    );
    out.push_str("/// Родини вбудованих шрифтів за номером.\nconst List<String> fontFamilies = [");
    for (_, family) in FONTS {
        let _ = write!(out, "'{family}',");
    }
    out.push_str("];\n");
    for (about, name, design) in [
        ("Стандартний дизайн", "standardDesign", standard),
        ("Вигляд екрана блокування", "lockDesign", lock),
    ] {
        let _ = write!(
            out,
            "\n/// {about}, уже перевірений: порядок — crates/kg-theme/src/encode.rs.\n\
             const List<int> {name} = ["
        );
        for cell in encode(design) {
            let _ = write!(out, "{cell},");
        }
        out.push_str("];\n");
    }
    out
}

fn members<'a>(
    out: &mut String,
    about: &str,
    name: &str,
    members: impl Iterator<Item = (&'a str, &'a str, String)>,
    body: &str,
) {
    let _ = write!(out, "/// {about}\nenum {name} {{\n");
    for (key, about, args) in members {
        if !about.is_empty() {
            let _ = writeln!(out, "/// {about}");
        }
        let _ = writeln!(out, "{}{args},", camel(key));
    }
    if !body.is_empty() {
        let _ = write!(out, ";\n{body}");
    }
    out.push_str("}\n\n");
}

/// `list_bg` → `listBg`.
fn camel(key: &str) -> String {
    let mut name = String::with_capacity(key.len());
    let mut up = false;
    for c in key.chars() {
        if c == '_' {
            up = true;
        } else {
            name.push(if up { c.to_ascii_uppercase() } else { c });
            up = false;
        }
    }
    name
}
