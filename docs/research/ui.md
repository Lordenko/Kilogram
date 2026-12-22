# R2 — UI на Flutter: що закриває слабкі місця і що ламає рішення

- **Дата перевірки:** 09/12/2026.
- **Зафіксовані версії:** Flutter stable **3.50.2** (05/12/2026, Dart 3.14.2), beta 3.51.0-0.3.pre ([маніфест релізів](https://storage.googleapis.com/flutter_infra_release/releases/releases_linux.json)). Код рушія й фреймворку читав за тегом `3.50.2`.
- **Метод:** первинні джерела — код flutter/flutter, flutter/packages і canonical/flutter, issue і PR, pub.dev, crates.io, docs.flutter.dev, developer.android.com, learn.microsoft.com, wayland.app, специфікації. Кількість файлів на GitHub рахував через `gh api search/code` 09/12/2026. Ці числа приблизні: пошук бачить лише проіндексовані файли.
- **Питання блоку R2** (з `docs/phase-0-brief.md`):
  1. Платформи: Android; Linux на Hyprland (нативний Wayland, дробове масштабування, fcitx5 через text-input-v3); Windows 11; розмір застосунку.
  2. Екран чату: віртуалізований список на 10 000+ повідомлень, стрибок до відповіді й до непрочитаного, rich text із сутностями Telegram, TGS, WebM, GIF, відео, голосові, доступність.
  3. Декодери: що розбирає медіа нативним C-кодом і як подати в UI кадри, вже декодовані в Rust.
  4. `flutter_rust_bridge`: стан проєкту, потоки, стріми, ціна копіювання, межа Rust↔Dart.
  5. Безпека UI: `FLAG_SECURE`, `enableIMEPersonalizedLearning`, sensitive у буфері обміну, `WDA_EXCLUDEFROMCAPTURE`; як відбирати плагіни.
  6. Імпорт тем Telegram (`.attheme`, `.tdesktop-theme`).
  7. Дизайн через нейронку: власний формат проти `rfw` і `ThemeData` у JSON; референси; три рівні глибини.
  8. Перша UI-задача фази 1: прототип екрана чату і як міряти.

---

## Коротко

1. **Linux на Hyprland — найслабше місце, і припущення брифа підтвердилось.** GTK3-ембедер у 3.50.2 працює на нативному Wayland, але масштаб у нього тільки цілий: він бере `gtk_widget_get_scale_factor`, а Wayland-бекенд GTK 3.24 взагалі не знає `wp_fractional_scale_v1`. Друга проблема — кадри обмежені 60 Гц: ембедер не задає `vsync_callback` ([#196776](https://github.com/flutter/flutter/issues/196776), відкрито). Новий рендерер на Wayland-підповерхнях (subsurface) у 3.47–3.50 приніс регресії. Arch не входить до підтримуваних дистрибутивів Flutter.
2. **GTK4 не буде.** Canonical закрила [#94804](https://github.com/flutter/flutter/issues/94804) 30/11/2026: замість переходу на GTK4 пише ембедер без GTK — `linux_next`. Він у форку [canonical/flutter](https://github.com/canonical/flutter/tree/linux-next-test/engine/src/flutter/shell/platform/linux_next) і вже вміє `fractional-scale-v1`, `viewporter`, `text-input-unstable-v3`, `linux-dmabuf`, `presentation-time`. Стан експериментальний, готових артефактів немає, перехід планують «у 2027».
3. **IME на Hyprland через GTK3 має працювати, але це треба перевірити руками.** Flutter передає ввід через `GtkIMMulticontext`, а GTK3 сам говорить `zwp_text_input_v3`. Hyprland підтримує text-input-v3 та input-method-v2. Позначку `sensitive_data` GTK3 ставить лише для `GTK_INPUT_PURPOSE_PASSWORD`. Flutter виставляє цю мету лише для `TextInputType.visiblePassword`; `obscureText` її не дає.
4. **Список чату: стрибка до індексу в SDK немає.** Команда Flutter сама радить [`super_sliver_list`](https://pub.dev/packages/super_sliver_list) (pure Dart, MIT). Проте в нього фактично один автор, останній реліз — 03/2024, і `jumpToItem` не працює у двобічному списку з `center` ([#59](https://github.com/superlistapp/super_sliver_list/issues/59)). Репозиторій `scrollable_positioned_list` заархівовано. План: вендорити й форкнути, а в прототипі порівняти з [`scrollview_observer`](https://pub.dev/packages/scrollview_observer).
5. **Flutter сам розбирає медіа кодом на C/C++.** Це libpng, libjpeg-turbo, libwebp, Wuffs (GIF), BMP/ICO від Skia, свій APNG, а коли Skia не впоралась — системні декодери: Android `ImageDecoder` (API 28+) і Windows WIC. Шрифти розбирає FreeType ([CVE-2025-27363](https://nvd.nist.gov/vuln/detail/CVE-2025-27363) є в CISA KEV). Щоб дотримати інваріанти 10 і 14, недовірені закодовані байти не можна давати `Image.memory`, `instantiateImageCodec` і `loadFontFromList`. Подавати треба сирі пікселі з Rust або `Texture`.
6. **Готового відео й голосу на ПК немає.** Офіційний `video_player` не має Windows і Linux. `media_kit` — це libmpv+ffmpeg, останній реліз 12/2025. `fvp` спирається на закритий libmdk. Для стікерів WebM з альфою потрібен libvpx: Telegram Desktop примусово бере `libvpx-vp9`. Отже, свій конвеєр у Rust (де саме декодувати — вирішує R3), вивід через `Texture`.
7. **TGS малює пакет [`lottie`](https://pub.dev/packages/lottie)** — pure Dart, `LottieComposition.decodeGZip`. Але вбудовані в Lottie зображення він декодує кодеками Flutter. Тому TGS треба санітизувати в Rust: специфікація Telegram однаково забороняє в стікерах зображення й expressions.
8. **`flutter_rust_bridge` 2.13.0 (23/08/2026) живий, але тримається на одному мейнтейнері.** Передача `Vec<u8>` з Rust у Dart в async-режимі й у стрімах відбувається без копіювання. Opaque-типи лишають дані в Rust. Є бекенд через Dart build hooks. Межу утримуємо так: лише крейт `kg-bridge`, лише DTO для показу й ID текстур, перевірка згенерованого API в CI.
9. **Із захисту від витоків через ОС у Flutter є лише дві речі.** Перша — `enableIMEPersonalizedLearning`: працює тільки на Android і **за замовчуванням увімкнений**. Друга — `SensitiveContent`: Android 15+, лише для трансляції екрана, з відомими вразливостями. `FLAG_SECURE`, позначку sensitive у буфері обміну й `WDA_EXCLUDEFROMCAPTURE` робимо своїм тонким шаром платформи. На Linux стандартного протоколу Wayland, щоб сховати вікно від захоплення, немає; є лише правило Hyprland `no_screen_share` у конфігу користувача.
10. **`rfw` — не «дані без логіки».** У ньому є обробники `event`, вирази `switch`, цикли `...for` і `set state`. Віджет `Image` з абсолютним URL сам ходить у мережу (`NetworkImage`). Довільне дерево віджетів дозволяє намалювати підробний екран. На GitHub лише ~152 файли `.rfwtxt`. Сам README rfw каже, що зміну look & feel треба робити у Flutter-коді. `ThemeData` у JSON — нестабільна мішень: Material винесли в пакет `material_ui`, а `json_theme` позначено discontinued.
11. **Рекомендація для дизайнів:** власний JSON-формат із версією. На рівні (а) — токени, на (б) — стилі компонентів із закритим словником і межами значень, (в) — лише слоти з білого списку. Схему генеруємо з Rust (`schemars`), помилки даємо з JSON Pointer (`jsonschema`) плюс семантичні перевірки (контраст за WCAG). Кольори — рядком `#RRGGBB[AA]`: DTCG 2025.10 вимагає кольори-об'єкти, а нейронки пишуть hex.
12. **Нічого не ламає рішення «Flutter + FRB» остаточно.** Але є чотири серйозні ускладнення: Linux-UI на дробовому масштабі до 2027, власний медіаконвеєр, своя платформна обв'язка для прапорців безпеки, форк віртуалізованого списку. Від них залежить порядок платформ (питання 5 брифа) і обсяг фази «оболонка UI».

---

## 1. Платформи

### 1.1. Версії, темп, рендерер

- У 2026 Flutter випускає чотири stable на рік: 3.41 (02/2026), 3.44 (05/2026), 3.47 (08/2026), 3.50 (11/2026) ([3.41](https://flutter.dev/blog/whats-new-in-flutter-3-41), [маніфест](https://storage.googleapis.com/flutter_infra_release/releases/releases_linux.json)). На кожен stable виходить 5–9 хотфіксів.
- Impeller за замовчуванням: на Android API 29+ з Vulkan, на старших пристроях і без Vulkan — відкат на OpenGL. На macOS, Windows і Linux він став типовим із 3.47, і вимикач Skia обіцяють прибрати ([Impeller](https://docs.flutter.dev/perf/impeller), [3.47](https://flutter.dev/blog/whats-new-in-flutter-3-47)).
- Material і Cupertino винесено з SDK у пакети [`material_ui`](https://pub.dev/packages/material_ui) і [`cupertino_ui`](https://pub.dev/packages/cupertino_ui). Обидва від flutter.dev, мають власні версії й вимагають Flutter ≥ 3.47. Наслідок для дизайнів — у §7.3.
- Із 3.44 супровід ембедерів Linux, Windows і macOS веде Canonical ([3.44](https://flutter.dev/blog/whats-new-in-flutter-3-44)).
- Мультивіконний API досі експериментальний ([3.50](https://flutter.dev/blog/whats-new-in-flutter-3-50)). У 3.47 на Windows і Linux з'явились popup-вікна, і кожне з них — окреме нативне вікно. Наслідок для `WDA_EXCLUDEFROMCAPTURE` — у §5.

### 1.2. Android

- У 3.50 типові `minSdk` 24, `compileSdk`/`targetSdk` 36, AGP 9.3.1, Gradle 9.5.0 ([3.50](https://flutter.dev/blog/whats-new-in-flutter-3-50)). У таблиці [підтримуваних платформ](https://docs.flutter.dev/reference/supported-platforms) Android має рядок «24 to 37» для x64, Arm32 і Arm64.
- 3.50 у release-збірках ігнорує `route`, `dart_entrypoint`, `cached_engine_id` і прапорці рушія, що приходять в extras `Intent`. Це закриває вектор, коли чужий `Intent` керував рушієм ([3.50](https://flutter.dev/blog/whats-new-in-flutter-3-50)).
- 16 KB pages: Google Play вимагає підтримки для оновлень із 01/02/2027. NDK r28+ вирівнює бібліотеки за замовчуванням, тож для наших Rust `.so` потрібен NDK ≥ r28 або прапорці лінкера ([Android](https://developer.android.com/guide/practices/page-sizes)).
- IME: `TextInputPlugin` виставляє `IME_FLAG_NO_PERSONALIZED_LEARNING`, лише коли `enableIMEPersonalizedLearning == false` ([код](https://github.com/flutter/flutter/blob/3.50.2/engine/src/flutter/shell/platform/android/io/flutter/plugin/editing/TextInputPlugin.java)). Детальніше — §5.

### 1.3. Linux і Hyprland

| Що | GTK3-ембедер у stable 3.50.2 | `linux_next` (Canonical, експериментальний) |
|---|---|---|
| Нативний Wayland без XWayland | Так. На Wayland з 3.49 рендерить у підповерхню (`fl_view_renderer_subsurface.cc`) | Так, власний Wayland-клієнт без GTK |
| Дробове масштабування `wp_fractional_scale_v1` | **Ні**. `FlView` бере цілий `gtk_widget_get_scale_factor` ([fl_view.cc](https://github.com/flutter/flutter/blob/3.50.2/engine/src/flutter/shell/platform/linux/fl_view.cc)); у Wayland-бекенді GTK 3.24 протоколу немає ([gdkdisplay-wayland.c, gtk-3-24](https://gitlab.gnome.org/GNOME/gtk/-/blob/gtk-3-24/gdk/wayland/gdkdisplay-wayland.c)), а в гілці GTK main він є | **Так**: `fractional-scale-v1` + `viewporter` у `wayland_window.cc` |
| Частота кадрів | **60 Гц стеля**: не задано `vsync_callback`, працює `VsyncWaiterFallback` ([#196776](https://github.com/flutter/flutter/issues/196776), [#183703](https://github.com/flutter/flutter/issues/183703) — перевірено на Hyprland) | Є `presentation-time`, `fifo-v1`, `vsync_predictor` |
| IME, fcitx5 | Через GTK IM: `GtkIMMulticontext`, `set_cursor_location` ([fl_text_input_handler.cc](https://github.com/flutter/flutter/blob/3.50.2/engine/src/flutter/shell/platform/linux/fl_text_input_handler.cc)); на Wayland GTK3 сам говорить text-input-v3 ([imwayland.c](https://gitlab.gnome.org/GNOME/gtk/-/blob/gtk-3-24/modules/input/imwayland.c)) | Власна реалізація `zwp_text_input_v3`; `obscureText` → `HIDDEN_TEXT \| SENSITIVE_DATA` |
| Доступність | ATK, тобто AT-SPI через GTK | Власний AT-SPI (`atspi/`) |
| Буфер обміну | `GtkClipboard`, Flutter API лише для тексту | `wl_data_device`, лише текстові MIME, API `Clipboard::SetText` |
| Артефакти | Готові | **Немає** — рушій треба збирати локально, `--local-engine` ([README](https://github.com/canonical/flutter/blob/linux-next-test/engine/src/flutter/shell/platform/linux_next/README.md)) |

**Що з цього випливає.**

- **Масштаб.** Hyprland підтримує `fractional-scale-v1` ([wayland.app](https://wayland.app/protocols/fractional-scale-v1)). Клієнт без протоколу отримує цілий масштаб і малює з запасом, а композитор його зменшує. При масштабі 1.25 або 1.5 очікую трохи розмитий текст і зайву роботу GPU. На хості це не перевірено, бо Flutter не встановлено; перевіримо в прототипі (§8). Таку саму поведінку описує [Arch Wiki HiDPI](https://wiki.archlinux.org/title/HiDPI) для GTK.
- **Стабільність Wayland-шляху.** 3.47–3.50 змінили рендерер на Linux. Відкриті й нещодавно закриті регресії: неправильний розмір після переходу на монітор з іншим масштабом ([#196476](https://github.com/flutter/flutter/issues/196476); у 3.47.9 її не було), дедлок при другому resize ([#196663](https://github.com/flutter/flutter/issues/196663)), чорне вікно на NVIDIA ([#195822](https://github.com/flutter/flutter/issues/195822)), повне CPU-очищення вікна на кожен кадр ([#194211](https://github.com/flutter/flutter/issues/194211), виправлення в master). У 3.50.2 є хотфікс «Fix performance and lockup issues with new Linux rendering» ([CHANGELOG](https://github.com/flutter/flutter/blob/3.50.2/CHANGELOG.md)). Для 3.50 активно готують cherry-pick «Fix Wayland subsurface scaling» ([#198030](https://github.com/flutter/flutter/pull/198030)).
- **IME.** Вікі Fcitx пише: «Gtk3 and Gtk4 support text-input-v3 natively», працюють і `GTK_IM_MODULE=wayland`, і `=fcitx`, а змінну краще не задавати глобально ([fcitx-im.org](https://fcitx-im.org/wiki/Using_Fcitx_5_on_Wayland)). Hyprland 0.57.2 підтримує `text-input-unstable-v3` та `input-method-unstable-v2` ([wayland.app](https://wayland.app/protocols/text-input-unstable-v3), [wayland.app](https://wayland.app/protocols/input-method-unstable-v2)). Старі відкриті issue про fcitx у Flutter Linux: позиція вікна кандидатів ([#126329](https://github.com/flutter/flutter/issues/126329), 2023, X11/Sogou), гарячі клавіші з fcitx ([#77461](https://github.com/flutter/flutter/issues/77461)). У 3.47 виправлено падіння на сурогатних парах під IME ([#190046](https://github.com/flutter/flutter/issues/190046)).
- **Пароль.** Лінуксовий канал мапить у `GTK_INPUT_PURPOSE_PASSWORD` тільки `TextInputType.visiblePassword` ([fl_text_input_channel.cc](https://github.com/flutter/flutter/blob/3.50.2/engine/src/flutter/shell/platform/linux/fl_text_input_channel.cc)). Лише для `PASSWORD`/`PIN` GTK3 шле `HIDDEN_TEXT | SENSITIVE_DATA` ([imwayland.c](https://gitlab.gnome.org/GNOME/gtk/-/blob/gtk-3-24/modules/input/imwayland.c)). Тому поле пароля на Linux має задавати `keyboardType: TextInputType.visiblePassword` разом з `obscureText: true`. Чи fcitx5 справді не вчиться на полях із `sensitive_data`, не перевірено.
- **Майбутнє ембедера.** Robert Ancell (Canonical) написав 30/11 і 01/12/2026: «we can build an effective Linux embedder without GTK… Newer Flutter apps will be able to run without GTK… The goal would be to migrate in 2027». Гілка `linux-next` у форку міститиме обидва ембедери, а «at some point a Flutter stable release will use the new embedder» ([#94804](https://github.com/flutter/flutter/issues/94804)). Опційний ембедер на GTK4 ([PR #193405](https://github.com/flutter/flutter/pull/193405)) лишився відкритою чернеткою. У нового ембедера **інший API** (`libflutter_linux.so`, тека `linux_next`). Отже, плагіни на GTK доведеться переписати — ще одна причина тримати платформну логіку Linux у Rust, а не в GTK-плагінах.
- **Дистрибутив.** У таблиці [підтримуваних платформ](https://docs.flutter.dev/reference/supported-platforms) Linux — це Debian 10–13 і Ubuntu 20.04–24.04 LTS (CI тестує Ubuntu 22.04). Arch, Wayland і Hyprland не згадано. На практиці працює, але в CI Flutter ніхто цього не тестує.
- **Потоки.** Із 3.41 на Linux UI-ізолят і платформний потік за замовчуванням злиті (merged threads) ([3.41](https://flutter.dev/blog/whats-new-in-flutter-3-41)). Тому синхронний виклик Rust (`#[frb(sync)]`) блокує ще й головний цикл GTK.

**Що робити.**

1. Цикл розробки ядра й безпеки на Linux не залежить від UI — його можна лишити першим.
2. Для UI на Hyprland — цілий масштаб на моніторі розробки або прийняти розмиття.
3. Пароль на Linux — з `visiblePassword`.
4. Linux-специфіку писати в Rust або в мінімальному C, який легко перенести.
5. Відстежувати `linux_next`. Щойно з'являться його артефакти у flutter/flutter — пробувати.
6. Збирати рушій із форку Canonical самим — дорого: свій тулчейн GN/Ninja, CI для збірки рушія, ризик розходження з upstream. Для фази 1 не рекомендую.

### 1.4. Windows 11

- Підтримуються Windows 10 і 11, x64 і Arm64; CI тестує лише Windows 10 ([таблиця](https://docs.flutter.dev/reference/supported-platforms)).
- Impeller на Vulkan типовий з 3.47. У 3.50 OpenGL ES 3 запитується за замовчуванням із відкатом на ES 2 ([3.47](https://flutter.dev/blog/whats-new-in-flutter-3-47), [3.50](https://flutter.dev/blog/whats-new-in-flutter-3-50)). Хотфікс 3.50.2 виправив падіння при паралельній роботі IO- і raster-потоків із GPU.
- IME працює через IMM32 (`text_input_manager.cc`), а не через TSF. Аналога «не навчатись», крім мети пароля, немає. У 3.47 виправлено позицію каретки для корейської.
- Доступність — UIA (`accessibility_bridge_windows.cc`).
- Вікно створює код runner-а (`runner/win32_window.cpp`) — це код застосунку. Отже, `SetWindowDisplayAffinity` — один виклик у нашому runner-і (§5).
- Окремі вікна з мультивіконного API — `host_window_popup`, `_dialog`, `_tooltip` — потребують своєї display affinity.

### 1.5. Розмір застосунку

Офіційних чисел «мінімальний застосунок» на сторінці [app size](https://docs.flutter.dev/perf/app-size) немає. FAQ каже лише: «a few megabytes compressed» ([FAQ](https://docs.flutter.dev/resources/faq)). Тому виміряв бібліотеки рушія 3.50.2 з офіційних артефактів (engine `243fd893…`):

| Платформа | Бібліотека рушія | Розмір |
|---|---|---|
| Android arm64 | `libflutter.so` (Maven `arm64_v8a_release`, після `llvm-strip`) | 11.3 МБ; ≈5.4 МБ у gzip |
| Linux x64 | `libflutter_linux_gtk.so` (release, stripped) | 17.4 МБ, плюс `icudtl.dat` 0.86 МБ |
| Windows x64 | `flutter_windows.dll` (release) | 21.3 МБ, плюс `icudtl.dat` |

До цього додаються AOT-код Dart (`libapp.so`/`app.so`), наше ядро Rust (SQLCipher, криптографія, `wasmtime` з R5), рушій дзвінків (R1), шрифти й емодзі. Як міряти — `--analyze-size` і DevTools app size, див. §8. Платформні ресурси можна відсікати з 3.41 ([3.41](https://flutter.dev/blog/whats-new-in-flutter-3-41)).

---

## 2. Екран чату

### 2.1. Віртуалізований список на 10 000+ повідомлень

**Що є в SDK.**

- `ListView.builder` і `SliverList` віртуалізують, але не вміють «перейти до індексу» для елементів різної висоти. Запит [#69585](https://github.com/flutter/flutter/issues/69585) відкритий з 2020 (P3).
- 28/07/2026 команда закрила [#189769](https://github.com/flutter/flutter/issues/189769) з порадою: «It looks like super_sliver_list is what you are looking for».
- Двобічне довантаження навколо точки дає `CustomScrollView(center: key)`. Збереження стану при вставці — `findChildIndexCallback`. У 3.50 з'явився `ListView.separated.itemExtentBuilder` ([3.50](https://flutter.dev/blog/whats-new-in-flutter-3-50)).

**Пакети.**

| Пакет | Версія, дата | Стан | Для чату |
|---|---|---|---|
| [`super_sliver_list`](https://pub.dev/packages/super_sliver_list) | 0.4.1, 26/03/2024 | MIT, pure Dart. Автор Matej Knopp (83 з 87 комітів). 2024-07 → 2026-10 тиша, у 10–12/2026 два коміти від нового контриб'ютора. Issue «Is this package unmaintained?» ([#96](https://github.com/superlistapp/super_sliver_list/issues/96)) без відповіді | Швидкий layout для різної висоти, `ListController.jumpToItem`/`animateToItem`. **Але** з `center`/`anchor` стрибок не працює: «Mixing normal and reverse growth direction slivers… is not supported» ([#59](https://github.com/superlistapp/super_sliver_list/issues/59)). Збереження позиції при вставці зверху — відкрите питання ([#71](https://github.com/superlistapp/super_sliver_list/issues/71)). Семантика на desktop — [#102](https://github.com/superlistapp/super_sliver_list/issues/102) |
| [`scrollview_observer`](https://pub.dev/packages/scrollview_observer) | 1.27.3, 14/09/2026 | MIT, fluttercandies, 2 відкриті issue. Використовує `flutter_chat_ui` | Спостерігає видимі елементи поверх звичайних slivers. Вміє «keeping IM message position when inserting», стрибок до елемента, сесійний чат ([README](https://github.com/fluttercandies/flutter_scrollview_observer)) |
| [`scrollable_positioned_list`](https://pub.dev/packages/scrollable_positioned_list) | 0.3.8, 08/05/2023 | Репозиторій `google/flutter.widgets` **заархівовано** | Не брати |
| [`flutter_chat_ui`](https://pub.dev/packages/flutter_chat_ui) | 2.12.0, 12/09/2026 | Apache-2.0, Flyer Chat | Готовий UI-кіт. Для нас — референс: тягне `provider`, `cross_cache`, власну модель даних |

**Рекомендація для прототипу** (09/12/2026; заміри 22/12/2026 вирішили інакше — `center` із SDK, §8; пункти 1–2 про вікно даних чинні).

1. Дані тримаємо в Rust вікном навколо точки (напр., ±300 повідомлень). Список — один `SuperSliverList`; `center` не вживаємо, бо він ламає стрибок.
2. Стрибок до відповіді чи непрочитаного: Rust віддає нове вікно навколо цілі, Dart замінює модель і робить `jumpToItem(index, alignment)`.
3. Догрузку зверху робимо компенсацією зсуву. Саме тут конкурує `scrollview_observer` — у прототипі пробуємо обидва.
4. `super_sliver_list` **вендоримо** (копія в `third_party/super_sliver_list/` зі своїм LICENSE): автор фактично один, релізів нема 2.5 року.

### 2.2. Rich text із сутностями Telegram

- **Сутності.** Сервер віддає Bold, Italic, Underline, Strike, Spoiler, Code, Pre (з мовою), Blockquote, TextUrl, Url, Mention, MentionName, Hashtag, Cashtag, BotCommand, Email, BankCard, CustomEmoji. Новіші — `messageEntityFormattedDate`, а також Diff-сутності, але лише для AI-композера. Зсуви рахуються в **UTF-16 code units** ([entities](https://core.telegram.org/api/entities)). Рядки Dart теж у UTF-16, тож зсуви лягають на `TextSpan` без перерахунку; у Rust треба конвертувати.
- **Розкладка.** Інлайн-сутності — це `TextSpan` зі стилем, посилання — `TextSpan.recognizer` і `mouseCursor`. `Pre` і `Blockquote` — блочні віджети, тож повідомлення розбиваємо на блоки. Кастомні емодзі — `WidgetSpan` із `PlaceholderAlignment.middle`. У 3.47 вкладені спани в `Text.rich` отримали правильний порядок у дереві семантики ([3.47](https://flutter.dev/blog/whats-new-in-flutter-3-47)).
- **Спойлер.** Готового віджета немає. Робимо `ui.FragmentProgram` (шейдер частинок) поверх прямокутників із `TextPainter.getBoxesForSelection`; доки спойлер прихований, текст не віддаємо в семантику.
- **Виділення й копіювання.** Для бульбашок — `Text.rich` у `SelectionArea`. У `SelectableText` з `WidgetSpan` сам фреймворк лишає TODO: «we still do not yet have nice handling of things like carets, clipboard» ([selectable_text.dart](https://github.com/flutter/flutter/blob/3.50.2/packages/flutter/lib/src/material/selectable_text.dart)). Що потрапить у буфер при копіюванні кастомного емодзі (U+FFFC чи замінник), **не перевірено** — тест у прототипі. У 3.44 `SelectableRegion` почав зберігати переноси рядків ([3.44](https://flutter.dev/blog/whats-new-in-flutter-3-44)).
- **Композер із кастомними емодзі.** `EditableText` малює `WidgetSpan` із `buildTextSpan` (`WidgetSpan.extractFromInlineSpan` у `_Editable`). Але кожен плейсхолдер займає один символ, а TL-сутність посилається на текст емодзі-замінника довжиною в кілька UTF-16. Потрібна власна модель композера (символ-маркер ↔ сутність). Це ризик, у прототипі — окремий тест.

### 2.3. Анімовані стікери, GIF, відео, голосові

- **TGS (Lottie у gzip).** [`lottie`](https://pub.dev/packages/lottie) 3.8.2 (02/11/2026, MIT) — порт Lottie Android на Dart. Читає TGS через `LottieComposition.decodeGZip`, має `renderCache` проти зайвого навантаження на CPU і GPU ([README](https://github.com/xvrh/lottie-flutter)). Залежить від `http` (для `Lottie.network`) і `archive`. **Але:** вбудовані зображення він декодує через `ImageProvider`, тобто кодеками Flutter на C ([load_image.dart](https://github.com/xvrh/lottie-flutter/blob/master/lib/src/providers/load_image.dart)). Вимоги Telegram до TGS — 512×512, ≤64 КБ, 60 fps, ≤3 с, без Images, Expressions, Masks, Texts тощо ([stickers](https://core.telegram.org/stickers)). Санітайзер у Rust відкидає все, що виходить за ці межі, ще до передачі в Dart. Нативні альтернативи: [`thorvg`](https://pub.dev/packages/thorvg) (C++, 9 лайків), `rlottie` (C++ через FFI, саме ним рендерить Telegram), Rust-растеризатори `velato` (через vello) і `rasterlottie` — останні двоє **не оцінювались**.
- **WebM-стікери.** VP9, ≤256 КБ, ≤3 с, без звуку ([stickers](https://core.telegram.org/stickers)). Для прозорості Telegram Desktop примусово бере `libvpx-vp9`: «Force libvpx-vp9, because we need alpha channel support» ([ffmpeg_utility.cpp](https://github.com/telegramdesktop/tdesktop/blob/dev/Telegram/SourceFiles/ffmpeg/ffmpeg_utility.cpp)). Зрілого VP9-декодера на чистому Rust не знайшов (пошук crates.io 09/12/2026). Отже, libvpx на C — в ізоляції (R3).
- **GIF у Telegram — це MP4 без звуку, а відео — MP4 чи WebM.**
  - Офіційний [`video_player`](https://pub.dev/packages/video_player) має реалізації лише для Android, iOS/macOS і web — Windows і Linux немає ([flutter/packages](https://github.com/flutter/packages/tree/main/packages/video_player)).
  - [`media_kit`](https://pub.dev/packages/media_kit) 1.2.6 (13/12/2025) — libmpv+ffmpeg у процесі застосунку, 383 відкриті issue, останній коміт 23/11/2026. На етапі збірки качає готові бінарники — ризик ланцюга постачання.
  - [`fvp`](https://pub.dev/packages/fvp) спирається на закритий libmdk: «Free for Flutter users. A key is already included» ([mdk-sdk](https://github.com/wang-bin/mdk-sdk)). Закритий бінарник, що розбирає недовірене відео, з інваріантом 10 не сумісний.
- **Голосові** — OGG/Opus. `just_audio` і `audioplayers` на ПК знову тягнуть media_kit або системні бекенди. Варіант: декодувати Opus у Rust і грати через `cpal` (0.18.2). Рушію дзвінків (R1) аудіостек у Rust однаково потрібен. Чистий Rust-Opus `rusty-opus` (1.2.1) новий — **не оцінено**.
- **Висновок.** Медіаконвеєр свій. Rust (або ізольований процес) декодує, а UI отримує кадри через `Texture` чи сирі пікселі (§3.3). Плагіни відео й аудіо Flutter не беремо.

### 2.4. Доступність

- Flutter будує дерево семантики й віддає його ОС: TalkBack на Android; на Windows Narrator або NVDA через UIA; на Linux Orca через ATK/AT-SPI ([assistive technologies](https://docs.flutter.dev/ui/accessibility/assistive-technologies)). Явних «рівнів підтримки» для desktop документація не дає.
- У 3.47 Android сам визначає high contrast і інверсію кольорів ([3.47](https://flutter.dev/blog/whats-new-in-flutter-3-47)). У 3.50 з'явились `MediaQueryData.reduceMotion` і `SemanticsRole.slider`. У 3.44.4 на Linux виправлено перевірку меж у `FlAccessibleTextField` ([CHANGELOG](https://github.com/flutter/flutter/blob/3.50.2/CHANGELOG.md)).
- **Конфлікт із безпекою.** Дерево семантики — копія тексту повідомлень у пам'яті ОС і в доступі служб доступності; на Android це `AccessibilityNodeInfo`. Передаю як вхід для R3. Захист від захоплення на Windows може зламати читачі екрана й лупу: Signal прямо попереджає, що «screen readers and magnification tools… may not function correctly» ([Signal](https://signal.org/blog/signal-doesnt-recall/)).
- **Для дизайнів.** Валідатор перевіряє контраст (WCAG 2.2: 4.5:1 для тексту, 3:1 для великого тексту й UI-компонентів — [1.4.3](https://www.w3.org/TR/WCAG22/#contrast-minimum), [1.4.11](https://www.w3.org/TR/WCAG22/#non-text-contrast)) і мінімальні розміри тексту та цілей дотику.

---

## 3. Декодери: що розбирає C-код і як подати кадри з Rust

### 3.1. Що розбирає Flutter сам

- **Кодеки Skia.** У рушії 3.50.2 зареєстровано `SkPngDecoder`, `SkJpegDecoder`, `SkWebpDecoder`, `SkGifDecoder`, `SkBmpDecoder`, `SkWbmpDecoder`, `SkIcoDecoder`. Першим іде власний `APNGImageGenerator` ([image_generator_registry.cc](https://github.com/flutter/flutter/blob/3.50.2/engine/src/flutter/lib/ui/painting/image_generator_registry.cc)). За бібліотеками: PNG і ICO — libpng, JPEG — libjpeg-turbo, WebP — libwebp, **GIF — Wuffs** ([skia/BUILD.gn](https://github.com/flutter/flutter/blob/3.50.2/engine/src/flutter/skia/BUILD.gn)).
- **Системні запасні декодери** — для того, з чим Skia не впоралась:
  - Windows: `SkImageGeneratorWIC` (WIC з усіма встановленими кодеками) — той самий файл;
  - Android API 28+: `AndroidImageGenerator` через `android.graphics.ImageDecoder` з пріоритетом −1 ([android_shell_holder.cc](https://github.com/flutter/flutter/blob/3.50.2/engine/src/flutter/shell/platform/android/android_shell_holder.cc)).
- **Історія.** Flutter латав libwebp під CVE-2023-4863 у 3.13.4 ([flutter/engine#45742](https://github.com/flutter/engine/pull/45742)) і libpng у 3.47.2 ([CHANGELOG](https://github.com/flutter/flutter/blob/3.50.2/CHANGELOG.md)). Тобто латки цих декодерів приходять лише разом з оновленням Flutter.
- **Шрифти.** Skia на Linux і Android розбирає їх через FreeType (`SK_TYPEFACE_FACTORY_FREETYPE` у тому ж BUILD.gn), шейпінг — HarfBuzz. FreeType CVE-2025-27363 — out-of-bounds write, «may have been exploited in the wild», у CISA KEV з 06/05/2025 ([NVD](https://nvd.nist.gov/vuln/detail/CVE-2025-27363)).
- **Наслідок для інваріантів 10 і 14.** Недовірені байти не можна давати `Image.memory`, `Image.network`, `instantiateImageCodec`, `ImmutableBuffer` + `ImageDescriptor.encoded`, `FontLoader`/`loadFontFromList`. Пропускаємо або сирі пікселі після декодування в Rust чи ізоляції, або `Texture`. Шрифти в дизайнах — питання до власника (§6). Заборону ловимо власним правилом лінтера чи `grep` у CI. Вбудовані в застосунок і перевірені нами ресурси (іконки, логотипи) лишаються дозволеними.

### 3.2. Пакети Flutter із нативним кодом для медіа (довідково)

| Пакет | Нативне ядро | Платформи |
|---|---|---|
| `video_player` | ExoPlayer (Android), AVFoundation | без Windows і Linux |
| `media_kit` | libmpv + ffmpeg, готові бінарники | усі |
| `fvp` | libmdk (закритий) + ffmpeg, libass | усі |
| `thorvg` | ThorVG (C++) | усі |
| `lottie` | — (Dart; зображення через кодеки Flutter) | усі |
| `just_audio`, `audioplayers` | платформні плеєри або media_kit на ПК | усі |

### 3.3. Як подати в UI кадри, декодовані в Rust

| Шлях | Копії на кадр | Де живуть пікселі | Підходить для |
|---|---|---|---|
| FRB `Vec<u8>` → `Uint8List` → `ui.decodeImageFromPixels` або `ImmutableBuffer.fromUint8List` + `ImageDescriptor.raw` → `ui.Image` | Rust→Dart без копії в async і стрімах ([FRB zero-copy](https://github.com/fzyzcjy/flutter_rust_bridge/blob/master/website/docs/guides/types/translatable/zero-copy.md)). `ImmutableBuffer.fromUint8List` «Creates a copy» ([painting.dart](https://github.com/flutter/flutter/blob/3.50.2/engine/src/flutter/lib/ui/painting.dart)). Далі вивантаження в GPU | **У купі Dart** (`Uint8List`), у буфері рушія і в GPU | Мініатюри, фото, статичні стікери. Кодеки Flutter не задіяні: `ImageDescriptor.raw` бере вже розкодовані пікселі |
| `Texture(textureId)` + реєстр текстур платформи | Одна копія (Rust → буфер текстури) або нуль (GPU-surface) | Поза Dart: Rust/нативний буфер → GPU | Відео, GIF-MP4, анімовані стікери, кастомні емодзі в анімації, **одноразові медіа** |
| `CustomPainter` з векторними командами з Rust | — | Dart | Прості індикатори, не медіа |

API текстур на платформах:

- **Android:** `TextureRegistry.createSurfaceProducer()` → `Surface` ([TextureRegistry.java](https://github.com/flutter/flutter/blob/3.50.2/engine/src/flutter/shell/platform/android/io/flutter/view/TextureRegistry.java)). Rust пише в нього через JNI → `ANativeWindow`.
- **Windows:** `kFlutterDesktopPixelBufferTexture` або `kFlutterDesktopGpuSurfaceTexture` з D3D11-текстурою чи DXGI shared handle ([flutter_texture_registrar.h](https://github.com/flutter/flutter/blob/3.50.2/engine/src/flutter/shell/platform/common/public/flutter_texture_registrar.h)).
- **Linux:** `FlPixelBufferTexture` (`copy_pixels`) чи `FlTextureGL` ([fl_pixel_buffer_texture.h](https://github.com/flutter/flutter/blob/3.50.2/engine/src/flutter/shell/platform/linux/public/flutter_linux/fl_pixel_buffer_texture.h)).
- **Готова обгортка для Rust:** [`irondash_texture`](https://crates.io/crates/irondash_texture) 0.5.0 (05/08/2026, MIT, автор той самий, що в super_sliver_list). Стан і якість **не оцінено** — кандидат для `dep-auditor`.

**Чому `Texture` важливий для R3:** розшифровані пікселі медіа не потрапляють у купу Dart, яку не стерти. Для одноразових медіа (інваріант 15) — це єдиний чистий шлях.

### 3.4. Варіанти для R3 (де декодувати)

1. **Rust у процесі застосунку, лише пам'ятебезпечні декодери.** `image-webp`, `zune-jpeg`, `png`/`image`, `jxl-oxide`; GIF — Wuffs чи `gif`. Без VP9, H.264 і Opus.
2. **Окремий ізольований процес-декодер** (seccomp, `isolatedProcess`, AppContainer — R3). Там libvpx, dav1d, ffmpeg, rlottie; назад віддає сирі кадри через спільну пам'ять, а UI малює `Texture`.
3. **Системні декодери:** Android MediaCodec (у Android він живе в окремому процесі-сервісі), Windows Media Foundation, на Linux — VA-API. Тут залежність від ОС, і на Linux це однаково C у нашому процесі.

Для UI всі три варіанти однакові: на вході ID текстури або сирі RGBA.

---

## 4. `flutter_rust_bridge`

**Стан.**

- pub.dev [2.13.0](https://pub.dev/packages/flutter_rust_bridge) від 23/08/2026; GitHub-релізи 2.14.0-beta.1 і beta.2 (05 і 12/09/2026). На crates.io 9.3 млн завантажень.
- Останні коміти — 05–06/12/2026 (адаптація під Flutter 3.50) ([репозиторій](https://github.com/fzyzcjy/flutter_rust_bridge)).
- Мейнтейнер фактично один — власник особистого репозиторію `fzyzcjy`. За 06–12/2026 комітів від нього 58, від `y-young` 18, від `shri-acha` 12, від решти поодинокі. Ліцензія MIT.

**Потоки й стріми.**

- Типово виклик асинхронний для Dart, а Rust виконується в пулі потоків. `async fn` іде в async-рантайм, який можна замінити (`BaseAsyncRuntime`). `#[frb(sync)]` блокує UI-потік ([concurrency](https://github.com/fzyzcjy/flutter_rust_bridge/tree/master/website/docs/guides/concurrency)).
- `StreamSink<T>` у Rust стає `Stream<T>` у Dart. Його можна тримати після повернення функції й класти в структури ([stream](https://github.com/fzyzcjy/flutter_rust_bridge/blob/master/website/docs/guides/types/translatable/stream.md)). Для оновлень чату: один довгоживучий `StreamSink<UiEvent>` на екран, а пакети подій зливаємо в Rust (≈16 мс), щоб не засипати UI-ізолят.

**Ціна копіювання.**

- `Vec<u8>` з Rust у Dart в async-режимі й у стрімах передається без копіювання — через external typed data. У sync-режимі нуль копій немає ([zero-copy](https://github.com/fzyzcjy/flutter_rust_bridge/blob/master/website/docs/guides/types/translatable/zero-copy.md)).
- Типові кодеки CST+DCO мають менше копій, ніж SSE, тож краще підходять для великих `Vec<u8>` ([codec](https://github.com/fzyzcjy/flutter_rust_bridge/blob/master/website/docs/guides/miscellaneous/codec.md)). Офіційних бенчмарків із числами в документації немає, лише дашборд CI.
- Для медіа однаково краще `Texture` (§3.3).

**Збірка.** Бекенд `--integration-backend native-assets` (з 2.13.0-beta.2) працює через Dart build hooks (з Dart 3.10) і `native_toolchain_rust`. Вимагає `crate-type = ["staticlib", "cdylib"]` і `rust-toolchain.toml` із закріпленою версією ([native assets](https://github.com/fzyzcjy/flutter_rust_bridge/blob/master/website/docs/manual/integrate/03-native-assets.md), [hooks](https://dart.dev/tools/hooks)).

**Як утримати межу Rust↔Dart** (інваріанти 1, 3, 15; «що перетинає міст» — ризиковий клас):

1. Вхід для кодогенератора — лише модуль `api` крейта `kg-bridge`. Решта крейтів міст не бачить.
2. API повертає тільки дані для показу: рядки, числа, enum, ID текстур. Ключі, сесії й сирі записи сховища не мають FRB-представлення. Їхні типи без `pub` полів, без `Serialize`, `Debug`, `Display` (інваріант 3).
3. Opaque-типи (`RustAutoOpaque`) лишають об'єкт у Rust, а в Dart — лише вказівник із `dispose()` ([opaque](https://github.com/fzyzcjy/flutter_rust_bridge/tree/master/website/docs/guides/types/arbitrary/rust-auto-opaque)). Для «ручок» на чат чи текстуру це годиться. Методи такого типу не повинні віддавати секрети.
4. CI розбирає згенерований `frb_generated.dart` і `api` і падає, якщо зустрічає заборонені імена (`key`, `secret`, `auth`, `session`, `master`) чи нові `Uint8List`-поля без позначки в білому списку.
5. Логи FRB — за інваріантом 8: обробник логів із Rust не пише вміст.
6. Ризик одного мейнтейнера. FRB генерує звичайний `dart:ffi`. Запасний план — зафіксувати версію кодогенератора й мати форк або перейти на ручний `ffigen` + `native_toolchain_rust`.

---

## 5. Безпека UI

| Механізм | Що дає Flutter 3.50.2 | Android | Windows 11 | Linux (Hyprland) |
|---|---|---|---|---|
| Знімки екрана, «останні застосунки» | Нічого для знімків. `SensitiveContent` — лише Android API 35+, лише для трансляції (media projection), з відомими вразливостями ([sensitive_content.dart](https://github.com/flutter/flutter/blob/3.50.2/packages/flutter/lib/src/widgets/sensitive_content.dart), [#164820](https://github.com/flutter/flutter/issues/164820), [#177054](https://github.com/flutter/flutter/issues/177054)) | `window.setFlags(FLAG_SECURE)` у `MainActivity` (Kotlin, кілька рядків) ([Android](https://developer.android.com/about/versions/14/features/screenshot-detection)). Відомі проблеми лише в add-to-app з `FlutterFragment` ([#147960](https://github.com/flutter/flutter/issues/147960)) | `SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)` (з Windows 10 2004) у нашому runner-і. Лише top-level вікна свого процесу, «unlike a security feature… no guarantee» ([MS Learn](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowdisplayaffinity)). Кожне popup- чи dialog-вікно мультивіконного API — окремо. Signal так блокує Recall, увімкнено за замовчуванням ([Signal](https://signal.org/blog/signal-doesnt-recall/)) | Стандартного протоколу немає: [wayland-protocols#95](https://gitlab.freedesktop.org/wayland/wayland-protocols/-/issues/95) відкрито, чернетки не змерджені. Hyprland має правило `no_screen_share` (bool, «Hides the window and its popups from screen sharing by drawing black rectangles», Lua-конфіг `hl.window_rule`) ([wiki](https://wiki.hypr.land/configuring/core/rules/window-rules/)) — це конфіг користувача, не API застосунку |
| Сповіщення про знімок (секретні чати) | Немає | API 34+: `Activity.ScreenCaptureCallback`, дозвіл `DETECT_SCREEN_CAPTURE`; ловить лише апаратні комбінації, не adb ([Android](https://developer.android.com/about/versions/14/features/screenshot-detection)). Чи спрацьовує при `FLAG_SECURE` — **не перевірено** | Немає API ОС | Немає |
| Навчання клавіатури | `enableIMEPersonalizedLearning`: «This flag only affects Android», **default true** ([text_input.dart](https://github.com/flutter/flutter/blob/3.50.2/packages/flutter/lib/src/services/text_input.dart)) | → `IME_FLAG_NO_PERSONALIZED_LEARNING`. Це підказка клавіатурі; гарантій для сторонніх клавіатур немає | IMM32 без аналога | Лише мета пароля → `sensitive_data` (§1.3) |
| Перевірка орфографії | `spellCheckConfiguration` null → вимкнено за замовчуванням | — | — | — |
| Буфер обміну з позначкою sensitive | `Clipboard.setData` — лише текст, без позначок ([clipboard.dart](https://github.com/flutter/flutter/blob/3.50.2/packages/flutter/lib/src/services/clipboard.dart)); Android-рушій робить `ClipData.newPlainText` ([PlatformPlugin.java](https://github.com/flutter/flutter/blob/3.50.2/engine/src/flutter/shell/platform/android/io/flutter/plugin/platform/PlatformPlugin.java)) | `ClipDescription.EXTRA_IS_SENSITIVE`, для старих SDK — рядок `"android.content.extra.IS_SENSITIVE"`; ховає прев'ю на 13+ ([Android](https://developer.android.com/develop/ui/views/touch-and-input/copy-paste)) | Формати `ExcludeClipboardContentFromMonitorProcessing`, `CanIncludeInClipboardHistory`=0, `CanUploadToCloudClipboard`=0 ([MS Learn](https://learn.microsoft.com/en-us/windows/win32/dataxchg/clipboard-formats)) — можна з Rust (`windows`) | Де-факто MIME `x-kde-passwordManagerHint: secret` (так робить `wl-copy --sensitive`) ([wl-clipboard](https://github.com/bugaevc/wl-clipboard/blob/master/src/types/copy-action.c)). Встановити його можна лише через з'єднання ембедера: на GTK3 — свій плагін з `gtk_clipboard_set_with_data`. У `linux_next` API тільки `SetText` |

**Як перехопити всі копіювання.** Меню виділення й `SelectionArea` копіюють через `Clipboard.setData` → канал `flutter/platform`. Два способи:

- **(а)** власні `contextMenuBuilder` і `Actions` для `CopySelectionTextIntent` скрізь;
- **(б)** власний `WidgetsFlutterBinding` із перевизначеним `ServicesBinding.createBinaryMessenger()` ([binding.dart](https://github.com/flutter/flutter/blob/3.50.2/packages/flutter/lib/src/services/binding.dart)), що перенаправляє `Clipboard.setData` у наш канал.

(б) ловить усе разом, але залежить від внутрішнього протоколу каналу — тому тест у CI.

**Одноразові медіа (інваріант 15) з боку UI.**

- Показуємо лише через `Texture` з пам'яті Rust.
- Без `SelectionArea`, без меню «поділитись» чи «зберегти».
- `FLAG_SECURE` і WDA і так глобальні.
- На Linux чесне попередження: ОС не дає захисту від захоплення. Можна підказати користувачу правило Hyprland.

**Що UI тримає поза купою Dart** — вхід для R3, коли вирішуватиме, що робити при блокуванні:

- Android: копія тексту композера на боці Java (`ListenableEditingState extends SpannableStringBuilder`);
- кеші абзаців і текстури GPU в рушії;
- дерево доступності в ОС;
- системний буфер обміну;
- текст попереднього вводу в IME.

### 5.1. Як відбирати сторонні Flutter-плагіни

1. **Спершу без плагіна.** Своя логіка — у Rust; платформна обв'язка — десятки рядків у нашому runner-і чи `MainActivity`.
2. **Pure Dart (без `flutter.plugin` у pubspec)** — нижчий ризик, але код працює в UI-ізоляті, що бачить увесь розшифрований текст. Перевіряти `dart:io`, `package:http` і сокети. Приклад: `lottie` залежить від `http`.
3. **Плагіни з нативним кодом** — найвищий ризик. Що перевіряти:
   - `AndroidManifest.xml` плагіна (дозволи, сервіси, receivers) і об'єднаний маніфест застосунку. У CI зберігаємо список дозволів зі збірки й порівнюємо з білим списком; зайві знімаємо через `tools:node="remove"`;
   - залежності Gradle (Play Services, аналітика);
   - Windows/Linux: код C++ і CMake, чи не качає він бінарники під час збірки, як `media_kit`.
4. **Інструменти.**
   - `pubspec.lock` у git;
   - попередження про advisories в `dart pub get` з GitHub Advisory Database ([Dart](https://dart.dev/tools/pub/security-advisories));
   - OSV має екосистему `Pub` ([OSV](https://osv-vulnerabilities.storage.googleapis.com/ecosystems.txt)), тож `osv-scanner` у CI;
   - CI порівнює список плагінів у `.flutter-plugins-dependencies` з білим списком;
   - кожна нова залежність — через `dep-auditor` (вже в брифі).
5. **Вендорити критичне й рідко оновлюване** — можливо `lottie`. Pinned-форк у репозиторії з оглядом диффів при оновленні.

---

## 6. Імпорт тем Telegram

| Формат | Будова | Обсяг | Ліцензія коду-джерела |
|---|---|---|---|
| `.attheme` (Android) | Текст рядками `key=value`; значення — int ARGB чи `#hex`. Рядок `WLS=` — посилання на шпалери; `WPS` — після нього до кінця вбудовано JPEG шпалер ([Theme.java](https://github.com/TelegramMessenger/Telegram-Android/blob/master/TMessagesProj/src/main/java/org/telegram/ui/ActionBar/Theme.java), `getThemeFileValues`) | **863** записи в `ThemeColors.createColorKeysMap` (з них один службовий `wallpaperFileOffset`) ([ThemeColors.java](https://github.com/TelegramMessenger/Telegram-Android/blob/master/TMessagesProj/src/main/java/org/telegram/ui/ActionBar/ThemeColors.java)) | GPL-2.0 (текст LICENSE) |
| `.tdesktop-theme` | ZIP: `colors.tdesktop-theme` (чи `.tdesktop-palette`) + `background.jpg/png` або `tiled.jpg/png`; є ліміти розміру ([window_theme.cpp](https://github.com/telegramdesktop/tdesktop/blob/dev/Telegram/SourceFiles/window/themes/window_theme.cpp)) | **587** ключів `name: #rrggbb[aa]` або посилання на інший ключ ([colors.palette](https://github.com/desktop-app/lib_ui/blob/master/ui/colors.palette)) | GPLv3+ з винятком для OpenSSL ([LEGAL](https://github.com/desktop-app/legal/blob/master/LEGAL)) |
| Хмарні теми API | `theme` + `themeSettings`: `base_theme` (Classic, Day, Night, Tinted, Arctic), `accent_color`, `outbox_accent_color`, `message_colors`, `wallpaper`; документ теми у форматі клієнта ([themes](https://core.telegram.org/api/themes)) | ~5 параметрів + шпалери | API, не код |

**Висновок: реально, але лише частково й з втратами.**

- Розбір тривіальний і робиться в Rust. Шпалери йдуть тим самим недовіреним шляхом медіа (§3); архів ZIP — з лімітами.
- 863 і 587 ключів на наші ~30–60 токенів мапляться з втратами. Мапінг доведеться підтримувати, бо Telegram додає ключі.
- Найпростіше й найстабільніше — хмарні теми: акцент, кольори повідомлень і шпалери стають seed для палітри.
- Назви ключів — це інтерфейс сумісності, код ми не переносимо. Якщо Kilogram буде GPLv3 (питання 6 брифа), конфлікту ліцензій немає. Юридичну оцінку не давав.
- На GitHub ~797 файлів `.attheme` і ~298 `.tdesktop-theme` (code search; zip-архіви індексуються погано).
- **Рекомендація:** не MVP. Пізніше — імпорт хмарних тем і «найкраще зусилля» для двох файлових форматів через таблицю відповідностей у `kg-theme`.

---

## 7. Дизайн через нейронку

### 7.1. Референси — що живе

| Референс | Стан на 09/12/2026 | Що беремо |
|---|---|---|
| W3C Design Tokens CG | **Перша стабільна версія 2025.10** (28/10/2025): модулі Format, Color, Resolver. Final Community Group Report, «not a W3C Standard nor… on the W3C Standards Track» ([designtokens.org](https://www.designtokens.org/technical-reports/), [оголошення](https://www.w3.org/community/design-tokens/2025/10/28/design-tokens-specification-reaches-first-stable-version/)). Токен — `$value`, `$type`, `$description`, `$deprecated`, `$extensions`; посилання `{group.token}` і `$ref` (JSON Pointer). Типи: color, dimension, fontFamily, fontWeight, duration, cubicBezier, number + композити. **JSON Schema немає** («exploring») ([format](https://www.designtokens.org/TR/2025.10/format/)). **Колір у 2025.10 — об'єкт** `{colorSpace, components, alpha, hex?}`, а не рядок `#hex` ([color](https://www.designtokens.org/TR/2025.10/color/)) | Ідею груп, `$type`/`$value`, посилання. Імпорт і експорт DTCG як опцію. Кольори у своєму форматі — рядки hex |
| Теми VS Code | Живі: JSON `colors` (ID кольорів робочого простору) + `tokenColors` (TextMate) ([гайд](https://code.visualstudio.com/api/extension-guides/color-theme)). На GitHub ~57 000 JSON-файлів із `tokenColors`, ~15 000 `package.json` з `contributes.themes` | Доказ, що великий плаский словник ключ→`#RRGGBBAA` нейронки пишуть упевнено |
| Material Theme Builder | GitHub-репозиторій **заархівовано**, останній push 21/05/2025 ([репо](https://github.com/material-foundation/material-theme-builder)). Веб-інструмент відкривається, експорт для Flutter **не перевірено** (SPA). `material_color_utilities` 0.13.1 (08/2026) живий | Генерувати повну палітру з 1–3 seed (HCT, `DynamicScheme`) — і в Dart, і в Rust (`material-colors` 0.5.0) |
| Теми Telegram | Живі, §6 | Імпорт пізніше |
| BetterDiscord (CSS) | Живий (v1.14.5, 04/11/2026). Правила: «Only import code from trusted services (GitHub, GitLab, Google Fonts…)», «Do not abuse remote resources to gather user information», не погіршувати UX — «hiding potentially important actions, unreadable text contrast» ([guidelines](https://github.com/BetterDiscord/docs/blob/main/docs/themes/publishing/guidelines.md)) | Антиприклад: CSS по нестабільних класах і `@import` віддалених файлів |
| Vencord (CSS) | Живий. «Online Themes» — це буквально `@import url("…")` для кожного посилання ([Themes.ts](https://github.com/Vendicated/Vencord/blob/main/src/api/Themes.ts)); вкладка позначена «for advanced users» | Антиприклад: тема з мережі під час роботи — це IP й трекінг, а вміст може змінитись будь-коли |
| `llms.txt` | Пропозиція Jeremy Howard від 03/09/2024 (v2.1). Markdown: H1, blockquote, H2-розділи з посиланнями. Сама себе називає «proposal» і «informal overview» ([llmstxt.org](https://llmstxt.org/)). Android-документація вже публікує `llms.txt` | Конвенція для репозиторію: `docs/design/llms.txt` → набір для нейронки. У застосунку — один самодостатній Markdown |

### 7.2. `rfw` (Remote Flutter Widgets)

- **Стан.** [2.0.0](https://pub.dev/packages/rfw) від 21/10/2026 (міграція на `material_ui`, Flutter ≥ 3.44). README: «relatively stable», сумісність формату — «best-effort only».
- **Це не «дані без логіки»** ([README](https://github.com/flutter/packages/tree/main/packages/rfw)):
  - обробники `event "name" { … }`;
  - вирази `switch`;
  - цикли `...for x in data.list:`;
  - локальний стан `set state.down = true`;
  - віджети-будівники.
- **Мережа.** `Image` із core-набору з абсолютним URL повертає `NetworkImage` ([argument_decoders.dart](https://github.com/flutter/packages/blob/main/packages/rfw/lib/src/flutter/argument_decoders.dart)). Тобто дизайн сам ходить у мережу, а потім віддає байти кодекам на C. Перекрити можна (`imageProviderDecoders`), але за замовчуванням так.
- **Підробка.** Core- і material-набір (`Text`, `Stack`, `Positioned`, `GestureDetector`, `Scaffold`, `ElevatedButton`, `Card`…) дає довільне дерево. Намалювати «екран пароля» простіше простого.
- **Помилки.** Синтаксичні — `ParserException` з рядком і колонкою ([text.dart](https://github.com/flutter/packages/blob/main/packages/rfw/lib/src/dart/text.dart)). Семантичні мовчать: `DataSource.v<T>` за невідповідності типу «returns null», тобто значення тихо підміняється типовим, а помилка видна лише як `ErrorWidget` під час виконання ([runtime.dart](https://github.com/flutter/packages/blob/main/packages/rfw/lib/src/flutter/runtime.dart)). Схеми немає.
- **Знайомість нейронкам.** ~152 файли `.rfwtxt` і ~421 Dart-файл з `import 'package:rfw/rfw.dart'` на GitHub. Для порівняння: токени з `"$type": "color"` — ~48 000 JSON.
- **Призначення.** README прямо пише: «updating the application's look and feel… are all changes that are best made in Flutter itself».
- **Висновок:** для зовнішніх дизайнів — ні. Інваріант 14 і питання 3 брифа такий формат порушує.

### 7.3. `ThemeData` у JSON

- `ThemeData` тепер у [`material_ui`](https://github.com/flutter/packages/tree/main/packages/material_ui) — окремий пакет із частими релізами (1.11 → 1.13 за кілька тижнів; Material 3 Expressive, `StyleVariant`).
- Клас має ~82 поля. У файлі 13 позначок `@Deprecated`, зокрема `DialogThemeData` (3.27), `TabBarThemeData.indicatorColor` (3.28), `useMaterial3`.
- Пакет-серіалізатор [`json_theme`](https://pub.dev/packages/json_theme) позначено **discontinued**.
- Нейронки вчились на старих API (M2, `CardTheme` замість `CardThemeData`), тож вигадуватимуть застарілі поля.
- Головне: `ThemeData` описує віджети Material, а не наш продукт — бульбашки, список чатів, індикатори безпеки.
- **Висновок:** ні як формат. Так — як внутрішня ціль, у яку наш формат перекладається кодом.

### 7.4. Рекомендований формат: власний JSON з версією

Основа — JSON, бо під нього є JSON Schema і з ним найчастіше працюють нейронки. Помилки з номером рядка дає `serde_json`, шлях — JSON Pointer. Що має бути у форматі:

- **Шапка:** `"format": "kilogram-design"`, `"version": 1`. `$schema` з URL не вживаємо: деякі інструменти підвантажують схему з мережі.
- **Токени (рівень а):** кольори рядком `#RRGGBB`/`#RRGGBBAA`; `seed` + довільні перевизначення ролей; радіуси й відступи числами з межами; шрифт — **назва з вбудованого набору**; шпалери — base64 у файлі з лімітом розміру й розмірності, декодує Rust.
- **Компоненти (рівень б):** закритий словник компонентів і властивостей із типами й діапазонами — `bubble.radius` 0–32, `bubble.padding` ≥ 4, `chatList.density` ∈ {compact, normal, comfortable}.
- **Розкладка (рівень в):** лише слоти на екранах із білого списку — порядок і видимість кнопок, наприклад `composer.buttons: ["attach", "emoji", "voice"]`. Жодного вільного тексту, лише ключі i18n; жодних довільних дерев. Обов'язкові елементи задаються в схемі.
- **Поблажливий розбір — як експеримент (§8):** коментарі й кінцеві коми (JSON5/JSONC, крейт `json5` 1.3.8). Вставлене з чату — витягти перший блок ```json.

Ілюстрація (не код продукту):

```json
{
  "format": "kilogram-design",
  "version": 1,
  "meta": { "name": "Нічна синява", "base": "dark" },
  "tokens": {
    "color": { "seed": "#3D7BFF", "background": "#0E1621", "text": "#E9EEF5",
               "bubbleOut": "#2B5278", "bubbleIn": "#182533", "link": "#6AB3F3" },
    "radius": { "bubble": 14, "button": 10 },
    "font": { "family": "Inter", "scale": 1.0 }
  },
  "components": {
    "bubble": { "tail": true, "padding": [8, 12] },
    "chatList": { "density": "compact", "avatar": { "shape": "circle", "size": 48 } }
  }
}
```

Помилки для нейронки — один рядок на помилку: шлях, очікуване, отримане.

```
/tokens/color/bubbleOut: очікується колір #RRGGBB або #RRGGBBAA, отримано "dark blue"
/components/bubble/padding/0: мінімум 4, отримано 0
/tokens/color: контраст text (#9AA4B0) на bubbleIn (#8A96A3) 1.2:1, потрібно ≥ 4.5:1 (WCAG 2.2, 1.4.3)
```

**Валідатор.**

- Розбирає Rust — пам'ятебезпечно, інваріант 14.
- Схему генерує `schemars` 1.2.3 з тих самих типів `serde`. Структурні помилки з JSON Pointer дає `jsonschema` 0.65.0; шлях для помилок `serde` — `serde_path_to_error`.
- Семантичні перевірки: контраст пар (текст/фон, посилання/фон бульбашки), мінімальні розміри, обов'язкові елементи розкладки, ліміти (розмір файлу, глибина — `serde_json` має ліміт рекурсії 128; розмірність зображень).
- Той самий крейт збирається в CLI.
- Схема й приклади з набору для нейронки проходять валідатор у CI — так бриф і вимагає.

### 7.5. Три рівні глибини (питання 3 брифа)

| Рівень | Що вимагає від формату | Що дає людині | Що можна зламати чи підробити | Захист |
|---|---|---|---|---|
| **(а) Тема:** кольори, шрифти, радіуси, відступи, фони | Токени + seed-палітра, шпалери, вибір шрифту з набору | Майже все, що роблять теми Telegram, VS Code і BetterDiscord без CSS | Нечитабельний текст (контраст, альфа 0); сховати індикатор кольором фону; DoS великим зображенням; шрифт як вектор атаки | Перевірка контрасту й мінімальної альфи; індикатори безпеки й спонсорські — фіксовані кольори поза темою; ліміти; шрифти лише вбудовані |
| **(б) + стилі компонентів:** бульбашки, список чатів, панелі | Закритий словник властивостей із діапазонами; ефекти (тінь, blur) з лімітом кількості | Вигляд «інший месенджер» без зміни структури | Обрізаний текст (нульові відступи, крихітний шрифт); спонсорське повідомлення схоже на звичайне; дорогі ефекти, що «вбивають» FPS | Мінімуми в схемі; спонсорське й security-бейджі рендерять захищені компоненти, що не читають стилі дизайну; бюджет ефектів |
| **(в) + розкладка:** що де стоїть і які кнопки є | Слоти з білого списку на кожному екрані, порядок і видимість, обов'язкові елементи, дії лише за ID з білого списку слота | Переставити кнопки, сховати непотрібні | Сховати «назад» чи «скинути дизайн»; зібрати з елементів підробку екрана; підмінити дію кнопки | Обов'язкові елементи; екрани пароля, примусу, дозволів, стирання й показу дизайну — поза дією дизайну; жодного вільного тексту й довільних дерев; таймер відкату ~15 с і скидання з незмінного місця |

**Межа «дизайн — не плагін»** (перетин із R5). Дизайн лише вибирає з наперед заданих компонентів, значень і дій. Він ніколи не обчислює: без виразів, умов, подій, мережі. Усе, що потребує умови чи події, — це плагін із дозволами.

### 7.6. Що дизайн здатен зламати — підсумок

1. Читабельність: контраст, розмір, альфа.
2. Доступність: цілі дотику, приховані елементи.
3. Продуктивність: великі зображення, ефекти.
4. Безпеку:
   - підробка екранів — на рівні (в) або з rfw;
   - мережа — rfw `Image`, CSS `@import`;
   - розбір недовірених зображень і шрифтів на C.
5. Правила API: сховати спонсорські повідомлення → бан `api_id`.

Рівні (а) і (б) з захищеними компонентами закривають 4 і 5 цілком, 1–3 — валідатором.

---

## 8. Перша UI-задача фази 1: прототип екрана чату і метрики

**Склад прототипу.**

- Flutter 3.50.x + FRB + заглушка ядра в Rust, що генерує дані. Справжньої мережі й сховища немає.
- Генератор: 20 000 повідомлень. Розподіл: 60% короткий текст, 20% довгий із сутностями (зокрема спойлери й кастомні емодзі), 10% фото (Rust → сирі пікселі), 5% TGS, 5% «важкі» (цитати, `Pre`).
- Екрани: список чатів, чат, композер. Дизайн задається JSON-форматом v1 (§7.4).

| Метрика | Як міряти | Порогова мета (пропозиція) |
|---|---|---|
| FPS на довгому списку | `integration_test` + `binding.traceAction` → `TimelineSummary` (`average/worst_frame_build_time_millis`, `…rasterizer…`, `missed_frame_*_budget_count`, `frame_count`). Запуск `flutter drive --profile` ([профілювання](https://docs.flutter.dev/cookbook/testing/integration/profiling)); для Android `--no-dds`. Сценарії: S1 — fling 30 с через 10 000; S2 — стрибок до відповіді на 5 000 назад і назад; S3 — відкриття на першому непрочитаному; S4 — 20 вхідних/с, поки список прогорнуто вгору (позиція тримається); S5 — зміна розміру вікна (ПК). На desktop працездатність `traceAction` документація не підтверджує — перевірити першим кроком | p90 build+raster < 8 мс на Android середнього класу; на Linux пам'ятати про стелю 60 Гц (§1.3) |
| Пам'ять | Купа Dart через `vm_service` `getMemoryUsage`; процес — Android `adb shell dumpsys meminfo <pkg>` (TOTAL PSS), Linux `/proc/<pid>/smaps_rollup` (Pss), Windows Private Bytes. Три цикли S1, ріст між ними | Без монотонного росту; бюджет кешу зображень зафіксований |
| Розмір | `flutter build apk --release --split-per-abi --analyze-size --target-platform android-arm64` + DevTools App Size (diff між комітами); `flutter build appbundle`; `du -sh build/linux/x64/release/bundle`; той самий підсумок для Windows. Окремо: рушій, `libapp.so`, Rust `.so`, ресурси | Базова лінія + бюджет на кожну залежність |
| IME на Hyprland | Ручний чекліст: fcitx5 (rime чи mozc + українська розкладка) з `GTK_IM_MODULE` не заданим і `=fcitx`. Перевіряємо preedit, вікно кандидатів біля каретки, commit, Backspace у preedit, емодзі й сурогатні пари, кастомне емодзі в композері. Для поля пароля — `WAYLAND_DEBUG=1` показує `zwp_text_input_v3.set_content_type` з hint `hidden_text\|sensitive_data`. Лише на тестових даних: лог містить текст | Усі пункти — так |
| IME на Android | Gboard і одна стороння клавіатура; ті самі пункти. Прапорець `IME_FLAG_NO_PERSONALIZED_LEARNING` — через `adb shell dumpsys input_method` (поле `imeOptions` поточного `EditorInfo`; формат виводу **не перевірено**) | Прапорець виставлено на всіх полях |
| Безпека UI (додатково) | `adb shell screencap` при `FLAG_SECURE` дає чорний кадр; на Windows Snipping Tool і Win+Alt+R; прев'ю sensitive у буфері на Android 13+; на Linux `wl-paste --list-types` показує `x-kde-passwordManagerHint` | Так |
| Медіашлях | N анімованих стікерів (1, 10, 30) через `decodeImageFromPixels` проти `Texture`: CPU%, пам'ять, пропущені кадри | Вибір шляху для фази UI |
| Дизайни з першої спроби | 20 запитів (тема, «як Telegram X», висококонтрастний, великий шрифт, «сховай кнопку голосу» тощо) × 4 нейронки (ChatGPT, Claude, Gemini, локальна) × 3 повтори = 240 спроб. Записувати назву, версію моделі й дату. Метрики: % валідних з першої спроби (розбір + схема + семантика); % після одного кола з текстом помилок; типи помилок; оцінка 1–5 «відповідає запиту» за скриншотом на демо-даних (golden). A/B: строгий JSON проти JSONC; набір із прикладами проти без; розмір набору в токенах | ≥ 80% з першої спроби, ≥ 95% після одного кола |

**Результати (22/12/2026, PR P): список чату — `CustomScrollView(center:)` із SDK.** Прототип — `prototypes/chat/`, заміри — `python3 prototypes/chat/measure.py`; усі три списки й цю таблицю відтворює коміт `74a92c8`, далі лишився тільки обраний. Зміряно лише Linux і лише список; дизайни, розмір, Android і медіашлях — ні (`AUDIT.md` D6).

| | SDK, `center` | `super_sliver_list` | `scrollview_observer` |
|---|---|---|---|
| S2, стрибок на 5000 назад: мс / хибних кадрів | 36 / 0 | 63 / 0 | 9306 / 557 |
| S3, відкриття на непрочитаному: мс / хибних кадрів | 37 / 0 | 50 / 1 | 9314 / 557 |
| Кидок 8000 px/с (стеля Flutter): p90 build+raster, мс / кадрів понад 16,6 мс | 3,8 / 0% | 3,9 / 0% | 3,7 / 0% |
| S1, 86 000 px/с: p90, мс / кадрів понад 16,6 мс, за трьома циклами | 11,7–12,4 / 0,2–0,8% | 11,3–12,0 / 0,1–0,9% | 12,9–13,6 / 3,0–3,7% |
| S4, 100 вхідних за 5 с: зсув прочитуваного, px | 0 | 0 (з поправкою) | 0 |
| S4, 30 вхідних одним кадром: зсув прочитуваного, px | 0 | 0 (з поправкою) | зникло з екрана |
| S5, зміна ширини: найбільший зсув верху / низу, px | 0 / 180 | 180 / 0 | 260 / 80 |
| S6, 40 000 px за один кадр: найдовший кадр, мс / приріст Pss, МіБ | 191 / 38 | **30 / 0** | 194 / 35 |
| S6, 100 000 px за один кадр: те саме, приріст — понад попередній рядок | 455 / 59 | **30 / 0** | 462 / 69 |
| Pss до S1 і після десяти циклів, МіБ / ріст за останні два | 133 → 188 / −0,5% | 135 → 185 / 0,8% | 169 → 275 / 1,6% |

S1–S3 і S5 — медіани трьох проходів; S4, S6 (по п'ять ривків) і десять циклів — по одному. Середовище: Ryzen 7 5800H, вбудована Radeon Vega, Linux 7.3.9, Mesa 26.3.2, Hyprland 0.57.2 (вкладений, 1920×1080, 60 Гц, масштаб 1), Flutter 3.50.2 у profile.

- **`scrollview_observer` відпадає:** ціль він шукає гортанням по екрану за кадр, а після пачки вхідних губить прочитуване.
- **`center` тримає позицію сам:** новіші ростуть від опори вниз, старіші — вгору, і вставка нікого не зсуває. `super_sliver_list` робить це лише з нашою поправкою (`AUDIT.md` U11): вона спирається на внутрішню будову пакета, і дві її версії з трьох були хибні. А пачка — не рідкість: так приходить кожна довантажена сторінка новіших.
- **Слабке місце `center` — ривок** (`AUDIT.md` U13): `SliverList` розкладає за кадр усе, що пропустив. 40 000 px — це приблизно край вікна ±300 повідомлень (§2.1), тож у застосунку гірше не буде, **доки вікно не більше**. У прототипі без вікна список раз не оговтався після чужого збою: 35 кадрів за 27 с, 724 МіБ.
- **Залежності немає:** близько 25 рядків власного коду проти 3200 рядків чужого без супроводу. Якщо вікна забракне, запасний варіант — `super_sliver_list` із поправкою з того самого коміту.
- **Поріг 8 мс на S1 не виконав ніхто,** але це вдесятеро швидше за будь-який справжній кидок; на справжньому p90 — близько 4 мс. Android не зміряно, а поріг писався для нього.
- **Пам'ять** насичується за шість-сім циклів, тож ріст за три цикли (10–15%) — розігрів, а не витік.
- **Не перевірено:** вхідні під час гортання, довантаження старіших і обрізання вікна, плавну анімацію стрибка, доступність, release-збірку.

Розмір і склад прототипу — пропозиція, а не рішення; клас задачі визначає пайплайн.

---

## Що ламає (чи ускладнює) рішення власника

**Рішення не ламає жоден знайдений факт.** Flutter + `flutter_rust_bridge` лишаються робочим вибором для трьох платформ. Але п'ять фактів суттєво ускладнюють план і частину припущень брифа.

1. **Linux на Hyprland гірший, ніж здається.**
   - Доказ: у GTK3-ембедері лише цілий масштаб (`fl_view.cc`; у GTK 3.24 немає `fractional_scale`).
   - Доказ: стеля 60 Гц ([#196776](https://github.com/flutter/flutter/issues/196776)).
   - Доказ: регресії нового Wayland-рендерера в 3.47–3.50 ([#196476](https://github.com/flutter/flutter/issues/196476), [#196663](https://github.com/flutter/flutter/issues/196663), [#195822](https://github.com/flutter/flutter/issues/195822)).
   - Доказ: заміна (`linux_next`) — у форку Canonical, без артефактів, ціль 2027 ([#94804](https://github.com/flutter/flutter/issues/94804)).
   - Чим ускладнює: питання 5 брифа (Linux першим). Ядро й безпека на Linux — так. Але якість UI на Hyprland до 2027 буде компромісом.
2. **Інваріант 10 проти вбудованих декодерів Flutter.**
   - Доказ: `image_generator_registry.cc`, `skia/BUILD.gn`, `android_shell_holder.cc`.
   - Чим ускладнює: звичні `Image.memory`/`Image.network`, вбудовані зображення `lottie`, `loadFontFromList`, `rfw Image` під забороною для недовірених даних. Медіа — лише сирі пікселі чи `Texture`.
3. **Немає готового медіа на ПК.**
   - Доказ: `video_player` без Windows і Linux; `media_kit` — C-стек; `fvp` — закритий libmdk.
   - Чим ускладнює: відео, GIF-MP4, голосові й WebM — власний конвеєр (декодування + `Texture` + аудіо).
4. **«Розкладка як дані без логіки» через `rfw` — хибне припущення брифа.**
   - Доказ: README і код rfw (`event`, `switch`, `...for`, `set state`, `NetworkImage`).
   - Чим ускладнює: потрібен власний формат і валідатор.
5. **Віртуалізований список зі стрибками — не «з коробки».**
   - Доказ: [#69585](https://github.com/flutter/flutter/issues/69585), [#189769](https://github.com/flutter/flutter/issues/189769), [super_sliver_list#59](https://github.com/superlistapp/super_sliver_list/issues/59).
   - Чим ускладнює: форк і власна логіка вікна даних.

---

## Рекомендація

1. **Лишити Flutter + FRB.** Зафіксувати мінімум Flutter 3.50.x і FRB 2.13.x; оновлювати з кожним stable після прогону прототипних метрик.
2. **Linux.** Ядро й безпеку робити на хості, як пропонує власник. Для UI на Hyprland прийняти GTK3-ембедер із відомими обмеженнями і відстежувати `linux_next`. Платформну логіку Linux тримати в Rust. Пароль — `visiblePassword` + `obscureText`.
3. **Медіа.** Ніяких C-декодерів Flutter для недовірених даних. Розкодовані пікселі з Rust або ізоляції (R3) йдуть через `ImageDescriptor.raw` (статичне) і `Texture` (анімація, відео, одноразові). Свій аудіошлях у Rust, спільний із дзвінками. Лінт-правило проти `Image.memory`, `Image.network` і `instantiateImageCodec` поза білим списком.
4. **Список.** `CustomScrollView(center:)` із SDK і модель «вікно навколо точки» (обрано прототипом 22/12/2026, §8; початкова рекомендація — вендорити `super_sliver_list`).
5. **Безпека UI.** Свій тонкий шар:
   - `FLAG_SECURE`, `EXTRA_IS_SENSITIVE`, `ScreenCaptureCallback` — у Kotlin;
   - `WDA_EXCLUDEFROMCAPTURE` у runner-і — і на кожне додаткове вікно;
   - формати буфера Windows — у Rust;
   - `x-kde-passwordManagerHint` — у GTK-плагіні.

   Обгортка над `TextField` з `enableIMEPersonalizedLearning: false`, лінт проти «голого» `TextField`. Копіювання — через перехоплення `Clipboard.setData`.
6. **Межа Rust↔Dart.** Лише `kg-bridge::api`, DTO + ID текстур, CI-перевірка згенерованого API.
7. **Дизайни.** Власний JSON-формат v1 з рівнями (а)+(б) і (в) лише як слоти; кольори hex; шрифти з набору; схема з Rust; помилки з JSON Pointer; WCAG-контраст. `rfw` і `ThemeData` у JSON — ні. DTCG 2025.10 — імпорт і експорт як опція. `llms.txt` — для репозиторію.
8. **Теми Telegram.** Не MVP. Пізніше — хмарні теми й найкраще зусилля для `.attheme` і `.tdesktop-theme`.
9. **Перша UI-задача фази 1** — прототип із §8, у ризиковому класі: межа Rust↔Dart, розбір дизайнів, нові залежності.

---

## Питання до власника

1. **UI на Linux до 2027.** Порядок платформ — питання 5 брифа.
   - (а) GTK3-ембедер як є: цілий масштаб, 60 Гц, розмиття при 1.25 чи 1.5. **Рекомендовано**, а на моніторі розробки — цілий масштаб.
   - (б) Збирати рушій із `linux_next` Canonical самим: дробовий масштаб і вища частота, але експериментально, свій тулчейн і CI.
   - (в) Оболонку UI робити спершу на Android, Linux-UI — після переходу Flutter на новий ембедер. Ядро однаково на Linux.
   - Компроміс: швидкість циклу на хості проти якості UI на Hyprland.
2. **Глибина дизайну** — питання 3.
   - (а) лише тема;
   - (б) тема + стилі компонентів — **рекомендовано для v1**;
   - (в) + розкладка — **рекомендовано пізніше**, і лише слоти з білого списку.

   Вбудований UI — код Dart із hot reload. Стандартний дизайн записано тим самим форматом як приклад і тест. Редактор у застосунку — не в v1.
3. **Шрифти в дизайнах.**
   - (а) лише з вбудованого набору — **рекомендовано**: FreeType без чужих файлів;
   - (б) вбудовані у файл дизайну — перевіряються в Rust, але FreeType однаково їх розбирає;
   - (в) без обмежень.
   - Компроміс: свобода проти поверхні атаки (інваріанти 10 і 14).
4. **Звідки ставити дизайни** — питання 10.
   - (а) вставка тексту + файл — **рекомендовано для v1**;
   - (б) + «з чату Telegram» — лише через той самий екран перевірки й попереднього перегляду, ніколи не одним дотиком без підтвердження;
   - (в) + каталог — це мережа, а отже окреме рішення з урахуванням інваріанту 9.
5. **Захист від захоплення на Windows за замовчуванням.**
   - (а) увімкнено, вимкнення — з попередженням, як у Signal — **рекомендовано**;
   - (б) вимкнено.
   - Компроміс: Recall і знімки екрана проти читачів екрана й лупи.

---

## Джерела

**Flutter: релізи, документація**
- https://storage.googleapis.com/flutter_infra_release/releases/releases_linux.json
- https://docs.flutter.dev/release/release-notes
- https://flutter.dev/blog/whats-new-in-flutter-3-50
- https://flutter.dev/blog/whats-new-in-flutter-3-47
- https://flutter.dev/blog/whats-new-in-flutter-3-44
- https://flutter.dev/blog/whats-new-in-flutter-3-41
- https://github.com/flutter/flutter/blob/3.50.2/CHANGELOG.md
- https://docs.flutter.dev/perf/impeller
- https://docs.flutter.dev/reference/supported-platforms
- https://docs.flutter.dev/perf/app-size
- https://docs.flutter.dev/resources/faq
- https://docs.flutter.dev/ui/accessibility/assistive-technologies
- https://docs.flutter.dev/cookbook/testing/integration/profiling

**Flutter: код рушія й фреймворку (тег 3.50.2)**
- https://github.com/flutter/flutter/blob/3.50.2/engine/src/flutter/shell/platform/linux/fl_view.cc
- https://github.com/flutter/flutter/blob/3.50.2/engine/src/flutter/shell/platform/linux/fl_text_input_channel.cc
- https://github.com/flutter/flutter/blob/3.50.2/engine/src/flutter/shell/platform/linux/fl_text_input_handler.cc
- https://github.com/flutter/flutter/blob/3.50.2/engine/src/flutter/shell/platform/linux/public/flutter_linux/fl_pixel_buffer_texture.h
- https://github.com/flutter/flutter/blob/3.50.2/engine/src/flutter/shell/platform/common/public/flutter_texture_registrar.h
- https://github.com/flutter/flutter/blob/3.50.2/engine/src/flutter/shell/platform/android/io/flutter/plugin/editing/TextInputPlugin.java
- https://github.com/flutter/flutter/blob/3.50.2/engine/src/flutter/shell/platform/android/io/flutter/plugin/platform/PlatformPlugin.java
- https://github.com/flutter/flutter/blob/3.50.2/engine/src/flutter/shell/platform/android/io/flutter/view/TextureRegistry.java
- https://github.com/flutter/flutter/blob/3.50.2/engine/src/flutter/shell/platform/android/android_shell_holder.cc
- https://github.com/flutter/flutter/blob/3.50.2/engine/src/flutter/lib/ui/painting/image_generator_registry.cc
- https://github.com/flutter/flutter/blob/3.50.2/engine/src/flutter/lib/ui/painting.dart
- https://github.com/flutter/flutter/blob/3.50.2/engine/src/flutter/skia/BUILD.gn
- https://github.com/flutter/flutter/blob/3.50.2/packages/flutter/lib/src/services/text_input.dart
- https://github.com/flutter/flutter/blob/3.50.2/packages/flutter/lib/src/services/clipboard.dart
- https://github.com/flutter/flutter/blob/3.50.2/packages/flutter/lib/src/services/binding.dart
- https://github.com/flutter/flutter/blob/3.50.2/packages/flutter/lib/src/widgets/sensitive_content.dart

**Flutter: issue і PR**
- https://github.com/flutter/flutter/issues/94804
- https://github.com/flutter/flutter/pull/193405
- https://github.com/flutter/flutter/issues/196776
- https://github.com/flutter/flutter/issues/183703
- https://github.com/flutter/flutter/issues/196476
- https://github.com/flutter/flutter/issues/196663
- https://github.com/flutter/flutter/issues/195822
- https://github.com/flutter/flutter/issues/194211
- https://github.com/flutter/flutter/pull/198030
- https://github.com/flutter/flutter/issues/126329
- https://github.com/flutter/flutter/issues/77461
- https://github.com/flutter/flutter/issues/190046
- https://github.com/flutter/flutter/issues/69585
- https://github.com/flutter/flutter/issues/189769
- https://github.com/flutter/flutter/issues/164820
- https://github.com/flutter/flutter/issues/177054
- https://github.com/flutter/flutter/issues/147960
- https://github.com/flutter/engine/pull/45742

**Новий Linux-ембедер (Canonical)**
- https://github.com/canonical/flutter/tree/linux-next-test/engine/src/flutter/shell/platform/linux_next

**GTK, Wayland, Hyprland, IME**
- https://gitlab.gnome.org/GNOME/gtk/-/blob/gtk-3-24/gdk/wayland/gdkdisplay-wayland.c
- https://gitlab.gnome.org/GNOME/gtk/-/blob/gtk-3-24/modules/input/imwayland.c
- https://wayland.app/protocols/fractional-scale-v1
- https://wayland.app/protocols/text-input-unstable-v3
- https://wayland.app/protocols/input-method-unstable-v2
- https://gitlab.freedesktop.org/wayland/wayland-protocols/-/issues/95
- https://fcitx-im.org/wiki/Using_Fcitx_5_on_Wayland
- https://wiki.hypr.land/configuring/core/rules/window-rules/
- https://wiki.archlinux.org/title/HiDPI
- https://github.com/bugaevc/wl-clipboard/blob/master/src/types/copy-action.c

**flutter/packages, pub.dev**
- https://github.com/flutter/packages/tree/main/packages/rfw
- https://github.com/flutter/packages/blob/main/packages/rfw/lib/src/flutter/argument_decoders.dart
- https://github.com/flutter/packages/blob/main/packages/rfw/lib/src/flutter/runtime.dart
- https://github.com/flutter/packages/blob/main/packages/rfw/lib/src/dart/text.dart
- https://github.com/flutter/packages/tree/main/packages/material_ui
- https://github.com/flutter/packages/tree/main/packages/video_player
- https://pub.dev/packages/rfw
- https://pub.dev/packages/json_theme
- https://pub.dev/packages/material_ui
- https://pub.dev/packages/super_sliver_list
- https://pub.dev/packages/scrollview_observer
- https://pub.dev/packages/scrollable_positioned_list
- https://pub.dev/packages/flutter_chat_ui
- https://pub.dev/packages/lottie
- https://pub.dev/packages/thorvg
- https://pub.dev/packages/video_player
- https://pub.dev/packages/media_kit
- https://pub.dev/packages/fvp
- https://pub.dev/packages/flutter_rust_bridge

**Репозиторії пакетів**
- https://github.com/superlistapp/super_sliver_list (issues #59, #71, #96, #102)
- https://github.com/fluttercandies/flutter_scrollview_observer
- https://github.com/google/flutter.widgets
- https://github.com/xvrh/lottie-flutter
- https://github.com/media-kit/media-kit
- https://github.com/wang-bin/mdk-sdk

**flutter_rust_bridge**
- https://github.com/fzyzcjy/flutter_rust_bridge
- https://github.com/fzyzcjy/flutter_rust_bridge/tree/master/website/docs/guides
- https://github.com/fzyzcjy/flutter_rust_bridge/blob/master/website/docs/manual/integrate/03-native-assets.md

**Dart**
- https://dart.dev/tools/hooks
- https://dart.dev/tools/pub/security-advisories

**crates.io**
- https://crates.io/crates/irondash_texture
- https://crates.io/crates/schemars
- https://crates.io/crates/jsonschema
- https://crates.io/crates/serde_path_to_error
- https://crates.io/crates/json5
- https://crates.io/crates/material-colors
- https://crates.io/crates/velato
- https://crates.io/crates/rasterlottie
- https://crates.io/crates/rusty-opus
- https://crates.io/crates/cpal

**Android**
- https://developer.android.com/about/versions/14/features/screenshot-detection
- https://developer.android.com/develop/ui/views/touch-and-input/copy-paste
- https://developer.android.com/guide/practices/page-sizes

**Windows**
- https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowdisplayaffinity
- https://learn.microsoft.com/en-us/windows/win32/dataxchg/clipboard-formats
- https://signal.org/blog/signal-doesnt-recall/

**Telegram**
- https://core.telegram.org/api/entities
- https://core.telegram.org/api/themes
- https://core.telegram.org/stickers
- https://github.com/TelegramMessenger/Telegram-Android/blob/master/TMessagesProj/src/main/java/org/telegram/ui/ActionBar/ThemeColors.java
- https://github.com/TelegramMessenger/Telegram-Android/blob/master/TMessagesProj/src/main/java/org/telegram/ui/ActionBar/Theme.java
- https://github.com/desktop-app/lib_ui/blob/master/ui/colors.palette
- https://github.com/desktop-app/legal/blob/master/LEGAL
- https://github.com/telegramdesktop/tdesktop/blob/dev/Telegram/SourceFiles/window/themes/window_theme.cpp
- https://github.com/telegramdesktop/tdesktop/blob/dev/Telegram/SourceFiles/ffmpeg/ffmpeg_utility.cpp

**Дизайн-референси**
- https://www.designtokens.org/technical-reports/
- https://www.designtokens.org/TR/2025.10/format/
- https://www.designtokens.org/TR/2025.10/color/
- https://www.w3.org/community/design-tokens/2025/10/28/design-tokens-specification-reaches-first-stable-version/
- https://code.visualstudio.com/api/extension-guides/color-theme
- https://github.com/material-foundation/material-theme-builder
- https://github.com/BetterDiscord/docs/blob/main/docs/themes/publishing/guidelines.md
- https://github.com/Vendicated/Vencord/blob/main/src/api/Themes.ts
- https://github.com/Vendicated/Vencord/blob/main/src/components/settings/tabs/themes/OnlineThemesTab.tsx
- https://llmstxt.org/

**Вразливості й стандарти**
- https://nvd.nist.gov/vuln/detail/CVE-2025-27363
- https://osv-vulnerabilities.storage.googleapis.com/ecosystems.txt
- https://www.w3.org/TR/WCAG22/#contrast-minimum
- https://www.w3.org/TR/WCAG22/#non-text-contrast

**Неперевірене — з причиною**
- Поведінку Hyprland для клієнта без fractional-scale (розмиття, ціна для GPU) не перевірено на хості: Flutter не встановлено.
- Чи вчиться fcitx5 у полях із `sensitive_data`: у полі пароля — ні, у звичайному тексті — так (перевірено 22/12/2026, `AUDIT.md` D45, D61).
- Чи спрацьовує `ScreenCaptureCallback` при `FLAG_SECURE` — не перевірено.
- Що копіюється з `WidgetSpan` у `SelectionArea` — не перевірено.
- Формат виводу `dumpsys input_method` — не перевірено.
- Експорт Material Theme Builder для Flutter — не перевірено: SPA.
- Якість `irondash_texture`, `velato`, `rasterlottie`, `rusty-opus` не оцінено.
- Чи працює `traceAction` на desktop: на Linux так, але губить кадри (`AUDIT.md` U10).
