//! Перевірка збірки SQLCipher (`AUDIT.md` S21).
//!
//! `libsqlite3-sys` бере прапорці з `LIBSQLITE3_FLAGS` лише під час збірки, а змінну ставить
//! `.cargo/config.toml` кореня — збірка з іншого каталогу (`cargo --manifest-path`) її не бачить
//! і мовчки дає `load_extension`, тимчасові файли й журнал SQLCipher. Тому перевірка стоїть у
//! шляху відкриття бази, а не лише в тесті.

use std::sync::OnceLock;

use rusqlite::Connection;

use crate::error::{BuildCheck, StoreError};

/// Версія SQLCipher, з якою перевірено крейт.
pub const CIPHER_VERSION: &str = "4.20.0 community";

/// Вендорений OpenSSL (`openssl-src`): системний `libcrypto` дав би іншу версію.
pub const OPENSSL_VERSION: &str = "OpenSSL 3.6.3 ";

/// Прапорці, без яких базу не відкриваємо, і ті, яких бути не мусить.
const REQUIRED: &[&str] = &[
    "HAS_CODEC",
    "OMIT_LOAD_EXTENSION",
    "TEMP_STORE=3",
    "SECURE_DELETE",
    "DEFAULT_LOOKASIDE=0,0",
    "DQS=0",
];
// `DEBUG` і `MEMDEBUG` видно в `compile_options`; `CODEC_DEBUG*` SQLCipher (сторінки відкритим
// текстом у stdout) — ні: його відсутність тримає лише `.cargo/config.toml` (`AUDIT.md` S21).
const FORBIDDEN: &[&str] = &["ENABLE_LOAD_EXTENSION", "USE_URI", "DEBUG", "MEMDEBUG"];

/// Сирий ключ пробного з'єднання: `cipher_provider` відповідає лише на ключованій базі. Не
/// секрет — база в пам'яті й порожня.
const PROBE_KEY: &str = "x'0000000000000000000000000000000000000000000000000000000000000000'";

/// Перевіряє збірку раз на процес. Заразом вмикає `cipher_memory_security` — глобально, до
/// першої справжньої бази, — і проходить ініціалізацію SQLCipher в одному потоці: у 4.20
/// паралельні перші з'єднання можуть зіткнутися в ній (виправлено в 4.21).
pub fn check_build() -> Result<(), StoreError> {
    static RESULT: OnceLock<Result<(), BuildCheck>> = OnceLock::new();
    (*RESULT.get_or_init(probe)).map_err(StoreError::Build)
}

fn probe() -> Result<(), BuildCheck> {
    let conn = Connection::open_in_memory().map_err(|_| BuildCheck::Probe)?;
    conn.key(None::<&str>, PROBE_KEY, false)
        .map_err(|_| BuildCheck::Probe)?;
    conn.execute_batch("PRAGMA cipher_memory_security = ON")
        .map_err(|_| BuildCheck::MemorySecurity)?;
    // Відповідь — рядок, і «1» лише після першого виділення через обгортку SQLCipher: так видно,
    // що обгортка справді стоїть.
    let on: String =
        pragma(&conn, "cipher_memory_security").map_err(|_| BuildCheck::MemorySecurity)?;
    if on != "1" {
        return Err(BuildCheck::MemorySecurity);
    }
    let version: String = pragma(&conn, "cipher_version").map_err(|_| BuildCheck::CipherVersion)?;
    if version != CIPHER_VERSION {
        return Err(BuildCheck::CipherVersion);
    }
    let provider: String = pragma(&conn, "cipher_provider").map_err(|_| BuildCheck::Provider)?;
    let provider_version: String =
        pragma(&conn, "cipher_provider_version").map_err(|_| BuildCheck::Provider)?;
    if provider != "openssl" || !provider_version.starts_with(OPENSSL_VERSION) {
        return Err(BuildCheck::Provider);
    }
    let options = compile_options(&conn).map_err(|_| BuildCheck::CompileOptions)?;
    let has = |o: &str| options.iter().any(|x| x == o);
    if !REQUIRED.iter().all(|o| has(o)) || FORBIDDEN.iter().any(|o| has(o)) {
        return Err(BuildCheck::CompileOptions);
    }
    // `SQLCIPHER_OMIT_LOG` у `compile_options` не видно. З ним `sqlcipher_set_log` повертає
    // `SQLITE_ERROR` (1), і прагма віддає цей код; без нього — 0, а журнал SQLCipher (рівень WARN
    // у stderr і logcat) вже ввімкнений ініціалізацією, до будь-якої нашої прагми.
    let log: String = pragma(&conn, "cipher_log = 'off'").map_err(|_| BuildCheck::Log)?;
    if log != "1" {
        return Err(BuildCheck::Log);
    }
    Ok(())
}

fn pragma<T: rusqlite::types::FromSql>(conn: &Connection, name: &str) -> rusqlite::Result<T> {
    conn.query_row(&format!("PRAGMA {name}"), [], |r| r.get(0))
}

fn compile_options(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut s = conn.prepare("PRAGMA compile_options")?;
    let rows = s.query_map([], |r| r.get::<_, String>(0))?;
    rows.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // Окремо від `this_build_passes`: `BuildCheck` навмисно без подробиць, а тут видно, якого
    // саме прапорця бракує на платформі (компілятори по-різному розбирають `-D`/`-U`).
    #[test]
    fn compile_options_are_as_configured() {
        let conn = Connection::open_in_memory().unwrap();
        let options = compile_options(&conn).unwrap();
        let has = |o: &str| options.iter().any(|x| x == o);
        let missing: Vec<_> = REQUIRED.iter().filter(|o| !has(o)).collect();
        let forbidden: Vec<_> = FORBIDDEN.iter().filter(|o| has(o)).collect();
        assert!(
            missing.is_empty() && forbidden.is_empty(),
            "missing {missing:?}, forbidden {forbidden:?}, options {options:?}"
        );
    }

    #[test]
    fn this_build_passes() {
        assert_eq!(check_build(), Ok(()));
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn openssl_is_linked_statically() {
        check_build().unwrap();
        let maps = std::fs::read_to_string("/proc/self/maps").unwrap();
        assert!(!maps.contains("libcrypto"), "system libcrypto is mapped");
        assert!(!maps.contains("libsqlite3"), "system libsqlite3 is mapped");
    }
}
