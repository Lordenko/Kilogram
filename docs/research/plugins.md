# R5 — плагіни

- **Дата перевірки:** 09/12/2026
- **Блок брифу:** R5 (`docs/phase-0-brief.md`, розділ «2. Дослідження»)
- **Рішення власника, яке перевіряємо:** WebAssembly на `wasmtime`, API — WIT; для не-програмістів — JS, який виконує інтерпретатор, зібраний у WASM; нативних бібліотек (`.so`, `.dll`) не буде.

**Питання блоку:**

1. Референси: Vencord, BetterDiscord, форки Telegram із плагінами (exteraGram та інші), розширення браузерів (маніфест і дозволи), Zed (розширення на WebAssembly).
2. `wasmtime`: tier `aarch64-linux-android`, краш v42 на arm64 через pointer authentication, Cranelift чи Pulley на Android, W^X/JIT, поточна версія й політика релізів, ліміти CPU (fuel чи epoch) і пам'яті, гаряче перезавантаження, розмір рушія.
3. JS-рушій у WASM: QuickJS через Javy, StarlingMonkey через `componentize-js`, інші — розмір, старт, швидкість, ліцензія, WIT, супровід.
4. Модель дозволів і що робити з небезпечними комбінаціями (сирий MTProto; читання повідомлень разом із мережею).
5. Межа з інваріантами безпеки (сховище, блокування, примус, екрани безпеки, логи).
6. UI плагінів у Flutter і межа між дизайном і плагіном.
7. Встановлення, підпис, оновлення, відкликання дозволів.
8. Правила Telegram API: чого API плагінів не дає взагалі.

---

## Коротко

1. **Рішення власника тримається; фатального не знайдено.** Але дві речі його ускладнюють: `aarch64-linux-android` у `wasmtime` — **Tier 3** («Not Production Ready»: без CI й без мейнтейнера), а за 2026 рік репозиторій `wasmtime` опублікував **91 security advisory** (7 critical, 6 high), серед них два виходи з пісочниці через помилки Cranelift саме на aarch64. Тому пісочниця `wasmtime` не повинна бути єдиною межею: **хост плагінів — в окремому процесі без ключів**, як рушій дзвінків. На Android — сервіс з `isolatedProcess`: політика SELinux дозволяє JIT (`execmem`) усім `appdomain`, а `isolated_app` — теж `appdomain`.
2. **Краш v42 виправлено у v45.0.0 (21.05.2026)** — [PR #13118](https://github.com/bytecodealliance/wasmtime/pull/13118) прибрав інструкції pointer authentication з перемикання стеків fiber. У LTS 36.x фікс не бекпортовано. Брати **LTS 48.x** (підтримка до ~08/2028); поточна версія — 51.0.1, реліз 52.0.0 — 20.12.2026.
3. **Cranelift на Android реально працює.** W^X в Android 10+ забороняє виконувати *файли* з домашньої теки застосунку, а не анонімну JIT-пам'ять. Тому скомпільований код плагіна кешуємо в AEAD-сховищі й завантажуємо з байтів у пам'яті. Pulley (інтерпретатор, Tier 2, «~10x» повільніший) — запасний варіант; вибір між ними — за спайком на пристрої.
4. **CPU обмежуємо epoch, а не fuel.** Epoch коштує ~10 %, гість не може його обійти. Fuel у 2–3 рази повільніший за epoch, а [GHSA-pv4f-cfmc-gph7](https://github.com/bytecodealliance/wasmtime/security/advisories/GHSA-pv4f-cfmc-gph7) (high, 12/2026) показав, що fuel можна «підсилити» через LICM у Cranelift. Пам'ять — `StoreLimits`, обсяг даних у викликах хоста — `Store::set_hostcall_fuel`, і окремо власні квоти хоста: `ResourceLimiter` не рахує алокацій хоста.
5. **JS-рушій: QuickJS-NG (MIT) у власному компоненті-рантаймі на Rust (`rquickjs`)**, що входить у підписаний застосунок. Плагін — це текст JS плюс маніфест, тулчейн авторові не потрібен. На кожен плагін — окремий `Store`, `eval` вимкнено. Байткод QuickJS ззовні не приймаємо: QuickJS-NG прямо пише, що байткод не захищений від зловмисного вводу. Розглянуті й відкладені: StarlingMonkey/ComponentizeJS (~8 МБ рушія в кожному компоненті, статус «experimental»), Javy CLI (видає core-модуль, а не компонент), Boa (0.x), `componentize-qjs` (з'явився у 04/2026, один автор) — його беремо як зразок для спайку.
6. **Модель дозволів: за замовчуванням нічого.** Сирого MTProto не буде ніколи. **Фонове читання (обрані чи всі чати, список чатів) разом із мережею — заборонена комбінація**: такий плагін не встановлюється. Плагіну з мережею хост дає лише те повідомлення, на якому користувач сам викликав команду (аналог `activeTab` у Chrome), і пише журнал запитів. Позначки «небезпечно» й посередник хоста самі по собі витоку не закривають.
7. **Референси показують, що дозволи без пісочниці не працюють.** BetterDiscord: «malicious plugins will just not use the permissions-based API anyways». Плагіни exteraGram — Python із хуками будь-яких Java-методів, без підпису. У Zed є WASM-пісочниця, але `process:exec` за замовчуванням дозволено з `*`, тобто з пісочниці є вихід. Головний канал атак — **оновлення й крадіжка сесії**: ShowHiddenChannels (BetterDiscord, 2022), Cyberhaven (Chrome, 12/2024), 108 Chrome-розширень, що кожні 15 с крали сесію Telegram Web (04/2026), PyPI-пакет `extera-runtime`, що крав `tgnet.dat` (11/2026).
8. **UI: плагін не малює сам.** Він передає декларативне дерево вузлів із закритого словника, хост малює його у своїх слотах у рамці з іменем плагіна, події йдуть назад у плагін — модель `rfw`. WIT не має рекурсивних типів, тож дерево передається плоским списком. **Межа з дизайном:** дизайн визначає лише вигляд того, що хост уже знає, а його події — лише закритий перелік вбудованих дій. Плагін додає нове лише в слотах і лише з дозволами.
9. **Встановлення у v1 — лише з локального файла**, з підписом автора: ключ закріплюється при першому встановленні (TOFU). Оновлення лише вручну; нові дозволи — нова згода. Каталог — пізніше. Канали й репозиторії «як в exteraGram» — ні.
10. **Правила API:** §1.4 ([терміни](https://core.telegram.org/api/terms)) забороняє дії без відома користувача, ghost mode і обхід самознищення, §1.5 — використання даних для AI, §3.3 — втручання в спонсорські повідомлення. Санкції застосовують до `api_id` застосунку, а не до користувача, тому таких можливостей API плагінів не дає взагалі. У v1 немає й автономного запису в Telegram.
11. **Місце у фазах.** Спайк рантайму на Android — рано, разом із першою Android-збіркою: це Tier 3, і невдача змінить рішення. Саму систему плагінів — після формату дизайну (спільні словник UI, валідатор і слоти) і після готовності першої платформи. Рушій дзвінків в окремому процесі вже задає шаблон для окремого процесу плагінів.

---

## 1. Референси

### 1.1. Vencord (Discord)

- **Плагіни вбудовані в збірку.** У репозиторії [Vendicated/Vencord](https://github.com/Vendicated/Vencord) (GPL-3.0) близько 170 тек плагінів у `src/plugins`. Сторонні плагіни можна додати лише збіркою з коду: [документація](https://docs.vencord.dev/installing/custom-plugins/) вимагає покласти їх у `src/userplugins` і перезібрати Vencord («To add custom plugins, you need to build Vencord from source»), з попередженням «Danger», що це лише для досвідчених користувачів і проєкт їх не підтримує. Магазину й завантаження під час роботи немає.
- **Права — повні.** Плагін оголошує `patches` — регулярні вирази, що переписують модулі коду Discord (`find`/`replacement` у `src/utils/types.ts`). Файл `native.ts` виконується в головному процесі Electron із доступом до Node (наприклад, [`src/plugins/translate/native.ts`](https://github.com/Vendicated/Vencord/blob/main/src/plugins/translate/native.ts) сам робить `fetch` до DeepL). Моделі дозволів немає; безпеку замінює рев'ю коду в репозиторії.
- **Інциденти.** Шкідливих плагінів в основному репозиторії я не знайшов. Траплялися фейкові домени й інсталятори: [issue #2085](https://github.com/Vendicated/Vencord/issues/2085) про vencord[.]app. Звіт [#3310](https://github.com/Vendicated/Vencord/issues/3310) про «підміну оновлення» мейнтейнери закрили: оновлення йде через HTTPS. Для тем Vencord обмежує завантаження віддалених ресурсів білим списком доменів (CSP) — [#3478](https://github.com/Vendicated/Vencord/issues/3478).
- **Урок:** модель «плагіни — частина збірки, сторонні лише з коду» найбезпечніша, але це не «користувацькі скрипти без тулчейну».

### 1.2. BetterDiscord

- **Плагіни вантажаться під час роботи** з теки користувача: файли `*.plugin.js` «dynamically added, removed, and updated to match the files on the users' system» ([структура плагіна](https://docs.betterdiscord.app/plugins/introduction/structure)).
- **Права — повні, з доступом до Node.** [Правила публікації](https://docs.betterdiscord.app/plugins/publishing/guidelines) забороняють `child_process` («Plugins must not make use of the `child_process` node module»), отже модуль плагіну доступний. Так само забороняють доступ до токенів («must not access user tokens, emails, or passwords»), віддалені бібліотеки, обфускацію й власні системи оновлення («must not bypass the addon approval system by implementing their own update system»). Усе це — правила рев'ю для каталогу, а не технічні межі.
- **Дозволи так і не зробили.** [Issue #1388 «Add plugin permissions»](https://github.com/BetterDiscord/BetterDiscord/issues/1388) відкритий з 2022 року. Мейнтейнер пише: «malicious plugins will just not use the permissions-based API anyways», а плагіни поза каталогом — «on your own». Запит [#670](https://github.com/BetterDiscord/BetterDiscord/issues/670) на захист файлу з токеном теж відкритий.
- **Конкретні випадки:**
  - 09/2022, [#1392](https://github.com/BetterDiscord/BetterDiscord/issues/1392): бібліотека автора ShowHiddenChannels сама оновила плагін у користувачів без їхньої дії й замінила його функціональність. Команда BetterDiscord визнала, що оновлення «automatically applied to users' plugin files without any prerequisite interaction or consent».
  - [moom825/Better-pwn](https://github.com/moom825/Better-pwn) (2021–2022) — генератор крадіїв токенів і дроперів у формі плагінів BetterDiscord з обфускованим кодом.
- **Урок:** дозволи без ізоляції — декорація. Оновлення плагіна має проходити через хоста зі згодою користувача.

### 1.3. Форки Telegram із плагінами

**exteraGram** ([документація плагінів](https://plugins.exteragram.app/docs), SDK 1.4.4.3, базова версія застосунку 12.5.1+):

- **Мова:** Python 3.11 через Chaquopy, «run inside the app through the built-in plugin engine».
- **Права:** перехоплення запитів, відповідей, оновлень і вихідних повідомлень; рефлексія Java-класів; [Xposed-хуки Java-методів](https://plugins.exteragram.app/docs/xposed-hooking) («intercept method calls inside the app»; документація сама називає це «one of the easiest to misuse»); pip-залежності (лише pure-Python wheels, спільні для всіх плагінів — [PIP](https://plugins.exteragram.app/docs/pip)). Моделі дозволів чи пісочниці в документації немає.
- **Розповсюдження** ([Plugin Repositories](https://plugins.exteragram.app/docs/plugin-repositories)): файли `.plugin` (до 2 МБ) чи архіви `.elyx`/`.eaf` (до 10 МБ). Джерела — будь-який публічний канал Telegram («Any public channel works as a repository») або git-репозиторій з індексом `extera-plugins.json`. Застосунок перевіряє лише розмір і SHA-256 файла проти індексу, тобто цілісність, а не автора. Плагіни з git вимагають увімкнути «Unknown sources»; перед встановленням показується «security analysis result».
- **Критика (не перевірено незалежно).** Стаття [«exteraRCE»](https://teletype.in/@shwinri/exteraRCE) (teletype, 11 серпня, рік на сторінці не вказано): плагіни й оновлення беруться з каналу без підпису і виконуються з правами застосунку; захоплення каналу автора означає доступ до ключів авторизації. «Safe Mode» у 12.9.0, за автором, — лише вимикач, а не ізоляція. Підтвердженого інциденту стаття не наводить.
- **Реальний шкідник поруч.** [MAL-2026-18633](https://osv.dev/vulnerability/MAL-2026-18633) (OSV, 04.11.2026): PyPI-пакет `extera-runtime` 1.1.0 за командою з `extera-plugins-updater.top` збирав `tgnet.dat`, `accounts_map.json`, `userconf*.xml` (сесія Telegram для Android) і відправляв їх на сервер — «enables full account takeover». Кампанія називається `2026-11-extera-plugin-runtime`. Прямого зв'язку з exteraGram адвізорі не стверджує, але назва й цілі збігаються з тим, що доступно Python-плагіну всередині процесу.
- **AyuGram для Android** — [AyuGram4A](https://github.com/AyuGram/AyuGram4A) з описом «exteraGram based client with ToS breaking features in mind». Сторонні менеджери плагінів заявляють сумісність з «exteraGram / AyuGram». Офіційної документації плагінів AyuGram я не знайшов — **не перевірено**.
- **Інші форки** (Nekogram/Nagram, Cherrygram, Octogram, Forkgram, десктопні): системи плагінів у пошуку не знайшлося. **Не перевірено вичерпно** — бракувало первинних джерел.

**Урок:** єдиний живий референс у Telegram — це повний доступ до процесу без підпису й без дозволів, тобто протилежність тому, що потрібно Kilogram. Ціль атак та сама, що й у браузерних шкідників: файл сесії й ключ авторизації.

### 1.4. Розширення браузерів

- **Маніфест** ([Chrome: declare permissions](https://developer.chrome.com/docs/extensions/develop/concepts/declare-permissions)): `permissions` (відомі рядки), `host_permissions` (шаблони URL), `optional_permissions` і `optional_host_permissions` («Granted by the user at runtime, instead of at install time»).
- **Попередження** ([permission warnings](https://developer.chrome.com/docs/extensions/develop/concepts/permission-warnings)) показуються при встановленні. Якщо оновлення додає дозвіл із попередженням, «the extension will be disabled until the user accepts the new permission». Деякі попередження поглинаються ширшими: «tabs» не показується, якщо є `<all_urls>`. Приклади текстів зі [списку дозволів](https://developer.chrome.com/docs/extensions/reference/permissions-list): `debugger` — «Read and change all your data on all websites», `clipboardRead` — «Read data you copy and paste», `history` — «Read and change your browsing history on all signed-in devices».
- **`activeTab`** «grants temporary host permission to the site the user is on» і не показує попередження. Це модель «доступ лише до того, на чому користувач сам натиснув» — саме її пропоную для плагінів із мережею (розділ 4).
- **Опційні дозволи** ([permissions API](https://developer.chrome.com/docs/extensions/reference/api/permissions)) запитуються лише в обробнику дії користувача («Permissions must be requested from inside a user gesture»). Деякі дозволи (`debugger`, `proxy`, `declarativeNetRequest`…) опційними бути не можуть.
- **Firefox** ([MDN host_permissions](https://developer.mozilla.org/en-US/docs/Mozilla/Add-ons/WebExtensions/manifest.json/host_permissions)): з версії 127 host permissions MV3 показуються при встановленні. Користувач може видати чи відкликати їх будь-коли, тому «most browsers treat `host_permissions` as optional». Але нові host permissions в оновленні користувачеві не показуються ([bug 1893232](https://bugzil.la/1893232)) — приклад того, як згода втрачається на оновленні.
- **Випадки:**
  - Cyberhaven, 12/2024 ([TechCrunch](https://techcrunch.com/2024/12/27/cyberhaven-says-it-was-hacked-to-publish-a-malicious-update-to-its-chrome-extension/)): фішинг акаунта розробника → шкідливе оновлення, яке приходило автоматично й крало паролі й токени сесій.
  - [Socket, 13.04.2026](https://socket.dev/blog/108-chrome-ext-linked-to-data-exfil-session-theft-shared-c2): 108 розширень (~20 тис. встановлень). «Telegram Multi-account» інжектив скрипт у `https://web.telegram.org/*`, діставав `user_auth` з localStorage і надсилав його на C2 «every 15 seconds». Сервер міг підмінити сесію.
- **Урок:** дозволи з поясненням, опційні дозволи з запитом у момент дії, повторна згода на оновлення — працюють лише разом з ізоляцією. Найцінніша ціль — сесія Telegram.

### 1.5. Zed

- **Розширення — WASM-компоненти.** Процедурний код пишеться на Rust під ціль `wasm32-wasip2` ([developing extensions](https://zed.dev/docs/extensions/developing-extensions)). API — WIT ([`extension.wit`](https://github.com/zed-industries/zed/blob/main/crates/extension_api/wit/since_v0.8.0/extension.wit), крейт `zed_extension_api` 0.8.0). Версії WIT лежать у теках `since_v0.0.1` … `since_v0.8.0`, і хост підтримує старі API паралельно з новими. Це добрий зразок еволюції API без поломки старих розширень.
- **Що дає хост:** імпорти `process`, `http-client`, `github`, `nodejs`, `download-file`, `make-file-executable`, `get-settings`; експорти — команди мовних серверів, мітки автодоповнення, slash-команди, DAP. **Власного UI розширення не малюють**: вони повертають дані (мітки, текст), а малює Zed.
- **Capabilities** ([документація](https://zed.dev/docs/extensions/capabilities)): `process:exec`, `download_file`, `npm:install` у налаштуванні `granted_extension_capabilities`. **За замовчуванням усе дозволено з `*`** ([`default.json`](https://github.com/zed-industries/zed/blob/main/assets/settings/default.json): `{ "kind": "process:exec", "command": "*", "args": ["**"] }`). Отже WASM-пісочниця має відчинені двері: розширення може запустити будь-яку програму.
- **Публікація** — PR у [zed-industries/extensions](https://github.com/zed-industries/extensions), «every submission is reviewed». Розробник ставить свою версію кнопкою «Install Dev Extension».
- **Урок:** WIT і компоненти — правильна основа, але жоден дозвіл не повинен бути «виходом із пісочниці» (exec, файлова система, сирий протокол). Розширення без власного UI — найпростіша модель.

### 1.6. Підсумок референсів

| Референс | Коли вантажаться | Мова | Права | Ізоляція | Що показує |
|---|---|---|---|---|---|
| Vencord | у збірці; сторонні — лише збірка з коду | TS | повні (patches, `native.ts` з Node) | немає | рев'ю замість дозволів |
| BetterDiscord | під час роботи з теки | JS | повні, Node | немає | дозволи без ізоляції марні; самовільне оновлення |
| exteraGram (+AyuGram) | під час роботи, з каналів і git | Python | повні, хуки Java | немає | без підпису; ціль — `tgnet.dat` |
| Chrome/Firefox | магазин, автооновлення | JS | маніфест, попередження, опційні дозволи, `activeTab` | процеси й ізольовані світи | оновлення — канал атак; ціль — сесія Telegram Web |
| Zed | WASM-компоненти | Rust→WASM | capabilities, за замовчуванням `*` | WASM | WIT з версіями; без UI; «люк» exec |

---

## 2. `wasmtime`

### 2.1. Версії й політика релізів

- **Поточна версія — 51.0.1** ([реліз 04.12.2026](https://github.com/bytecodealliance/wasmtime/releases/tag/v51.0.1)). `v52.0.0-rc.1` вийшла 05.12.2026, реліз 52.0.0 — 20.12.2026.
- **Політика** ([release process](https://docs.wasmtime.dev/stability-release.html)): нова мажорна версія 20-го числа щомісяця, гілка відгалужується 5-го. Кожна 12-та — LTS, «supported for 24 months», решта — 2 місяці. «Security bugs are guaranteed to be backported to all supported releases», інші виправлення — «on a volunteer basis». Кожна мажорна версія може ламати API.
- **Живі LTS:** 36.x (з 20.08.2025, приблизно до 08/2027) і **48.x (з 20.08.2026, приблизно до 08/2028)**. Наприклад, 04.12.2026 вийшли 48.0.11 і 36.0.24. Для 24.x останній випуск — 24.0.13 (20.08.2026): 24 місяці підтримки минули.
- **Wizer тепер у репозиторії `wasmtime`** — крейт [`wasmtime-wizer`](https://crates.io/crates/wasmtime-wizer) 51.0.1. Його використовує Javy. Це знімок ініціалізованого стану модуля для швидкого старту.

### 2.2. Стабільність платформ ([stability tiers](https://docs.wasmtime.dev/stability-tiers.html))

| Наша платформа | Ціль | Tier | Чого бракує до вищого |
|---|---|---|---|
| Arch Linux | `x86_64-unknown-linux-gnu` | 1 | — |
| Windows 11 x64 | `x86_64-pc-windows-msvc` | 1 | — |
| Android arm64 | `aarch64-linux-android` | **3** | «CI testing, full-time maintainer» |
| Android x86_64 (емулятор) | `x86_64-linux-android` | 3 | те саме |
| Windows 11 на ARM (якщо колись) | `aarch64-pc-windows-msvc` | 3 | те саме |
| Linux arm64 | `aarch64-unknown-linux-gnu` | 2 | continuous fuzzing |
| Інтерпретатор | Pulley | 2 | «More time fuzzing/baking» |

Tier 3 означає «Not Production Ready»: «This baseline level of support notably does not require any degree of testing, fuzzing, or verification». Такі цілі «may be disabled in CI or removed from the repository». Мейнтейнер про Android ([#11295](https://github.com/bytecodealliance/wasmtime/issues/11295)): «aarch64-linux-android is a Tier 3 target … of which we have no maintainer». Про продакшн на Android ([#10757](https://github.com/bytecodealliance/wasmtime/issues/10757), закрито 22.10.2026): «I'm not aware of any users using Wasmtime on Android». Там же користувачі повідомляють, що на Android arm64 працюють і Cranelift (AOT і JIT), і режим інтерпретатора.

Що це для нас: ми фактично стаємо тестувальниками `wasmtime` на Android. Потрібна власна перевірка в CI (емулятор чи пристрій) і закріплена LTS-версія.

### 2.3. Android

**Краш v42 на arm64 (pointer authentication).**

- [#12778](https://github.com/bytecodealliance/wasmtime/issues/12778) (03/2026, `wasmtime-v42.0.1-aarch64-android`, Android 16): SIGILL на `autiasp` у `wasmtime_internal_fiber::stackswitch::aarch64::wasmtime_fiber_switch_`. Той самий збій описано в [#11295](https://github.com/bytecodealliance/wasmtime/issues/11295) (07/2025, async-виклики в tokio).
- **Причина** — з [PR #13118](https://github.com/bytecodealliance/wasmtime/pull/13118): «Android uses the "A" key to sign return addresses, but the "A" key differs between threads. This causes resuming fibers across threads to crash». До того ж Rust не дає надійно дізнатися, чи увімкнено pointer authentication.
- **Виправлення:** PR #13118 «Remove pointer authentication from fibers», злито 16.04.2026, **випущено в 45.0.0 (21.05.2026)** — у [release notes](https://github.com/bytecodealliance/wasmtime/releases/tag/v45.0.0): «Wasmtime no longer uses pointer authentication instructions for the implementation of fibers due to issues on Android». У нотатках 36.x фіксу немає, тож **36 LTS досі вразлива — потрібна ≥45, тобто LTS 48**. #11295 формально лишається відкритим, хоча корінь той самий; на пристрої я це **не перевіряв**.
- Код, скомпільований Cranelift, цієї помилки не мав: `cranelift-native` визначає `paca` сам (коментар мейнтейнера в #12778).

**Інші Android-issue 2026 року** — що саме ламається без CI:

- [#14496](https://github.com/bytecodealliance/wasmtime/issues/14496): WASI-реалізація викликала `openat2`, який seccomp Android вбиває (SIGSYS). Закрито 19.10.2026. Нас не стосується, якщо не вмикати WASI filesystem.
- [#12691](https://github.com/bytecodealliance/wasmtime/issues/12691): `.cwasm`, скомпільований під Android, не вантажився через конфлікт налаштувань concurrency. Налаштування компіляції й виконання мають збігатися.
- [#13403](https://github.com/bytecodealliance/wasmtime/issues/13403): паузи GC (WasmGC) до ANR. Нас не стосується: QuickJS має власний GC у лінійній пам'яті, WasmGC вимикаємо.
- [#12220](https://github.com/bytecodealliance/wasmtime/issues/12220) / [PR #12246](https://github.com/bytecodealliance/wasmtime/pull/12246): релізні Android-бінарники з v42 зібрані під більший розмір сторінки (16 КБ). Свою збірку `wasmtime` у застосунок збираємо з тими самими лінкерними прапорцями, що й решту нативного коду (R1/R2).

**Cranelift чи Pulley на Android; W^X і JIT.**

- **JIT для застосунків дозволено.** У політиці SELinux AOSP є [`allow appdomain self:process execmem;`](https://android.googlesource.com/platform/system/sepolicy/+/refs/heads/main/private/app.te) з коментарем «WebView and other application-specific JIT compilers». `isolated_app` оголошено через [`app_domain(isolated_app)`](https://android.googlesource.com/platform/system/sepolicy/+/refs/heads/main/private/isolated_app.te), тож JIT дозволено й в `isolatedProcess`. На пристрої **не перевірено**.
- **W^X в Android 10+** ([behavior changes](https://developer.android.com/about/versions/10/behavior-changes-10)): «Untrusted apps that target Android 10 cannot invoke `execve()` directly on files within the app's home directory»; бібліотека «cannot have been mapped `PROT_EXEC` through a writable file descriptor». Висновок: скомпільований код плагінів не мапимо з файла в теці даних. Зберігаємо його в AEAD-сховищі (інваріант 1) і вантажимо через `Component::deserialize` з байтів у пам'яті. Чи працює на Android `deserialize_file` — **не перевірено**, і він нам не потрібен. `deserialize` — `unsafe`: дані мають бути лише нашого походження, цілісність дає AEAD.
- **Pulley** ([документація](https://docs.wasmtime.dev/examples-pulley.html)) вмикається фічею `pulley` і ціллю `pulley64`. Фічі ті самі, що в Cranelift, але «expect a ~10x order-of-magnitude slowdown relative to native code or Cranelift». Байткод Pulley теж генерує Cranelift, тож час компіляції не менший. Плюс Pulley — не потрібна виконувана пам'ять і немає залежності від aarch64-бекенду Cranelift, де 2026 року були два critical (розділ 2.4). Мінус — JS-інтерпретатор усередині ще одного інтерпретатора.
- **Winch** (базовий компілятор, Tier 1, aarch64 «complete for Core Wasm») мав критичний вихід із пісочниці саме на aarch64 ([GHSA-xx5w-cvp6-jv83](https://github.com/bytecodealliance/wasmtime/security/advisories/GHSA-xx5w-cvp6-jv83)). Брати не варто.
- **Рекомендація:** Cranelift на всіх платформах за замовчуванням, Pulley — як перемикач. Вибір на Android — після спайку: розмір, час компіляції компонента-рантайму JS, холодний старт, затримка виклику, стабільність в `isolatedProcess`.

**Google Play** (якщо там буде Kilogram). Політика [Device and Network Abuse](https://support.google.com/googleplay/android-developer/answer/16273414) забороняє завантажувати виконуваний код (dex, JAR, `.so`) не з Play, але «This restriction does not apply to code that runs in a virtual machine or an interpreter where either provides indirect access to Android APIs». WASM у `wasmtime` під цей виняток підпадає. Однак «Apps or third-party code … with interpreted languages (JavaScript, Python, Lua, etc.) loaded at run time … must not allow potential violations of Google Play policies». Отже, що API плагінів не дає (розділ 8), — важливо й для Play.

### 2.4. Безпека пісочниці: advisories 2026 року

За даними [GitHub Security Advisories репозиторію](https://github.com/bytecodealliance/wasmtime/security/advisories) на 09.12.2026:

| Рік | 2021 | 2022 | 2023 | 2024 | 2025 | 2026 |
|---|---|---|---|---|---|---|
| Адвізорі | 4 | 8 | 4 | 4 | 4 | **91** (7 critical, 6 high) |

З 91 адвізорі 2026 року приблизно 24 стосуються WASI (здебільшого `wasi-http` і файлова система), приблизно 27 — component model і async. Критичні:

- [GHSA-jhxm-h53p-jm7w](https://github.com/bytecodealliance/wasmtime/security/advisories/GHSA-jhxm-h53p-jm7w) (04/2026) — «Miscompiled guest heap access enables sandbox escape on aarch64 Cranelift». Спрацьовує лише з memory64 або з вимкненими захистами від Spectre чи signals-based traps.
- [GHSA-mghf-wjfp-p5xm](https://github.com/bytecodealliance/wasmtime/security/advisories/GHSA-mghf-wjfp-p5xm) (10/2026) — `br_table` з понад ~256 тис. цілей на aarch64 дає перехід за довільною адресою «with default settings». Уражені всі версії з 2020 року; виправлено в 36.0.19, 48.0.7, 49.0.4.
- [GHSA-32h6-97mm-8q3c](https://github.com/bytecodealliance/wasmtime/security/advisories/GHSA-32h6-97mm-8q3c) (10/2026) — component-model-async дозволяв гостю записати ~16 КБ у нативний стек хоста.
- [GHSA-897f-g5gm-fmxm](https://github.com/bytecodealliance/wasmtime/security/advisories/GHSA-897f-g5gm-fmxm), [GHSA-grwg-pjfq-cww7](https://github.com/bytecodealliance/wasmtime/security/advisories/GHSA-grwg-pjfq-cww7), [GHSA-wpp4-fx5c-2pjv](https://github.com/bytecodealliance/wasmtime/security/advisories/GHSA-wpp4-fx5c-2pjv) — помилки компіляції в Cranelift.

**Висновки:**

1. Пісочниця `wasmtime` — сильна межа, але не абсолютна. Для застосунку, де захист даних — пріоритет №1, плагіни треба виконувати **в окремому процесі без ключа бази, майстер-ключа й ключа авторизації**. Тоді вихід із пісочниці дає лише дані, які плагіну вже видано.
2. Оновлення `wasmtime` у 2026 році приходять кілька разів на місяць. Security-релізи LTS 48 мають швидко потрапляти в реліз Kilogram — це процес, а не одноразова дія (інваріанти 11 і 12).
3. Менша площа атаки — менше адвізорі. Рекомендована конфігурація:
   - без WASI взагалі (лише наші WIT-інтерфейси);
   - `wasm_memory64(false)`, `wasm_threads(false)`, `wasm_gc(false)`, `wasm_stack_switching(false)`, `wasm_component_model_async(false)` у v1;
   - захисти від Spectre і signals-based traps — увімкнені (за замовчуванням).

   Усі ці методи `Config` є у v51.0.1 (`crates/wasmtime/src/config.rs`); `async_support` позначено «no longer has any effect».

### 2.5. Ліміти CPU: fuel чи epoch

- **Epoch** ([Interrupting Wasm](https://docs.wasmtime.dev/examples-interrupting-wasm.html), [`Config::epoch_interruption`](https://docs.rs/wasmtime/latest/wasmtime/struct.Config.html#method.epoch_interruption)):
  - накладні «around a 10% slowdown»;
  - недетермінований: прив'язаний до часу, хост викликає `Engine::increment_epoch` за таймером;
  - «Epochs are designed to handle malicious WebAssembly guests — the deadline check cannot be avoided by WebAssembly code»;
  - реакції: `epoch_deadline_trap`, `epoch_deadline_callback`, `epoch_deadline_async_yield_and_update`.

  Обмеження: `memory.copy` і подібні операції перевіряють дедлайн лише на початку (обмежено розміром пам'яті, тож потрібен ліміт пам'яті), а заблокованих викликів хоста epoch не перериває — свої таймаути хост ставить сам.
- **Fuel** ([`Config::consume_fuel`](https://docs.rs/wasmtime/latest/wasmtime/struct.Config.html#method.consume_fuel)):
  - детермінований, але «epoch-based interruption results in faster execution … up to 2-3x»;
  - облік неточний після trap;
  - [GHSA-pv4f-cfmc-gph7](https://github.com/bytecodealliance/wasmtime/security/advisories/GHSA-pv4f-cfmc-gph7) (high, 04.12.2026): LICM у Cranelift давав змогу зробити багато обчислень за мало fuel;
  - [GHSA-j366-h8gg-77pm](https://github.com/bytecodealliance/wasmtime/security/advisories/GHSA-j366-h8gg-77pm): `poll_oneoff` у WASI preview 0 обходив fuel.

  Продакшн-приклад fuel — Shopify Functions: JS через Javy з лімітом 11 млн інструкцій WASM; JS «costly», бо інтерпретується ([Shopify](https://shopify.dev/docs/apps/build/functions/optimize-instruction-counts)).
- **Рекомендація:**
  - один `Engine`, потік-таймер щодесять мілісекунд збільшує epoch;
  - на кожну подію — дедлайн (наприклад, 50–100 мс на подію UI);
  - перевищення → trap → після кількох поспіль плагін вимикається з повідомленням;
  - fuel не потрібен; детермінізм нам не важливий;
  - числа — за спайком.

### 2.6. Ліміти пам'яті

- [`StoreLimitsBuilder`](https://docs.rs/wasmtime/latest/wasmtime/struct.StoreLimitsBuilder.html): `memory_size`, `table_elements`, `instances`, `tables`, `memories`, `trap_on_grow_failure`. Свою політику дає трейт [`ResourceLimiter`](https://docs.rs/wasmtime/latest/wasmtime/trait.ResourceLimiter.html), асинхронну — `ResourceLimiterAsync`.
- **Обмеження:** «this trait does not limit 100% of memory allocated via a Store … embedder-specific memory allocations are not tracked». Хост сам обмежує розмір рядків і списків, які плагін передає, кількість вузлів UI, розмір сховища, мережевий трафік.
- **`Store::set_hostcall_fuel`** — новіший механізм component model: «limit the amount of data that the host allocates on behalf of the guest». Він ще дозріває: [GHSA-fc7q-w4mv-833p](https://github.com/bytecodealliance/wasmtime/security/advisories/GHSA-fc7q-w4mv-833p) (12/2026) — списки zero-sized типів не рахувалися, виправлено в 48.0.11 і 51.0.1.
- Усередині QuickJS додатково є `JS_SetMemoryLimit`, `JS_SetMaxStackSize`, `JS_SetInterruptHandler` ([quickjs.h](https://github.com/quickjs-ng/quickjs/blob/master/quickjs.h)), але межа безпеки — саме `StoreLimits`.

### 2.7. Гаряче перезавантаження

Вбудованого механізму в `wasmtime` немає. «Перезавантаження» — це відкинути старий `Store` і створити новий екземпляр. Стан плагін зберігає через `storage` (розділ 4), тож після перезапуску він його відновлює. Референси:

- Zed — «Install Dev Extension» з локальної теки;
- exteraGram — dev-сервер і `exteragram-utils` з hot-reload ([setup](https://plugins.exteragram.app/docs/setup));
- BetterDiscord — стежить за файлами теки.

Для Kilogram пропоную режим розробника, вимкнений за замовчуванням: тека на ПК, перезапуск плагіна при зміні файла, позначка «DEV», ті самі дозволи. Оскільки компонент-рантайм JS скомпільований один раз, перезапуск JS-плагіна — лише нове інстанціювання. Його час — **виміряти** у спайку.

### 2.8. Розмір вбудованого рушія

- [Minimal embedding](https://docs.wasmtime.dev/examples-minimal.html) (цифри від 12.12.2024, x86_64): C API без default features (без компілятора, лише `.cwasm`) — 2,1 МБ; з nightly-оптимізаціями — 698 КБ. Розмір із Cranelift документація не наводить («no effort has yet been put into minimizing the code size of Cranelift»).
- Сторонній замір в [#12220](https://github.com/bytecodealliance/wasmtime/issues/12220): повна Android-бібліотека 29 МБ проти 3,9 МБ без JIT.
- Висновок: Cranelift додає кілька мегабайт до APK. Точно — **не перевірено**: завантажити релізні артефакти 51.0.1 для Android не вдалося через таймаут мережі. Виміряти у спайку.
- Альтернатива для зменшення: скомпілювати компонент-рантайм JS заздалегідь (`.cwasm` у підписаному застосунку) і не вбудовувати Cranelift на Android. Тоді плагіни, зібрані в нативний WASM-компонент, на Android працювали б лише через Pulley або не працювали б зовсім. Компроміс вирішує спайк.

---

## 3. JS-рушій у WASM

Спільне для всіх варіантів: **усередині WASM JIT неможливий** («WebAssembly doesn't allow you to dynamically generate new machine code … You can only use the interpreter» — [Bytecode Alliance, 2021](https://bytecodealliance.org/articles/making-javascript-run-fast-on-webassembly)). Холодний старт рятує знімок Wizer: у тій статті простий JS-застосунок стартує за 0,36 мс проти ~5 мс для окремого isolate. Тому «JS-плагіни повільніші» — це гарантовано інтерпретатор. Для обробників подій (перевірити текст, поставити позначку, сформувати запит) цього вистачає. Для важких обчислень — нативний WASM-компонент (Rust тощо).

| Варіант | Рушій | Ліцензія | Розмір | Старт | Швидкість | WIT / компоненти | Супровід | Для Kilogram |
|---|---|---|---|---|---|---|---|---|
| **Власний компонент-рантайм на [`rquickjs`](https://github.com/DelSkayn/rquickjs) 0.15.0** | [QuickJS-NG](https://github.com/quickjs-ng/quickjs) v0.18.0 (01.11.2026) | MIT / MIT | орієнтир ~0,5–1,5 МБ: `plugin.wasm` Javy — 509 КБ у gzip; `qjs-wasi.wasm` QuickJS-NG з CLI — 1,56 МБ; точно — **виміряти** | знімок Wizer (`wasmtime-wizer`) | інтерпретатор | міст WIT↔JS пишемо самі (чи як у `componentize-qjs`) | QuickJS-NG активний, але «no longer accept private security reports nor issue CVEs» | **рекомендовано** |
| [Javy](https://github.com/bytecodealliance/javy) CLI 9.1.0 (30.07.2026), крейт `javy` 8.1.0 | QuickJS-NG через `rquickjs` | Apache-2.0 WITH LLVM-exception | статично ≥869 КБ; динамічно 1–16 КБ плюс спільний модуль-рушій | швидкий (Wizer) | інтерпретатор; ES2023 | WIT лише для експорту функцій без аргументів і без результатів; «a core Wasm module, **not** a Wasm component» ([exports](https://github.com/bytecodealliance/javy/blob/main/docs/docs-using-exports.md)) | Bytecode Alliance, активний; в продакшні в Shopify | CLI для авторів — ні: потрібен тулчейн і результат не компонент. Крейт `javy` як бібліотека в нашому рантаймі — так |
| [`componentize-qjs`](https://github.com/andreiltd/componentize-qjs) 0.6.1 (27.11.2026) | QuickJS-NG через `rquickjs` + `wit-dylib` + Wizer | Apache-2.0 | у README не вказано; є режим `--opt-size` | Wizer | інтерпретатор | повні компоненти з WIT; async або `--sync`; `--stub-wasi` | створено 30.04.2026, один основний автор, 13 зірок | **зразок для спайку**; як залежність — лише з форком |
| [ComponentizeJS](https://github.com/bytecodealliance/ComponentizeJS) 0.25.0 (01.12.2026) / [StarlingMonkey](https://github.com/bytecodealliance/StarlingMonkey) 0.5.2 (23.11.2026) | SpiderMonkey | Apache-2.0 плюс MPL-2.0 (SpiderMonkey) | «The total embedding size is around 8MB» — у кожному компоненті | Wizer | AOT weval: 2,77× geomean, до 4,39× ([cfallin, 2024](https://cfallin.org/blog/2024/08/28/weval/)); є також NightMonkey AOT | повні компоненти з WIT; web API (fetch, streams) | Bytecode Alliance; у продакшні у Fastly і Fermyon Spin; ComponentizeJS: «This is an experimental project, no guarantees» | ні для v1: ×8 розмір на плагін, збірка через Node, статус experimental |
| [Boa](https://github.com/boa-dev/boa/releases/tag/v0.22) 0.22 (28.08.2026) | Boa (чистий Rust) | MIT OR Unlicense | **не перевірено** | **не перевірено** | **не перевірено** (очікувано повільніший за QuickJS) | міст пишемо самі | активний, 0.x; test262 — 95,60 % | стежити; перевага Rust усередині пісочниці тут другорядна |

**Чому QuickJS-NG у власному рантаймі:**

1. **Без тулчейну для автора.** Плагін — це `main.js` плюс маніфест. Застосунок має вбудований, підписаний і відтворювано зібраний `kg-js-runtime.wasm`, який експортує світ Kilogram і завантажує текст плагіна при інстанціюванні. Це відповідає «плагін теж можна навайбкодити без тулчейну». Javy CLI і ComponentizeJS вимагають тулчейна в автора.
2. **Один рантайм — одна компіляція.** Cranelift компілює рантайм один раз (чи заздалегідь у збірці), а кожен JS-плагін — лише окремий `Store` із власною лінійною пам'яттю (shared-nothing). Помилки QuickJS (use-after-free у [змінах 0.18.0](https://github.com/quickjs-ng/quickjs/releases/tag/v0.18.0)) обмежені пам'яттю того самого плагіна — плагін і так контролює свій код.
3. **Байткод ззовні не приймаємо.** [SECURITY.md QuickJS-NG](https://github.com/quickjs-ng/quickjs/blob/master/SECURITY.md): «Loading untrusted bytecode … is equivalent to executing untrusted native code». Плагіни постачаються лише текстом. Байткод-кеш генерує сам застосунок і зберігає під AEAD. Окремий плюс: текст плагіна може прочитати людина чи нейронка перед встановленням.
4. **`eval` вимикаємо.** Контекст створюється через `JS_NewContextRaw` без `JS_AddIntrinsicEval`, тож плагін не виконає код, завантажений з мережі (той самий принцип, що й правило BetterDiscord «must not use remote libraries»). Інтерпретатор, написаний на самому JS, повністю не заборониш, але межа безпеки — дозволи, а не рев'ю коду.
5. **Ліцензії:** MIT (QuickJS-NG, `rquickjs`) і Apache-2.0 WITH LLVM-exception (`wasmtime`, `javy`) сумісні з будь-якою ліцензією Kilogram, включно з GPLv3.

---

## 4. Модель дозволів

### 4.1. Принципи

1. **За замовчуванням нічого** (інваріант 13). Без дозволів плагін може лише писати в лог і реагувати на власні елементи UI — а щоб вони з'явились, потрібен дозвіл `ui`.
2. **Плагін не має виходу з пісочниці**: ні WASI filesystem, ні сокетів, ні exec, ні нативних бібліотек, ні сирого MTProto. Усе — високорівневі операції хоста. Урок Zed і BetterDiscord: один «люк» знецінює всю модель.
3. **Хост перевіряє кожен виклик**, а не лише маніфест при встановленні. Відкликання діє одразу; функція повертає `error::denied`.
4. **Для нативних WASM-компонентів — статична перевірка**: імпорти компонента мають бути підмножиною оголошених дозволів, інакше встановлення відхиляється. Для JS-плагінів рантайм імпортує все, тож діє лише перевірка під час виконання.
5. **Плагіни не мають спільних каналів між собою**: окремі сховища, жодного IPC, жодного читання буфера обміну. Інакше «читач» і «мережевик» одного автора зійдуться разом.
6. **Поза межею назавжди:** секретні чати, одноразові медіа, приховані акаунти й профіль примусу, спонсорські й сервісні повідомлення, індикатори безпеки.

### 4.2. Таблиця дозволів (рекомендація v1)

| Дозвіл | Що дає | Ризик | Обмеження |
|---|---|---|---|
| — (без дозволів) | `log`, обробка власних подій | — | лог лише в пам'яті (розділ 5) |
| `storage` | власне ключ-значення під AEAD хоста | низький | квота (наприклад, 256 КБ – 5 МБ); при видаленні плагіна — криптографічне стирання |
| `ui:<слот>` | команда чи панель у слоті: меню повідомлення, шапка чату, кнопка біля поля вводу, позначка під повідомленням, бічна панель, сторінка налаштувань | низький | рамка з іменем плагіна; словник вузлів закритий (розділ 6) |
| `messages-read: active-message` | повідомлення, на якому користувач **сам** викликав команду плагіна | середній | аналог `activeTab`: лише в момент дії, лише це повідомлення |
| `messages-send: draft` | вставити текст у поле вводу відкритого чату | низький | надсилає людина |
| `clipboard-write` | записати в буфер обміну | середній | лише за дією користувача; позначка sensitive (інваріант 7). Читання буфера — ніколи |
| `network:<домени>` | HTTPS через хоста лише на задекларовані домени | середній, якщо немає читання | журнал запитів; ліміт трафіку; без cookies і ключів хоста |
| `chats-list` | список чатів (назва, тип) з області дозволу | високий (соціальний граф) | несумісний з `network` |
| `messages-read: selected-chats` | історія й нові повідомлення чатів, **обраних користувачем** при встановленні | високий | несумісний з `network`; області можна змінювати |
| `messages-read: all-chats` | усі чати, крім секретних і прихованих | критичний | несумісний з `network`; позначка «Небезпечно»; повторне підтвердження |
| `messages-render` | змінити відображення тексту чи додати позначку (переклад, форматування) | високий | не для спонсорських, сервісних і повідомлень з індикаторами безпеки |
| `background` | таймери, робота без дії користувача | середній | лише поки розблоковано; мінімальний інтервал |
| `messages-send: confirm` (не v1) | запит на надсилання; хост показує текст і кнопку | високий | лише в чати з області читання; ліміт частоти |
| `telegram-api:<операція>` (не v1) | високорівневі операції лише на читання з білого списку | високий | жодних операцій запису публічного стану |
| Сирий MTProto/TL, ключ авторизації, сесії, 2FA, експорт входу | — | — | **ніколи** |

### 4.3. Небезпечні комбінації: читання разом із мережею

Головна проблема: плагін, що прочитав повідомлення, може закодувати їх у будь-який вихідний канал. Канали витоку — мережа (очевидно); надсилання повідомлення в чат зловмисника; запис публічного стану (біо, реакції в каналі зловмисника, приєднання до каналів); буфер обміну. Оцінка варіантів із брифу:

| Захід | Що закриває | Чому недостатньо сам по собі |
|---|---|---|
| Посередник хоста (вся мережа через хоста) | обмеження доменів, журнал, ліміти | вміст запиту хост не розуміє: дані можна закодувати в будь-яке поле |
| Видимий запит на кожен мережевий виклик | рідкісні явні дії | втома від підтверджень; зловмисник змішає витік із «легітимним» запитом |
| Лише вибрані чати | обсяг витоку | канал витоку лишається |
| Аудит-журнал | виявлення після факту | не запобігає |
| Позначка «небезпечно» | інформування | користувачі погоджуються не читаючи (це визнали в BetterDiscord, #1388) |
| Відстеження потоку даних (taint) | — | у загальному випадку нездійсненне: плагін тримає дані у своїй пам'яті й кодує як завгодно |
| **Заборона комбінацій** | **канал витоку існує технічно** | лише її хост може гарантувати |

**Рекомендація:**

1. **Фонове читання (`chats-list`, `messages-read: selected-chats` чи `all-chats`) + `network` — заборонено.** Такий маніфест не встановлюється, і жодна позначка цього не змінює. Те саме для фонового читання разом із `messages-send: confirm` у чати поза областю читання і з будь-яким записом у Telegram.
2. **Плагіну з мережею доступне лише `active-message`.** Користувач сам передає конкретне повідомлення дією «Перекласти через …». На першому використанні з кожним доменом хост показує: «Плагін X надішле текст цього повідомлення на api.example.com». Це інваріант 9: дані третім сторонам — лише явною дією. Далі — журнал запитів: домен, розмір, час, без вмісту.
3. **Плагін, якому «потрібні обидва»** (наприклад, автоматичний переклад усіх вхідних), у v1 неможливий. Альтернатива — переклад за дією на кожному повідомленні або локальна модель без мережі. Якщо власник колись дозволить фонове читання з мережею, то лише для обраних чатів, з позначкою «Небезпечно», окремим підтвердженням паролем Kilogram, постійним індикатором і журналом — і чесним текстом, що це готовий канал витоку.
4. **Сирий MTProto не розводиться ні з чим**: це повний контроль акаунта (сесії, 2FA, вихід з усіх пристроїв, експорт токена входу). Його немає в API за жодних умов.

### 4.4. Маніфест (ілюстрація; формат не остаточний)

```toml
# kilogram-plugin.toml
id = "dev.example.keyword-marker"
name = "Позначки ключових слів"
version = "1.2.0"
api = "kilogram:plugin@0.1.0"
author = "Example Dev"
# Відкритий ключ автора; пакет підписано відповідним закритим ключем.
author-key = "ed25519:BASE64..."
entry = "main.js"            # або "plugin.wasm" для нативного компонента
description = "Позначає повідомлення з обраними словами. Нічого не надсилає в мережу."

[permissions]
storage = { quota-kib = 256 }
ui = ["message-badge", "settings-page"]
messages-read = "selected-chats"   # none | active-message | selected-chats | all-chats
messages-send = "none"             # none | draft
network = []                       # з selected-chats/all-chats має бути порожнім

[limits]
memory-mib = 32
```

```toml
# Плагін перекладу: мережа можлива лише тому, що читання — active-message.
[permissions]
ui = ["message-menu"]
messages-read = "active-message"
messages-send = "draft"
network = ["api.example-translate.com"]
```

---

## 5. Межа з інваріантами безпеки

### 5.1. Окремий процес хоста плагінів

Обґрунтування — розділ 2.4: 7 критичних адвізорі за 2026 рік, з них два виходи з пісочниці на aarch64.

| Платформа | Як | Що має процес |
|---|---|---|
| Android | `Service` з `android:isolatedProcess="true"`; IPC — Binder (великі дані — спільна пам'ять) | без мережі й без файлів застосунку; JIT дозволено (`execmem` для `appdomain`, розділ 2.3); на пристрої **не перевірено** |
| Linux | окремий процес; seccomp/landlock; без мережевого простору імен | лише IPC до ядра |
| Windows 11 | окремий процес в AppContainer чи з low integrity | лише IPC до ядра |

- У процесі плагінів **немає** ключа бази, майстер-ключа, ключа авторизації, сесії. Туди передаються лише дані, на які плагін має дозвіл.
- Мережу для плагінів виконує ядро (`kg-core`) за дозволом, а не процес плагінів.
- Ціна: IPC (серіалізація подій і викликів), складність, пам'ять на другий `Engine`. API хоста одразу проєктуємо як обмін повідомленнями, тож перший прототип може працювати в процесі ядра, а перехід в окремий процес не потребуватиме переробки. **До того, як плагіни зможе ставити будь-хто, — лише окремий процес.**

### 5.2. Відповідність інваріантам

| Інваріант | Як виконується для плагінів |
|---|---|
| 1 — нічого відкритого на диску | Файлової системи в плагіна немає. Єдина персистентність — `storage` в `kg-store` під ключем цього плагіна, загорнутим майстер-ключем; при видаленні плагіна ключ знищується (криптографічне стирання, інваріант 5). Пакети плагінів і кеш компіляції теж у зашифрованому сховищі: перелік встановлених плагінів — це метадані |
| 3 — ключі лише поки розблоковано | Плагіни працюють лише поки розблоковано. При блокуванні: (1) `Engine::increment_epoch` з дедлайном → trap у коді, що виконується; (2) хост скасовує свої запити (мережа, підтвердження); (3) **процес хоста плагінів завершується**, і ОС забирає всю пам'ять. Без окремого процесу — `drop` усіх `Store` і `zeroize` буферів хоста; але `wasmtime` обнуляє пам'ять гостя лише «where it can» ([security](https://docs.wasmtime.dev/security.html)), тож гарантії немає. Події, що прийшли під час блокування, після розблокування плагіну не повторюються. Текст із UI плагінів у купі Dart — та сама проблема, що й для решти UI (R3) |
| 4 — автоблокування | Плагін не може його відкласти: API «не блокувати» немає |
| 6 — примус і паніка | У профілі примусу плагіни не завантажуються, їхні ключі не розгортаються. Розділ «Плагіни» виглядає як у застосунку без плагінів, слоти порожні. На екрані розблокування (його не змінюють ні дизайни, ні плагіни) — «Розблокувати без плагінів» |
| 7 — витоки через ОС | Плагін не створює системних сповіщень (лише `toast` усередині застосунку), не читає буфер обміну, записує в нього лише з позначкою sensitive, не робить знімків екрана. UI плагіна живе у вікнах застосунку з тими самими прапорцями (`FLAG_SECURE` тощо) |
| 8 — логи | Лог плагіна — кільцевий буфер у пам'яті хоста, стирається при блокуванні; на диск не пишеться. Хост не може знати, чи є в рядку лога вміст повідомлень, тому весь лог плагіна вважається чутливим: видно лише в режимі розробника, жодного автоматичного надсилання. Аудит-журнал хоста (мережа, надсилання, використання дозволів) — без вмісту, лише лічильники й домени |
| 10 — розбір недовірених даних | Пакет плагіна, маніфест і дерево UI розбирає Rust із лімітами (розмір, кількість вузлів, глибина, довжина рядків) |
| 11 — залежності | `wasmtime`, `rquickjs`/QuickJS-NG — через `dep-auditor`; оновлення безпеки `wasmtime` — пришвидшений реліз |
| 12 — підписані релізи | Компонент-рантайм JS — частина підписаного застосунку, збирається відтворювано |
| 14 — дизайни | Дизайн не змінює рамку плагіна й не ховає її підпис; плагін не з'являється на екранах, які дизайн теж не змінює |
| 15, 16 — одноразові медіа, секретні чати | Плагіну не доступні ні в подіях, ні в історії, ні в слотах |

**Пропозиція до тексту інваріанта 13 у `SECURITY.md`:**

> Плагіни виконуються в пісочниці WebAssembly в окремому процесі без ключів і лише з дозволами, які користувач підтвердив; за замовчуванням не мають нічого. Сирого доступу до MTProto, файлової системи, мережі в обхід хоста й нативного коду немає ніколи; фонове читання повідомлень і мережа несумісні. При блокуванні плагіни зупиняються, а їхній процес завершується; у режимі примусу вони не завантажуються й не видні. Дані плагіна — лише в сховищі хоста під AEAD. UI плагіна — лише в слотах хоста й ніколи на екранах безпеки.

---

## 6. UI плагінів

### 6.1. Як роблять інші

| Референс | Як плагін показує UI | Межа |
|---|---|---|
| Vencord, BetterDiscord | патчі React-коду й DOM Discord | немає: плагін може підробити будь-що |
| exteraGram | Android View через рефлексію і хуки; `AlertDialogBuilder`, `BulletinHelper` | немає |
| Chrome | власні поверхні (popup, side panel, options); content scripts — у DOM сторінки | власні поверхні ізольовані, content scripts — ні |
| Zed | розширення UI не малюють, лише повертають дані (мітки, текст) | сильна, але мало можливостей |
| [`rfw`](https://pub.dev/packages/rfw) 2.0.0 (видавець flutter.dev) | віджети з даних: бібліотека віджетів + `DynamicContent` + події `onEvent(name, args)` назад до хоста; «declarative and not code» | лише заздалегідь зібрані віджети |

[README `rfw`](https://github.com/flutter/packages/blob/main/packages/rfw/README.md) прямо описує нашу схему: події «can … be combined with other packages such as `wasm_run_flutter` so that events trigger code obtained at runtime». У розділі Limitations там же попереджено: «Once you realize that you can ship UI (and maybe logic, e.g. using Wasm) you will slowly be tempted to move your whole application to this model. This won't work». Отже RFW-подібна модель — для інтерфейсів «made out of prebuilt components», тобто саме для слотів плагінів, а не для всього застосунку.

### 6.2. Пропозиція

- **Слоти — точки розширення, які визначає хост:**

  | Слот | Що там може плагін |
  |---|---|
  | `message-menu` | пункт меню повідомлення |
  | `chat-header` | кнопка з іконкою в шапці чату |
  | `compose-actions` | кнопка біля поля вводу |
  | `message-badge` | коротка позначка під повідомленням |
  | `side-panel` | бічна панель чи сторінка плагіна |
  | `settings-page` | сторінка налаштувань плагіна |

  Інших місць немає.
- **Закритий словник вузлів:** `column`, `row`, `text`, `badge`, `button`, `toggle`, `text-input` (без режиму пароля), `icon` з вбудованого набору, `divider`. Стиль — лише семантичні тони (`normal`, `muted`, `accent`, `danger`), що беруться з токенів поточного дизайну. Без абсолютного позиціонування, без власних кольорів, без URL і довільних зображень: зображення лише з пакета плагіна через безпечний декодер (інваріант 10).
- **Потік даних:** плагін → `ui.render(slot, nodes)` → Rust перевіряє ліміти → дерево як дані через міст → Dart малює. Події: Dart → Rust → подія `ui-action` у плагін. **Dart ніколи не говорить з WASM напряму**; межа Rust↔Dart лишається як у брифі.
- **WIT не має рекурсивних типів** («Types, however, cannot be recursive» — [WIT.md](https://github.com/WebAssembly/component-model/blob/main/design/mvp/WIT.md)). Тому дерево — плоский список вузлів із посиланням на батька (розділ «Рекомендація»), а не вкладені записи.
- **Рамка й підпис.** Кожна поверхня плагіна в рамці з іменем та іконкою плагіна, яку не змінюють ні плагін, ні дизайн. Так плагін не може видати себе за системний діалог, наприклад «Введіть пароль Kilogram». Хост ніколи не просить пароль усередині поверхонь плагінів — це правило для UX самого Kilogram.
- **Закриті екрани.** Слотів немає на: блокуванні й паролі, примусі, підтвердженні дозволів (включно з дозволами плагінів), стиранні, вході й 2FA, керуванні сесіями, секретних чатах, переглядачі одноразових медіа. Немає їх і поряд зі спонсорськими повідомленнями та індикаторами безпеки (позначки scam/fake, замок секретного чату). Поки показано екран безпеки, поверхні плагінів сховані; плагін не може відкрити повноекранний маршрут поверх інших.

### 6.3. Межа «дизайн ↔ плагін» (конфлікт із питанням 3 брифу)

| | Дизайн | Плагін |
|---|---|---|
| Автор | будь-хто, без дозволів | будь-хто, з дозволами |
| Що містить | лише дані: токени, стилі, розкладка **вбудованих** компонентів | код (WASM чи JS) і декларативний UI |
| Події | лише **закритий перелік вбудованих дій** хоста (відкрити чат, відповісти…), реалізованих у Rust | у плагін |
| Дані | лише поля view-model поточного екрана, які хост перелічує в схемі | лише через дозволи |
| Мережа | ніколи | лише через дозвіл |
| Де діє | усі екрани, крім закритих | лише у своїх слотах |
| Чи змінює чуже | вигляд клієнта — так; рамку плагіна — ні | вигляд клієнта — ні |

**Правила, щоб дизайн не став плагіном із чорного ходу:**

1. У форматі дизайну немає коду й посилань на код: ні WASM, ні JS, ні виразів із викликами функцій, ні URL.
2. Подія в дизайні — значення з enum вбудованих дій. Рядка, який хост передав би плагіну чи будь-якому обробнику «за іменем», немає. Дизайн може розташувати слот (якщо глибина «в» — розкладка), але не заповнити його й не назвати плагін.
3. Дизайн не створює нових прив'язок даних: лише поля, перелічені в схемі екрана.
4. Плагін може постачати дизайн лише як окремий артефакт через той самий валідатор і той самий процес застосування (перегляд, відкат за ~15 с), без жодних додаткових прав.
5. Валідатор і рендерер спільні (Rust, з лімітами), але профілі різні: «дизайн» без подій у плагін і «UI плагіна» без вбудованих руйнівних дій і без доступу за межі слоту. Так у застосунку існує один словник віджетів, а не два.

Глибина дизайну (питання 3: а/б/в) на цю межу не впливає. При «в» з'являється лише право розміщувати слоти.

---

## 7. Встановлення, підпис, оновлення, відкликання

- **Пакет** — один файл (`.kgplugin`): маніфест, код (`main.js` чи `plugin.wasm`), ресурси й підпис. Розбирає Rust із лімітами; орієнтир — ліміти exteraGram (2 МБ на плагін, 10 МБ на архів).
- **Підпис.** Ключ автора (наприклад, ed25519) закріплюється при першому встановленні (TOFU). Оновлення приймається лише з тим самим ключем; новий ключ — це новий плагін і нова згода. SHA-256 проти індексу, як в exteraGram, дає цілісність, але не автентичність: захоплення каналу чи репозиторію автора дає RCE (аналіз «exteraRCE», Cyberhaven). Каталог (пізніше) додасть другий підпис рецензентів Kilogram; його ключ вшитий у застосунок.
- **Джерела у v1** — лише локальний файл, який користувач сам відкрив. Файл, отриманий у чаті Telegram, — лише через «Зберегти → Відкрити» на тому самому екрані перевірки, без встановлення «в один дотик». Підписки на канали чи репозиторії з автооновленням — ні.
- **Що користувач бачить перед встановленням** (екран хоста, який не змінюють ні дизайни, ні плагіни):
  - назва, версія, автор і відбиток ключа, джерело; «Ніхто не перевіряв» для локального файла;
  - дозволи людською мовою, згруповані за ризиком; червоним — «Небезпечно»; домени мережі списком;
  - вибір чатів, якщо `selected-chats`;
  - для JS — кнопка «Переглянути код» (це текст, його можна дати прочитати нейронці);
  - для нативного компонента — результат статичної перевірки імпортів проти дозволів.

  Підтвердження — паролем чи біометрією Kilogram.
- **Оновлення** — лише вручну. Нові чи ширші дозволи — повторна згода з різницею (як у Chrome: до згоди плагін вимкнено). Зміна коду без зміни дозволів — показати версію й хеш. Самооновлення плагіна неможливе (`eval` вимкнено) і заборонено правилами (як у BetterDiscord). Попередня версія лишається для відкату. Пізніше можливе автооновлення лише для плагінів із каталогу і лише без зміни дозволів — окремим налаштуванням.
- **Відкликання** — у налаштуваннях плагіна:
  - перемикачі кожного дозволу й кожного чату з області; діє одразу, плагін отримує `denied`;
  - «Вимкнути», «Видалити» (криптографічне стирання даних плагіна);
  - глобальне «Вимкнути всі плагіни» і «Розблокувати без плагінів» на екрані розблокування;
  - аудит-журнал плагіна: мережа, надсилання, використання дозволів — без вмісту.
- **Набір для нейронки** — як для дизайнів: один документ (WIT, з нього згенерований `.d.ts` для JS, приклади, обмеження, шаблон промпта), вбудований у застосунок і в репозиторій; приклади проходять перевірку в CI.

---

## 8. Правила Telegram API: чого API плагінів не дає взагалі

Що кажуть правила ([API Terms of Service](https://core.telegram.org/api/terms)):

- §1.4: «It is forbidden to interfere with the basic functionality of Telegram. This includes but is not limited to: making actions on behalf of the user without the user's knowledge and consent, preventing self-destructing content from disappearing, preventing last seen and online statuses from being displayed correctly, tampering with the 'read' statuses of messages (e.g. implementing a 'ghost mode'), preventing typing statuses from being sent/displayed, etc.»
- §1.5 забороняє використовувати дані з Telegram, щоб «train, fine-tune or otherwise engage in the development, enhancement or deployment of artificial intelligence». Формулювання «deployment» широке: плагін, що відправляє тексти чатів у хмарну LLM, ризикований. Технічно хост цього не відрізнить, якщо є `active-message` і мережа; лишаються правила каталогу й чесне попередження. Межу з AI-функціями визначає R4.
- §3.3: «you must include support for official sponsored messages in Telegram channels and may not interfere with this functionality». [Sponsored messages](https://core.telegram.org/api/sponsored-messages): показувати, викликати `messages.viewSponsoredMessage` і `messages.clickSponsoredMessage`; застосунки без них «will have to be disconnected».
- §4.1–4.2: порушення → повідомлення власнику → 10 днів на виправлення → «discontinue your access to Telegram API» і звернення до магазинів застосунків.

Санкція б'є по `api_id` усього Kilogram, а не по користувачу плагіна. Тому заборони мають бути **технічними: таких операцій в API просто немає**, а не правилами для авторів.

**Чого API плагінів не дає ніколи:**

1. Сирого MTProto чи TL-виклику, ключа авторизації, експорту сесії чи токена входу (`auth.exportLoginToken`), керування сесіями, 2FA, видалення акаунта, зміни номера.
2. Доступу до спонсорських повідомлень: їх немає в подіях і в історії, немає слоту поруч, `messages-render` на них не діє, оверлеїв немає.
3. Впливу на статуси прочитання, набору тексту й «онлайн» (ghost mode).
4. Обходу самознищення, збереження одноразових медіа, обходу заборони копіювання (protected content) — інваріанти 15–16 і §1.4.
5. Дій від імені користувача без його відома. У v1 немає автономного запису взагалі: надсилання — лише чернетка, яку надсилає людина. Пізніше — лише `confirm` із видимим текстом. Масових дій (приєднання, вихід, запрошення, реакції в циклі) — ніколи. Ліміти частоти хоста також захищають акаунт від `FLOOD_WAIT` і бану за спам.
6. Запису публічного стану (профіль, біо, ім'я користувача, історії) — і як порушення, і як канал витоку.
7. Доступу до секретних чатів, прихованих акаунтів, профілю примусу, екранів безпеки, файлової системи, мережі в обхід хоста, нативного коду, читання буфера обміну, системних сповіщень із вмістом.

---

## Що ламає (чи ускладнює) рішення власника

**Ламає — нічого не знайдено.** Рішення (`wasmtime`, WIT, JS через інтерпретатор у WASM, без нативних бібліотек) реалізовне на всіх трьох платформах. Ускладнює:

1. **Android — Tier 3 у `wasmtime`** ([stability tiers](https://docs.wasmtime.dev/stability-tiers.html)). Без CI й мейнтейнера помилки на Android виправляє спільнота: PAC-краш висів з 07/2025 до 05/2026 ([#11295](https://github.com/bytecodealliance/wasmtime/issues/11295), [#12778](https://github.com/bytecodealliance/wasmtime/issues/12778)), падіння через seccomp — 10/2026 ([#14496](https://github.com/bytecodealliance/wasmtime/issues/14496)). Наслідок: власний тест `wasmtime` на Android у CI, версія не нижче 45 (практично LTS 48), без WASI. Якщо спайк на Android провалиться — варіанти: лише Pulley, або плагіни на Android пізніше за ПК.
2. **91 адвізорі за 2026 рік** (7 critical, з них 2 — вихід із пісочниці на aarch64). Пісочниця `wasmtime` не може бути єдиною межею для застосунку з пріоритетом №1 «захист даних» → **окремий процес хоста плагінів без ключів** (як рушій дзвінків) і швидкі оновлення LTS. Це додаткова ціна: процес, IPC, пам'ять.
3. **«JS без тулчейну» досяжний лише з власним компонентом-рантаймом у застосунку.** Javy CLI і ComponentizeJS вимагають тулчейна в автора, а Javy до того ж видає core-модуль, а не компонент. Міст WIT↔JS доведеться писати й підтримувати нам; зразки — `componentize-qjs` і Javy.
4. **QuickJS-NG не приймає приватних звітів про вразливості й не видає CVE** ([SECURITY.md](https://github.com/quickjs-ng/quickjs/blob/master/SECURITY.md)). Межею безпеки є лише WASM; тому один плагін — один `Store`, байткод ззовні не приймаємо.
5. **Fuel не годиться як надійний ліміт CPU** ([GHSA-pv4f-cfmc-gph7](https://github.com/bytecodealliance/wasmtime/security/advisories/GHSA-pv4f-cfmc-gph7)), а `ResourceLimiter` не рахує пам'ять хоста → epoch, `StoreLimits`, `set_hostcall_fuel` і власні квоти хоста.
6. **Розмір:** Cranelift додає кілька мегабайт до APK; точно не виміряно.
7. **«Плагіни як Vencord» буквально — несумісні з пріоритетом №1.** У Vencord і exteraGram плагіни мають повний доступ до процесу. Kilogram дасть менше: слоти замість патчів UI, дозволи замість доступу до всього. Деяких «функцій як у форках» через плагіни не буде взагалі (розділ 8). Це свідома ціна, яку варто записати в `ARCHITECTURE.md`.

---

## Рекомендація

### Модель дозволів

Таблиця розділу 4.2 плюс правила:

- за замовчуванням нічого;
- перевірка на кожному виклику;
- фонове читання і мережа несумісні;
- для мережевих плагінів — лише `active-message` (аналог `activeTab`);
- надсилання у v1 — лише чернетка;
- сирого MTProto немає ніколи;
- секретні чати, одноразові медіа, приховані акаунти, спонсорські повідомлення й екрани безпеки — поза межею;
- окремий процес без ключів;
- журнал використання дозволів без вмісту.

### Мінімальний API першої версії (ілюстративний WIT)

```wit
package kilogram:plugin@0.1.0;

/// Спільні типи. Ідентифікатори WIT — kebab-case; `list`, `type`, `map` — ключові слова.
interface types {
    /// Peer id Telegram.
    type chat-id = s64;
    type message-id = s32;

    /// Хост повертає помилку замість паніки.
    variant error {
        /// Дозволу немає або його відкликано.
        denied,
        /// Чат поза областю, яку користувач дав плагіну.
        out-of-scope,
        /// Квоту вичерпано; повторити через стільки секунд.
        rate-limited(u32),
        /// Kilogram блокується — плагін зупиняють.
        locked,
        not-found,
        invalid(string),
    }

    enum chat-kind { private, group, channel, bot }

    record chat-info {
        id: chat-id,
        title: string,
        kind: chat-kind,
    }

    enum entity-kind { bold, italic, underline, strike, code, pre, spoiler, link, mention, hashtag, custom-emoji }

    record entity {
        kind: entity-kind,
        offset: u32,
        length: u32,
    }

    /// Секретних, одноразових, спонсорських і сервісних повідомлень тут не буває ніколи.
    record message {
        chat: chat-id,
        id: message-id,
        /// Unix-час, секунди.
        date: s64,
        outgoing: bool,
        sender-name: option<string>,
        text: string,
        entities: list<entity>,
    }
}

/// Лог: лише пам'ять хоста, стирається при блокуванні. Дозвіл не потрібен.
interface log {
    enum level { debug, info, warn, error }
    write: func(level: level, text: string);
}

/// Власне сховище плагіна в kg-store під його ключем, з квотою. Дозвіл: `storage`.
interface storage {
    use types.{error};
    get: func(key: string) -> result<option<list<u8>>, error>;
    put: func(key: string, value: list<u8>) -> result<_, error>;
    remove: func(key: string) -> result<_, error>;
    keys: func(prefix: string) -> result<list<string>, error>;
}

/// Читання в межах дозволів `chats-list` і `messages-read` (selected-chats | all-chats).
interface chats {
    use types.{chat-id, message-id, chat-info, message, error};
    list-chats: func() -> result<list<chat-info>, error>;
    history: func(chat: chat-id, before: option<message-id>, limit: u32) -> result<list<message>, error>;
}

/// Надсилання лише через людину. Дозвіл: `messages-send = draft`.
interface compose {
    use types.{chat-id, error};
    /// Вставити текст у поле вводу; надсилає користувач.
    insert-draft: func(chat: chat-id, text: string) -> result<_, error>;
}

/// HTTPS через хоста лише на домени з маніфесту. Дозвіл: `network`.
/// Хост не дасть цей дозвіл разом із `chats-list` чи фоновим `messages-read`.
interface net {
    use types.{error};
    enum method { get, post, put, patch, delete }
    record request {
        method: method,
        url: string,
        headers: list<tuple<string, string>>,
        body: option<list<u8>>,
    }
    /// Номер запиту; відповідь прийде подією `http` чи `http-failed`.
    start: func(req: request) -> result<u64, error>;
}

/// UI: плагін описує, хост малює у своїх слотах у рамці з іменем плагіна. Дозвіл: `ui:<слот>`.
interface ui {
    use types.{chat-id, message-id, error};

    enum slot { message-menu, chat-header, compose-actions, message-badge, side-panel, settings-page }

    /// Лише вбудовані іконки хоста; довільних зображень і URL немає.
    enum glyph { star, bookmark, translate, tag, bell, search, info, warning, check }

    /// Кольори беруться з токенів поточного дизайну.
    enum tone { normal, muted, accent, danger }

    record button-spec { label: string, action: string, tone: tone }
    record toggle-spec { label: string, action: string, value: bool }
    /// Режиму пароля немає: плагін не може показати поле, схоже на введення пароля.
    record input-spec { label: string, action: string, value: string, max-len: u32 }

    variant node-kind {
        column,
        row,
        text(string),
        badge(string),
        button(button-spec),
        toggle(toggle-spec),
        input(input-spec),
        icon(glyph),
        divider,
    }

    /// WIT не має рекурсивних типів: дерево — плоский список із посиланням на батька.
    record node {
        id: u32,
        parent: option<u32>,
        kind: node-kind,
    }

    add-command: func(slot: slot, id: string, label: string, icon: option<glyph>) -> result<_, error>;
    remove-command: func(id: string) -> result<_, error>;
    /// Вміст `side-panel` чи `settings-page`; хост перевіряє кількість вузлів, глибину й довжину тексту.
    render: func(slot: slot, nodes: list<node>) -> result<_, error>;
    /// Позначка під повідомленням (`message-badge`); `none` — прибрати.
    set-badge: func(chat: chat-id, message: message-id, text: option<string>) -> result<_, error>;
    /// Коротке повідомлення всередині застосунку, не системне сповіщення.
    toast: func(text: string) -> result<_, error>;
}

/// Події від хоста. Доставляються лише поки Kilogram розблоковано.
interface events {
    use types.{chat-id, message};

    record command-invoked {
        command: string,
        chat: option<chat-id>,
        /// Повідомлення, на якому користувач викликав команду. Передається лише цією
        /// дією (аналог `activeTab`) і лише з `messages-read` не нижче `active-message`.
        target: option<message>,
    }

    record ui-action {
        action: string,
        value: option<string>,
    }

    record http-response {
        request: u64,
        status: u16,
        body: list<u8>,
    }

    variant event {
        /// Нове повідомлення в чаті з області фонового `messages-read`.
        message-new(message),
        command(command-invoked),
        ui(ui-action),
        http(http-response),
        http-failed(u64),
    }
}

world plugin {
    import log;
    import storage;
    import chats;
    import compose;
    import net;
    import ui;

    use events.{event};

    /// Один раз після встановлення та після кожного розблокування.
    export init: func() -> result<_, string>;
    /// Одна подія; час обмежено epoch-дедлайном хоста.
    export handle: func(e: event);
}
```

Примітки до WIT:

- Світ імпортує всі інтерфейси. Хост лінкує їх завжди, а без дозволу повертає `error::denied`. Для нативних компонентів імпорти додатково звіряються з маніфестом при встановленні.
- Еволюція — нові функції з `@since(version = 0.1.x)` і `@unstable(feature = …)` ([Feature Gates у WIT.md](https://github.com/WebAssembly/component-model/blob/main/design/mvp/WIT.md)). Мажорні версії світу хост тримає паралельно, як Zed (`since_vX`).
- У v1 без `async func`, `stream` і `future`: WASI 0.3 з нативним async вийшов 11.06.2026, у `wasmtime` увімкнений з 46 ([roadmap](https://wasi.dev/roadmap)), але component-model-async дав частину адвізорі 2026 року. Мережа влаштована як «запит → подія», і це працює з будь-яким рушієм.
- `messages-send: confirm`, `telegram-api` (лише читання) і `background` — у v2, після досвіду з v1.

JS-плагін для цього світу — лише ілюстрація; форма прив'язок залежить від рантайму:

```js
// main.js
export function init() {
  kilogram.ui.addCommand("message-menu", "mark", "Позначити", "star");
}

export function handle(e) {
  if (e.tag === "command" && e.val.command === "mark" && e.val.target) {
    const m = e.val.target;
    kilogram.ui.setBadge(m.chat, m.id, "★");
  }
}
```

### JS-рушій

**QuickJS-NG через `rquickjs` у власному компоненті-рантаймі** (`kg-js-runtime.wasm`):

- експортує світ `kilogram:plugin`, завантажує текст плагіна при інстанціюванні;
- знімок `wasmtime-wizer` для швидкого старту;
- `eval` вимкнено, байткод ззовні не приймається;
- один `Store` на плагін;
- рантайм входить у підписаний застосунок і збирається відтворювано.

Міст WIT↔JS — за зразком `componentize-qjs` (`wit-dylib`) чи Javy (крейт `javy`); вибір — у спайку. Нативні WASM-компоненти (Rust тощо) — той самий світ, для важких задач.

Відкладено: StarlingMonkey/ComponentizeJS (розмір, experimental), Boa (0.x, без замірів). Повернутися, якщо QuickJS-NG перестане підтримуватись чи продуктивності забракне (тоді — StarlingMonkey з AOT).

### Місце у фазах

1. **Фаза 1 (фундамент безпеки)** — нічого з плагінів, але `kg-store` одразу підтримує простори імен із власним ключем (для плагінів і для дизайнів).
2. **Під час ядра, з першою Android-збіркою — спайк рантайму**. Що робимо:
   - `wasmtime` LTS 48 під `aarch64-linux-android`, Cranelift і Pulley;
   - компонент на QuickJS-NG;
   - сервіс з `isolatedProcess`.

   Що міряємо: розмір APK, час компіляції, холодний старт, затримку виклику через Binder, стабільність (async, кілька потоків), 16 КБ сторінки. Це Tier 3: якщо спайк провалиться, рішення треба переглянути до того, як на нього спиратися.
3. **Архітектура з самого початку**: усі можливості ядра — через API `kg-core` у вигляді повідомлень, слоти в UI-оболонці як поняття. Тоді хост плагінів пізніше додається без переробки.
4. **Сама система плагінів (`kg-plugin`, процес хоста, v1 API)** — після формату дизайну: спільний декларативний словник UI, валідатор, слоти й екрани, закриті для змін. Також після готовності першої платформи (Linux) і стабілізації API ядра: API плагінів — публічний контракт, який дорого змінювати. На Android — після того, як там готові дзвінки й секретні чати.
5. **Пізніше:** каталог із підписом рецензентів, `confirm`-надсилання, `telegram-api` лише на читання, `background`.

---

## Питання до власника

**1. Хто пише плагіни?**

| Варіант | Компроміси |
|---|---|
| (а) Лише ти: плагіни вбудовані в збірку, як у Vencord | найбезпечніше; але це не «користувацькі скрипти» і не «навайбкодити» |
| (б) Ти й довірені автори через каталог із рев'ю | потрібні рецензенти й інфраструктура підпису; повільно для нових авторів |
| **(в) Будь-хто — рекомендовано** | у межах моделі дозволів, у пісочниці в окремому процесі, з підписом автора; з першого дня потрібні окремий процес і заборона небезпечних комбінацій |

**2. Звідки встановлюються?**

| Варіант | Компроміси |
|---|---|
| **(а) Лише локальний файл — рекомендовано для v1** | найменше поверхні; поширення незручне |
| (б) + файл із чату Telegram в один дотик | зручно, але це канал соціальної інженерії («постав цей плагін»); якщо робити, то лише через той самий екран перевірки, без «одного дотику» |
| (в) + каталог Kilogram із другим підписом | рекомендовано пізніше; потрібні рев'ю й ключі |
| (г) + будь-які канали чи репозиторії з автооновленням, як в exteraGram | не рекомендовано: захоплення каналу автора = RCE; так крадуть сесії |

**3. Чи можна плагіну мережу і на яких умовах?**

| Варіант | Компроміси |
|---|---|
| (а) Ніколи у v1 | найпростіше; без перекладу, інтеграцій, вебхуків |
| **(б) Лише на домени з маніфесту, лише через хоста, з журналом і несумісно з фоновим читанням — рекомендовано** | плагін із мережею бачить лише повідомлення, які користувач передав дією; переклад за дією можливий, автоматичний — ні |
| (в) Будь-яка мережа з позначкою «Небезпечно» | готовий канал витоку; суперечить пріоритету №1 |

**4. Чи може плагін надсилати від імені користувача без підтвердження кожного повідомлення (автоматизація)?**

| Варіант | Компроміси |
|---|---|
| **(а) Ні: лише чернетка, яку надсилає людина — рекомендовано для v1** | автовідповідачів немає; ризик для `api_id` (§1.4) мінімальний |
| (б) Постійна згода для обраних чатів із лімітом частоти й журналом | зручно, але це дії «без відома» в розумінні §1.4 при зловживанні, плюс канал витоку для плагінів із читанням; якщо колись — лише в чати з області читання і без мережі |

---

## Джерела

**wasmtime**
- [Stability tiers](https://docs.wasmtime.dev/stability-tiers.html) · [Release process](https://docs.wasmtime.dev/stability-release.html) · [Pulley](https://docs.wasmtime.dev/examples-pulley.html) · [Interrupting Wasm](https://docs.wasmtime.dev/examples-interrupting-wasm.html) · [Minimal embedding](https://docs.wasmtime.dev/examples-minimal.html) · [Security](https://docs.wasmtime.dev/security.html)
- Релізи: [v51.0.1](https://github.com/bytecodealliance/wasmtime/releases/tag/v51.0.1) · [v52.0.0-rc.1](https://github.com/bytecodealliance/wasmtime/releases/tag/v52.0.0-rc.1) · [v45.0.0](https://github.com/bytecodealliance/wasmtime/releases/tag/v45.0.0)
- Issue і PR: [#12778](https://github.com/bytecodealliance/wasmtime/issues/12778) · [#11295](https://github.com/bytecodealliance/wasmtime/issues/11295) · [PR #13118](https://github.com/bytecodealliance/wasmtime/pull/13118) · [#10757](https://github.com/bytecodealliance/wasmtime/issues/10757) · [#14496](https://github.com/bytecodealliance/wasmtime/issues/14496) · [#12691](https://github.com/bytecodealliance/wasmtime/issues/12691) · [#12220](https://github.com/bytecodealliance/wasmtime/issues/12220) · [PR #12246](https://github.com/bytecodealliance/wasmtime/pull/12246) · [#13403](https://github.com/bytecodealliance/wasmtime/issues/13403)
- API: [`Config::epoch_interruption`](https://docs.rs/wasmtime/latest/wasmtime/struct.Config.html#method.epoch_interruption) · [`Config::consume_fuel`](https://docs.rs/wasmtime/latest/wasmtime/struct.Config.html#method.consume_fuel) · [`ResourceLimiter`](https://docs.rs/wasmtime/latest/wasmtime/trait.ResourceLimiter.html) · [`StoreLimitsBuilder`](https://docs.rs/wasmtime/latest/wasmtime/struct.StoreLimitsBuilder.html) · [`Store`](https://docs.rs/wasmtime/latest/wasmtime/struct.Store.html)
- Адвізорі: [усі](https://github.com/bytecodealliance/wasmtime/security/advisories) · [GHSA-jhxm-h53p-jm7w](https://github.com/bytecodealliance/wasmtime/security/advisories/GHSA-jhxm-h53p-jm7w) · [GHSA-mghf-wjfp-p5xm](https://github.com/bytecodealliance/wasmtime/security/advisories/GHSA-mghf-wjfp-p5xm) · [GHSA-32h6-97mm-8q3c](https://github.com/bytecodealliance/wasmtime/security/advisories/GHSA-32h6-97mm-8q3c) · [GHSA-xx5w-cvp6-jv83](https://github.com/bytecodealliance/wasmtime/security/advisories/GHSA-xx5w-cvp6-jv83) · [GHSA-897f-g5gm-fmxm](https://github.com/bytecodealliance/wasmtime/security/advisories/GHSA-897f-g5gm-fmxm) · [GHSA-grwg-pjfq-cww7](https://github.com/bytecodealliance/wasmtime/security/advisories/GHSA-grwg-pjfq-cww7) · [GHSA-wpp4-fx5c-2pjv](https://github.com/bytecodealliance/wasmtime/security/advisories/GHSA-wpp4-fx5c-2pjv) · [GHSA-pv4f-cfmc-gph7](https://github.com/bytecodealliance/wasmtime/security/advisories/GHSA-pv4f-cfmc-gph7) · [GHSA-fc7q-w4mv-833p](https://github.com/bytecodealliance/wasmtime/security/advisories/GHSA-fc7q-w4mv-833p) · [GHSA-j366-h8gg-77pm](https://github.com/bytecodealliance/wasmtime/security/advisories/GHSA-j366-h8gg-77pm)
- Крейт [`wasmtime-wizer`](https://crates.io/crates/wasmtime-wizer)

**Component model і WASI**
- [WIT.md](https://github.com/WebAssembly/component-model/blob/main/design/mvp/WIT.md) · [WASI roadmap](https://wasi.dev/roadmap)

**JS-рушії**
- [Javy](https://github.com/bytecodealliance/javy) · [Javy: exports](https://github.com/bytecodealliance/javy/blob/main/docs/docs-using-exports.md) · [Javy: dynamic linking](https://github.com/bytecodealliance/javy/blob/main/docs/docs-using-dynamic-linking.md)
- [QuickJS-NG](https://github.com/quickjs-ng/quickjs) · [v0.18.0](https://github.com/quickjs-ng/quickjs/releases/tag/v0.18.0) · [SECURITY.md](https://github.com/quickjs-ng/quickjs/blob/master/SECURITY.md) · [quickjs.h](https://github.com/quickjs-ng/quickjs/blob/master/quickjs.h)
- [rquickjs](https://github.com/DelSkayn/rquickjs) · [componentize-qjs](https://github.com/andreiltd/componentize-qjs)
- [ComponentizeJS](https://github.com/bytecodealliance/ComponentizeJS) · [StarlingMonkey](https://github.com/bytecodealliance/StarlingMonkey)
- [Boa v0.22](https://github.com/boa-dev/boa/releases/tag/v0.22)
- [weval (C. Fallin, 28.08.2024)](https://cfallin.org/blog/2024/08/28/weval/) · [Making JavaScript run fast on WebAssembly (2021)](https://bytecodealliance.org/articles/making-javascript-run-fast-on-webassembly)
- [Shopify: optimize instruction counts](https://shopify.dev/docs/apps/build/functions/optimize-instruction-counts)

**Android**
- [Android 10 behavior changes (W^X)](https://developer.android.com/about/versions/10/behavior-changes-10)
- SELinux: [`private/app.te`](https://android.googlesource.com/platform/system/sepolicy/+/refs/heads/main/private/app.te) · [`private/isolated_app.te`](https://android.googlesource.com/platform/system/sepolicy/+/refs/heads/main/private/isolated_app.te)
- [Google Play: Device and Network Abuse](https://support.google.com/googleplay/android-developer/answer/16273414)

**Vencord і BetterDiscord**
- Vencord: [custom plugins](https://docs.vencord.dev/installing/custom-plugins/) · [репозиторій](https://github.com/Vendicated/Vencord) · [#2085](https://github.com/Vendicated/Vencord/issues/2085) · [#3310](https://github.com/Vendicated/Vencord/issues/3310) · [#3478](https://github.com/Vendicated/Vencord/issues/3478)
- BetterDiscord: [guidelines](https://docs.betterdiscord.app/plugins/publishing/guidelines) · [structure](https://docs.betterdiscord.app/plugins/introduction/structure) · [#1388](https://github.com/BetterDiscord/BetterDiscord/issues/1388) · [#670](https://github.com/BetterDiscord/BetterDiscord/issues/670) · [#1392](https://github.com/BetterDiscord/BetterDiscord/issues/1392)
- [moom825/Better-pwn](https://github.com/moom825/Better-pwn)

**Форки Telegram**
- exteraGram: [документація плагінів](https://plugins.exteragram.app/docs) · [Xposed hooking](https://plugins.exteragram.app/docs/xposed-hooking) · [Plugin repositories](https://plugins.exteragram.app/docs/plugin-repositories) · [PIP](https://plugins.exteragram.app/docs/pip) · [Setup](https://plugins.exteragram.app/docs/setup)
- [«exteraRCE» (teletype)](https://teletype.in/@shwinri/exteraRCE) · [MAL-2026-18633 (OSV)](https://osv.dev/vulnerability/MAL-2026-18633) · [AyuGram4A](https://github.com/AyuGram/AyuGram4A)

**Розширення браузерів**
- Chrome: [declare permissions](https://developer.chrome.com/docs/extensions/develop/concepts/declare-permissions) · [permission warnings](https://developer.chrome.com/docs/extensions/develop/concepts/permission-warnings) · [permissions API](https://developer.chrome.com/docs/extensions/reference/api/permissions) · [permissions list](https://developer.chrome.com/docs/extensions/reference/permissions-list)
- [MDN: host_permissions](https://developer.mozilla.org/en-US/docs/Mozilla/Add-ons/WebExtensions/manifest.json/host_permissions)
- [TechCrunch: Cyberhaven (27.12.2024)](https://techcrunch.com/2024/12/27/cyberhaven-says-it-was-hacked-to-publish-a-malicious-update-to-its-chrome-extension/) · [Socket: 108 Chrome extensions (13.04.2026)](https://socket.dev/blog/108-chrome-ext-linked-to-data-exfil-session-theft-shared-c2)

**Zed**
- [Capabilities](https://zed.dev/docs/extensions/capabilities) · [Developing extensions](https://zed.dev/docs/extensions/developing-extensions) · [`default.json`](https://github.com/zed-industries/zed/blob/main/assets/settings/default.json) · [`extension.wit` (since_v0.8.0)](https://github.com/zed-industries/zed/blob/main/crates/extension_api/wit/since_v0.8.0/extension.wit) · [zed-industries/extensions](https://github.com/zed-industries/extensions)

**Flutter**
- [rfw на pub.dev](https://pub.dev/packages/rfw) · [README rfw](https://github.com/flutter/packages/blob/main/packages/rfw/README.md)

**Telegram**
- [API Terms of Service](https://core.telegram.org/api/terms) · [Sponsored messages](https://core.telegram.org/api/sponsored-messages)
