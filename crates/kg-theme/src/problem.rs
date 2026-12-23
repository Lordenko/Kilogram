//! Що не так із дизайном: де, чого чекали, що побачили.

use std::fmt;

/// Одна помилка чи попередження. Тексти — англійською: їх читає нейронка, а не лише людина.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// JSON Pointer (RFC 6901); порожній — весь файл.
    pub pointer: String,
    /// Рядок файла від 1; 0 — не про місце у файлі.
    pub line: u32,
    pub expected: String,
    pub got: String,
    /// Дизайн можна застосувати й так.
    pub warning: bool,
}

impl Problem {
    pub(crate) fn error(pointer: &str, line: u32, expected: &str, got: &str) -> Self {
        Self {
            pointer: pointer.to_owned(),
            line,
            expected: expected.to_owned(),
            got: got.to_owned(),
            warning: false,
        }
    }

    pub(crate) fn warning(pointer: &str, line: u32, expected: &str, got: &str) -> Self {
        Self {
            warning: true,
            ..Self::error(pointer, line, expected, got)
        }
    }
}

/// `/tokens/light/list_bg (line 12): expected #RRGGBB, got "blue"`.
impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.warning {
            f.write_str("warning: ")?;
        }
        f.write_str(if self.pointer.is_empty() {
            "/"
        } else {
            &self.pointer
        })?;
        if self.line > 0 {
            write!(f, " (line {})", self.line)?;
        }
        write!(f, ": expected {}, got {}", self.expected, self.got)
    }
}

/// Наступний крок JSON Pointer. Ключ — чужий: він теж іде на екран і в запит до нейронки.
pub(crate) fn step(pointer: &str, key: &str) -> String {
    let key = crate::json::shorten(key);
    format!("{pointer}/{}", key.replace('~', "~0").replace('/', "~1"))
}
