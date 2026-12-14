---
paths:
  - "crates/kg-store/**"
  - ".cargo/config.toml"
---

# `kg-store`

Чому так — `AUDIT.md` S21–S29, W6, D34; `ARCHITECTURE.md` §1.6, §5; інваріанти 1, 3 і 8.

## Правила

### 9. Ключ бази — лише `Connection::key`, а текст SQLite і SQL не виходить із крейта

- **Ключ — через `key()` (`sqlite3_key_v2`), ніколи не текстом SQL.** `PRAGMA key`, `ATTACH … KEY`, `rekey` рядком: на помилці розбору `rusqlite` кладе весь текст SQL у `Error::SqlInputError` і показує його в `Display`, тож ключ опинився б у `String` поза ареною й у лозі (S22). Запис `x'<64 hex>'` пишеться в `SecretArray` з арени; зіпсований запис SQLCipher мовчки бере за пароль і пропускає через PBKDF2 — тест `raw_key_skips_the_kdf` це стереже.
- **Помилки — коди без тексту.** `StoreError` не несе ні `rusqlite::Error`, ні повідомлення SQLite, ні SQL: у них бувають значення й імена (інваріант 8). Нова помилка — новий варіант із кодом.
- **Збірку перевіряє `check_build` на кожному відкритті.** Прапорці `LIBSQLITE3_FLAGS` діють лише зі збірки через `.cargo/config.toml` кореня (S21). Змінив прапорець, версію SQLCipher чи OpenSSL — зміни й `REQUIRED`/`FORBIDDEN` та сталі в `build.rs`, а `sqlcipher-src` звір скриптом `scripts/verify-sqlcipher-src.py` (D34).
- **Порядок відкриття не міняти.** `check_build` (вмикає `cipher_memory_security`) → ключ → `locking_mode = EXCLUSIVE` → перше читання → прагми → міграції. Читання до `EXCLUSIVE` створює `-shm`, а його SQLCipher не шифрує.
- **Нова база — `create`, наявна — `open`.** `open` без `SQLITE_OPEN_CREATE`: зникла база — `Missing`, а не порожня нова (S26). `close_for_lock` повертає незакриту базу в `CloseError`, а не губить її з ключем усередині (S25).
- **Ім'я простору — лише тегом, ключ — лише з keyring.** У SQL і в колонки ім'я не потрапляє, лише `name_tag`; значення — лише блобом `kg-crypto`, а ключ простору `namespace` бере з `KeyringBody` за (вид, id) сам; розшифроване (`NsValue`) позичає базу, щоб не пережити блокування (S28, S29).
- **Міграція — лише новий крок у кінці.** Злитий крок не змінюється: бази користувачів його вже пройшли; хеш кожного — у тесті `frozen_migrations`.
