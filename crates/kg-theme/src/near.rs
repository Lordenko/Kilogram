//! Підказка «може, мали на увазі»: нейронка частіше помиляється в одній літері, ніж у задумі.

/// Найближча назва з `known`; `None` — схожої немає.
pub fn nearest<'a>(word: &str, known: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    // Довге слово порівнювали б задовго, а схожих назв такої довжини немає.
    const LONGEST: usize = 32;
    if word.len() > LONGEST {
        return None;
    }
    let close = (word.chars().count() / 3).max(1);
    known
        .map(|name| (distance(word, name), name))
        .filter(|(far, name)| *far <= close || name.starts_with(word) || word.starts_with(name))
        .min_by_key(|(far, _)| *far)
        .map(|(_, name)| name)
}

/// Відстань Левенштейна.
fn distance(one: &str, two: &str) -> usize {
    let mut row: Vec<usize> = (0..=two.chars().count()).collect();
    for (i, a) in one.chars().enumerate() {
        let mut corner = i;
        let mut left = i.saturating_add(1);
        let mut cells = row.iter_mut();
        if let Some(first) = cells.next() {
            *first = left;
        }
        for (cell, b) in cells.zip(two.chars()) {
            let swap = corner.saturating_add(usize::from(a != b));
            corner = *cell;
            left = swap
                .min(corner.saturating_add(1))
                .min(left.saturating_add(1));
            *cell = left;
        }
    }
    row.last().copied().unwrap_or_default()
}
