# R1 — ядро протоколу й дзвінки

- **Дата перевірки:** 09/12/2026
- **Блок:** R1 фази 0 (див. [`docs/phase-0-brief.md`](../phase-0-brief.md), розділ «2. Дослідження»)
- **Метод:** код читано з клонів у тимчасовій теці (нічого не запускалося): grammers (Codeberg, `11e13a98`, 26.11.2026), tgcalls (`development` `690e8150`, 26.11.2026; `calls-engine` `1559f6d0` — версія, на яку вказує Telegram Desktop), ntgcalls (`master` `3e2f302a`, `dev` `91767924`), Telegram Android (`4a0740dc`, 13.4.6 від 08.12.2026, sparse-клон каталогу voip). Решта — офіційна документація core.telegram.org і developer.android.com, AOSP sepolicy, crates.io, GitHub/Codeberg API.

**Питання блоку.** Чи потрапляє хоч один байт на диск у відкритому вигляді з grammers і з рушія дзвінків. Стан grammers і що доведеться дописати. Що перевірити в `grammers-crypto` і авторизації. TDLib як референс і запасні реалізації MTProto на Rust. Обсяг роботи над секретними чатами. Дзвінки: `tgcalls` чи `ntgcalls`, окремий процес, платформи, сигналізація, оцінка. Пуші на Android. Версії протоколу дзвінків для CI і для діагностики в клієнті.

---

## 1. Коротко

1. **grammers сам пише на диск лише у двох місцях, і обидва вимикаються фічами Cargo:** `SqliteSession` (фіча `sqlite-storage` у `grammers-session`, яка зберігає `auth_key` відкритим текстом) і `Client::download_media`/`upload_file` (фіча `fs` у `grammers-client`, увімкнена за замовчуванням). Тимчасових файлів, кешу на диску чи файлових логів немає. Сховище сесії підміняється: трейт `grammers_session::Session` реалізуємо поверх свого `kg-store`. **Але** через `tracing` може витекти вміст повідомлень: `trace!(?updates)` і навіть `warn!("{:#?}", updates)`. До того ж `DcOption` і `SessionData` виводять `auth_key` через `derive(Debug)`, а `zeroize` у grammers немає ніде. Усе це правимо у форку.
2. **`tgcalls` пише файли лише тоді, коли хост передає йому шляхи** (`Config::logPath`, `statsLogPath`). Порожні рядки дають нуль файлів. Офіційні клієнти ці шляхи передають, і Android додатково пише `voip_persistent_state.json`: це антиприклад, його не повторюємо. **Прихований канал** — WebRTC на Android. Конструктори `tgcalls` безумовно викликають `LogToDebug(LS_INFO)`, а `rtc_base/logging.cc` на Android пише в logcat незалежно від `SetLogToStderr(false)`. Це не диск, але витік через ОС. Його треба вимкнути на рівні збірки чи патча.
3. **grammers живий, але це по суті одна людина, і внесків від ШІ він не приймає.** Репозиторій на GitHub заархівовано (останній push 10.02.2026), на Codeberg 157 комітів за 2026 рік, релізи 0.9–0.12 на crates.io, остання 0.12.0 від 08.11.2026. Шар TL — 234, тоді як Telegram Desktop уже на 237, а TDLib на 236. Ліцензія MIT/Apache-2.0. Усі коміти в Codeberg записує Lonami. Шаблон PR прямо забороняє «AI-assisted or AI-written code». Наш пайплайн на Claude Code не зможе нічого злити назад, тож **свій форк — одразу, назавжди**.
4. **У grammers бракує частини обов'язкових перевірок MTProto:** парності й дублікатів `msg_id` (захисту від replay), довжини padding 12..1024, кратності довжини 4. Немає PFS (тимчасових ключів через `auth.bindTempAuthKey`). Немає `zeroize`. Є паніки на даних сервера. Для SRP 2FA як `a` береться серверний `secure_random` без власної ентропії (документація це допускає, але для Kilogram це слабко). Перевірки DH при створенні `auth_key` зроблені добре.
5. **Чого в grammers немає:** секретних чатів (схема API є, але протоколу немає), сигналізації дзвінків (лише сирі типи TL), локального кешу чатів і повідомлень, PFS, QR-входу у високорівневому API, MTProxy. Оновлення з відновленням пропусків є (`message_box`: `getDifference`, `getChannelDifference`, `qts` для секретних чатів), але у 2026 році там було багато багів, і два з них досі відкриті ([#29](https://codeberg.org/Lonami/grammers/issues/29), [#32](https://codeberg.org/Lonami/grammers/issues/32)).
6. **Рушій дзвінків — `tgcalls`, а не `ntgcalls`.** `ntgcalls` має C API і Rust-крейт, але:
   - вимикає ехоподавлення, шумозаглушення й автопідсилення (AEC/NS/AGC): він зроблений для ботів-стримерів;
   - не вміє 11.0.0 — версію, яка в продакшні за замовчуванням;
   - ігнорує серверні `custom_parameters` (`network_use_mtproto` та ін.), хоча якщо такий прапорець є лише в одного з учасників, дзвінок падає;
   - його Rust-крейт качає готові статичні бібліотеки з GitHub і не підтримує Android.

   `tgcalls` — той самий код, що в офіційних клієнтах. Ціна: C API немає, окремої системи збірки немає, тож хост рушія на C++ і збірку пишемо самі.
7. **Версію протоколу дзвінка обирає сервер.** Клієнт віддає список у `phoneCallProtocol.library_versions`, сервер зводить списки обох сторін і повертає один. За замовчуванням у продакшні це 11.0.0, а 13.0.0, 14.0.0 і 18/19 крутяться в A/B-гілках. CI має стежити за наборами `Register<…>` у трьох офіційних клієнтах і за списком ключів `custom_parameters`, а не за одним номером.
8. **`isolatedProcess` на Android може читати й писати TCP/UDP-сокети, передані через IPC, але не може їх створювати** (AOSP sepolicy). Аудіо, камери, MediaCodec і GPU він теж не отримує: знайти дозволено лише `activity`, `display` і `webviewupdate`. Відкривати файли даних застосунку він не може взагалі. Отже, в ізольованому варіанті рушій гарантовано не пише на диск, але введення-виведення медіа живе в батьківському процесі, кадри ходять через спільну пам'ять, а відео кодується й декодується програмно.
9. **Пуші.** У FCM вміст шифрується ключем `secret` з `account.registerDevice` за MTProto 2.0, тож Google бачить лише метадані. Без Google документація пропонує `token_type = 4` (Simple Push, «can also be used by» UnifiedPush). Сервер шле тоді лише сигнал «забери оновлення», без вмісту. Робочої реалізації в жодному клієнті я не знайшов, тож це **не перевірено**.
10. **Розрізнити «несумісну версію» і «погану мережу» можна** за помилками RPC (`CALL_PROTOCOL_COMPAT_LAYER_INVALID`, `CALL_PROTOCOL_LAYER_INVALID`, `PARTICIPANT_VERSION_OUTDATED`), за версією, яку обрав сервер (поза нашим реєстром — однозначно несумісність), і за лічильниками самого рушія. У сучасних рушіях `tgcalls` метод `getLastError()` завжди повертає порожній рядок, тож `ERROR_INCOMPATIBLE` більше не приходить.
11. **Оцінка обсягу (припущення — у розділі 11.2):** дзвінки додають до фази ядра приблизно **27–48 людино-тижнів**; перший робочий 1:1 на Linux без пісочниці — 10–16. Секретні чати — 6–10, форк і зміцнення grammers — 4–7, локальний кеш — 8–14.
12. **Рішення власника нічого не ламає.** Але три пункти суттєво дорожчі, ніж закладено в брифі: свій форк grammers без можливості злити зміни назад, вибір `tgcalls` (потрібні свої хост і збірка) та ізоляція на Android (проксі сокетів і медіа, програмні кодеки).

---

## 2. Головне питання: чи потрапляє щось на диск у відкритому вигляді

### 2.1. grammers

| Компонент | Що й куди пише | Коли | Як вимкнути | Де в коді |
|---|---|---|---|---|
| `grammers-session` → `SqliteSession` | Файл SQLite (бібліотека `libsql`) з таблицями `dc_home`, `dc_option` (зокрема **`auth_key` відкритим текстом**), `peer_info` (`access_hash` співрозмовників), `update_state`, `channel_state`. SQLite за замовчуванням ще й пише журнал відкату | `SqliteSession::open(path)` | Фіча `sqlite-storage` (за замовчуванням увімкнена саме в `grammers-session`). `grammers-client` і `grammers-mtsender` тягнуть `grammers-session` з `default-features = false` | [`grammers-session/Cargo.toml`](https://codeberg.org/Lonami/grammers/src/commit/11e13a989a754f9cf01a798480a2e20ce9e5b1fd/grammers-session/Cargo.toml), [`storages/sqlite.rs`](https://codeberg.org/Lonami/grammers/src/commit/11e13a989a754f9cf01a798480a2e20ce9e5b1fd/grammers-session/src/storages/sqlite.rs) |
| `grammers-client` → `download_media` | `tokio::fs::File::create(path)`, для великих файлів ще й `set_len(size)` (паралельне завантаження) — **відкритий файл на диску** | Лише при виклику | Фіча `fs` (за замовчуванням увімкнена). Без неї є `iter_download`: шматки по `MAX_CHUNK_SIZE` у пам'ять | [`client/files.rs`](https://codeberg.org/Lonami/grammers/src/commit/11e13a989a754f9cf01a798480a2e20ce9e5b1fd/grammers-client/src/client/files.rs) (рядки 211–300) |
| `grammers-client` → `upload_file(path)` | Лише читає | Лише при виклику | Без `fs` лишається `upload_stream(AsyncRead)` | там само, рядки 390, 500 |
| `tracing` (усі крейти) | Файлів не пише: куди йдуть події, вирішує subscriber застосунку. **Але:** `trace!(?updates, "processing updates")` і `trace!(?difference, …)` виводять повні оновлення з текстами; `warn!("{:#?}", updates)` на рівні WARN робить те саме, коли не знаходить щойно надіслане повідомлення; `debug!(error = ?…)` — помилки RPC | Залежно від рівня логування | У форку: прибрати чи замаскувати; `tracing` з `release_max_level_*`; subscriber без файлів | [`message_box/mod.rs:397`](https://codeberg.org/Lonami/grammers/src/commit/11e13a989a754f9cf01a798480a2e20ce9e5b1fd/grammers-session/src/message_box/mod.rs), [`client/messages.rs:684`](https://codeberg.org/Lonami/grammers/src/commit/11e13a989a754f9cf01a798480a2e20ce9e5b1fd/grammers-client/src/client/messages.rs) |
| `Debug` для ключів | `AuthKey` у `Debug` показує лише `key_id` (добре). Проте `DcOption` і `SessionData` мають `#[derive(Debug)]` над полем `auth_key: Option<[u8; 256]>`, тож будь-який `{:?}` у нашому коді виведе ключ | — | У форку: свій `Debug`, тип секрету без `Debug`/`Display` (інваріант 3) | [`grammers-session/src/types.rs:19-45`](https://codeberg.org/Lonami/grammers/src/commit/11e13a989a754f9cf01a798480a2e20ce9e5b1fd/grammers-session/src/types.rs) |
| `println!` під час генерації `auth_key` | Друкує `auth_key` у hex | Лише якщо `const TRACE_AUTH_GEN: bool = true`. Зараз `false`, тож це мертвий код | Залишити `false`; у CI — grep як контрольну пастку | [`authentication.rs:47`](https://codeberg.org/Lonami/grammers/src/commit/11e13a989a754f9cf01a798480a2e20ce9e5b1fd/grammers-mtproto/src/authentication.rs) |

Що ще перевірено пошуком: `tempfile`, `temp_dir`, `create_dir`, `OpenOptions`, `fs::write` і `mmap` у неекзамплевому коді grammers не трапляються; `File::create` є лише в `build.rs` крейта `grammers-tl-types` (генерація під час збірки) і в `files.rs`. `os_info` і `locate-locale` лише читають дані ОС для `initConnection`. `hickory-resolver` (фіча `proxy`) лише читає налаштування DNS.

**Підміна сховища сесії.** Трейт ([`session.rs`](https://codeberg.org/Lonami/grammers/src/commit/11e13a989a754f9cf01a798480a2e20ce9e5b1fd/grammers-session/src/session.rs)) — `pub trait Session: Send + Sync + 'static { type Error: Send; … }` з методами:
- `home_dc_id`, `set_home_dc_id`;
- `dc_option`, `set_dc_option` (саме тут живе `auth_key`);
- `peer`, `peer_ref`, `cache_peer`, `cache_peers`;
- `updates_state`, `set_update_state`.

Готові реалізації — `MemorySession` і `ErasedSession`. Наша реалізація `KgSession` тримає все в пам'яті, а пише через `kg-store` (SQLCipher і AEAD). У режимі «онлайн при блокуванні» база закрита. Тоді `set_update_state` і `cache_peer` лише оновлюють стан у пам'яті й нічого не пишуть, а при розблокуванні стан скидається в сховище (інакше — добирається через `updates.getDifference`, див. R3). Синхронні `home_dc_id` і `dc_option` викликаються на кожен запит, тому мають працювати з пам'яті.

**Висновок для grammers:** якщо підключати його з `default-features = false` (без `fs` і без `sqlite-storage`), підставити свій `Session`, прибрати логування вмісту й `Debug` ключів, **grammers сам не записує на диск жодного байта**. Залишаються наші власні записи, і всі вони йдуть через `kg-store` (інваріант 1).

### 2.2. Рушій дзвінків: `tgcalls` і WebRTC

| Джерело | Що пише | Коли | Як вимкнути | Де |
|---|---|---|---|---|
| `LogSinkImpl` | `std::ofstream` у `Config::logPath` — повний лог WebRTC: IP-адреси, кандидати ICE, теги реле | Якщо `logPath` непорожній | Передавати порожній `FilePath` | [`tgcalls/LogSinkImpl.cpp`](https://github.com/TelegramMessenger/tgcalls/blob/690e8150f36ce6d7144cc11aa12217a31f1f3e5d/tgcalls/LogSinkImpl.cpp), [`v2/InstanceV2ReferenceImpl.cpp:2458-2466`](https://github.com/TelegramMessenger/tgcalls/blob/690e8150f36ce6d7144cc11aa12217a31f1f3e5d/tgcalls/v2/InstanceV2ReferenceImpl.cpp) |
| Журнал статистики | `std::ofstream` у `Config::statsLogPath`: JSON із мережею і бітрейтом після `stop()` | Якщо `statsLogPath` непорожній | Порожній шлях | там само, рядки 2303–2309; так само в `InstanceV2Impl`, `InstanceV2CompatImpl`, `v2wasm/CallCoreHost`, `group/GroupInstanceCustomImpl` |
| `PersistentState` | Файлів не пише: віддає байти хосту у `FinalState` | — | Тримати в пам'яті або не зберігати | [`Instance.h`](https://github.com/TelegramMessenger/tgcalls/blob/690e8150f36ce6d7144cc11aa12217a31f1f3e5d/tgcalls/Instance.h) |
| WebRTC `LogMessage::OutputToDebug` | **Android: `__android_log_print`, тобто logcat, на кожне повідомлення з рівнем ≥ `g_dbg_sev`.** Windows: `OutputDebugStringA` лише в debug-збірках (`RTC_DLOG_IS_ON`). stderr вимкнено через `SetLogToStderr(false)` | Завжди: конструктори всіх рушіїв `tgcalls` безумовно викликають `LogToDebug(LS_INFO)` | Збирати WebRTC з `rtc_disable_logging` або патчити виклик `LogToDebug` у `tgcalls`. Чи збереться `tg_owt` та збірка для Android з `rtc_disable_logging` — **не перевірено** | [`tg_owt/src/rtc_base/logging.cc`](https://github.com/desktop-app/tg_owt/blob/master/src/rtc_base/logging.cc), функція `OutputToDebug` |
| Інші файлові механізми WebRTC (AEC dump, RTC event log, `FileRotatingLogSink`) | Пишуть лише за явним викликом API | `tgcalls` їх не викликає (пошук `AecDump`, `StartRtcEventLog`, `FileRotatingLogSink` нічого не дав) | — | — |
| `CallPlayoutRecorder` | Налагоджувальний запис звуку | Лише на iOS | Нас не стосується | `tgcalls/platform/darwin/iOS/` |

**Офіційні клієнти пишуть на диск — це антиприклад, а не шаблон:**
- Telegram Android ([`VoIPService.java:3719-3725`](https://github.com/DrKLO/Telegram/blob/4a0740dc2a41e53bbb563eee9dafdcf3999bb8d7/TMessagesProj/src/main/java/org/telegram/messenger/voip/VoIPService.java)) передає `logFilePath` і `statsLogFilePath` для кожного дзвінка і зберігає `voip_persistent_state.json` у `getCacheDir()`. За прапорцем `need_debug` від сервера він вивантажує лог через `phone.saveCallDebug` (`VoIPDebugToSend.java`).
- Telegram Desktop ([`calls_call.cpp:1274-1286`](https://github.com/telegramdesktop/tdesktop/blob/dev/Telegram/SourceFiles/calls/calls_call.cpp)) пише `DebugLogs/last_call_log.txt` лише при ввімкненому налагоджувальному логуванні.
- Telegram iOS ([`OngoingCallContext.swift`](https://github.com/TelegramMessenger/Telegram-iOS/blob/master/submodules/TelegramVoip/Sources/OngoingCallContext.swift)) пише логи в `callLogsPath`.

**`ntgcalls`** файлів не пише, крім `audio_file_writer.cpp` — і то лише коли хост явно просить записувати звук у файл. Логи йдуть колбеком до хоста. Але і `ntgcalls` викликає `LogToDebug(LS_VERBOSE/LS_INFO)`, тож на Android виходить той самий logcat. На рівні `LS_VERBOSE` він ще й друкує `peer_tag` реле як «password» ([`p2p/rtc_server.cpp`](https://github.com/pytgcalls/ntgcalls/blob/3e2f302a0ecfb909f7471477e2ec85f062ec7640/ntgcalls/src/p2p/rtc_server.cpp)).

### 2.3. Канали ОС, через які дзвінок потрапляє на диск

Деталі — у R3; тут лише те, що стосується протоколу й дзвінків.

- **Core dump чи tombstone процесу рушія.** У дампі опиняться ключ дзвінка й декодований звук. На Linux у процесі рушія: `prctl(PR_SET_DUMPABLE, 0)` і `RLIMIT_CORE = 0`. На Windows: виключити процес зі звітів Windows Error Reporting (`WerAddExcludedApplication`) — **як саме це працює на практиці, не перевірено**. На Android tombstone пише debuggerd (у `/data/tombstones`, без root недоступні). Повністю цього не вимкнути; можна лише перехопити сигнали власним обробником. Це **не перевірено**, рішення за R3.
- **Системний журнал дзвінків Android.** Через Core-Telecom дзвінки VoIP потрапляють у системний `CallLog` лише тоді, коли застосунок реєструє `TelecomManager.ACTION_CALL_BACK`. Окремому дзвінку можна поставити `isLogExcluded = true` ([документація](https://developer.android.com/develop/connectivity/telecom/call-log-integration)). Kilogram цей фільтр не реєструє і всім дзвінкам ставить `isLogExcluded = true`.
- **Сповіщення й Telecom.** `CallAttributesCompat.displayName` і `address` бачать системний UI, Bluetooth-гарнітури й Android Auto. Поки Kilogram заблоковано, туди йде «Вхідний дзвінок» і адреса без ID.
- **logcat.** Див. 2.2. Це RAM-буфер logd, але він потрапляє в bugreport і за ввімкненого `logpersist` зберігається на диск. Ізольований процес теж може писати в logd: правило «Inherit logd write socket» у sepolicy.

---

## 3. grammers: стан проєкту

### 3.1. Активність, релізи, люди, ліцензія

- **GitHub** [`Lonami/grammers`](https://github.com/Lonami/grammers): `archived: true`, останній push 10.02.2026. Припущення з брифу підтверджено.
- **Codeberg** [`Lonami/grammers`](https://codeberg.org/Lonami/grammers): створено 10.02.2026; 77 зірок, 30 форків, 4 відкриті issue, 0 відкритих PR; останній коміт 26.11.2026 (`Set TCP_NODELAY…`). За 2026 рік — 157 комітів, з них 105 від Lonami Exo. Від 10.02.2026 — 19 різних авторів, але **всі 125 комітів записав (committer) Lonami**, тобто bus factor = 1. Скільки людей мають право злиття, через API Codeberg не видно (потрібен токен): **не перевірено**.
- **Релізи** — лише на crates.io (на Codeberg `release_counter: 0`): [`grammers-client`](https://crates.io/crates/grammers-client) 0.9.0 (21.02.2026), 0.10.0 (02.07), 0.11.0 (15.10), 0.12.0 (08.11). За останні 90 днів крейт завантажили близько 165 тис. разів.
- **Шар TL:** у `grammers-tl-types/tl/api.tl` — `LAYER 234` (коміт «Update to layer 234» від 24.11.2026). Для порівняння: Telegram Desktop — 237 ([коміт від 07.12.2026](https://github.com/telegramdesktop/tdesktop/commits/dev/Telegram/SourceFiles/mtproto/scheme/api.tl)), TDLib — 236 ([17.11.2026](https://github.com/tdlib/td/commits/master/td/generate/scheme/telegram_api.tl)), публічна сторінка [core.telegram.org/api/layers](https://core.telegram.org/api/layers) — лише 225. grammers відстає на 2–3 шари, тобто на 2–4 тижні.
- **Ліцензія:** `MIT OR Apache-2.0` (`LICENSE-MIT`, `LICENSE-APACHE`, поле `license` у кожному `Cargo.toml`).
- **Аудит:** README прямо каже: «As far as I know, this code has not been audited… I strongly encourage you to review at least `grammers-crypto` and the authentication part of `grammers-mtproto`». Підтверджено.
- **Політика щодо ШІ** ([`.forgejo/pull_request_template.md`](https://codeberg.org/Lonami/grammers/src/commit/11e13a989a754f9cf01a798480a2e20ce9e5b1fd/.forgejo/pull_request_template.md), README, розділ «Contribution»): «Code and PR description must be entirely human-written. DO NOT submit any AI-assisted or AI-written code or text.» Наш процес побудований на Claude Code, тож **жодна наша зміна не потрапить в upstream**.

### 3.2. Що вміє

- **MTProto 2.0:** транспорти abridged, intermediate, full і obfuscated; генерація `auth_key` з RSA_PAD і перевірками DH; солі (`future_salts`, `bad_server_salt`); контейнери; ACK; `gzip_packed`; повтор після `FLOOD_WAIT` (`AutoSleep`); кілька DC (`invoke_in_dc`). Проксі SOCKS5 — за фічею `proxy`. MTProxy (секрети, fake-TLS) — **немає**.
- **Вхід:** код через `request_login_code` і `sign_in`, 2FA через `check_password` (SRP), бот-токен. QR-вхід (`auth.exportLoginToken`) і реєстрації нового акаунта у високорівневому API **немає**, але їх можна викликати сирим TL.
- **Оновлення:** `message_box` ([`grammers-session/src/message_box/`](https://codeberg.org/Lonami/grammers/src/commit/11e13a989a754f9cf01a798480a2e20ce9e5b1fd/grammers-session/src/message_box/mod.rs), близько 1,9 тис. рядків) з пошуком пропусків за `pts`, `qts` і `seq`, а також `updates.getDifference` і `updates.getChannelDifference`. `updateNewEncryptedMessage` іде за `qts` (`Key::Secondary`), а `new_encrypted_messages` із difference підхоплюються. Незнайомі оновлення (`updatePhoneCall`, `updatePhoneCallSignalingData`, `updateEncryption`) приходять як `Update::Raw`. Відкриті issue по цій частині: [#29](https://codeberg.org/Lonami/grammers/issues/29) (паніка в `get_difference`), [#32](https://codeberg.org/Lonami/grammers/issues/32) (`catch_up` послідовно викликає `getChannelDifference` для всіх каналів і блокує), [#17](https://codeberg.org/Lonami/grammers/issues/17), [#45](https://codeberg.org/Lonami/grammers/issues/45). За 2026 рік закрито ще близько 8 багів пропусків і паніки.
- **Файли:** `iter_download` (у пам'ять, шматками), паралельне завантаження у файл (фіча `fs`), `upload_stream`, перехід на інший DC для файлу (`FILE_MIGRATE`). CDN не використовується (`cdn_supported: false`).
- **Сесія:** трейт `Session` (див. 2.1). Імпорт і експорт рядком закрито в [#21](https://codeberg.org/Lonami/grammers/issues/21).

### 3.3. Чого немає і скільки дописувати

Оцінки — у розділі 11.2.

| Чого немає | Що писати | Референс |
|---|---|---|
| Секретні чати | Увесь протокол: DH, стан-машина, `seq_no`, перегенерація ключів, шари, `messages.sendEncrypted*`, зашифровані файли, `messages.receivedQueue` | [core.telegram.org/api/end-to-end](https://core.telegram.org/api/end-to-end), TDLib `SecretChatActor.cpp` (близько 2,4 тис. рядків), `SecretChatsManager.cpp` (0,5 тис.); BSL-1.0 |
| Сигналізація дзвінків | Стан-машина `phone.*`, DH з комітментом `g_a_hash`, емодзі, конфіг, передача сигналізації рушію | [core.telegram.org/api/calls](https://core.telegram.org/api/calls), TDLib `CallActor.cpp` (близько 1 тис. рядків) |
| Локальний кеш (діалоги, повідомлення, користувачі, медіа-метадані, `file_reference`) | Усе: grammers нічого не кешує, крім peer'ів у `Session` | TDLib `MessagesManager.cpp` (37 тис. рядків — для масштабу), `UpdatesManager.cpp` (5,3 тис.) |
| PFS (тимчасові ключі) | `p_q_inner_data_temp_dc`, `auth.bindTempAuthKey`, оновлення до закінчення строку | [core.telegram.org/api/pfs](https://core.telegram.org/api/pfs) |
| Перевірки з security guidelines | Див. розділ 4 | [security_guidelines](https://core.telegram.org/mtproto/security_guidelines) |
| `zeroize`, типи секретів | Обгортки для `auth_key`, ключів DH, ключів секретних чатів | — |
| QR-вхід, MTProxy | Сирий TL; MTProxy — транспорт | — |

### 3.4. Чи тримати свій форк одразу

**Так, одразу.** Причини:
1. upstream не прийме наших змін (політика щодо ШІ, 3.1);
2. зміцнення змінює публічні типи: `DcOption::auth_key` → тип-секрет без `Debug`, `Result` замість паніки;
3. bus factor = 1;
4. MIT/Apache форк дозволяє.

Як: крейти `grammers-{crypto,mtproto,mtsender,session,tl-*}` переходять у workspace Kilogram як свої (наприклад, `kg-mtproto*`) з NOTICE про походження. Upstream лишається як `remote`, і раз на місяць ми цілеспрямовано переносимо з нього оновлення шару й виправлення багів у `message_box`. Схему TL можна генерувати самим (генератор у `grammers-tl-gen` уже є). Звідки upstream бере `api.tl`, у репозиторії не сказано (**не перевірено**). Як джерело схеми зручно брати TDLib (`telegram_api.tl`, BSL-1.0), але чи збігається вона повністю зі схемою Desktop — **не перевірено**. Високорівневий `grammers-client` бери лише як приклад: наш `kg-core` однаково буде своїм (кеш, сховище, секретні чати).

---

## 4. `grammers-crypto` і авторизація: що вже зроблено і що перевірити до фази ядра

Код: [`grammers-crypto/src/lib.rs`](https://codeberg.org/Lonami/grammers/src/commit/11e13a989a754f9cf01a798480a2e20ce9e5b1fd/grammers-crypto/src/lib.rs), [`grammers-mtproto/src/authentication.rs`](https://codeberg.org/Lonami/grammers/src/commit/11e13a989a754f9cf01a798480a2e20ce9e5b1fd/grammers-mtproto/src/authentication.rs), [`mtp/encrypted.rs`](https://codeberg.org/Lonami/grammers/src/commit/11e13a989a754f9cf01a798480a2e20ce9e5b1fd/grammers-mtproto/src/mtp/encrypted.rs), [`manual_tl.rs`](https://codeberg.org/Lonami/grammers/src/commit/11e13a989a754f9cf01a798480a2e20ce9e5b1fd/grammers-mtproto/src/manual_tl.rs), [`two_factor_auth.rs`](https://codeberg.org/Lonami/grammers/src/commit/11e13a989a754f9cf01a798480a2e20ce9e5b1fd/grammers-crypto/src/two_factor_auth.rs). Еталон — [MTProto security guidelines](https://core.telegram.org/mtproto/security_guidelines), [auth_key](https://core.telegram.org/mtproto/auth_key), [SRP](https://core.telegram.org/api/srp), [PFS](https://core.telegram.org/api/pfs).

### 4.1. Що знайдено читанням коду

| Перевірка (вимога документації) | Стан у grammers | Що робити |
|---|---|---|
| `dh_prime` — безпечне 2048-бітне просте, `g` — квадратичний лишок (таблиця для g = 2..7) | ✅ `check_dh_prime`: `bits() == 2048`, умови за модулем для g = 2..7, `safe_prime::check` (`glass_pumpkin`). Перевірка пропускається, якщо `dh_prime == CURRENT_DH_PRIME && g == CURRENT_G` (вбудована відома пара — це дозволено документацією). Але `.unwrap()` панікує, якщо ОС не дала випадковості | Звірити `CURRENT_DH_PRIME` з документацією; `unwrap` → помилка |
| `g`, `g_a`, `g_b` у межах `(2^{2048-64}, p - 2^{2048-64})` | ✅ `check_g_in_range` для `g_a` і `g_b` | Тести на межах |
| SHA1 від `answer_with_hash`, перевірка `nonce`, `server_nonce`, `new_nonce_hash` | ✅ | — |
| RSA_PAD | ✅ реалізовано за документацією. Розбіжність: коли `key_aes_encrypted ≥ modulus`, документація вимагає новий випадковий `temp_key`, а grammers робить `increment(&mut temp_key)` ([`rsa.rs:103`](https://codeberg.org/Lonami/grammers/src/commit/11e13a989a754f9cf01a798480a2e20ce9e5b1fd/grammers-crypto/src/rsa.rs)) | Привести до документації; оцінка впливу — не перевірено |
| `retry_id` у `client_DH_inner_data` | ⚠️ `retry_id: 0 // TODO use an actual retry_id` | Реалізувати `dh_gen_retry` |
| `msg_key` = середні 128 біт SHA256(частина `auth_key` ‖ відкритий текст ‖ padding) | ✅ перевіряється, але звичайним `!=` (не за сталий час) | `subtle::ConstantTimeEq` |
| «Будь-яка помилка до перевірки `msg_key` має давати ту саму відповідь, що й збій `msg_key`» | ⚠️ `decrypt_data_v2` повертає `InvalidBuffer` і `AuthKeyMismatch` ще до обчислення `msg_key` | Однакова помилка, `msg_key` рахувати завжди |
| Довжина з тіла ≤ відкритого тексту; padding 12..1024; довжина кратна 4; не читати за межами буфера | ❌ `Message::deserialize` перевіряє лише `assert!(len >= 0)` і `assert!(len < MAX_BODY_SIZE)` (паніка), а `read_exact` не дає вийти за межі. Довжина padding і кратність 4 **не перевіряються** | Додати перевірки; паніки → відкинути повідомлення й перепідключитися |
| `session_id` збігається | ✅ перевіряється, але через `panic!("wrong session id")` ([`encrypted.rs:1325`](https://codeberg.org/Lonami/grammers/src/commit/11e13a989a754f9cf01a798480a2e20ce9e5b1fd/grammers-mtproto/src/mtp/encrypted.rs)) | Паніка → відкинути |
| Парність `msg_id` (від сервера — непарні); дублікати (останні N `msg_id`); вікно часу (+30 с / −300 с) | ❌ **Немає.** Є лише `// TODO Check salt, session_id and sequence_number` у `decrypt_data_v2`. Тобто **немає захисту від повторної відправки (replay) записаних пакетів сервера** | Реалізувати за guidelines; тести з повтором |
| `server_salt` | Вхідна сіль ігнорується (`let _salt`); вихідна — з `future_salts` і `bad_server_salt` | Окремих вимог до клієнта сторінка guidelines не формулює. Залишити, але задокументувати |
| Розпакування `gzip_packed` | ⚠️ без ліміту розміру (`GzDecoder` у `Vec`) | Ліміт (gzip-бомба; ризик лише від сервера) |
| PFS | ❌ немає `auth.bindTempAuthKey`. Без PFS записаний трафік розшифровується постійним `auth_key`, якщо той колись витече, наприклад з вилученого пристрою | Реалізувати до релізу; тимчасовий ключ — лише в RAM (так дозволяє документація) |
| SRP (2FA): `a` — 2048-бітне число «using sufficient entropy or the server's random» | ⚠️ `let a = password_info.secure_random.clone()` ([`auth.rs:442`](https://codeberg.org/Lonami/grammers/src/commit/11e13a989a754f9cf01a798480a2e20ce9e5b1fd/grammers-client/src/client/auth.rs)): **лише серверна випадковість**. Документація SRP це допускає, але для DH секретних чатів guidelines прямо забороняють використовувати серверний `random` без змішування | XOR з локальним CSPRNG |
| SRP: перевірка `p`, `g` | ✅ `check_p_and_g`, але `panic!("Unexpected g parameter")` для g поза 2..7 | Паніка → помилка |
| Стирання ключів | ❌ `zeroize` ніде немає; `AuthKey: Clone`, `[u8; 256]` копіюється між `Encrypted`, `DcOption` і `SessionData` | Тип-секрет із `ZeroizeOnDrop`, без `Clone` |
| Генерація випадкових чисел | `getrandom` для `session_id`, padding, nonce, `b` | OK |
| AES-IGE, SHA, PBKDF2 | RustCrypto (`aes` 0.9, `sha1`, `sha2`, `pbkdf2` 0.13, 100 000 ітерацій для SRP — як у документації) | Залежності — через `dep-auditor` |

### 4.2. Чекліст «перевірити самим до фази ядра»

1. **Тестові вектори:** шифрування й розшифрування MTProto 2.0 (`x = 0` і `8`), `msg_key`, `aes_key` і `aes_iv`, RSA_PAD, SRP (є у [документації SRP](https://core.telegram.org/api/srp) і в тестах grammers), ключ і `key_fingerprint` секретного чату, емодзі дзвінка. Взяти з офіційних прикладів і TDLib (BSL-1.0).
2. **Негативні тести на кожен рядок таблиці 4.1:** підроблений `msg_key`, padding 11 і 1025 байтів, довжина не кратна 4, `session_id` чужий, `msg_id` парний, повтор, поза вікном часу, `g_a = 1`, `g_a = p - 1`, `g_a` біля меж `2^{2048-64}`, небезпечне `p`, `g = 8`. Очікувана реакція — «відкинути повідомлення й перепідключитися», а не паніка.
3. **Фазинг** (`cargo-fuzz`) розбору: транспорт, `Message`, `MessageContainer`, `gzip_packed`, десеріалізація TL (`grammers-tl-types`) — це вхідні дані від мережі.
4. **Сталий час** порівнянь `msg_key`, `new_nonce_hash` і `key_fingerprint`.
5. **PFS:** прив'язка тимчасового ключа, оновлення до `expires_at`, обробка `ENCRYPTED_MESSAGE_INVALID` (за [api/pfs](https://core.telegram.org/api/pfs)), окремий тимчасовий ключ на кожну сесію при `tmp_sessions > 1`.
6. **Ревізія `panic!`, `assert!`, `unwrap`, `expect`** у `grammers-mtproto/src/mtp/encrypted.rs` і `grammers-session/src/message_box` (28 входжень у цих двох файлах) — кожну замінити помилкою.
7. **Ревізія `Debug` і логів:** жодного ключа, вмісту повідомлень, номера телефону чи `access_hash` у подіях `tracing`.
8. **Залежності:** `glass_pumpkin` (перевірка безпечного простого), `num-bigint` (не сталий час, але `b` і `a` одноразові — прийнятно, проте задокументувати), `flate2`, `aes`.

---

## 5. TDLib та інші реалізації MTProto

### 5.1. TDLib — лише референс поведінки

- [tdlib/td](https://github.com/tdlib/td), ліцензія **BSL-1.0** (дозвільна: логіку можна переносити в Rust зі збереженням notice). Версія в `CMakeLists.txt` — 1.8.72, останній push 08.12.2026, шар API 236.
- Що брати за зразок: стан-машину секретних чатів (`SecretChatActor`, шар `SecretChatLayer::Current = 144`, [`SecretChatLayer.h`](https://github.com/tdlib/td/blob/master/td/telegram/SecretChatLayer.h)), дзвінки (`CallActor.cpp`: `get_emojis_fingerprint` = SHA256(`key` ‖ `g_a`) → `get_emoji_fingerprints`), DH (`mtproto/DhHandshake.cpp`, `DhCache`), оновлення (`UpdatesManager`), конференц-дзвінки (`tde2e/`).
- Чому не залежність: TDLib пише на диск за дизайном. Файли в `files_directory` зберігаються як є, база — під `database_encryption_key` ([`setTdlibParameters`](https://core.telegram.org/tdlib/docs/classtd_1_1td__api_1_1set_tdlib_parameters.html)). Ключі живуть у C++, і контролю над кожним записом немає. Це рішення власника, і факти його підтверджують.
- Корисно для CI: незалежний автоматичний співрозмовник для тестів сумісності секретних чатів. Наприклад, через [`tdlib-rs`](https://crates.io/crates/tdlib-rs) 1.4.0 (12.04.2026) лише в тестовому стенді — див. 6.4.

### 5.2. Інші реалізації на Rust — запасний план

| Крейт | Стан на 09/12/2026 | Оцінка як запасного плану |
|---|---|---|
| [`layer`](https://crates.io/crates/layer) (+ `layer-client`, `layer-mtproto`, `layer-tl-types`) | 0.5.0 від 12.04.2026, шар 224, близько 540 завантажень. Репозиторій `github.com/ankit-chaubey/layer` повертає 404 | Фактично покинутий; автор перейшов на `ferogram` |
| [`ferogram`](https://github.com/ankit-chaubey/ferogram) | 0.6.8 від 04.12.2026, 40 зірок, 250 із 255 комітів — від одного автора. README: «AI tools were used as part of the development process». Сесії за замовчуванням — бінарний файл, також SQLite і libsql | Молодий проєкт, одна людина, сесія на диску за замовчуванням. Слабший за grammers |
| [`tdlib-rs`](https://crates.io/crates/tdlib-rs) | Обгортка TDLib (C++), 1.4.0 | Не відповідає вимозі «ключі не живуть у C++»; годиться лише для тестового стенду |
| `mtproto` (0.0.0, 2023), `rust-tdlib` (2023), `tdlib` (2023) | Покинуті | — |

**Висновок:** реального запасного плану на Rust немає. Найкращий запасний план — наш форк grammers: він і є основою. Якщо колись доведеться міняти основу, то лише на своє ядро MTProto. Крипто й транспорт (близько 3 тис. рядків) ми однаково переглядаємо й зміцнюємо самі.

---

## 6. Секретні чати

### 6.1. Обсяг за офіційною документацією

Джерела: [api/end-to-end](https://core.telegram.org/api/end-to-end), [pfs](https://core.telegram.org/api/end-to-end/pfs), [seq_no](https://core.telegram.org/api/end-to-end/seq_no), [схема end-to-end](https://core.telegram.org/schema/end-to-end).

1. **DH (спільний модуль із дзвінками):**
   - `messages.getDhConfig(version, random_length)` з кешем `p`, `g` і версії; `messages.dhConfigNotModified`;
   - перевірка безпечного простого (з кешем результату);
   - `a` і `b` — з локального CSPRNG, серверний `random` лише домішується;
   - `g`, `g_a`, `g_b` у межах `(1, p-1)`, рекомендовано — `(2^{2048-64}, p - 2^{2048-64})`;
   - `key` доповнюється нулями зліва до 256 байтів;
   - `key_fingerprint` = молодші 64 біти SHA1(`key`).
2. **Створення, прийняття, відхилення:**
   - створення — `messages.requestEncryption(user_id, random_id, g_a)`;
   - вхідний запит — `updateEncryption` з `encryptedChatRequested`;
   - прийняття — `messages.acceptEncryption(peer, g_b, key_fingerprint)`; інші пристрої отримують `encryptedChatDiscarded`;
   - при розбіжності `key_fingerprint` — `messages.discardEncryption`;
   - видалення — `messages.discardEncryption(delete_history)`.
3. **Шифрування:** MTProto 2.0 з ключем чату; `x = 0` для творця й `x = 8` для іншої сторони; padding 12..1024 байти, загальна довжина кратна 16; на початку — 4 байти довжини; AES-256-IGE; пакет = `key_fingerprint` ‖ `msg_key` ‖ шифротекст. Відправка — `messages.sendEncrypted`, `sendEncryptedService`, `sendEncryptedFile`. Отримання — `updateNewEncryptedMessage` за `qts`; підтвердження — `messages.receivedQueue` або `updates.getDifference`. Сервер може видаляти підтверджене і все, що старше 7 днів.
4. **Шари:** обгортка `decryptedMessageLayer` (`random_bytes`, `layer`, `in_seq_no`, `out_seq_no`, `message`). Віддалений шар на старті — 46. `decryptedMessageActionNotifyLayer` надсилається при створенні чату та при підвищенні свого шару. **Поточного шару документація не називає.** TDLib — 144 (`SpoilerAndCustomEmojiEntities`), Telegram Android — `CURRENT_SECRET_CHAT_LAYER = 151` ([`SecretChatHelper.java:72`](https://github.com/DrKLO/Telegram/blob/master/TMessagesProj/src/main/java/org/telegram/messenger/SecretChatHelper.java)). Що змінилося в шарах 145–151 — **не перевірено**: публічна схема end-to-end цього не показує. Рекомендація: шар 144 за TDLib, а 145–151 — після звірки з кодом Android (GPL: читати можна, переносити код — з урахуванням ліцензії).
5. **`seq_no`:** надсилається `2*raw + x`. Неправильна парність — «abort the secret chat». Дублікати відкидаються, пропуски ставляться в чергу, на кожен пропуск надсилається один `decryptedMessageActionResend`. `in_seq_no` не спадає і не перевищує D+1. Якщо `Resend` неможливо виконати — чат розривається.
6. **Перегенерація ключів (обов'язкова для сумісності):** після понад 100 повідомлень або через тиждень. Обмін `RequestKey` → `AcceptKey` → `CommitKey` з `exchange_id`. Одночасні запити розв'язуються порівнянням `exchange_id` як знакових i64 у little-endian; є `AbortKey` і `Noop`. Старий ключ стирається за правилами (у відповідача — після `CommitKey` і коли немає пропусків). SHA1 початкового ключа зберігається для візуалізації. Telegram Android перевіряє `key_use_count_out >= 100` або вік понад 7 днів, а на вхідних — `key_use_count_in >= 120` (рядки 628 і 819).
7. **Візуалізація ключа:** перші 128 біт SHA1(початковий ключ) ‖ перші 160 біт SHA256(ключ на момент оновлення до шару 46). Картинку 12×12 описано в TDLib (`secretChat.key_hash`). **Емодзі для секретних чатів у документації не описано.** Є лише код Android `EncryptionKeyEmojifier.emojify` (GPL), тож алгоритм потребує звірки.
8. **Самознищення, знімки екрана, видалення:** поле `ttl` у `decryptedMessage`, дії `decryptedMessageActionSetMessageTTL`, `ScreenshotMessages`, `DeleteMessages`, `ReadMessages`, `FlushHistory` (повний список — у `secret_api.tl` TDLib). Окремих статей про це на core.telegram.org я не знайшов, тож поведінку беремо з TDLib.
9. **Зашифровані файли:**
   - на кожен файл — випадкові `key` і `iv` по 256 біт; AES-256-IGE;
   - `fingerprint` = `substr(md5(key+iv), 0, 4) XOR substr(md5(key+iv), 4, 4)`;
   - завантаження через `upload.saveFilePart` або `saveBigFilePart`, потім `inputEncryptedFileUploaded` чи `inputEncryptedFileBigUploaded` у `messages.sendEncryptedFile`;
   - `key` і `iv` передаються в `decryptedMessageMedia*`; мініатюра — в самому повідомленні (Android приймає не більше 6000 байтів і 100×100);
   - у Kilogram файл розшифровується потоком прямо в `kg-media` (чанковий AEAD під ключем чату).

### 6.2. Що з цього вже дає наш форк grammers

Схему API (`messages.*Encryption*`, `updateEncryption`, `updateNewEncryptedMessage`, `encryptedChat*`), `qts` у `message_box`, AES-IGE і SHA. Схеми end-to-end (`decryptedMessage*`) у grammers **немає**: її треба згенерувати з `secret_api.tl` TDLib (BSL-1.0) тим самим `grammers-tl-gen`.

### 6.3. Інваріанти Kilogram, що впливають на реалізацію

Ключ і стан чату зберігаються під майстер-ключем. Окремий ключ на чат потрібен для криптографічного стирання (інваріант 16). Повідомлення, стерте таймером, не має відновлюватися зі старих сторінок SQLCipher — це R3. Старі ключі після перегенерації — `zeroize`. У режимі «онлайн при блокуванні» база закрита, тож вхідні `updateNewEncryptedMessage` не підтверджувати (`qts` не рухати) і добрати після розблокування: сервер тримає чергу до 7 днів. Альтернативу описано в R3.

### 6.4. Як тестувати сумісність

- **Автоматично в CI:** співрозмовник — TDLib (шар 144) через `tdlib-rs` у тестовому стенді на тестовому DC Telegram. Сценарії: створення, прийняття, відхилення, `NotifyLayer`, примусова перегенерація після 100 повідомлень, втрата пакета й `Resend`, одночасні `RequestKey`, файли й мініатюри, TTL, видалення.
- **Вручну перед релізом кожної платформи:** Telegram Android (шар 151) і iOS на реальних акаунтах, той самий сценарій плюс звірка картинки й емодзі ключа. Чи вміють офіційні мобільні застосунки підключатися до тестового DC — **не перевірено**.
- **Фазинг** розбору `decryptedMessageLayer` і медіа.

---

## 7. Дзвінки

### 7.1. `tgcalls` проти `ntgcalls`

| Критерій | `tgcalls` (TelegramMessenger) | `ntgcalls` (pytgcalls) |
|---|---|---|
| Ліцензія | LGPL-3.0 ([LICENSE](https://github.com/TelegramMessenger/tgcalls/blob/development/LICENSE)) | LGPL-3.0-only ([LICENSE](https://github.com/pytgcalls/ntgcalls/blob/master/LICENSE), `Cargo.toml`) |
| Хто розвиває | Команда Telegram: за 2025–2026 роки — isaac, Mikhail Filimonov, John Preston, Arseny271, Fela та ін. Дуже активно (WebRTC M159, AV1, Opus DRED, листопад–грудень 2026) | Фактично одна людина: коміти від `Laky64` і `Lauren`, імовірно той самий автор (**не перевірено**). Активно, але `dev` за грудень — це перекодування відео, HDR, GPU, тобто сценарій стримінгу |
| Сумісність версій | Той самий код, що в офіційних клієнтах. Desktop фіксує submodule на коміт `1559f6d0` (гілка `calls-engine`, 06.12.2026) | Сигналізація P2P лише для **8.0.0, 9.0.0, 12.0.0, 13.0.0** ([`signaling.cpp`](https://github.com/pytgcalls/ntgcalls/blob/3e2f302a0ecfb909f7471477e2ec85f062ec7640/ntgcalls/src/signaling/signaling.cpp), так само в `dev`). **Немає 11.0.0, тобто версії, яку продакшн використовує за замовчуванням**, і немає 14/18/19 |
| Серверні `custom_parameters` | Підтримує близько 13 ключів: `network_use_mtproto`, `network_kcp_experiment`, `network_signaling_nosctp`, `network_standalone_reflectors`, `network_reflector_resolve_remote_candidate_ip`, `audio_dred`… | Лише `network_standalone_reflectors` і таймери SCTP. За [CLAUDE.md tgcalls](https://github.com/TelegramMessenger/tgcalls/blob/development/CLAUDE.md) («Both ends must have the flag… A one-sided flag pairs DTLS with mtproto and fails»): щойно сервер увімкне `network_use_mtproto`, дзвінки з `ntgcalls` перестануть працювати |
| Звук | `Config::enableAEC/enableNS/enableAGC`, програмний AEC3 і вбудований у платформу | `audio_options.echo_cancellation = false` (так само `noise_suppression` і `auto_gain_control`); ADM повертає `BuiltInAECIsAvailable() = false`. На Android Oboe з `VoiceCommunication` дає системний AEC, **на ПК ехоподавлення немає** |
| C API | **Немає** (C++: `Descriptor` з `std::function`, типи WebRTC) | Є (згенерований `ntgcalls.h`) |
| Rust | Немає | [`ntgcalls`](https://crates.io/crates/ntgcalls) і `ntgcalls-sys` 4.0.0-beta07 (04.12.2026). `build.rs` **качає готові статичні бібліотеки** з GitHub Releases (`ureq`); цілі — Linux (gnu, musl), macOS arm64, Windows x86_64. **Android немає** (лише AAR через Maven) |
| Збірка | Самостійної немає: у репозиторії лише `Package.swift` і Bazel для CLI (iOS-суперпроєкт). Desktop збирає через `Telegram/cmake/lib_tgcalls.cmake` (GPLv3) і [`tg_owt`](https://github.com/desktop-app/tg_owt) (BSD-3, WebRTC з PipeWire-камерою, Pulse/ALSA і WASAPI); Android — свій CMake у `TMessagesProj/jni/voip` | CMake і `setup.py`, готові артефакти для Linux, macOS, Windows і Android |
| Приватні дзвінки 1:1 | Так (основний сценарій офіційних клієнтів) | Так: `P2PCall` з `init_exchange`, `exchange_keys`, `skip_exchange`, `connect(servers, versions, p2p_allowed, custom_parameters)`, реле через `RTCServer` з `peer_tag`, емодзі ключа |
| Групові й конференц-дзвінки | `GroupInstanceCustomImpl`, `GroupInstanceReferenceImpl`; хук `e2eEncryptDecrypt` для E2E | Є `group_call` і `conference_call` зі своєю C++-реалізацією блокчейну E2E (`src/e2e/`) |
| Розмір | Окремої збірки немає. Для оцінки: `libtmessages` Android включає все разом — **не виміряно** | Архіви релізу v4.0.0-beta07: Linux x86_64 shared — 19,5 МБ (zip), arm64 — 16,6 МБ, Windows x86_64 shared — 51,7 МБ (zip, разом з FFmpeg та ін.). Порядок величини для рушія на WebRTC — десятки МБ на ціль |

**Вибір R1: `tgcalls`.** Головний критерій — сумісність з офіційними клієнтами. `ntgcalls` уже зараз не вміє продакшн-версію 11.0.0, ігнорує серверні експерименти, що змінюють формат пакетів, і вимикає AEC: це бібліотека для ботів, а не для живого мікрофона. Ціна `tgcalls`: (1) хост рушія на C++ пишемо самі; (2) систему збірки під три цілі пишемо самі на основі `tg_owt` (desktop) і рецепта Android; (3) оновлюємо `tgcalls` слідом за офіційними клієнтами (див. розділ 8).

Про **LGPL** (оцінка, а не юридична консультація): рушій живе в окремому виконуваному файлі (див. 7.2), і Rust-ядро з `tgcalls` не лінкується взагалі. Для самого виконуваного файлу рушія LGPL-3.0 вимагає дати змогу замінити бібліотеку. Динамічне лінкування `libtgcalls` всередині процесу рушія це забезпечує. Статичне теж допустиме, якщо код хоста рушія відкритий. Ліцензію Kilogram вирішує питання 6 брифу: якщо це GPLv3, сумісність є. `lib_tgcalls.cmake` з Desktop — GPLv3, тож для не-GPL Kilogram рецепт збірки доведеться писати заново.

### 7.2. Рушій в окремому процесі, де є лише ключ дзвінка

**Розподіл обов'язків:**

- **Rust-ядро (основний процес):**
  - DH, `g_a_hash`, ключ (256 байтів), `key_fingerprint`, емодзі;
  - усі виклики `phone.*`;
  - пересилання непрозорих байтів сигналізації між `updatePhoneCallSignalingData` і `phone.sendSignalingData`;
  - політика P2P;
  - рішення про версію.
- **Процес рушія:**
  - лише `tgcalls`, WebRTC і хост на C++;
  - отримує ключ дзвінка (`EncryptionKey`, 256 байтів, `isOutgoing`), `connections` (`phoneConnection`, `phoneConnectionWebrtc`), `custom_parameters`, обрану версію, `enableP2P`;
  - повертає стани (`WaitInit`, `WaitInitAck`, `Established`, `Failed`, `Reconnecting`), рівні сигналу й звуку, байти сигналізації. `tgcalls` шифрує їх ключем дзвінка з `x = 128/136` ([video-calls](https://core.telegram.org/api/end-to-end/video-calls)), тож основний процес бачить лише шифротекст.
- **IPC:** простий протокол із кадрами довжини поверх пайпа чи Unix-сокета (Windows — named pipe), плюс спільна пам'ять для PCM і відеокадрів. Сам протокол розбираємо пам'ятебезпечним кодом на Rust.

**Політика P2P (рішення власника) реалізується локально.** `Config::enableP2P = false` → `IceTransportsType::kRelay` ([`InstanceV2ReferenceImpl.cpp:828-831`](https://github.com/TelegramMessenger/tgcalls/blob/690e8150f36ce6d7144cc11aa12217a31f1f3e5d/tgcalls/v2/InstanceV2ReferenceImpl.cpp)): збираються лише кандидати реле, і співрозмовник нашої IP-адреси не бачить. Kilogram ставить `enableP2P = phoneCall.p2p_allowed && співрозмовник_у_контактах && !P2P_вимкнено_в_налаштуваннях`. Налаштування акаунта (`privacyKeyPhoneP2P`) при цьому не змінюються. Сервер, залежно від приватності, однаково не дасть STUN для P2P ([api/calls](https://core.telegram.org/api/calls)).

**Linux і Windows.** Процес рушія має мережу, аудіо й камеру, але не має доступу до файлів. Linux: seccomp і Landlock (без запису у файлову систему), `PR_SET_DUMPABLE = 0`. Windows: AppContainer з можливостями `internetClient`, `microphone` і `webcam` — **практично не перевірено**, деталі за R3. Це дає «жодного запису на диск» на рівні ядра ОС.

**Android: `isolatedProcess`.** Факти з AOSP sepolicy:
- [`private/isolated_app.te`](https://android.googlesource.com/platform/system/sepolicy/+/refs/heads/main/private/isolated_app.te): «Allow access to network sockets received over IPC. New socket creation is not permitted.» → `allow isolated_app { ephemeral_app priv_app untrusted_app_all }:{ tcp_socket udp_socket } { rw_socket_perms_no_ioctl };`
- [`private/isolated_app_all.te`](https://android.googlesource.com/platform/system/sepolicy/+/refs/heads/main/private/isolated_app_all.te):
  - `neverallow isolated_app_all app_data_file_type:file open;` — файли даних застосунку відкрити не можна;
  - пошук сервісів дозволено лише для `activity_service`, `display_service`, `webviewupdate_service` — **немає AudioFlinger, cameraserver, `media.codec`**;
  - `hwservice_manager` заборонено, `gpu_device` заборонено;
  - сокети, крім `AF_UNIX`, створювати не можна, `netlink_route_socket` теж (тобто `getifaddrs` для переліку інтерфейсів не працює).
- [Документація `<service>`](https://developer.android.com/guide/topics/manifest/service-element): «runs under a special process that is isolated from the rest of the system and has no permissions of its own».

Тобто:
1. **Мережа.** Батьківський процес створює UDP- і TCP-сокети й передає FD через Binder (`ParcelFileDescriptor`). Інший варіант — проксіювати датаграми через IPC; так робить рендерер Chromium з WebRTC. У `tgcalls` мережа йде через `socketserver()` мережевого потоку й `BasicNetworkManager` ([`v2/NativeNetworkingImpl.cpp`](https://github.com/TelegramMessenger/tgcalls/blob/690e8150f36ce6d7144cc11aa12217a31f1f3e5d/tgcalls/v2/NativeNetworkingImpl.cpp)), тож потрібні свої `SocketServer`/`PacketSocketFactory` і `NetworkManager`. Це патч до `tgcalls` і `StaticThreads`, який доведеться переносити з кожним оновленням. `ioctl` на переданих сокетах заборонено: чи кличе його WebRTC — **не перевірено**.
2. **Аудіо.** `AudioRecord`/`AudioTrack` (або Oboe) працюють у батьківському процесі зі `STREAM_VOICE_CALL` і `VOICE_COMMUNICATION` (системний AEC). PCM ходить через `SharedMemory`, а в рушій ставимо свій ADM через `Descriptor::createAudioDeviceModule` (хук у `tgcalls` уже є).
3. **Камера й відео.** Захоплення — в батьківському процесі, кадри — через спільну пам'ять у свій `VideoCaptureInterface`. Декодовані кадри повертаються в батьківський процес, звідти — у текстуру Flutter. **Кодеки лише програмні** (libvpx, openh264, dav1d), бо MediaCodec недоступний. Для відео 720p це додаткове навантаження на CPU й батарею — **не виміряно**.
4. **Бонус.** Ізольований процес фізично не може відкрити файли застосунку, тож інваріант 1 для рушія виконується на рівні SELinux.

Альтернатива — окремий **неізольований** процес (`android:process=":calls"`). Той самий UID, усі дозволи, MediaCodec, простіше в рази. Але зламаний рушій зможе відкрити файли застосунку (зашифровані), користуватися мікрофоном і мережею. Чи зможе він читати пам'ять основного процесу (`ptrace`, `/proc/<pid>/mem` з тим самим UID) — **не перевірено**. Вибір — питання власнику (розділ 12).

Для довідки: офіційний Telegram Android крутить рушій в основному процесі.

### 7.3. Групові дзвінки пізніше: що закласти зараз

- Звичайні групові дзвінки в чатах і каналах (SFU, без E2E) у `tgcalls` — це `GroupInstanceCustomImpl` і `GroupInstanceReferenceImpl`, а сигналізація — `phone.joinGroupCall(params: DataJSON)` і `updateGroupCallConnection`. IPC-протокол рушія варто одразу робити багатопотоковим (кілька учасників, SSRC, рівні звуку) і не прив'язувати до «двох сторін».
- **Конференц-дзвінки з E2E** ([api/end-to-end/group-calls](https://core.telegram.org/api/end-to-end/group-calls)): блокчейн стану, `phone.createConferenceCall`, `phone.joinGroupCall(public_key, block)`, `phone.sendConferenceCallBroadcast`, `phone.getGroupCallChainBlocks`, шифрування кожного кадру. 1:1 переводиться в конференцію через `phone.createConferenceCall` і `phoneCallDiscardReasonMigrateConferenceCall(slug)`; прапорець `phoneCall.conference_supported` ([api/calls](https://core.telegram.org/api/calls)). Логіку блокчейну природно писати в Rust (основний процес, за TDLib `tde2e`, BSL-1.0). Шифрування кадрів `tgcalls` викликає колбеком `e2eEncryptDecrypt` ([`group/GroupInstanceImpl.h:186`](https://github.com/TelegramMessenger/tgcalls/blob/690e8150f36ce6d7144cc11aa12217a31f1f3e5d/tgcalls/group/GroupInstanceImpl.h)). IPC на кожен кадр — дорого, тож ключ епохи доведеться віддавати в процес рушія. Це той самий принцип «у рушії лише ключ дзвінка», але ключі ротуються з кожною епохою.
- Що закласти в першій версії:
  - DH і емодзі — окремим модулем;
  - IPC з адресацією потоків;
  - механізм ротації ключа в рушії;
  - кнопку «Додати учасників» не показувати, поки немає конференцій;
  - на `conference_supported` не реагувати.

### 7.4. Вимоги платформ

**Android**
- **Foreground service** типу `phoneCall` ([типи FGS](https://developer.android.com/develop/background-work/services/fgs/service-types)): `FOREGROUND_SERVICE_PHONE_CALL`, плюс `MANAGE_OWN_CALLS` у маніфесті (або роль `ROLE_DIALER`). Для відео — ще тип `camera` (`FOREGROUND_SERVICE_CAMERA`, `CAMERA`), для мікрофона — `microphone` (`RECORD_AUDIO`). Обидва — «while-in-use»: з фону не стартують, лише з винятками.
- **Telecom:** Jetpack [Core-Telecom](https://developer.android.com/develop/connectivity/telecom/voip-app/telecom) (`androidx.core:core-telecom:1.0.0`): `CallsManager.registerAppWithTelecom`, `addCall(CallAttributesCompat…)`. На API ≤ 33 бібліотека сама використовує `ConnectionService`, на 34+ — типи FGS. Сповіщення `NotificationCompat.CallStyle` — протягом 5 секунд після `addCall`. Маршрути звуку — `currentCallEndpoint`, `availableEndpoints`, `requestEndpointChange()`. `AudioManager#setCommunicationDevice` і `startBluetoothSco` разом із Telecom використовувати **не можна**. Потік — `STREAM_VOICE_CALL`.
- **Повноекранний вхідний дзвінок:** з Android 14 `USE_FULL_SCREEN_INTENT` за замовчуванням лишається лише застосункам дзвінків і будильників. Google Play його відкликає в інших. Перевірка — `NotificationManager.canUseFullScreenIntent()`, налаштування — `ACTION_MANAGE_APP_USE_FULL_SCREEN_INTENT` ([зміни Android 14](https://developer.android.com/about/versions/14/behavior-changes-14)).
- **Системний журнал дзвінків:** див. 2.3 (`isLogExcluded`).
- **Режим блокування:** `displayName = "Вхідний дзвінок"`; `phone.receivedCall` можна надіслати, маючи лише ключ авторизації. `phone.acceptCall` — після розблокування: для нього потрібні `messages.getDhConfig` і `g_b`, а бази не потрібно.
- **Запуск FGS з фону після пушу:** для високопріоритетного FCM є виняток. Чи дає такий виняток Telecom для self-managed дзвінків після пушу UnifiedPush — **не перевірено**.

**Linux (Arch, Hyprland)**
- Аудіо — WebRTC ADM PulseAudio чи ALSA з `tg_owt` (через `pipewire-pulse` працює на PipeWire). Нативного PipeWire-ADM у WebRTC немає. Telegram Desktop використовує свій ADM на OpenAL (`lib_webrtc`).
- Камера — V4L2 або PipeWire через `xdg-desktop-portal` (у `tg_owt` є `video_capture_pipewire.cc` і `camera_portal.cc`).
- Демонстрація екрана — не для першої версії (PipeWire і портал `xdg-desktop-portal-hyprland`).
- Пісочниця рушія — див. 7.2.

**Windows 11**
- Аудіо — WASAPI (`core_audio_*_win.cc` у `tg_owt`); камера — модуль `video_capture/windows` у `tg_owt`. Telegram Desktop на Windows дзвонить з камерою, тож шлях робочий.
- Пісочниця (AppContainer чи LPAC) і доступ до мікрофона й камери з неї — **не перевірено**.

### 7.5. Сигналізація і спільний DH

Потік за [api/calls](https://core.telegram.org/api/calls) і [voice-calls](https://core.telegram.org/api/end-to-end/voice-calls):

1. **A:** `messages.getDhConfig` → `a`, `g_a`, `g_a_hash = SHA256(g_a)` → `phone.requestCall(video?, user_id, random_id, g_a_hash, protocol)` → `phoneCallWaiting`.
2. **B** отримує `updatePhoneCall(phoneCallRequested)` на всіх пристроях → `phone.receivedCall` (необов'язково; блокує інші дзвінки до кінця цього).
3. **B:** `b`, `g_b` → `phone.acceptCall(peer, g_b, protocol)` → `phoneCallAccepted`. Інші пристрої B отримують `phoneCallDiscarded`. Відмова — `phone.discardCall(reason: phoneCallDiscardReasonMissed)`.
4. **A** отримує `phoneCallAccepted(g_b)` → `key = g_b^a mod p`, `key_fingerprint` → `phone.confirmCall(peer, g_a, key_fingerprint, protocol)` → `phoneCall`.
5. **B** отримує `phoneCall(g_a_or_b, key_fingerprint, connections, protocol, p2p_allowed, custom_parameters)` → **перевіряє `SHA256(g_a) == g_a_hash`**, діапазони, `key_fingerprint` → запускає рушій.
6. Обидві сторони: `phone.sendSignalingData` ↔ `updatePhoneCallSignalingData` — непрозорі байти від рушія й до нього.
7. Завершення: `phone.discardCall(duration, reason, connection_id)`, прапорці `phoneCallDiscarded.need_rating` і `need_debug`; оцінка — `phone.setCallRating(user_initiative…)`.
8. **Кожне оновлення приймати рівно один раз**; дублікати й альтернативні версії відкидати ([voice-calls](https://core.telegram.org/api/end-to-end/voice-calls)).

- **Емодзі ключа дзвінка:** `SHA256(key ‖ g_a)` → чотири 64-бітні числа → кожне `mod 333` → таблиця з 333 емодзі ([video-calls](https://core.telegram.org/api/end-to-end/video-calls)). Ні порядку байтів, ні самої таблиці на сторінці немає: брати з TDLib (`get_emoji_fingerprints`, BSL-1.0) і звірити з Android `EncryptionKeyEmojifier.emojifyForCall`.
- **`phoneCallProtocol`:** `udp_p2p = udp_reflector = true`, `min_layer = 65`, `max_layer = 92` («deprecated», у `tgcalls` не передаються). У `library_versions` — «order matters, the preferred tgcalls protocol version must come first».
- **`need_debug`:** офіційні клієнти автоматично вивантажують лог через `phone.saveCallDebug`. Kilogram цього **не робить** (інваріант 8); лише явна дія користувача.
- **Спільний DH-модуль (`kg-crypto`/`kg-core`):** `getDhConfig` з кешем; перевірка `p` і `g` з кешем; `a` і `b` з CSPRNG із домішуванням серверного `random`; діапазони; `key` з доповненням до 256 байтів; `key_fingerprint`. Окремі обгортки: для дзвінків — комітмент `g_a_hash` і емодзі, для секретних чатів — перегенерація ключів і візуалізація. Усі секрети — `ZeroizeOnDrop`.

---

## 8. Версії протоколу дзвінків

### 8.1. Де їх видно

| Джерело | Де саме | Що зараз (09/12/2026) |
|---|---|---|
| `tgcalls` | `static std::vector<std::string> GetVersions()` у кожному рушії: [`v2/InstanceV2Impl.cpp:2378`](https://github.com/TelegramMessenger/tgcalls/blob/690e8150f36ce6d7144cc11aa12217a31f1f3e5d/tgcalls/v2/InstanceV2Impl.cpp), `v2/InstanceV2ReferenceImpl.cpp:2577`, `v2/InstanceV2CompatImpl.cpp:2272`, `v2wasm/InstanceV2PumpImpl.cpp:95`. Реєстр — `Meta::Versions()` з `std::map` у [`Instance.cpp`](https://github.com/TelegramMessenger/tgcalls/blob/690e8150f36ce6d7144cc11aa12217a31f1f3e5d/tgcalls/Instance.cpp) | `InstanceV2Impl`: 7, 8, 9, 12, 13. `InstanceV2ReferenceImpl`: 10, 11. `InstanceV2CompatImpl`: 14. `InstanceV2PumpImpl`: 18, 19. Застарілий `InstanceImpl` (2.7.7, 5.0.0) **видалено** («the legacy engine removed», 25.11.2026) |
| Telegram Android | [`TMessagesProj/jni/voip/org_telegram_messenger_voip_Instance.cpp:43-44`](https://github.com/DrKLO/Telegram/blob/4a0740dc2a41e53bbb563eee9dafdcf3999bb8d7/TMessagesProj/jni/voip/org_telegram_messenger_voip_Instance.cpp) (`Register<InstanceV2Impl>`, `Register<InstanceV2ReferenceImpl>`) і вендорна копія `jni/voip/tgcalls/v2/*.cpp`. Список віддається через `NativeInstance.getAllVersions()` у `phone.requestCall` і `acceptCall` | 7–13 |
| Telegram iOS | [`submodules/TgVoipWebrtc/Sources/OngoingCallThreadLocalContext.mm`](https://github.com/TelegramMessenger/Telegram-iOS/blob/master/submodules/TgVoipWebrtc/Sources/OngoingCallThreadLocalContext.mm), функція `ensureRegisteredImplementations` | 7–14, 18, 19 |
| Telegram Desktop | [`Telegram/SourceFiles/calls/calls_call.cpp:77-78`](https://github.com/telegramdesktop/tdesktop/blob/dev/Telegram/SourceFiles/calls/calls_call.cpp) (`Register<InstanceV2Impl>`, `Register<InstanceV2ReferenceImpl>`), `CollectVersionsForApi()` (обернений `Meta::Versions()`), а також SHA submodule `Telegram/ThirdParty/tgcalls` | 7–13; `tgcalls` — `1559f6d0` |
| Продакшн за замовчуванням | **У коді клієнтів не видно: версію обирає сервер.** Коментар в iOS: «the server reconciles both endpoints' lists and returns one version». Android і Desktop беруть `phoneCall.protocol.library_versions[0]`. За [CLAUDE.md tgcalls](https://github.com/TelegramMessenger/tgcalls/blob/development/CLAUDE.md): «11.0.0 (`InstanceV2ReferenceImpl`) is the production default call version; 13.0.0, 14.0.0 and 18.0.0/19.0.0 run in optional A/B arms» | 11.0.0 |

**Як клієнт бачить версії співрозмовника:** `protocol.library_versions` у `phoneCallRequested` (для того, кому дзвонять, — список того, хто дзвонить) і в `phoneCallAccepted` (для того, хто дзвонить, — список того, хто прийняв). Остаточна обрана версія — перший елемент `protocol.library_versions` у підсумковому `phoneCall`.

### 8.2. Що порівнювати в щоденному CI

Простого «номера версії» мало: сервер обирає версію з перетину списків і веде A/B, а поведінку протоколу змінюють `custom_parameters`. Пропозиція для кроку CI (сам workflow — у фазі 1):

1. Неглибокі клони або сирі файли: `tgcalls` (гілки `development` і `calls-engine`), Desktop `dev` (`calls_call.cpp` і SHA submodule), Android `master` (`org_telegram_messenger_voip_Instance.cpp` і `jni/voip/tgcalls/v2/*.cpp`), iOS `master` (`OngoingCallThreadLocalContext.mm` і submodule `tgcalls`).
2. Для кожного клієнта: набір `Register<X>` → версії з `X::GetVersions()` у тій копії `tgcalls`, яку цей клієнт використовує.
3. Сповіщати в технічний чат, якщо:
   - (а) з'явилася версія, вища за наш максимум;
   - (б) перетин наших версій з будь-яким офіційним клієнтом звузився (видалили версію, яку ми підтримуємо);
   - (в) з'явився новий ключ у списку рядків `"network_*"` чи `"audio_*"`, які читає `getCustomParameter*` (зараз 13 штук) — новий серверний прапорець, що може змінити формат пакетів;
   - (г) змінився SHA `tgcalls` у Desktop;
   - (д) змінився `GetConnectionMaxLayer()` (зараз 92).
4. Наші власні версії — з того самого реєстру `Meta::Versions()` нашої збірки; збірка може виводити їх окремою командою.

### 8.3. «Несумісна версія» чи «погана мережа»

За станами й помилками:

| Сигнал | Висновок | Що показати |
|---|---|---|
| `phone.acceptCall` → `CALL_PROTOCOL_COMPAT_LAYER_INVALID` (406: «other side supports none of the local client's VoIP protocols», [документація](https://core.telegram.org/method/phone.acceptCall)) | Несумісність. Якщо в `phoneCallRequested.protocol.library_versions` є версії, вищі за наш максимум, — **оновити Kilogram**; інакше застарів співрозмовник | «Потрібне оновлення Kilogram» або «У співрозмовника застаріла версія» |
| `phone.requestCall` → `PARTICIPANT_VERSION_OUTDATED` ([документація](https://core.telegram.org/method/phone.requestCall)) | Застарів клієнт співрозмовника | Як у Desktop: `lng_call_error_outdated` |
| `CALL_PROTOCOL_LAYER_INVALID` або `CALL_PROTOCOL_FLAGS_INVALID` | Помилка в нашому `phoneCallProtocol` — баг Kilogram (Desktop показує `CallErrorIncompatible`) | «Потрібне оновлення Kilogram» і запропонувати звіт |
| Підсумковий `phoneCall.protocol.library_versions[0]` не в нашому реєстрі (`Meta::Create` поверне `nullptr`) | Однозначно наша несумісність | «Потрібне оновлення Kilogram» |
| Співрозмовник анонсує версію, вищу за наш максимум, але дзвінок пройшов | Не збій, а попередження | Тихо зберегти в пам'яті (не на диску) для майбутнього звіту |
| Рушій: сигналізація не приходить зовсім (жодного `updatePhoneCallSignalingData` за N секунд), а наш MTProto живий | Рушій співрозмовника не стартував — його збій чи несумісність на його боці | «Не вдалося з'єднатися» без «оновіть» |
| Рушій: сигналізація ходить в обидва боки, але `Established` не настає за `initializationTimeout`, ICE `failed`, немає відповідей від реле | Мережа (UDP заблоковано, реле недоступні) | «Погане з'єднання» |
| Рушій: сигналізація приходить, але `tgcalls` не може її розшифрувати чи розібрати (у логах — «Bad incoming data hash», «PARSE_FAILED») | Розбіжність протоколу чи прапорця (`network_use_mtproto` лише в одного з учасників) — **несумісність** | «Потрібне оновлення Kilogram» і звіт |
| `Reconnecting` ↔ `Established` по колу; `phoneCallDiscardReasonDisconnect` | Мережа | — |

Важливо: усі сучасні рушії `tgcalls` повертають `getLastError() = ""` (`InstanceV2Impl`, `InstanceV2ReferenceImpl`, `InstanceV2CompatImpl`, `InstanceV2PumpImpl`). `ERROR_INCOMPATIBLE` і `ERROR_AUDIO_IO`, які ще обробляє Desktop ([`handleControllerError`](https://github.com/telegramdesktop/tdesktop/blob/dev/Telegram/SourceFiles/calls/calls_call.cpp)), лишилися від `libtgvoip` і `InstanceImpl`. Рядки з лічильниками для двох останніх рядків таблиці — це наша пропозиція. Їх треба віддавати з хоста рушія через IPC: тексти логів WebRTC ми не пишемо (див. 2.2), тож треба патч або хук у `tgcalls`. **Евристику ще треба перевірити на стенді** (CLI `tgcalls` уміє `--version` і `--version2` для перехресних тестів версій, а також `--custom-params`).

---

## 9. Пуші на Android

Джерело: [api/push-updates](https://core.telegram.org/api/push-updates), [`account.registerDevice`](https://core.telegram.org/method/account.registerDevice) (`flags no_muted token_type token app_sandbox secret other_uids`).

- **FCM (`token_type = 2`) із `secret`.** «an optional encryption key used to encrypt push notifications can be passed to account.registerDevice (`secret`)… used to encrypt the payloads using MTProto v2». Вміст — JSON з полем `p` (base64url). Усередині — `auth_key_id` (молодші 8 байтів SHA1(`secret`)) ‖ `msg_key` ‖ шифротекст MTProto 2.0 з `x = 8`, а розшифрований текст починається з 32-бітної довжини JSON. Так робить Telegram Android ([`PushListenerController.java:123-148`](https://github.com/DrKLO/Telegram/blob/master/TMessagesProj/src/main/java/org/telegram/messenger/PushListenerController.java)). Перевірки — як для MTProto (розділ 4). Google бачить час, розмір і застосунок, але не вміст. Усередині є `loc_key` і `loc_args`, де `MESSAGE_TEXT` несе текст. Поки Kilogram заблоковано, ці поля ігноруються. Вхідний дзвінок — `loc_key` `PHONE_CALL_REQUEST`.
- **Без Google.**
  - `token_type = 4` (Simple Push): «can also be used by an open source push notification spec like UnifiedPush». Сервер робить PUT з `version=number`, тобто лише сигнал «забери оновлення через MTProto». Для приватності це ідеально (жодного вмісту в пуш-сервера), але **жодного клієнта, що робить так із Telegram, я не знайшов**. В офіційному Android є лише `PUSH_TYPE_FIREBASE = 2` і `PUSH_TYPE_HUAWEI = 13`; гілки Telegram-FOSS на GitHub UnifiedPush не містять. Перевірити на ділі (наприклад, з дистрибутором ntfy) — задача фази 1.
  - `token_type = 10` (Web Push, RFC 8291): `endpoint`, `keys.p256dh`, `keys.auth`. Шифрований вміст через ECDH; для дистрибуторів UnifiedPush, що вміють Web Push, — теоретично. **Не перевірено.**
  - `token_type = 7` («MTProto separate session») у документації лише згадано, без опису.
  - **Постійне з'єднання** — foreground service з живим MTProto. Працює завжди, але це постійне сповіщення й батарея. Тип FGS для «просто з'єднання» (`specialUse` чи `remoteMessaging`) — питання до політики Google Play; для F-Droid це не обмеження.
- **Конфлікт з інваріантами.** Якщо процес Kilogram убито, а Kilogram заблоковано, ключа авторизації в пам'яті немає: він під паролем (інваріант 2). Пуш розбудить застосунок, але підключитися до MTProto й отримати `updatePhoneCall` той не зможе, доки користувач не розблокує. Розшифрувати FCM-вміст теж можна лише тоді, коли `secret` доступний без пароля (Keystore без автентифікації користувача). Чи доставляє сервер `updatePhoneCall` повторно на нове з'єднання під час дзвінка — **не перевірено**. Див. питання 2 у розділі 12.

---

## 10. Що ламає (чи ускладнює) рішення власника

**Ламає — нічого не знайдено.** Своє ядро на grammers і рушій на WebRTC в окремому процесі реалізовні. Ускладнення з доказами:

1. **Злити зміни в grammers назад неможливо.** Шаблон PR і README забороняють внески від ШІ ([`.forgejo/pull_request_template.md`](https://codeberg.org/Lonami/grammers/src/commit/11e13a989a754f9cf01a798480a2e20ce9e5b1fd/.forgejo/pull_request_template.md)). Форк — не «готові тримати», а **з першого дня й назавжди**, з ручним перенесенням оновлень шару й виправлень з upstream.
2. **«Аудит `grammers-crypto`» замало: треба доробляти протокол.** Відсутні перевірки `msg_id` (replay), padding і довжини; немає PFS; немає `zeroize`; `Debug` з `auth_key`; логи з вмістом повідомлень на WARN; паніки на даних мережі; SRP з серверною випадковістю (розділ 4). Це 4–7 тижнів зміцнення до фази ядра.
3. **`ntgcalls` як вибір відпадає за головним критерієм** (розділ 7.1). `tgcalls` не має ні C API, ні самостійної збірки, тож у ціну рішення додаються хост рушія на C++, IPC і система збірки WebRTC під три цілі — найризикованіша частина за строками.
4. **`isolatedProcess` на Android означає не лише «без мережі».** Немає аудіо, камери, MediaCodec і GPU. Потрібні передача сокетів (дозволено SELinux, створення — ні), проксі аудіо й відео через спільну пам'ять, патчі мережевого шару `tgcalls` і програмні відеокодеки (розділ 7.2). Офіційний клієнт так не робить; готового рецепта немає, найближчий аналог — рендерер Chromium.
5. **«Версія протоколу» не є одним номером.** Сервер обирає версію з перетину й веде A/B; поведінку змінюють `custom_parameters`. `tgcalls` змінюється щотижня (WebRTC M159, AV1, DRED). CI мусить стежити за реєстрами `Register<…>`, SHA `tgcalls` і ключами `custom_parameters` (розділ 8.2), а оновлення рушія стає регулярною роботою.
6. **logcat на Android** (розділ 2.2). WebRTC пише туди завжди, і це вимикається лише на рівні збірки чи патча.
7. **«Онлайн при блокуванні» не переживає смерті процесу на Android** (розділ 9) — потрібне рішення власника.

---

## 11. Рекомендація й оцінка обсягу

### 11.1. Рекомендація

1. **Форк grammers одразу** як крейти workspace Kilogram з notice і upstream як `remote`. Без фіч `fs` і `sqlite-storage`. Свій `Session` поверх `kg-store`. Перед фазою ядра — зміцнення за розділом 4: перевірки за guidelines, PFS, `zeroize`, без `Debug` ключів, без вмісту в логах, паніки → помилки, фазинг.
2. **Рушій — `tgcalls`**, версія — та, на яку вказує Telegram Desktop (зараз `calls-engine`, `1559f6d0`). Реєструвати ті самі рушії, що Desktop і Android: `InstanceV2Impl` і `InstanceV2ReferenceImpl` (версії 7–13). WebRTC — `tg_owt` для desktop; для Android — рецепт `TMessagesProj/jni/voip` або `tg_owt` (чи збирається `tg_owt` під Android — **не перевірено**). WebRTC збирати з вимкненим логуванням. `logPath` і `statsLogPath` — порожні. `PersistentState` — лише в пам'яті. `need_debug` автоматично не обробляти.
3. **Процес рушія:**
   - хост на C++ і IPC з кадрами довжини, розбір на боці Rust;
   - у рушії лише ключ дзвінка;
   - Linux — seccomp і Landlock без запису у файлову систему;
   - Windows — AppContainer;
   - Android — див. питання 1.
4. **Спільний DH-модуль** для секретних чатів і дзвінків; емодзі дзвінка — за TDLib (BSL-1.0).
5. **Секретні чати** — за документацією й TDLib (шар 144, потім до 151 після звірки). Автоматичні тести сумісності з TDLib на тестовому DC, ручні — з Android і iOS.
6. **CI версій** — за розділом 8.2. **Діагностика в клієнті** — за таблицею 8.3: показати «потрібне оновлення Kilogram» і запропонувати звіт.
7. **Пуші:** FCM із `secret`, плюс опційно UnifiedPush (`token_type 4`) і постійне з'єднання (див. питання 3).

### 11.2. Оцінка обсягу (оцінки, не план)

Припущення:
- людино-тижні зосередженої роботи одного досвідченого розробника, який знає C++ і WebRTC, з асистентом-ШІ;
- ШІ прискорює написання коду, але не збірку WebRTC, налагодження й тести сумісності;
- окремі пункти не перетинаються, крім позначених;
- UI на Flutter рахується лише там, де без нього не обійтися.

| Робота | Людино-тижні |
|---|---|
| Форк grammers і зміцнення: перевірки guidelines, PFS, `zeroize` і типи секретів, логи й `Debug`, паніки, SRP, ліміти gzip, фазинг, автоматизація оновлення шару | 4–7 |
| Свій `Session` поверх `kg-store`, режим «онлайн при блокуванні» для стану оновлень | 1–2 |
| Вхід: QR (`auth.exportLoginToken`), 2FA, обробка помилок | 1–2 |
| Локальний кеш (діалоги, повідомлення, користувачі, метадані медіа, `file_reference`, стан difference) — до рівня MVP | 8–14 |
| **Секретні чати** (DH, стан-машина, `seq_no` і `Resend`, перегенерація ключів, шари, TTL, знімки, видалення, файли, візуалізація) + тести сумісності | **6–10** |
| Сигналізація дзвінків у Rust (стан-машина, протокол, емодзі, політика P2P, діагностика 8.3) | 2–3 |
| Хост рушія на C++ + IPC + стани й лічильники | 2–4 |
| Збірка `tgcalls`+WebRTC: Linux / Windows / Android (3 ABI) | 2–3 / 2–4 / 3–5 |
| Пісочниця рушія на desktop (seccomp і Landlock; AppContainer) | 2–4 |
| Android `isolatedProcess`: передача сокетів чи проксі, свій ADM через спільну пам'ять, камера, кадри у Flutter, програмні кодеки | 5–9 |
| Платформи: Android Core-Telecom, FGS, CallStyle, маршрути звуку, режим блокування / Linux / Windows | 3–5 / 1–2 / 1–2 |
| Екран дзвінка у Flutter (текстури відео) | 2–3 |
| Матриця сумісності (Android, iOS, Desktop × P2P/реле × аудіо/відео) + CI версій | 2–4 |
| **Разом дзвінки** | **≈ 27–48** |
| Перша точка: 1:1 аудіо й відео на Linux без пісочниці, сумісний з офіційними клієнтами | ≈ 10–16 (входить у «разом») |

Висновок: дзвінки подовжують фазу ядра приблизно на **6–11 місяців** роботи одного розробника. Секретні чати — ще на **1,5–2,5 місяця**. Більша частина ризику припадає на збірку WebRTC і ізоляцію на Android.

---

## 12. Питання до власника

Лише ті, що не вирішуються дослідженням.

**1. Ізоляція рушія дзвінків на Android**
- (а) `isolatedProcess`: SELinux гарантує, що рушій не відкриє жодного файлу й не створить сокета. Але аудіо й камера живуть у батьківському процесі через спільну пам'ять, відеокодеки лише програмні (CPU й батарея), а мережевий шар `tgcalls` треба патчити. Плюс 5–9 тижнів і постійне перенесення патчів.
- (б) Окремий неізольований процес `:calls`: той самий UID, MediaCodec, удвічі-втричі простіше. Але зламаний рушій зможе відкрити (зашифровані) файли застосунку й мікрофон; чи зможе він читати пам'ять основного процесу — не перевірено.
- (в) Етапами: (б) як крок розробки, щоб швидше дійти до сумісності, а в реліз Android — лише (а).
- **Рекомендовано (в).** Пакети дзвінка від будь-кого, хто дзвонить, — це zero-click поверхня атаки, тож для пріоритету №1 у релізі потрібне (а). Проте (б) знімає ризик збірки й сумісності на ранньому етапі.

**2. Вхідні дзвінки, коли процес Kilogram на Android убито, а Kilogram заблоковано**
- (а) У режимі «онлайн при блокуванні» тримати процес живим через foreground service. Ключ авторизації в RAM, постійне сповіщення, витрата батареї.
- (б) Додатково загорнути ключ авторизації апаратним ключем Keystore без автентифікації користувача, щоб пуш міг підключитися сам. Це послаблює інваріанти 2 і 3: на вилученому телефоні після першого розблокування ключ стає досяжним для апаратних атак чи експлойтів.
- (в) Змиритися: поки процес мертвий, дзвінок не приходить; після розблокування — пропущений дзвінок.
- **Рекомендовано (а)** як поведінку режиму «онлайн» і (в) як запасний варіант, якщо ОС усе одно вбила процес. (б) — ні.

**3. Канал пушів на Android**
- (а) FCM із `secret`: працює надійно; Google бачить лише метадані.
- (б) UnifiedPush (`token_type 4`): жодного вмісту в пуш-сервера, але на ділі з Telegram не перевірено, і потрібна окрема програма-дистрибутор.
- (в) Лише постійне з'єднання: без третіх сторін, але батарея й постійне сповіщення.
- **Рекомендовано:** (а) за замовчуванням у збірці з Google, (б) і (в) як опції, а для збірки без Google — (в) з (б) після перевірки у фазі 1.

---

## 13. Джерела

**grammers**
- [codeberg.org/Lonami/grammers](https://codeberg.org/Lonami/grammers) — коміт [`11e13a98`](https://codeberg.org/Lonami/grammers/src/commit/11e13a989a754f9cf01a798480a2e20ce9e5b1fd), [issues](https://codeberg.org/Lonami/grammers/issues), [README](https://codeberg.org/Lonami/grammers/src/commit/11e13a989a754f9cf01a798480a2e20ce9e5b1fd/README.md), [шаблон PR](https://codeberg.org/Lonami/grammers/src/commit/11e13a989a754f9cf01a798480a2e20ce9e5b1fd/.forgejo/pull_request_template.md)
- Файли: [`session.rs`](https://codeberg.org/Lonami/grammers/src/commit/11e13a989a754f9cf01a798480a2e20ce9e5b1fd/grammers-session/src/session.rs), [`grammers-session/Cargo.toml`](https://codeberg.org/Lonami/grammers/src/commit/11e13a989a754f9cf01a798480a2e20ce9e5b1fd/grammers-session/Cargo.toml), [`storages/sqlite.rs`](https://codeberg.org/Lonami/grammers/src/commit/11e13a989a754f9cf01a798480a2e20ce9e5b1fd/grammers-session/src/storages/sqlite.rs), [`types.rs`](https://codeberg.org/Lonami/grammers/src/commit/11e13a989a754f9cf01a798480a2e20ce9e5b1fd/grammers-session/src/types.rs), [`message_box/mod.rs`](https://codeberg.org/Lonami/grammers/src/commit/11e13a989a754f9cf01a798480a2e20ce9e5b1fd/grammers-session/src/message_box/mod.rs), [`grammers-client/Cargo.toml`](https://codeberg.org/Lonami/grammers/src/commit/11e13a989a754f9cf01a798480a2e20ce9e5b1fd/grammers-client/Cargo.toml), [`client/files.rs`](https://codeberg.org/Lonami/grammers/src/commit/11e13a989a754f9cf01a798480a2e20ce9e5b1fd/grammers-client/src/client/files.rs), [`client/messages.rs`](https://codeberg.org/Lonami/grammers/src/commit/11e13a989a754f9cf01a798480a2e20ce9e5b1fd/grammers-client/src/client/messages.rs), [`client/auth.rs`](https://codeberg.org/Lonami/grammers/src/commit/11e13a989a754f9cf01a798480a2e20ce9e5b1fd/grammers-client/src/client/auth.rs), [`grammers-crypto/src/lib.rs`](https://codeberg.org/Lonami/grammers/src/commit/11e13a989a754f9cf01a798480a2e20ce9e5b1fd/grammers-crypto/src/lib.rs), [`auth_key.rs`](https://codeberg.org/Lonami/grammers/src/commit/11e13a989a754f9cf01a798480a2e20ce9e5b1fd/grammers-crypto/src/auth_key.rs), [`rsa.rs`](https://codeberg.org/Lonami/grammers/src/commit/11e13a989a754f9cf01a798480a2e20ce9e5b1fd/grammers-crypto/src/rsa.rs), [`two_factor_auth.rs`](https://codeberg.org/Lonami/grammers/src/commit/11e13a989a754f9cf01a798480a2e20ce9e5b1fd/grammers-crypto/src/two_factor_auth.rs), [`authentication.rs`](https://codeberg.org/Lonami/grammers/src/commit/11e13a989a754f9cf01a798480a2e20ce9e5b1fd/grammers-mtproto/src/authentication.rs), [`mtp/encrypted.rs`](https://codeberg.org/Lonami/grammers/src/commit/11e13a989a754f9cf01a798480a2e20ce9e5b1fd/grammers-mtproto/src/mtp/encrypted.rs), [`manual_tl.rs`](https://codeberg.org/Lonami/grammers/src/commit/11e13a989a754f9cf01a798480a2e20ce9e5b1fd/grammers-mtproto/src/manual_tl.rs)
- [github.com/Lonami/grammers](https://github.com/Lonami/grammers) (заархівовано); [crates.io/crates/grammers-client](https://crates.io/crates/grammers-client)

**Документація Telegram**
- [MTProto security guidelines](https://core.telegram.org/mtproto/security_guidelines), [auth_key](https://core.telegram.org/mtproto/auth_key), [PFS](https://core.telegram.org/api/pfs), [SRP](https://core.telegram.org/api/srp), [account.password](https://core.telegram.org/constructor/account.password), [layers](https://core.telegram.org/api/layers)
- [End-to-end (секретні чати)](https://core.telegram.org/api/end-to-end), [PFS секретних чатів](https://core.telegram.org/api/end-to-end/pfs), [seq_no](https://core.telegram.org/api/end-to-end/seq_no), [схема end-to-end](https://core.telegram.org/schema/end-to-end)
- [Calls](https://core.telegram.org/api/calls), [voice-calls](https://core.telegram.org/api/end-to-end/voice-calls), [video-calls](https://core.telegram.org/api/end-to-end/video-calls), [group-calls (E2E)](https://core.telegram.org/api/end-to-end/group-calls), [phone.requestCall](https://core.telegram.org/method/phone.requestCall), [phone.acceptCall](https://core.telegram.org/method/phone.acceptCall)
- [Push updates](https://core.telegram.org/api/push-updates), [account.registerDevice](https://core.telegram.org/method/account.registerDevice)
- [TDLib setTdlibParameters](https://core.telegram.org/tdlib/docs/classtd_1_1td__api_1_1set_tdlib_parameters.html)

**TDLib**
- [github.com/tdlib/td](https://github.com/tdlib/td) (BSL-1.0): [`SecretChatLayer.h`](https://github.com/tdlib/td/blob/master/td/telegram/SecretChatLayer.h), [`CallActor.cpp`](https://github.com/tdlib/td/blob/master/td/telegram/CallActor.cpp), [`secret_api.tl`](https://github.com/tdlib/td/blob/master/td/generate/scheme/secret_api.tl), [історія `telegram_api.tl`](https://github.com/tdlib/td/commits/master/td/generate/scheme/telegram_api.tl)

**Офіційні клієнти**
- Telegram Android [`4a0740dc`](https://github.com/DrKLO/Telegram/tree/4a0740dc2a41e53bbb563eee9dafdcf3999bb8d7): [`org_telegram_messenger_voip_Instance.cpp`](https://github.com/DrKLO/Telegram/blob/4a0740dc2a41e53bbb563eee9dafdcf3999bb8d7/TMessagesProj/jni/voip/org_telegram_messenger_voip_Instance.cpp), [`VoIPService.java`](https://github.com/DrKLO/Telegram/blob/4a0740dc2a41e53bbb563eee9dafdcf3999bb8d7/TMessagesProj/src/main/java/org/telegram/messenger/voip/VoIPService.java), [`PushListenerController.java`](https://github.com/DrKLO/Telegram/blob/master/TMessagesProj/src/main/java/org/telegram/messenger/PushListenerController.java), [`SecretChatHelper.java`](https://github.com/DrKLO/Telegram/blob/master/TMessagesProj/src/main/java/org/telegram/messenger/SecretChatHelper.java), [`EncryptionKeyEmojifier.java`](https://github.com/DrKLO/Telegram/blob/master/TMessagesProj/src/main/java/org/telegram/messenger/voip/EncryptionKeyEmojifier.java)
- Telegram Desktop: [`calls_call.cpp`](https://github.com/telegramdesktop/tdesktop/blob/dev/Telegram/SourceFiles/calls/calls_call.cpp), [`.gitmodules`](https://github.com/telegramdesktop/tdesktop/blob/dev/.gitmodules), [історія `api.tl`](https://github.com/telegramdesktop/tdesktop/commits/dev/Telegram/SourceFiles/mtproto/scheme/api.tl)
- Telegram iOS: [`OngoingCallThreadLocalContext.mm`](https://github.com/TelegramMessenger/Telegram-iOS/blob/master/submodules/TgVoipWebrtc/Sources/OngoingCallThreadLocalContext.mm), [`OngoingCallContext.swift`](https://github.com/TelegramMessenger/Telegram-iOS/blob/master/submodules/TelegramVoip/Sources/OngoingCallContext.swift)

**Рушії дзвінків**
- [TelegramMessenger/tgcalls](https://github.com/TelegramMessenger/tgcalls) (`development` [`690e8150`](https://github.com/TelegramMessenger/tgcalls/tree/690e8150f36ce6d7144cc11aa12217a31f1f3e5d), `calls-engine` [`1559f6d0`](https://github.com/TelegramMessenger/tgcalls/commit/1559f6d02deec2b4270cbda62d3e778d841a8eaf)): [`Instance.h`](https://github.com/TelegramMessenger/tgcalls/blob/690e8150f36ce6d7144cc11aa12217a31f1f3e5d/tgcalls/Instance.h), [`Instance.cpp`](https://github.com/TelegramMessenger/tgcalls/blob/690e8150f36ce6d7144cc11aa12217a31f1f3e5d/tgcalls/Instance.cpp), [`LogSinkImpl.cpp`](https://github.com/TelegramMessenger/tgcalls/blob/690e8150f36ce6d7144cc11aa12217a31f1f3e5d/tgcalls/LogSinkImpl.cpp), [`v2/InstanceV2ReferenceImpl.cpp`](https://github.com/TelegramMessenger/tgcalls/blob/690e8150f36ce6d7144cc11aa12217a31f1f3e5d/tgcalls/v2/InstanceV2ReferenceImpl.cpp), [`v2/InstanceV2Impl.cpp`](https://github.com/TelegramMessenger/tgcalls/blob/690e8150f36ce6d7144cc11aa12217a31f1f3e5d/tgcalls/v2/InstanceV2Impl.cpp), [`v2/NativeNetworkingImpl.cpp`](https://github.com/TelegramMessenger/tgcalls/blob/690e8150f36ce6d7144cc11aa12217a31f1f3e5d/tgcalls/v2/NativeNetworkingImpl.cpp), [`group/GroupInstanceImpl.h`](https://github.com/TelegramMessenger/tgcalls/blob/690e8150f36ce6d7144cc11aa12217a31f1f3e5d/tgcalls/group/GroupInstanceImpl.h), [`CLAUDE.md`](https://github.com/TelegramMessenger/tgcalls/blob/development/CLAUDE.md), [`LICENSE`](https://github.com/TelegramMessenger/tgcalls/blob/development/LICENSE)
- [desktop-app/tg_owt](https://github.com/desktop-app/tg_owt) (BSD-3): [`rtc_base/logging.cc`](https://github.com/desktop-app/tg_owt/blob/master/src/rtc_base/logging.cc)
- [pytgcalls/ntgcalls](https://github.com/pytgcalls/ntgcalls) (`master` [`3e2f302a`](https://github.com/pytgcalls/ntgcalls/tree/3e2f302a0ecfb909f7471477e2ec85f062ec7640), `dev` [`91767924`](https://github.com/pytgcalls/ntgcalls/tree/917679241de7fdb4bd152dfad6cb07f0984397ed)): [`signaling.cpp`](https://github.com/pytgcalls/ntgcalls/blob/3e2f302a0ecfb909f7471477e2ec85f062ec7640/ntgcalls/src/signaling/signaling.cpp), [`p2p_call.cpp`](https://github.com/pytgcalls/ntgcalls/blob/3e2f302a0ecfb909f7471477e2ec85f062ec7640/ntgcalls/src/instances/p2p_call.cpp), [`outgoing_audio_channel.cpp`](https://github.com/pytgcalls/ntgcalls/blob/3e2f302a0ecfb909f7471477e2ec85f062ec7640/wrtc/src/interfaces/media/channels/outgoing_audio_channel.cpp), [`audio_device_module.cpp`](https://github.com/pytgcalls/ntgcalls/blob/3e2f302a0ecfb909f7471477e2ec85f062ec7640/wrtc/src/interfaces/media/audio_device_module.cpp), [`targets/rust/ntgcalls-sys/build.rs`](https://github.com/pytgcalls/ntgcalls/blob/3e2f302a0ecfb909f7471477e2ec85f062ec7640/targets/rust/ntgcalls-sys/build.rs), [реліз v4.0.0-beta07](https://github.com/pytgcalls/ntgcalls/releases/tag/v4.0.0-beta07)

**crates.io**
- [`ntgcalls`](https://crates.io/crates/ntgcalls), [`ntgcalls-sys`](https://crates.io/crates/ntgcalls-sys), [`tgcalls` (ankit-chaubey; обгортка ntgcalls — не плутати з офіційним)](https://crates.io/crates/tgcalls), [`layer`](https://crates.io/crates/layer), [`ferogram`](https://github.com/ankit-chaubey/ferogram), [`tdlib-rs`](https://crates.io/crates/tdlib-rs)

**Android**
- AOSP sepolicy: [`private/isolated_app.te`](https://android.googlesource.com/platform/system/sepolicy/+/refs/heads/main/private/isolated_app.te), [`private/isolated_app_all.te`](https://android.googlesource.com/platform/system/sepolicy/+/refs/heads/main/private/isolated_app_all.te)
- [`<service>` у маніфесті](https://developer.android.com/guide/topics/manifest/service-element), [типи foreground service](https://developer.android.com/develop/background-work/services/fgs/service-types), [Core-Telecom](https://developer.android.com/develop/connectivity/telecom/voip-app/telecom), [інтеграція з журналом дзвінків](https://developer.android.com/develop/connectivity/telecom/call-log-integration), [зміни поведінки Android 14](https://developer.android.com/about/versions/14/behavior-changes-14)
