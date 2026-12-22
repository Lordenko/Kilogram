---
paths:
  - "app/**"
---

# `app/`: UI-процес на Flutter

Чому так — `ARCHITECTURE.md` §1.5, §1.6 (PR B), §2 і §9.1; `AUDIT.md` D30, P9, S50–S52; інваріанти 3, 6, 7, 10 і 17.

## Правила

### 13. Runner Linux: захист — до GTK, послаблення — лише за `KG_DEV_BUILD`

- `HardenProcess` і `TakeIpcFd` (`linux/runner/process_guard.cc`) — найперші в `main`, саме в такому порядку: `PR_SET_DUMPABLE(0)` спершу зачиняє двері, і лише тоді `TracerPid` показує всіх, хто встиг. GTK, GLib і Flutter до них не кличемо: вони читають середовище й запускають потоки.
- Відмова — лише код виходу з `process_guard.h`, без тексту.
- `KG_DEV_BUILD` ставить CMake для Debug і Profile, тож невідома конфігурація збирається суворо. `NDEBUG` для цього не годиться: шаблон ставить його й у Profile.
- Аргументів командного рядка не отримують ні GTK, ні Dart: єдиний аргумент Dart — `--kg-ipc-fd=N` — складає runner.

### 14. Екран і стан — від ядра; пароль — лише через `PasswordField`

- Екран міняє `CoreScreen` від ядра, а не навігація Dart. У подіях `CoreClient` і в текстах немає нічого, що відрізняло б примус, прихований чи основний профіль (правило 11 `kg-vault`).
- Пароль живе в `PasswordController` і виходить один раз — `take()`: воно ще й будує поле наново. Самого `clear()` мало: історія Ctrl+Z старого поля повертає стертий пароль.
- `FakeCoreClient` — лише за `!kReleaseMode`: це константа, тож у release його немає в `libapp.so`. Умова, обчислена під час роботи, лишила б його в бінарнику.
- Заборонене в `lib/` (голий `TextField`, декодери Flutter, журнал, тексти поза ARB) перелічує `test/source_rules_test.dart`; нова заборона — рядок там.

- `app/lib/src/rust/` і `frb_generated.rs` — згенеровані: змінив `crates/kg-bridge/src/api.rs` — `flutter_rust_bridge_codegen generate` з `app/`, у той самий коміт. Функції мосту — лише `#[frb(sync)]`, DTO — без `derive(Default)`: інакше генератор хоче пул потоків, якого немає.
- `RustLib.init` — лише з абсолютним шляхом до бібліотеки (S51).
- UI не пише файлів і не ходить у мережу: Landlock цього не дасть (S50). Потрібно зберегти чи завантажити — просити ядро.

## Пастки

### 3. UI-процес не видно ні `strace`, ні самому собі

Після `PR_SET_DUMPABLE(0)` `strace` показує замість шляхів адреси, `/proc/<pid>/{environ,fd,fdinfo,maps}` чужим закриті, а `/proc/self/environ` не читає й сам процес (файл `0400` від root). Release під `strace` одразу виходить із кодом 77. Щоб побачити файли, запускай Debug через `strace -E LD_PRELOAD=<shim>`, де shim на `PR_SET_DUMPABLE` і `PR_GET_DUMPABLE` повертає 0, — лише на тестових даних.
