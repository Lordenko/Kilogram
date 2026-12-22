# Рушій дзвінків: що взято й навіщо

Версії, SHA і дати перевірки — `versions.toml`. Тут — що саме взято, що викинуто й чому.

```
cmake -S third_party/calls -B target/calls -G Ninja
cmake --build target/calls -j4
ctest --test-dir target/calls --output-on-failure
```

Потрібні submodules: `git submodule update --init third_party/calls/tg_owt`, далі в ньому —
`git submodule update --init src/third_party/libyuv src/third_party/libsrtp`. Не `--recursive`: решти
submodules ми не беремо. Те саме робить джоб `calls` у CI.

## Склад

| Каталог | Що |
|---|---|
| `tgcalls/` | Копія частини tgcalls, без змін |
| `tg_owt/` | WebRTC, git submodule, без змін |
| `patches/` | Наші патчі; їх накладає збірка на копію в каталозі збірки (`cmake/stage.cmake`) |
| `engine/` | Наше: `kg_call.h` (C-інтерфейс), кільця в спільній пам'яті, `PlatformInterface`, заглушки |
| `host/` | Наше: процес `kilogram-call` |
| `test/` | Дзвінок двох процесів, перевірка бінарників і syscalls |

Виходить `libkilogram_calls.so` (tgcalls, tg_owt і наш `engine/`) і `kilogram-call`, що кличе з неї лише
`kg_call_*`. Поділ — через LGPL tgcalls: бібліотеку можна замінити своєю збіркою.

## tgcalls

**Взято:** верхній рівень `tgcalls/`, `v2/`, `utils/`, `third-party/json11`, `platform/PlatformInterface.h`,
`LICENSE`. Без файлів `*Test.cpp`.

**Не збираємо, хоч і скопійовано:** `v2/InstanceV2CompatImpl` (версія 14.0.0) із `v2/SignalingTranslator`,
`FakeVideoTrackSource`, порожній `ThreadLocalObject.cpp`. `AudioDeviceHelper` і `FakeAudioDeviceModule`
потрібні: другий — це звуковий пристрій поверх кілець.

**Викинуто:** `group/` (групові дзвінки), `v2wasm/`, `v2_4_0_0/`, `av1/`, `desktop_capturer/`, `platform/*` (свій —
`engine/platform.cpp`: `tdesktop` захоплює екран і декларує H.264), `tools/`, `Tests/`.

Обидва рушії безумовно включають три заголовки з `group/`. Замість них — `engine/shim/group/`: показ екрана
й підмішування його звуку не роблять нічого, Opus DRED вимкнено (йому потрібні ваги нейромережі). Поведінка
та сама, що в оригіналі без показу екрана й без ваг.

| Патч | Навіщо |
|---|---|
| `tgcalls/0001-no-debug-log` | Конструктори рушіїв не вмикають журнал WebRTC у stderr (інваріант 8) |
| `tgcalls/0002-opus-only` | `InstanceV2Impl` не пропонує L16 |

## tg_owt

**Submodules:** `libyuv` і `libsrtp`. `abseil` — системний, з порогом версії в нашому `CMakeLists.txt`: замість
старого tg_owt шукав би свій submodule. `sframe` викинуто.

`libsrtp` — не системний, бо в Arch його зібрано з NSS: у процесі, що розбирає байти співрозмовника, жили б
NSS, NSPR і SQLite, а перший шифр підвантажував би їхні модулі через `dlopen`. З submodule він збирається з
OpenSSL. Advisories libsrtp тепер стежимо самі: дистрибутив його не оновить.

| Патч | Навіщо |
|---|---|
| `tg_owt/0001-only-opus-and-vp8` | Без H.264, H.265, VP9, AV1 і без ffmpeg, openh264, dav1d |
| `tg_owt/0002-no-sframe` | Без submodule `sframe`; виклики обриває `engine/sframe_stub.cpp` |
| `tg_owt/0003-bundled-libsrtp` | `libsrtp` лише з submodule, з OpenSSL |

Патчі зачіпають лише CMake: `src/` у каталозі збірки — посилання на submodule. Патч на файл із `src/` вимагає
копіювати й `src/` (`LINKS src` → `COPY src` у `CMakeLists.txt`).

Вимкнено опціями: X11, PipeWire, звукові бекенди (`WEBRTC_DUMMY_AUDIO_BUILD`). Під час збірки виконується один
скрипт submodule — `src/experiments/field_trials.py`: він генерує заголовок.

## Файли й syscalls після ініціалізації

Мітка кінця ініціалізації — `prctl(PR_SET_NO_NEW_PRIVS)` у `host/main.cpp`; там стане фільтр seccomp. Що
рушій кличе після неї, друкує `test/syscalls.py` (тест `syscalls`); він падає, якщо рушій створив файл чи
відкрив будь-який, крім двох, які читає glibc: `/sys/devices/system/cpu/online` (скільки процесорів) і
`/proc/sys/vm/overcommit_memory` (як malloc повертає пам'ять). Фільтр має відповідати на `openat` помилкою, а не
вбивати процес: дзвінок із такою відмовою перевірено 22/12/2026. Без першого файла glibc кличе
`sched_getaffinity` — його фільтр мусить дозволяти.

## Оновлення

1. Новий SHA — вердикт `dep-auditor`, далі submodule (tg_owt, libyuv, libsrtp) чи копія тих самих файлів (tgcalls).
2. `diff -r` копії з архівом коміту: відмінностей бути не повинно.
3. Патчі накладаються без fuzz: не ліг — переписати, а не послабити.
4. Перевірити, чи не з'явились нові `#include` з `group/` та `av1/` і чи збігаються сигнатури в
   `engine/shim/group/`.
5. `versions.toml`, `ctest`; новий syscall — у фільтр.
