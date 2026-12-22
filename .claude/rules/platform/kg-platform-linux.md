---
paths:
  - "crates/kg-platform-linux/**"
---

# `kg-platform-linux`

Чому так — `AUDIT.md` P2, P4, P7, S50, D30; `ARCHITECTURE.md` §1.5–1.6; інваріанти 12 і 17.

## Правила

### 8. Між `fork` і `execve` — лише прямі syscalls

Замикання `pre_exec` (`spawn.rs`, `child_setup`) виконується в копії багатопотокового процесу: алокатор, `Mutex` чи стан інших потоків там можуть бути посеред зміни, і перший `malloc` зависне назавжди. Тут — лише виклики `rustix` (прямі syscalls), `libc` для того, чого в `rustix` немає, і `io::Error` з коду `errno`: без `format!`, `Vec`, `String`, журналу й `Drop` з алокацією. Захоплене — лише `Copy`. Набір Landlock складає батько: у дочірньому лишається один виклик (`sandbox.rs`). Дескриптори — `CLOEXEC`, а не `close`: службовий pipe `std::process` має дожити до `execve`. Ядро не ставить `SIGCHLD` у `SIG_IGN` чи `SA_NOCLDWAIT` і не кличе `waitpid(-1)`: на тому, що pid не перевикористано до `pidfd_open`, тримається `Child`.

## Пастки

### 1. Дочірній процес — лише з головного потоку

`PR_SET_PDEATHSIG` спрацьовує, коли завершується *потік*, що створив дочірній процес (P2). Запуск із робочого потоку чи з пулу tokio вбив би UI разом із тим потоком, а перевірка `gettid() == getpid()` у `ChildCommand::spawn` поверне `NotMainThread`. Тому ядро запускає дочірні процеси з головного потоку, а тести запуску живуть у `tests/spawn.rs` без libtest (`harness = false`): libtest ганяє тести в інших потоках.
