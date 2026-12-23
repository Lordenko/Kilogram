//! Дизайн одним списком чисел: так він іде в Dart — і константою, і через міст.
//!
//! Порядок: кольори світлої, кольори темної, шрифт, розмір і насиченість кожної ролі тексту,
//! властивості компонентів, дерева екранів. Довжини відомі з `words`, тож у списку їх немає; і
//! читає його лише Dart тієї самої збірки (`app/lib/src/design/`).

use crate::design::{Branch, Design, What};
use crate::words::{self, SCREENS, Screen, WIDGETS};

/// Властивість не задано.
pub const NONE: i32 = i32::MIN;

pub fn encode(design: &Design) -> Vec<i32> {
    let mut cells = Vec::new();
    for color in design.light.colors.iter().chain(&design.dark.colors) {
        cells.push(color.0.cast_signed());
    }
    cells.push(number(design.font));
    for (size, weight) in &design.texts {
        cells.extend([*size, *weight]);
    }
    cells.extend(&design.metrics);
    for (screen, tree) in SCREENS.iter().zip(&design.screens) {
        branch(screen, tree, &mut cells);
    }
    cells
}

/// Вузол: вид, частка, дві умови, скільки дітей, властивості, самі діти.
fn branch(screen: &Screen, tree: &Branch, cells: &mut Vec<i32>) {
    let flag = |flag: Option<usize>| {
        let key = flag.and_then(|flag| screen.flags.get(flag));
        key.map_or(NONE, |(key, _)| shared(words::flags(), key))
    };
    let (kind, props) = match tree.what {
        What::Widget(at) => (at, WIDGETS.get(at).map_or(&[][..], |widget| widget.props)),
        What::Part(at) => {
            let part = screen.parts.get(at).map_or("", |part| part.key);
            let shared = words::parts().iter().position(|key| *key == part);
            (
                WIDGETS.len().saturating_add(shared.unwrap_or_default()),
                &[][..],
            )
        }
    };
    cells.extend([
        number(kind),
        tree.flex,
        flag(tree.show_if),
        flag(tree.hide_if),
        number(tree.children.len()),
    ]);
    for (prop, cell) in props.iter().zip(&tree.cells) {
        let at = usize::try_from(*cell).ok();
        cells.push(match prop.kind {
            // Поля й дії в екранів свої, а в Dart — один перелік на всіх.
            words::Kind::Field => at
                .and_then(|at| screen.fields.get(at))
                .map_or(NONE, |field| shared(words::fields(), field.key)),
            words::Kind::Action => at
                .and_then(|at| screen.actions.get(at))
                .map_or(NONE, |(key, _)| shared(words::actions(), key)),
            _ => *cell,
        });
    }
    for child in &tree.children {
        branch(screen, child, cells);
    }
}

fn shared(all: Vec<&str>, key: &str) -> i32 {
    all.iter()
        .position(|name| *name == key)
        .map_or(NONE, number)
}

/// Номер у таблиці чи кількість дітей: завжди мале.
fn number(number: usize) -> i32 {
    i32::try_from(number).unwrap_or(i32::MAX)
}
