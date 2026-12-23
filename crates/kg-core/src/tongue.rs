//! Якою мовою ядро каже те, що показує система, а не вікно: заголовок діалогу файла, сповіщення.
//! Решту текстів має UI.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tongue {
    Uk,
    Ru,
    En,
}

impl Tongue {
    pub(crate) fn ours() -> Self {
        let names = ["LC_ALL", "LC_MESSAGES", "LANG"];
        Self::of(names.map(|name| std::env::var(name).unwrap_or_default()))
    }

    /// Діє перша непорожня змінна, як у `setlocale`.
    pub(crate) fn of(locales: [String; 3]) -> Self {
        let locale = locales.into_iter().find(|locale| !locale.is_empty());
        let locale = locale.unwrap_or_default();
        match locale.split(['_', '.', '@']).next() {
            Some("uk") => Self::Uk,
            Some("ru") => Self::Ru,
            _ => Self::En,
        }
    }
}
