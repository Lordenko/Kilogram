# R3 — Безпека Kilogram

## 1. Заголовок

- **Блок:** R3 — безпека (фаза 0).
- **Дата перевірки фактів:** 09/12/2026. Версії крейтів, пакетів і документації — станом на цю дату.
- **Позначки.** «Не перевірено» — факт не вдалося підтвердити першоджерелом; причину вказано поруч. «Перевірено на хості» — команда на машині власника: Arch, ядро 7.2.6-arch2-1, systemd 261, Hyprland з пакета 0.57.2.
- **Питання блоку:**
  - референси: Partisan Telegram, Molly, Telegram Desktop проти Telegram Android, Signal Desktop проти Recall;
  - Android, Windows 11, Linux/Hyprland;
  - Rust-крейти й ланцюг постачання;
  - SQLCipher і стирання окремих повідомлень;
  - формат медіа;
  - онлайн-режим при блокуванні;
  - купа Dart;
  - медіа як поверхня атаки;
  - недовірені дизайни;
  - пошук і метадані.
- **Межі.** Стек не обираю заново, а деталізую й шукаю, що його ламає. Що ламає — у розділі 4.

---

## 2. Головні висновки

1. **Стек тримається, але не «з коробки».**
   - SQLCipher через `rusqlite` безпечний лише з конкретним набором PRAGMA і прапорців збірки (§3.6): сирий ключ, `cipher_memory_security = ON`, `secure_delete = ON`, `secure-delete` у FTS5, обрізання WAL при блокуванні, `cipher_log_level = NONE`.
   - Без останнього SQLCipher з 4.6.0 пише попередження в logcat.
2. **Інваріант 16 у чинному формулюванні недосяжний засобами SQLCipher.**
   - Формулювання: «стерте таймером не відновлюється зі старих сторінок флешу навіть із ключем бази».
   - SQLCipher перешифровує сторінку тим самим ключем із новим IV. Стара копія сторінки на флеші розшифровується ключем бази.
   - Ключі «на чат» чи «на повідомлення» всередині тієї ж бази не рятують: старі сторінки містять і ці ключі.
   - Працює лише ключ, що живе в місці, яке справді стирається, — апаратному: Keystore, TPM NV.
   - На Android це часткова гарантія: застосунок не може попросити `ROLLBACK_RESISTANCE`. На Linux без TPM — гарантії немає (§3.7).
3. **«У пам'яті лишається лише ключ авторизації» — неточно.**
   - Онлайн-режим тримає ще: сіль і стан сесії MTProto, `pts`/`qts`, конфіг DC, секрет пушів, відкритий ключ «вхідної скриньки» і транзитні буфери з розшифрованими оновленнями.
   - На Android ОС може вбити процес. Тоді ключа авторизації вже немає, і застосунок фактично в суворому режимі до розблокування (§3.9).
4. **Купу Dart стирає лише смерть процесу.**
   - Рушій Flutter за замовчуванням залишає Dart VM у процесі після знищення engine (`leak_vm = true`). Обнулення звільненої купи не задокументовано.
   - Отже, онлайн-режим при блокуванні без залишків тексту в пам'яті вимагає **двох процесів**: ядро з ключем авторизації живе, UI-процес Flutter убивається. Для `flutter_rust_bridge` це означає IPC (§3.10, розділ 4).
5. **Апаратний ключ — «перець», а не замок від root.**
   - Android: HMAC-ключ у StrongBox чи TEE поверх Argon2id (патерн Molly) з `setUnlockedDeviceRequired(true)` на Android 15+. На 12–14 там задокументовані баги.
   - Windows: TPM через Platform Crypto Provider. Anti-hammering 32 спроби, але адміністратор скидає лічильник.
   - Linux: TPM2 доступний лише членам групи `tss` (перевірено на хості), тому опційний.
   - Ліміт спроб у самому застосунку root обходить. Захищають лише сильний пароль і апаратне тротлінгування.
6. **Сповіщення — найбрудніший канал витоку на всіх трьох ОС.**
   - Android при ввімкненій «Історії сповіщень» пише заголовок і текст у `/data/system_ce/<user>/notification_history` і тримає добу.
   - Windows зберігає payload тостів відкритим XML у `wpndatabase.db`.
   - mako, dunst і swaync тримають історію в пам'яті, і її читає будь-який процес користувача.
   - Висновок: сповіщення без вмісту за замовчуванням.
7. **Захоплення екрана.**
   - Android: `FLAG_SECURE` — справжній бар'єр проти програмного захоплення.
   - Windows: `WDA_EXCLUDEFROMCAPTURE` — Microsoft прямо пише «no guarantee». Recall його поважає. Signal зазначає, що прапорець заважає засобам доступності.
   - Hyprland: застосунок **сам не може** виключити себе із захоплення. Стандартного протоколу немає, лише чернетки MR.
   - Правило в Hyprland тепер називається `no_screen_share` (з 0.53), а з 0.55 конфіг на Lua. Назва `noscreenshare` у брифі застаріла.
8. **Zero-click через декодери зображень — задокументована практика.** Приклади: CVE-2023-4863 libwebp, BLASTPASS, FORCEDENTRY, LANDFALL (CVE-2025-21042), DNG у ланцюжку з WhatsApp.
   - Рушій Flutter декодує зображення власними C/C++-кодеками в процесі (Flutter 3.13.4 латав CVE-2023-4863). Тому недовірені байти в `Image.memory`/`instantiateImageCodec` не передаємо.
   - Зображення декодуються в Rust (`image-webp`, `png`, `zune-jpeg` — без C), у Flutter іде сирий RGBA.
   - Відео й аудіо — платформний декодер або ізольований процес.
9. **Офіційні Flutter-плагіни порушують інваріант 1.** `image_picker` (Android) копіює вибрані файли в `getCacheDir()`, `camera_android_camerax` створює тимчасові файли там же. Потрібен свій платформний код.
10. **Ланцюг постачання сховища.**
    - C-код SQLCipher у `libsqlite3-sys` приходить із стороннього крейта `sqlcipher-src` (=421.0.0, SQLCipher 4.21.0). Крейт має **одного власника** на crates.io, не Zetetic і не мейнтейнерів rusqlite.
    - Криптопровайдер — OpenSSL (системний чи vendored).
    - Обидва треба закріпити версією, звірити з upstream і провести через `cargo-vet`.
11. **Дизайни.**
    - «Без мережі» — правильне рішення: BetterDiscord офіційно заохочує віддалений `@import` і сам попереджає «Do not abuse remote resources to gather user information».
    - Але «шрифти всередині файла» означає, що недовірений шрифт розбирає FreeType/HarfBuzz у процесі (CVE-2025-27363 експлуатувалась). Рекомендую лише вбудовані шрифти.
12. **Онлайн при блокуванні.**
    - Хмарні оновлення: не писати, добирати `updates.getDifference` після розблокування.
    - Секретні чати: сервер видаляє все підтверджене й усе старше 7 днів. Тому або не підтверджувати `qts`, поки заблоковано (працює, якщо блокування коротше 7 днів), або HPKE-«скринька» для сирих `encryptedMessage`. Рекомендую гібрид (§3.9).

---

## 3. Розділи за питаннями

### 3.1 Референси

| Проєкт | Що робить із локальними даними | Що взяти | Що не повторювати |
|---|---|---|---|
| **Molly** (форк Signal, репозиторій оновлено 04.12.2026) | Argon2id, калібрований на ~3000 мс (мінімум t=4; паралелізм — CPU−1). Вихід проходить HMAC-SHA256 ключем Keystore, у StrongBox, якщо є. При зміні пароля створюється новий alias, старий видаляється ([PassphraseBasedKdf.java](https://github.com/mollyim/mollyim-android/blob/HEAD/app/src/main/java/org/thoughtcrime/securesms/crypto/PassphraseBasedKdf.java)). Ключ бази загорнуто через Keystore, «As soon as Molly is locked, the encryption key is wiped from memory» ([wiki](https://github.com/mollyim/mollyim-android/wiki/Data-Encryption-At-Rest)). Після блокування [WipeMemoryService](https://github.com/mollyim/mollyim-android/blob/HEAD/app/src/main/java/org/thoughtcrime/securesms/service/WipeMemoryService.java) убиває процес, а новий процес займає й перезаписує вільну пам'ять. Чесно пише: «Until it's unlocked, Molly cannot receive notifications or calls». FGS типу `remoteMessaging` | Схема «Argon2id → HMAC апаратним ключем». Ротація alias при зміні пароля. Вбивство процесу при блокуванні | `allowBackup="true"` у маніфесті: шифротекст іде в бекап. Ми цього не робимо (§3.2.6) |
| **Partisan Telegram** (wrwrabbit, оновлено 01.12.2026) | Фальшиві паролі з діями ([fakepasscode](https://github.com/wrwrabbit/Partisan-Telegram-Android/tree/master/TMessagesProj/src/main/java/org/telegram/messenger/fakepasscode)): `LogOut`, `HideAccount`, `RemoveChats`, `ClearCache`, `ClearDownloads`, `ClearDrafts`, `DeleteContacts`, `TerminateOtherSessions`, `Sms`, `TelegramMessage`, `DeleteOtherFakePasscodes` тощо. Окремо — лічильник поганих спроб, rootbeer, «секретні групи». З 2025 року [fileprotection](https://github.com/wrwrabbit/Partisan-Telegram-Android/tree/master/TMessagesProj/src/main/java/org/telegram/messenger/partisan/fileprotection): ключі SQLCipher і токена випадкові, загорнуті AES-GCM ключем Keystore із `setUserAuthenticationRequired(false)`, **не прив'язані до пароля**. Опція «не зберігати чати на пристрої» | Каталог дій примусу; «не зберігати на пристрої»; дія `DeleteOtherFakePasscodes`, щоб не лишати слідів | Ключ сховища без прив'язки до пароля: з root чи експлойтом на AFU-пристрої дані відкриваються без пароля. Партизанський захист спрямований на огляд і примус, не на криміналістику |
| **Telegram Desktop** | Локальний пароль шифрує локальний ключ: PBKDF2-HMAC-SHA512, 100 000 ітерацій. **При порожньому паролі — 1 ітерація**, тобто лише обфускація. З 09.2026 додано обгортку з пам'ятежорстким KDF: Argon2id 64 MiB t=8 p=1 (t=4 на Win x86) або scrypt N=131072 ([storage_file_utilities.cpp](https://github.com/telegramdesktop/tdesktop/blob/dev/Telegram/SourceFiles/storage/details/storage_file_utilities.cpp)) | Підтвердження, що ринок іде до Argon2id | Режим «без пароля = шифрування» — це хибне відчуття захисту |
| **Telegram Android** | Пароль — лише замок UI: SHA256(salt+pass+salt) у налаштуваннях ([SharedConfig.java](https://github.com/DrKLO/Telegram/blob/master/TMessagesProj/src/main/java/org/telegram/messenger/SharedConfig.java)). `cache4.db` — **звичайний SQLite без шифрування**, хоч і з `PRAGMA secure_delete = ON`, `temp_store = MEMORY`, `journal_mode = WAL` ([MessagesStorage.java](https://github.com/DrKLO/Telegram/blob/master/TMessagesProj/src/main/java/org/telegram/messenger/MessagesStorage.java)) | Набір PRAGMA проти залишків | Замок без шифрування |
| **Signal Desktop** | На Windows 11 «Screen security» за замовчуванням: DRM-прапорець вікна, тобто `setContentProtection` Electron → `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)` ([блог](https://signal.org/blog/signal-doesnt-recall/), [Electron](https://www.electronjs.org/docs/latest/api/base-window)). Вимкнення — лише з попередженням і підтвердженням. Ключ бази з 07.2024 — через Electron `safeStorage` ([коміт](https://github.com/signalapp/Signal-Desktop/commit/e87eaff94824878ed432274bb598af9536709e9c)) | Захист за замовчуванням із чесним шляхом вимкнення для людей із засобами доступності | `safeStorage` = DPAPI / Secret Service; від шкідника під тим самим користувачем не захищає (§3.3, §3.4) |

### 3.2 Android

#### 3.2.1 Keystore і StrongBox

- **Межі Keystore.** Матеріал ключа не потрапляє в процес застосунку. Проте скомпрометована ОС може *користуватися* ключем: виконувати операції від імені застосунку ([Keystore](https://developer.android.com/privacy-and-security/keystore)). Апаратний ключ, отже, не дає root вкрасти ключ, але не заважає ним користуватися.
- **Вимоги до StrongBox:**
  - окремий CPU, захищене сховище, TRNG, захищений таймер;
  - підтримує AES-128/256, HMAC-SHA256 (ключ 8–64 Б), RSA-2048, ECDSA/ECDH P-256, 3DES;
  - повільніший за TEE.
- **Перевірка й відмова.** Наявність — `FEATURE_STRONGBOX_KEYSTORE`; запит через `setIsStrongBoxBacked(true)`. Якщо StrongBox немає, генерація кидає `StrongBoxUnavailableException`. Тоді відкат на TEE.
- **`ROLLBACK_RESISTANCE`.** Тег KeyMint гарантує, що ключ після `deleteKey()` «permanently deleted». Без нього ключ «could be deleted and then restored from backup», а реалізаціям підтримувати тег «not required» ([Tag.aidl](https://android.googlesource.com/platform/hardware/interfaces/+/refs/heads/main/security/keymint/aidl/android/hardware/security/keymint/Tag.aidl)).
  - У публічному Java-шляху фреймворку (`AndroidKeyStoreKeyGeneratorSpi`, [KeyStore2ParameterUtils](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/main/keystore/java/android/security/keystore2/KeyStore2ParameterUtils.java)) я не знайшов, як застосунку цей тег попросити.
  - **Висновок:** видалення ключа Keystore не гарантовано незворотне. Хто має root і може відновити блоб з образу флешу, теоретично поверне ключ. Це межа для інваріантів 5 і 16.

#### 3.2.2 `setUnlockedDeviceRequired`

Цитати з [KeyGenParameterSpec.Builder](https://developer.android.com/reference/android/security/keystore/KeyGenParameterSpec.Builder):

- **Що обмежує.** Ключ можна використовувати лише поки пристрій розблоковано.
  - Операції з відкритим ключем не обмежені.
  - Симетричні операції обмежуються лише з Android 12. До 11 включно шифрування не обмежувалось.
- **Задокументований патерн для шифрування, поки пристрій заблоковано:** «generate a key and encrypt the data in software, import the key into Keystore using `setUnlockedDeviceRequired(true)`, and zeroize the original key».
- **Баги Android 12–14** (виправлені в 15):
  - без захищеного екрана блокування ключ не генерується;
  - при знятті блокування екрана всі такі ключі видаляються;
  - розблокування не-strong біометрією (часто — обличчям) не відновлює доступ;
  - профілі.
- **Рекомендація документації:** на 12–14 застосовувати лише разом із `setUserAuthenticationRequired(true)`.
- **Реалізація.** keystore2: супер-ключ UnlockedDeviceRequired «is loaded into memory each time the user unlocks the device, and it is cleared from memory each time the user locks the device» ([super_key.rs](https://android.googlesource.com/platform/system/security/+/refs/heads/main/keystore2/src/super_key.rs)).
- **Наслідок для нас.**
  - На Android 15+ апаратний «перець» з `setUnlockedDeviceRequired(true)` вимагає спершу розблокувати сам телефон. Перебір пароля Kilogram на вилученому заблокованому телефоні впирається в тротлінг блокування екрана Android.
  - На 12–14 — або без прапорця, або разом з `setUserAuthenticationRequired(true)` + `setUserAuthenticationParameters(timeout, AUTH_DEVICE_CREDENTIAL | AUTH_BIOMETRIC_STRONG)`. Ціна: ключ інвалідується при скиданні блокування екрана.

#### 3.2.3 Біометрія та інвалідація

- **Ключ із `setUserAuthenticationRequired(true)`:**
  - стає недійсним, коли захищене блокування екрана вимкнено чи примусово скинуто;
  - ключ «на кожне використання» з біометрією — також при новій реєстрації біометрії, якщо не задано `setInvalidatedByBiometricEnrollment(false)` чи `AUTH_DEVICE_CREDENTIAL`;
  - при використанні такого ключа — `KeyPermanentlyInvalidatedException`.
- `setUserAuthenticationValidWhileOnBody` з Android 12 нічого не робить. `setMaxUsageCount` обмежує кількість використань.
- **Висновок для біометрії.** Окремий ключ «біометрія → майстер-ключ» з авторизацією на кожне використання й інвалідацією при новій реєстрації. Він обходить Argon2id, тож біометрія — зручність, яку можна примусити. Рішення — у питаннях власнику.

#### 3.2.4 FBE (CE/DE) і стан після першого розблокування

- **Сховища.** CE-сховище доступне лише після розблокування користувачем, DE — під час Direct Boot ([FBE](https://source.android.com/docs/security/features/encryption/file-based)).
- **Обов'язковість.** FBE обов'язкове для пристроїв, що виходять з Android 10+. Шифр — AES-256-XTS чи Adiantum.
- **Що після блокування.** Документація **не каже**, що ключі CE викидаються з пам'яті при блокуванні. Огляд JHU фіксує, що телефони переважно живуть у стані AFU, де ключі в пам'яті ([Zinkus, Jois, Green 2021](https://securephones.io/main.pdf)).
- **Перезавантаження при бездіяльності:**
  - Google Play services v25.14 (14.04.2025) вводить опційне перезавантаження заблокованого пристрою після 3 днів ([нотатки](https://support.google.com/product-documentation/answer/11412553));
  - GrapheneOS — за замовчуванням через 18 год ([features](https://grapheneos.org/features)).
- **Висновок.** Наш захист не покладається на BFU/AFU: майстер-ключ стирається з пам'яті при блокуванні Kilogram незалежно від стану ОС. FBE — додатковий шар.

#### 3.2.5 Екран: `FLAG_SECURE`, «Останні», знімки, доступність

- **`FLAG_SECURE`** — вміст вікна не потрапляє в знімки екрана й не показується на незахищених дисплеях ([LayoutParams](https://developer.android.com/reference/android/view/WindowManager.LayoutParams#FLAG_SECURE)). Окремо є `Activity.setRecentsScreenshotEnabled(false)` ([Activity](https://developer.android.com/reference/android/app/Activity)).
- **Детекція знімків і запису:**
  - Android 14: дозвіл `DETECT_SCREEN_CAPTURE` і `registerScreenCaptureCallback`; виявляє лише знімки апаратними кнопками ([документація](https://developer.android.com/about/versions/14/features/screenshot-detection));
  - Android 15: `WindowManager.addScreenRecordingCallback` ([документація](https://developer.android.com/about/versions/15/features#screen-recording-detection)).
  - Чи спрацьовує колбек знімка при `FLAG_SECURE`, коли сам знімок заблоковано: **не перевірено** (документація про це мовчить). Перевірити на пристрої для «сповіщення відправнику про знімок».
- **`View` ([довідник](https://developer.android.com/reference/android/view/View)):**
  - `setAccessibilityDataSensitive` пускає до вʼю лише служби доступності з `isAccessibilityTool()`. Це захист від шкідливих служб доступності — типового каналу Android-шкідників;
  - `setContentSensitivity(CONTENT_SENSITIVITY_SENSITIVE)` позначає чутливий вміст.
  - Рівні API обох методів і чи пробрасує їх Flutter: **не перевірено** (довідник у форматі md.txt не дав рівнів; Flutter — зона R2).

#### 3.2.6 Бекапи й `dataExtractionRules`

- **Правила за замовчуванням** ([Auto Backup](https://developer.android.com/identity/data/autobackup)):
  - `allowBackup` за замовчуванням `true`;
  - з Android 12 правила задає `android:dataExtractionRules` з секціями `<cloud-backup>` (атрибут `disableIfNoEncryptionCapabilities`), `<device-transfer>` і з Android 16 QPR2 `<cross-platform-transfer platform="ios">`;
  - **відсутня секція означає, що режим повністю ввімкнено**;
  - для застосунків, що цілять у 12+, на частині OEM `allowBackup="false"` не вимикає передачу пристрій-пристрій;
  - `cache` і `no_backup` виключаються завжди;
  - на старших версіях — `fullBackupContent`.
- **Рекомендація:**
  - `allowBackup="false"`;
  - `dataExtractionRules` з усіма трьома секціями, що виключають усі домени;
  - `fullBackupContent` для старших версій;
  - дані — у `getNoBackupFilesDir()`.
- **Чому навіть шифротекст не в бекап.** Стара копія загорнутого майстер-ключа + старий пароль = майстер-ключ. Зміна пароля таку копію не відкликає.

#### 3.2.7 Сповіщення

- **Історія сповіщень AOSP.** Якщо користувач увімкнув «Історію сповіщень», система пише заголовок і текст у `/data/system_ce/<user>/notification_history`. Для `MessagingStyle` — текст останнього повідомлення. Зберігання — 1 день (`HISTORY_RETENTION_DAYS`) ([NotificationHistoryDatabase.java](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/main/services/core/java/com/android/server/notification/NotificationHistoryDatabase.java)). Ми цим файлом не керуємо.
- **Рекомендація:**
  - сповіщення без імені, тексту й аватара («Нове повідомлення», «Вхідний дзвінок»);
  - без `MessagingStyle` із вмістом;
  - вміст — лише після відкриття розблокованого застосунку.
- **Пуші FCM.** Шифруються секретом із `account.registerDevice` (`secret`, MTProto v2) ([push-updates](https://core.telegram.org/api/push-updates)). Розшифровувати їх для показу вмісту не треба: вмісту не показуємо.

#### 3.2.8 Буфер обміну

- `ClipDescription.EXTRA_IS_SENSITIVE` ховає попередній перегляд на Android 13+. Документація радить ставити його всім, а з Android 12 ОС показує тост при вставці ([copy-paste](https://developer.android.com/develop/ui/views/touch-and-input/copy-paste)).
- Інші застосунки на передньому плані й IME читають буфер. Тому:
  - копіювання з секретних чатів і одноразових медіа заборонене;
  - решта — з позначкою sensitive і автоочищенням.

#### 3.2.9 Клавіатура

- `IME_FLAG_NO_PERSONALIZED_LEARNING` (`0x01000000`): «Applications need to be aware that the flag is not a guarantee, and some IMEs may not respect it» ([EditorInfo](https://developer.android.com/reference/android/view/inputmethod/EditorInfo)). Є також `setWritingToolsEnabled(false)`.
- Висновок: ставимо, але в `SECURITY.md` пишемо «просимо», а не «гарантуємо».

#### 3.2.10 Плагіни Flutter, що пишуть на диск

- **`image_picker_android`** копіює вибраний файл у `new File(context.getCacheDir(), uuid)`. У коді є TODO, що `deleteOnExit` на Android ненадійний ([FileUtils.java](https://github.com/flutter/packages/blob/main/packages/image_picker/image_picker_android/android/src/main/java/io/flutter/plugins/imagepicker/FileUtils.java)).
- **`camera_android_camerax`** робить `File.createTempFile(..., getCacheDir())` ([SystemServicesManager.java](https://github.com/flutter/packages/blob/main/packages/camera/camera_android_camerax/android/src/main/java/io/flutter/plugins/camerax/SystemServicesManager.java)).
- **Висновок.** Обидва кладуть відкритий вміст на диск і порушують інваріант 1. Потрібен свій Kotlin-шар:
  - вибір через системний picker → `ContentResolver.openInputStream` → потік прямо в Rust → зашифроване сховище;
  - камера — захоплення в пам'ять.
  - Точні API CameraX для захоплення в пам'ять: **не перевірено** (поза межами часу; R2/фаза 1).

#### 3.2.11 Ізольовані процеси

- **`android:isolatedProcess="true"`** — сервіс без дозволів, зв'язок лише через Service API. `android:process` задає окремий процес ([service-element](https://developer.android.com/guide/topics/manifest/service-element)).
- **FGS для онлайн-режиму:** тип `remoteMessaging` (`FOREGROUND_SERVICE_REMOTE_MESSAGING`) ([типи FGS](https://developer.android.com/develop/background-work/services/fgs/service-types)). Чи діють для нього часові ліміти, як для `dataSync`: **не перевірено**. Сторінку типів читав, окремої сторінки лімітів не знайшов; перевірити у фазі 1.
- **`RLIMIT_MEMLOCK` для застосунків Android:** **не перевірено** (немає першоджерела). Виміряти на пристрої до того, як покладатися на `mlock`.

### 3.3 Windows 11

#### 3.3.1 TPM через NCrypt (Platform Crypto Provider)

- **Провайдер.** `MS_PLATFORM_CRYPTO_PROVIDER` = `L"Microsoft Platform Crypto Provider"` — сховище ключів у TPM ([NCryptOpenStorageProvider](https://learn.microsoft.com/en-us/windows/win32/api/ncrypt/nf-ncrypt-ncryptopenstorageprovider)).
- **Прапорці `NCryptCreatePersistedKey`.** `NCRYPT_REQUIRE_VBS_FLAG`, `NCRYPT_PREFER_VBS_FLAG`, `NCRYPT_USE_PER_BOOT_KEY_FLAG` позначено як **prerelease**; вони вимагають VBS, TPM 2.0 і UEFI Secure Boot ([NCryptCreatePersistedKey](https://learn.microsoft.com/en-us/windows/win32/api/ncrypt/nf-ncrypt-ncryptcreatepersistedkey)). Покладатися на них у v1 не варто.
- **Властивості ключа.** `NCRYPT_UI_POLICY_PROPERTY` існує ([властивості](https://learn.microsoft.com/en-us/windows/win32/seccng/key-storage-property-identifiers)). Чи можна в PCP-ключа поставити PIN-авторизацію, яку перевіряє TPM із тротлінгом: **не перевірено** (потрібен пристрій).
- **Anti-hammering** ([TPM fundamentals](https://learn.microsoft.com/en-us/windows/security/hardware-security/tpm/tpm-fundamentals)):
  - Windows налаштовує TPM 2.0 на блокування після 32 невдач і «забуває» одну невдачу раз на 10 хв;
  - пароль власника TPM Windows за замовчуванням зберігає локально, тож адміністратор може скинути блокування.
  - Висновок: TPM зупиняє офлайн-перебір з образу диска (потрібен саме цей TPM), але не адміністратора на цьому ПК.

#### 3.3.2 Windows Hello

- **API.** `KeyCredentialManager` — RSA-2048, підпис «PKCS #1 RSA PSS with SHA256» ([KeyCredentialManager](https://learn.microsoft.com/en-us/uwp/api/windows.security.credentials.keycredentialmanager), [RequestSignAsync](https://learn.microsoft.com/en-us/uwp/api/windows.security.credentials.keycredential.requestsignasync)). Нові перевантаження з `KeyCredentialCacheConfiguration` / `ChallengeResponseKind` — prerelease.
- **Проблема для виведення ключа.** KeePassXC виводить ключ як SHA-256 від підпису `RequestSignAsync` ([WindowsHello.cpp](https://github.com/keepassxreboot/keepassxc/blob/develop/src/quickunlock/WindowsHello.cpp)), тобто розраховує на детермінований підпис. PSS за визначенням рандомізований.
  - Детермінований підпис на практиці: **не перевірено**. Суперечність між документацією й робочим кодом треба розв'язати тестом на пристрої.
  - Поки не перевірено — Hello лише як «ворота» над PCP-ключем, а не як джерело ключа.

#### 3.3.3 DPAPI

- `CryptProtectData` захищає від інших користувачів: «only a user with the same logon credential» ([DPAPI](https://learn.microsoft.com/en-us/windows/win32/api/dpapi/nf-dpapi-cryptprotectdata)).
- Google: «DPAPI does not protect against malicious applications able to execute code as the logged in user» ([Chrome App-Bound Encryption](https://security.googleblog.com/2024/07/improving-security-of-chrome-cookies-on.html)). Electron `safeStorage` на Windows: «not from other apps running in the same userspace» ([safeStorage](https://www.electronjs.org/docs/latest/api/safe-storage)).
- **Висновок.** DPAPI — не наш шар. Пароль + TPM.

#### 3.3.4 Захоплення екрана і Recall

- **`SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)`** ([документація](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowdisplayaffinity)):
  - значення `0x11`, з Windows 10 2004; на старших — поводиться як `WDA_MONITOR`;
  - лише для вікон верхнього рівня свого процесу, лише з композицією DWM;
  - «unlike a security feature or an implementation of DRM, there is no guarantee».
- **Recall:**
  - застосунок закривається від нього тим самим `SetWindowDisplayAffinity` ([Recall для розробників](https://learn.microsoft.com/en-us/windows/apps/develop/windows-integration/recall/));
  - Recall opt-in і видаляється; знімки зашифровані ключами під TPM, Windows Hello ESS і VBS-анклавом; DRM-вміст не зберігається; є фільтр застосунків ([архітектура](https://blogs.windows.com/windowsexperience/2024/09/27/update-on-recall-security-and-privacy-architecture/), [приватність](https://support.microsoft.com/en-us/windows/privacy-and-control-over-your-recall-experience-d404f672-7647-41e5-886c-a3c59680af15)).
- **Ціна для доступності.** Signal: «some accessibility software (such as screen …)» страждає; «People who care about privacy shouldn't be forced to sacrifice accessibility» ([блог Signal](https://signal.org/blog/signal-doesnt-recall/)).
- **Рекомендація:** увімкнено за замовчуванням, вимкнення — з попередженням, як у Signal.

#### 3.3.5 Сповіщення: `wpndatabase.db`

- `%LOCALAPPDATA%\Microsoft\Windows\Notifications\wpndatabase.db` — SQLite. Таблиця `Notification`, поле `Payload` — XML тосту відкритим текстом ([kacos2000](https://github.com/kacos2000/Win10/blob/master/Notifications/readme.md), [Velociraptor](https://docs.velociraptor.app/exchange/artifacts/pages/windows.forensics.notificationsdatabase/)). Це криміналістичні джерела, Microsoft формат не документує.
- `ToastNotificationHistory` дає прибрати тости з Центру дій ([документація](https://learn.microsoft.com/en-us/uwp/api/windows.ui.notifications.toastnotificationhistory)). Чи видаляється при цьому рядок із БД і чи не лишається він на диску: **не перевірено**.
- **Висновок:** у тост — жодного вмісту.

#### 3.3.6 Інше

- **Буфер обміну.** Формат `ExcludeClipboardContentFromMonitorProcessing` виключає вміст з історії й хмарної синхронізації. `CanIncludeInClipboardHistory` = 0 і `CanUploadToCloudClipboard` = 0 — окремо ([формати буфера](https://learn.microsoft.com/en-us/windows/win32/dataxchg/clipboard-formats)).
- **Клавіатура.** `InputScope` `IS_PRIVATE` (61): «intended for working with private data» ([InputScope](https://learn.microsoft.com/en-us/windows/win32/api/inputscope/ne-inputscope-inputscope)). Чи виставляє його Flutter Windows: **не перевірено** (R2).
- **Крах-дампи.** `WerRegisterExcludedMemoryBlock` (Windows 10 1703+) виключає блоки пам'яті з дампів WER ([документація](https://learn.microsoft.com/en-us/windows/win32/api/werapi/nf-werapi-werregisterexcludedmemoryblock)).
- **Ізоляція декодерів.** AppContainer ізолює облікові дані, пристрої, файли, мережу, процеси й вікна ([AppContainer](https://learn.microsoft.com/en-us/windows/win32/secauthz/appcontainer-isolation)).
- **Читання пам'яті процесом того самого користувача і шифрування pagefile/hiberfil:** **не перевірено** першоджерелами в цій сесії. Ставимося як до «читає» і «не шифрується»: на гірший випадок.

### 3.4 Linux (Arch, Hyprland)

#### 3.4.1 Secret Service і процеси того самого користувача

- **GNOME Keyring прямо пише.** Ілюзія, що застосунок у сесії користувача може щось сховати від іншого застосунку в тій самій сесії, — «security theater». Активний атакувальник у сесії поза моделлю ([SecurityPhilosophy](https://wiki.gnome.org/Projects/GnomeKeyring/SecurityPhilosophy)).
- **Electron `safeStorage` на Linux** без сховища секретів падає на `basic_text` — захардкоджений пароль. Список DE для автовибору (GNOME, KDE, XFCE…) **не містить Hyprland** ([safeStorage](https://www.electronjs.org/docs/latest/api/safe-storage)).
- **Висновок:** Secret Service не використовуємо як захист. Пароль + опційно TPM.

#### 3.4.2 TPM2 опційно

- `/dev/tpmrm0` — `root:tss 0660` за udev-правилом (перевірено на хості). Звичайний користувач без групи `tss` TPM не бачить. Додати себе в групу — дати TPM усім своїм процесам.
- **Крейт.** `tss-esapi` 7.7.0. Запечатаний об'єкт з `authValue`, виведеним із пароля, дає тротлінг перебору самим TPM (dictionary attack lockout).
- **Що не перевірено:**
  - параметри lockout і `lockoutAuth` за замовчуванням на Linux;
  - стирання через NV-індекс (`NV_UndefineSpace`) як основа інваріанта 16 — ресурс NV і зношування.
- **`systemd-creds --user`** (v256+) з TPM ([man](https://www.freedesktop.org/software/systemd/man/latest/systemd-creds.html)) — альтернатива. Чи придатна для застосунку: **не перевірено**.

#### 3.4.3 `PR_SET_DUMPABLE`, `ptrace_scope`, core dumps

- **`PR_SET_DUMPABLE(0)`** — процес не можна `PTRACE_ATTACH`, і `/proc/<pid>` переходить до root ([PR_SET_DUMPABLE](https://man7.org/linux/man-pages/man2/PR_SET_DUMPABLE.2const.html)). Перевірка доступу ptrace: «Deny access if the target process "dumpable" attribute has a value other than 1 … and the caller does not have CAP_SYS_PTRACE» ([ptrace(2)](https://man7.org/linux/man-pages/man2/ptrace.2.html)). Тобто захист від читання пам'яті процесами того самого користувача.
- **Yama.** `ptrace_scope=1` на хості: лише предки можуть трасувати нащадків ([Yama](https://docs.kernel.org/admin-guide/LSM/Yama.html)).
- **Core dumps на Arch ловлять навіть недампабельні процеси.**
  - Перевірено на хості: `/usr/lib/sysctl.d/50-coredump.conf` ставить `fs.suid_dumpable=2`, `kernel.core_pattern=|/usr/lib/systemd/systemd-coredump …`.
  - При `suid_dumpable=2` процес, що «normally would not be dumped», **дампиться, readable by root only** ([proc_sys_fs(5)](https://man7.org/linux/man-pages/man5/proc_sys_fs.5.html)).
  - Ядро ігнорує `RLIMIT_CORE` при пайпі ([core(5)](https://man7.org/linux/man-pages/man5/core.5.html)). Проте systemd-coredump обробляє дамп «only … when the related process resource limits (RLIMIT_CORE) are sufficient» ([systemd-coredump](https://www.freedesktop.org/software/systemd/man/latest/systemd-coredump.html)).
  - Висновок: потрібні **обидва** заходи — `setrlimit(RLIMIT_CORE, 0)` і `PR_SET_DUMPABLE(0)` першими рядками `main`, плюс `MADV_DONTDUMP` на сторінки з ключами ([madvise](https://man7.org/linux/man-pages/man2/madvise.2.html)).
  - Довідково: дампи лежать у `/var/lib/systemd/coredump/`; `Storage=none` / `ProcessSizeMax=0` — системний рецепт для користувача ([coredump.conf](https://www.freedesktop.org/software/systemd/man/latest/coredump.conf.html)).

#### 3.4.4 `mlock`, `memfd_secret`, гібернація

- **`mlock`** для непривілейованих обмежений `RLIMIT_MEMLOCK` ([mlock(2)](https://man7.org/linux/man-pages/man2/mlock.2.html)). На хості — 8192 KiB: вистачає на ключі, не на медіа.
- **`memfd_secret`** ([man](https://man7.org/linux/man-pages/man2/memfd_secret.2.html)):
  - Linux 5.14, увімкнено за замовчуванням з 6.5; на хості `CONFIG_SECRETMEM=y`;
  - сторінки прибрано з page tables ядра й заблоковано, як `mlock`;
  - «hibernation is inhibited for as long as any memfd_secret() descriptions exist»;
  - теж рахується в `RLIMIT_MEMLOCK`.
  - Кандидат для майстер-ключа й ключа авторизації.
- **Гібернація.** На хості `CONFIG_HIBERNATION=y`. Чи потрапляють `mlock`-сторінки в образ гібернації: **не перевірено** (`man` прямо цього не каже). `memfd_secret` гібернацію блокує явно.
- **Обнулення пам'яті.** На хості `CONFIG_INIT_ON_ALLOC_DEFAULT_ON=y`, `INIT_ON_FREE` вимкнено. Звільнені сторінки обнуляються лише при наступному виділенні, а до того лежать у RAM.

#### 3.4.5 Демони сповіщень

Код перевірено в клонах `mako`, `dunst`, `SwayNotificationCenter`:

| Демон | Історія | Диск | Підказка `transient` |
|---|---|---|---|
| mako | у пам'яті, `max-history` = 5; `makoctl history` / `restore` | не знайдено | обробки не знайдено |
| dunst | у пам'яті, `history_length` = 20; `dunstctl history`; правило `history_ignore`; `script` отримує `DUNST_BODY`/`DUNST_SUMMARY` | не знайдено | впливає на idle/timeout |
| swaync | у пам'яті | лише `config.json` | **поважає** — не додає в центр сповіщень |

- Специфікація: `transient` — «by-pass the server's persistence capability» ([hints](https://specifications.freedesktop.org/notification-spec/latest/hints.html)).
- Будь-який процес користувача читає історію через D-Bus чи ctl-утиліти.
- **Висновок:** без вмісту, з `transient`, закривати при блокуванні.

#### 3.4.6 Захоплення екрана у Wayland і Hyprland

- **Протоколу немає.** Стандартного способу, яким клієнт Wayland виключає себе із захоплення, **немає**. Відкриті MR: [!554](https://gitlab.freedesktop.org/wayland/wayland-protocols/-/merge_requests/554) «Draft: Add experimental client-requested capture exclusion protocol» (21.11.2026) і [!450](https://gitlab.freedesktop.org/wayland/wayland-protocols/-/merge_requests/450) «ext-surface-capture-control» (11.10.2025).
- **Назва правила за версіями** (перевірено по версійованих сторінках вікі):

  | Hyprland | Правило |
  |---|---|
  | ≤ 0.52 | `noscreenshare` |
  | 0.53–0.54 | `no_screen_share` (hyprlang): `windowrule = no_screen_share on, match:class …` ([0.53](https://wiki.hypr.land/0.53.0/Configuring/Window-Rules/)) |
  | з 0.55 | «hyprlang is deprecated in favor of lua»: `hl.window_rule({ match = { class = "…" }, no_screen_share = true })` ([window rules](https://wiki.hypr.land/configuring/core/rules/window-rules/)) |

  У Arch — 0.57.2 ([пакет](https://archlinux.org/packages/extra/x86_64/hyprland/)).
- **Що робить і де діє.** «Hides the window and its popups from screen sharing by drawing black rectangles in their place». За кодом [Hyprland](https://github.com/hyprwm/Hyprland) правило проходить через спільний ScreenshareManager для screencopy, toplevel export та image-copy-capture.
- **Чому це не гарантія:**
  - **правило — конфіг користувача, не застосунку**;
  - ефект динамічний (є `hl.window.set_prop`), тож процес користувача може зняти його через IPC.
- **Дозволи Hyprland.** `hl.permission({ binary, type = "screencopy", mode })` — лише з `hl.config({ ecosystem = { enforce_permissions = true } })`. Це за замовчуванням вимкнено, і дозволи не перезавантажуються на льоту ([permissions](https://wiki.hypr.land/configuring/core/advanced-configuration/permissions/)).
- **Висновок.** На Hyprland захист від захоплення — **рецепт для користувача**, а не гарантія застосунку. Застосунок може лише показати, що рецепт не застосовано. Чи можна це надійно виявити: **не перевірено**. Матч за `xdg_tag` підтримується, сам протокол `xdg-toplevel-tag` у staging.

#### 3.4.7 Буфер обміну й IME на Wayland

- **Буфер.** `wl-copy --sensitive` пропонує MIME `x-kde-passwordManagerHint` = `secret`. `cliphist` при `CLIPBOARD_STATE=sensitive` не зберігає запис ([wl-clipboard](https://github.com/bugaevc/wl-clipboard), [cliphist](https://github.com/sentriz/cliphist)). Типовий `cliphist` тримає БД у `$XDG_CACHE_HOME/cliphist/db` — на диску.
- **IME.** `text-input-v3` має підказку `sensitive_data` (0x80): «typed text should not be stored» ([протокол](https://gitlab.freedesktop.org/wayland/wayland-protocols/-/blob/main/unstable/text-input/text-input-unstable-v3.xml)).
  - GTK4 має `GTK_INPUT_HINT_PRIVATE` (з 4.0), **GTK3 — ні** ([GTK3](https://docs.gtk.org/gtk3/flags.InputHints.html), [GTK4](https://docs.gtk.org/gtk4/flags.InputHints.html)).
  - Ембедер Flutter на Linux — GTK3, тож навіть до fcitx5 підказку, ймовірно, не донести. Не перевірено, R2.

### 3.5 Rust: крейти, `unsafe`, ланцюг постачання, фазинг

| Що | Крейт, версія 09.12.2026 | Висновок |
|---|---|---|
| Стирання | `zeroize` 1.9.2 | Volatile-запис + бар'єри. **Не** захищає від копій при move, realloc і spill на стек, **не** робить `mlock` ([docs](https://docs.rs/zeroize/latest/zeroize/)). Звідси правила: секрети в `Box`/фіксованих буферах без `Vec`-росту, без `Clone` |
| Обгортки секретів | `secrecy` 0.10.3 (останнє оновлення 10.2024) | `forbid(unsafe)`, zeroize on drop, без `mlock`/`mprotect`. Сам радить крейт `secrets` ([docs](https://docs.rs/secrecy/latest/secrecy/)). Брати як тип-маркер; без `Debug`/`Display` |
| Заблокована пам'ять | `memsec` 0.7.0 (06.2024, не оновлюється), `region` 4.0.2, `secrets` 1.3.0 | Для `mlock`/`MADV_DONTDUMP`/`memfd_secret` краще маленький власний крейт `kg-secmem` з `unsafe` у списку дозволених: 3 платформи, кілька сисколів. Не тягнути `memsec` |
| KDF | `argon2` 0.6.0 (RustCrypto) | Argon2id. Параметри — §5(а) |
| AEAD | `chacha20poly1305` 0.11.0, `aes-gcm` 0.11.1, `aes-gcm-siv` 0.12.1; `aws-lc-rs` 1.19.0; `ring` 0.17.14 | RustCrypto `aes-gcm` і `chacha20poly1305` — аудит NCC Group (2020) без значущих знахідок ([AEADs](https://github.com/RustCrypto/AEADs)). Базовий вибір — ChaCha20-Poly1305 / XChaCha20-Poly1305: чистий Rust, константний час без AES-NI. `aws-lc-rs` — C/asm, ще одна C-залежність; лише якщо знадобиться FIPS чи швидкість AES (не потрібно) |
| HPKE | `hpke` 0.15.2 (rozbb) | RFC 9180 + PQ-чернетки. **Платного аудиту немає**. Ганяти тест-вектори RFC 9180 у CI |
| Пісочниці | `seccompiler` 0.5.0, `landlock` 0.4.8 | Landlock — непривілейоване самообмеження ([docs](https://docs.kernel.org/userspace-api/landlock.html)) |
| TPM | `tss-esapi` 7.7.0 | C-бібліотека tpm2-tss під капотом |
| Розбір JSON | `serde_json` 1.0.157 | Ліміт рекурсії 128 за замовчуванням; `disable_recursion_limit` — лише з фічею `unbounded_depth` ([Deserializer](https://docs.rs/serde_json/latest/serde_json/struct.Deserializer.html)). Свої ліміти — все одно |
| Ланцюг постачання | `cargo-deny` 0.22.3, `cargo-audit` 0.23.0, `cargo-vet` 0.10.4 | Усі три. `cargo-vet` — для C-несучих крейтів (`sqlcipher-src`, `openssl-src`, `tss-esapi-sys`, декодери) |
| Фазинг | `cargo-fuzz` 0.13.2 | libFuzzer: «only works on x86-64 and Aarch64, and only on Unix-like operating systems (not Windows)», потребує nightly ([README](https://github.com/rust-fuzz/cargo-fuzz)). Фазимо на Linux у CI: TL-парсер, формат медіа, keyring, дизайни, декодери |

**Політика `unsafe`:**

- `#![forbid(unsafe_code)]` скрізь, крім явного списку: `kg-secmem`, `kg-platform-*`, FFI-обгортки (`kg-store` через `rusqlite` — сам безпечний, `unsafe` у залежності).
- Кожен `unsafe` має коментар `// SAFETY:`.
- `cargo-geiger` у `dep-auditor`. Версію не перевіряв — у брифі його немає, лише пропозиція.

### 3.6 SQLCipher через `rusqlite`

**Факти:**

- **Шифр** ([design](https://www.zetetic.net/sqlcipher/design/)):
  - AES-256-CBC, випадковий IV на сторінку, **оновлюється при кожному записі**; HMAC-SHA512 на сторінку;
  - WAL і журнали зашифровані;
  - «Other transient files are not encrypted, so you must disable file based temporary storage… SQLITE_TEMP_STORE=2».
- **Ключ і параметри** ([API](https://www.zetetic.net/sqlcipher/sqlcipher-api/)):
  - сирий ключ `PRAGMA key = "x'<64 hex>'"` — без KDF; 96 hex = ключ + сіль;
  - за замовчуванням сторінка 4096, HMAC_SHA512, PBKDF2_HMAC_SHA512, 256 000 ітерацій (для сирого ключа KDF не працює);
  - `cipher_memory_security` вимкнено за замовчуванням «Due to performance impact». Свої криптоалокації SQLCipher блокує й чистить завжди;
  - `cipher_log_level` приймає NONE, ERROR, WARN, INFO, DEBUG, TRACE.
- **Changelog** ([CHANGELOG](https://github.com/sqlcipher/sqlcipher/blob/master/CHANGELOG.md)):
  - 4.5.0 — memory security вимкнено за замовчуванням; увімкнену не вимкнути;
  - 4.6.0 — лог за замовчуванням WARN, на Android — у logcat;
  - 4.7.0 — компіляція вимагає `SQLITE_TEMP_STORE` 2 чи 3;
  - є макрос `SQLCIPHER_LOG_LEVEL_DEFAULT`;
  - 4.21.0 (грудень 2026) на SQLite 3.54.1.
- **Збірка `rusqlite` 0.43.0 / `libsqlite3-sys`** ([build.rs](https://github.com/rusqlite/rusqlite/blob/master/libsqlite3-sys/build.rs)):
  - `bundled-sqlcipher` додає `SQLITE_HAS_CODEC` і `SQLITE_TEMP_STORE=2` (на Android — `=3`), FTS5 і **`SQLITE_ENABLE_LOAD_EXTENSION=1`**;
  - криптопровайдер — OpenSSL libcrypto: системний або `bundled-sqlcipher-vendored-openssl`;
  - змінна `LIBSQLITE3_FLAGS` приймає `-D`/`-U`.
- **Ланцюг постачання.** Джерело SQLCipher — крейт [`sqlcipher-src`](https://crates.io/crates/sqlcipher-src) =421.0.0 (опубліковано 01.12.2026), **один власник** (LucaCappelletti94). У `libsqlite3-sys` власники thomcc і gwenn.

**Рекомендовані налаштування:**

```sql
-- першим рядком після відкриття, до будь-якого запиту
PRAGMA key = "x'<64 hex: K_db>'";           -- сирий ключ; KDF не потрібен — він на рівні майстер-ключа
PRAGMA cipher_memory_security = ON;          -- ціна — швидкість; виміряти в прототипі
PRAGMA cipher_log_level = NONE;              -- інакше WARN у logcat (з 4.6.0)
PRAGMA temp_store = MEMORY;                  -- дублює SQLITE_TEMP_STORE=2/3 збірки
PRAGMA secure_delete = ON;                   -- не FAST: FAST лишає сліди на сторінках freelist
PRAGMA journal_mode = WAL;
PRAGMA journal_size_limit = 0;               -- WAL не обрізається після checkpoint сам
-- FTS5:
INSERT INTO ft(ft, rank) VALUES('secure-delete', 1);
-- при блокуванні, перед закриттям:
PRAGMA wal_checkpoint(TRUNCATE);
```

**Збірка й ланцюг постачання:**

- `LIBSQLITE3_FLAGS="-USQLITE_ENABLE_LOAD_EXTENSION -DSQLITE_OMIT_LOAD_EXTENSION"`. Додатково — `-DSQLCIPHER_LOG_LEVEL_DEFAULT=…`; значення макроса перевірити в коді SQLCipher, тут **не перевірено**. Фічу `load_extension` у `rusqlite` не вмикати.
- `bundled-sqlcipher-vendored-openssl` на всіх цілях: однакова збірка, без системного OpenSSL на Windows/Android. Ціна — оновлювати `openssl-src` за CVE OpenSSL (`cargo-audit` це ловить).
- `sqlcipher-src` закріпити `=версія`. У `cargo-vet` — аудит: diff вмісту крейта проти тегу `sqlcipher/sqlcipher` v4.21.0 і амальгамації SQLite 3.54.1. Запасний план — власний vendored-крейт.

**Що не вмикати:**

- `cipher_plaintext_header_size` — потрібен лише iOS;
- `PRAGMA rekey` для зміни пароля — пароль змінює лише обгортку майстер-ключа;
- contentless-delete таблиці FTS5: вони тримають tombstones, а `secure-delete` для них недоступний ([FTS5](https://www.sqlite.org/fts5.html)).

**Чому `secure-delete` у FTS5 обов'язковий.** Без нього старі записи індексу дають «trivially reconstruct the contents of deleted» рядків. Опція вимагає й `PRAGMA secure_delete` ([FTS5](https://www.sqlite.org/fts5.html), [PRAGMA](https://www.sqlite.org/pragma.html)).

### 3.7 Стирання окремого повідомлення: ключ на чат чи на повідомлення

**Чому одного SQLCipher замало:**

- `secure_delete` затирає сторінку в *логічному* файлі.
- Флеш (FTL, wear leveling) і CoW-ФС (btrfs) лишають *фізичні* старі версії.
- SQLCipher шифрує нову версію сторінки тим самим ключем із новим IV, тож стара версія розшифровується ключем бази.
- Ключ на повідомлення, що лежить у тій самій базі, теж лишається в старих сторінках. Ключ на чат — так само.
- **Отже, «навіть із ключем бази» вимагає, щоб ключ повідомлення ніколи не лежав там, де лежить база, або лежав у місці, що стирається фізично.**

**Схема, яка працює:**

1. Вміст повідомлень секретного чату з таймером шифрується **ключем епохи** `E(c, b)`: чат `c`, кошик часу закінчення `b` (наприклад, хвилина). У SQLCipher лягає вже шифротекст — подвійне шифрування.
2. Ключі епох — в окремому маленькому `keyring_sc`, а не в базі.
3. Кожен `E(c, b)` додатково загорнуто **апаратним ключем, що стирається**:
   - **Android:** окремий ключ Keystore (AES-256-GCM, alias на кошик). Коли таймер спливає, `deleteEntry(alias)`. Працює **навіть поки Kilogram заблоковано** (майстер-ключ не потрібен) і без мережі. Застереження: без `ROLLBACK_RESISTANCE` блоб у `/data/misc/keystore` можна відновити з образу флешу з root. Гарантія — проти всіх, крім «root + чип-офф + відновлення блоба Keystore».
   - **Windows / Linux з TPM:** один NV-індекс TPM з 32-байтним «секретом покоління» `G`. `keyring_sc` загорнуто `HKDF(MK, G)`. Видалення: переписати keyring без стертих ключів під `G'`, записати `G'` у NV — TPM NV перезаписується всередині чипа. Потребує MK, тож таймери, що спливли, поки Kilogram заблоковано, виконуються при наступному розблокуванні. Доступність NV-індексів користувачу й ресурс записів: **не перевірено**.
   - **Linux без TPM:** гарантії немає. Найкраще, що можна: `keyring_sc` перезаписується на місці, і чесний рядок у `SECURITY.md`.
4. Видалення чату — та сама операція для всіх його кошиків плюс ключа чату `K_sc(c)`.
5. Секретні чати **не індексуються** у FTS.
6. Опційно: повідомлення з таймером ≤ 1 хв тримати лише в пам'яті й не писати взагалі. Ціна — зникають при блокуванні чи смерті процесу.

**Звичайні чати.** Видалення — `DELETE` + `secure_delete` + FTS `secure-delete` + `wal_checkpoint(TRUNCATE)`. Від залишків на флеші з ключем бази **не захищаємо**, і так пишемо. Хмарні повідомлення й так лежать на сервері.

### 3.8 Медіа: формат чанкового AEAD і розміри

**Основа.**

- age (C2SP): чанки по 64 KiB ChaCha20-Poly1305. Nonce = 11-байтний big-endian лічильник + 1 байт «останній». Ключ payload = HKDF-SHA-256(file key, 16-байтний nonce, "payload") ([age](https://github.com/C2SP/C2SP/blob/main/age.md)).
- Конструкція STREAM — за [eprint 2015/189](https://eprint.iacr.org/2015/189). Аналог — Tink AES-GCM-HKDF streaming ([Tink](https://developers.google.com/tink/streaming-aead)).

**Формат (пропозиція):**

```
ім'я файла: 128-бітний випадковий ID, без розширення, плоский каталог
заголовок (відкрито, фіксовано 48 Б):
  magic "KGM1" (4) ‖ version (1) ‖ alg (1) ‖ log2(chunk) (1) ‖ reserved (9) ‖ file_salt (32)
FK      — випадковий 256-біт ключ файла; лежить у рядку media в SQLCipher
          (для секретних чатів — ще й під E(c,b) чи K_sc(c))
PK      = HKDF-SHA256(ikm=FK, salt=file_salt, info="kg/media/v1")
чанк i  = ChaCha20-Poly1305(PK, nonce = be96(i) з останнім байтом-прапорцем «last»,
                             aad = заголовок, pt = 64 KiB)
pt чанка 0 починається з u64 справжньої довжини L; решта — дані;
загальна довжина pt = Padmé(L + 8), доповнення нулями всередині шифротексту
```

**Властивості:**

- Довільний доступ до чанка `i` (стрімінг відео).
- Обрізання й перестановка чанків виявляються.
- Файли незмінні: редагування дає новий файл і новий `FK`.

**Розміри.**

- Без доповнення шифротекст розкриває точний розмір. Це дозволяє довести наявність відомого файла: конкретного відео, документа.
- Padmé обмежує витік до O(log log M) біт при накладних витратах «at most 12%» ([PURBs, PoPETs 2019](https://petsymposium.org/popets/2019/popets-2019-0056.pdf)).
- Дрібні файли (мініатюри, ≤ 64 KiB) краще тримати BLOB-ами в SQLCipher. Тоді їх кількість і розмір не видно у файловій системі.

### 3.9 Онлайн при блокуванні

**Що каже протокол:**

- **Скриньки оновлень.** Загальна скринька ~5 000 000 pts, канали ~100 000. При розриві, більшому за розмір, — `updates.differenceTooLong` / `channelDifferenceTooLong`, і клієнт перезапитує стан ([updates](https://core.telegram.org/api/updates)). Для хмарних чатів це штатний шлях.
- **Секретні чати.** «All messages acknowledged as delivered by the client [receivedQueue або getDifference з qts], as well as any messages older than 7 days, may (and will) be deleted from the server» ([end-to-end](https://core.telegram.org/api/end-to-end), [receivedQueue](https://core.telegram.org/method/messages.receivedQueue)).
- **Пуші.** Шифруються `secret` з `account.registerDevice`. У пуша `PHONE_CALL_REQUEST` є поле `updates` ([push-updates](https://core.telegram.org/api/push-updates)).

**Варіанти:**

| | А: не писати, `getDifference` після розблокування | Б: HPKE-«скринька» | Рекомендація: гібрид |
|---|---|---|---|
| Хмарні чати | Працює: сервер усе тримає | Зайве: шифрувати те, що й так на сервері | А |
| Секретні чати | Працює, якщо **не підтверджувати** `qts`, поки заблоковано, і блокування < 7 днів. Інакше повідомлення зникають | Сирі `encryptedMessage` (вже E2E-шифротекст) + `qts` запечатуються HPKE на відкритий ключ скриньки, пишуться в `inbox`, `qts` підтверджується | Б для `encryptedMessage` і службових оновлень секретних чатів; плюс попередження в UI про 7 днів, якщо скринька вимкнена |
| Що на диску поки заблоковано | Нічого | Лише HPKE-шифротекст із фіксованим доповненням | |

**Скринька:**

- RFC 9180, base mode: DHKEM(X25519, HKDF-SHA256), HKDF-SHA256, ChaCha20-Poly1305 ([RFC 9180](https://www.rfc-editor.org/rfc/rfc9180.html)).
- `sk_inbox` — під MK; `pk_inbox` — відкрито.
- Після розблокування й імпорту — **ротація пари**: новий `sk`, старий стерто. Залишки старої скриньки на флеші стають нечитними настільки, наскільки стирається `keyring` (§3.7).
- На Android можна додати шар: асиметричний ключ Keystore з `setUnlockedDeviceRequired(true)`. Операції з відкритим ключем дозволені на заблокованому пристрої, а приватний ключ потребує розблокованого.

**Що лишається в пам'яті в онлайн-режимі (процес ядра):**

- ключі авторизації MTProto: основний DC і DC медіа, якщо з'єднання відкриті;
- server salt, session id, seq_no, стан msg_id;
- `pts`/`qts`/`date`/`seq` — метадані активності;
- конфіг DC;
- секрет пушів;
- `pk_inbox`;
- транзитні буфери: кожне хмарне оновлення розшифровується транспортом у RAM, тож одразу відкидати й `zeroize`;
- під час дзвінка — DH-стан у ядрі й ключ дзвінка в процесі рушія.
- Ім'я абонента для «Вхідний дзвінок» не потрібне: не показуємо.

**Android:**

- Процес тримається FGS `remoteMessaging`. Якщо ОС його вб'є, ключа авторизації вже немає: він на диску лише під MK. Дзвінки не прийдуть до розблокування.
- Чесний вихід — загальне сповіщення «Kilogram заблоковано — дзвінки недоступні до розблокування».
- Альтернатива — ключ авторизації під Keystore-ключем без `UnlockedDeviceRequired`. **Не рекомендую:** ключ авторизації — найцінніший актив, вхід в акаунт без пароля.

**Перемикання в суворий режим** (налаштування, паніка, пароль-примус):

1. Опційно `account.unregisterDevice`, якщо є мережа й час. Не блокує, таймаут.
2. Закрити з'єднання.
3. `zeroize` ключів і стану.
4. Вбити UI-процес і процес ядра. На Android — зупинити FGS.
5. Опційно — Molly-подібне перезаписування вільної пам'яті.

- Перехід не залежить від мережі.
- Повернення в онлайн — лише після розблокування.

### 3.10 Купа Dart при блокуванні

**Факти:**

- `Settings::leak_vm = true` за замовчуванням: VM лишається в процесі після знищення останнього shell ([settings.h](https://github.com/flutter/flutter/blob/master/engine/src/flutter/common/settings.h), issue [#95903](https://github.com/flutter/flutter/issues/95903)).
- `FlutterEngine.destroy()` на Android знищує isolate й стан ([FlutterEngine.java](https://github.com/flutter/flutter/blob/master/engine/src/flutter/shell/platform/android/io/flutter/embedding/engine/FlutterEngine.java)).
- **Не перевірено:**
  - чи обнуляє GC Dart звільнені сторінки (документації не знайшов);
  - чи підтримують ембедери Linux (GTK3) і Windows знищення й повторне створення engine у живому процесі;
  - що з GPU-текстурами й кешами гліфів Skia/Impeller. Їх стан після знищення engine не задокументований. Окремо: CVE-2023-4969 (LeftoverLocals) показує, що GPU-пам'ять може протікати між процесами.

Варіанти з вартістю — у §5(г).

### 3.11 Медіа як поверхня атаки

**Задокументовані атаки** (NVD і дослідники):

| Атака | CVE, джерело | Що сталося |
|---|---|---|
| libwebp | [CVE-2023-4863](https://nvd.nist.gov/vuln/detail/CVE-2023-4863); KEV 13.09.2023 | Дублікат CVE-2023-5129 відхилено |
| BLASTPASS, ImageIO | [CVE-2023-41064](https://nvd.nist.gov/vuln/detail/CVE-2023-41064) | Вкладення PassKit із картинкою через iMessage ([Citizen Lab](https://citizenlab.ca/2023/09/blastpass-nso-group-iphone-zero-click-zero-day-exploit-captured-in-the-wild/)) |
| FORCEDENTRY | [CVE-2021-30860](https://nvd.nist.gov/vuln/detail/CVE-2021-30860) | JBIG2 у PDF ([Project Zero](https://googleprojectzero.blogspot.com/2021/12/a-deep-dive-into-nso-zero-click.html)) |
| LANDFALL, Samsung `libimagecodec.quram.so` | [CVE-2025-21042](https://nvd.nist.gov/vuln/detail/CVE-2025-21042) / [CVE-2025-21043](https://nvd.nist.gov/vuln/detail/CVE-2025-21043) | DNG, ймовірно через WhatsApp, з середини 2024 ([Unit 42](https://unit42.paloaltonetworks.com/landfall-is-new-commercial-grade-android-spyware/)) |
| WhatsApp + Apple ImageIO | [CVE-2025-55177](https://nvd.nist.gov/vuln/detail/CVE-2025-55177) + [CVE-2025-43300](https://nvd.nist.gov/vuln/detail/CVE-2025-43300) | Ланцюжок через DNG ([WhatsApp advisories](https://www.whatsapp.com/security/advisories/2025)) |
| FreeType | [CVE-2025-27363](https://nvd.nist.gov/vuln/detail/CVE-2025-27363); KEV 06.05.2025 | Шрифти |
| EvilVideo | — | Telegram Android: APK під виглядом відео, виправлено в 10.14.5 ([ESET](https://www.welivesecurity.com/en/eset-research/cursed-tapes-exploiting-evilvideo-vulnerability-telegram-android/)). Урок: тип файла визначається вмістом, а не заявленим MIME |

**Розподіл за типами вмісту:**

| Вміст | Де декодувати | Чим |
|---|---|---|
| JPEG, PNG, WebP (вкл. анімовані), GIF | Rust, процес ядра чи окремий процес-декодер; у Flutter — сирий RGBA | `image-webp` 0.2.5 («no unsafe code», повний WebP), `png` 0.18.1, `zune-jpeg` 0.5.15; `image` 0.25.10 **без default-features**: default тягне AVIF, а `avif-native` — dav1d на C. Ліміти — `image::Limits` (`max_image_width`, `max_image_height`, `max_alloc`) ([docs](https://docs.rs/image/latest/image/struct.Limits.html)) |
| AVIF, відео AV1 | Rust `rav1d` 1.1.0 — порт dav1d; фіча `asm` (асемблер dav1d) за замовчуванням | Без `asm` повільно; з `asm` — C-асемблер. Ізольований процес |
| H.264, HEVC, VP9 | Android: `MediaCodec` (поза процесом застосунку; ізоляцію системного сервісу кодеків тут **не перевірено**). Linux/Windows: ізольований процес з ffmpeg/платформним декодером | seccomp + Landlock / AppContainer |
| Opus (голосові) | Rust-кандидати: `opus-decoder` 0.1.1 («RFC 8251 conformant, no unsafe, no FFI»), `rusty-opus` 1.2.1, `opus-pure` 0.2.6 — молоді, зрілість **не перевірено** | Інакше libopus в ізольованому процесі. Чи декодує Opus `symphonia` 0.6.1 — **не перевірено** |
| TGS/Lottie | Розбір JSON у Rust з лімітами; рендер — R2 | Чи чистий Dart пакет `lottie`: **не перевірено** |
| Шрифти | Лише вбудовані | Див. §3.12 |

**Правило для Flutter.** Недовірені закодовані байти не передаються в API декодування Flutter: `Image.memory`, `instantiateImageCodec`, `ImageDescriptor.encoded`. Лише вже декодовані пікселі.

**Фазинг.** Кожен декодер, що лишається в процесі ядра, — у `cargo-fuzz` на CI.

### 3.12 Недовірені дизайни

- **Мережа.** BetterDiscord офіційно вчить віддаленого `@import` CSS через GitHub Pages для автооновлення тем ([Remote imports](https://docs.betterdiscord.app/themes/tutorials/remote)). Його правила публікації: «Only import code from trusted services», «Do not abuse remote resources to gather user information, use untrusted content, or circumvent security permissions» ([guidelines](https://docs.betterdiscord.app/themes/publishing/guidelines)). Тобто вектор (IP-адреса, трекінг відкриття, підміна вмісту на льоту) реальний і визнаний. Наш формат: **жодних URL** у схемі взагалі, не лише «без мережі» в рантаймі.
- **Підробка екранів.**
  - Екрани пароля, примусу, дозволів і стирання малюються вбудованою незмінною темою.
  - Дизайн не задає тексти, не додає полів вводу й не перекриває системні оверлеї.
  - Індикатори безпеки — з фіксованими кольорами й контрастом, які дизайн не змінює.
- **DoS парсера.** До розбору — ліміт розміру файла. Під час розбору:
  - власний ліміт глибини (наприклад, 32) поверх 128 у `serde_json`;
  - ліміти кількості вузлів і довжини рядків;
  - зображення — через ті самі Rust-декодери з `Limits` і лімітом сумарних пікселів;
  - валідація до попереднього перегляду, відкат за ~15 с (є в брифі).
- **Шрифти.** FreeType експлуатувався в дикій природі (CVE-2025-27363). Рушій Flutter розбирає шрифт, переданий `FontLoader`, своїм C++-кодом. Яким саме (FreeType чи інше) на кожній платформі: **не перевірено**, R2. Рекомендація — лише шрифти, вбудовані в застосунок; див. розділ 4.

### 3.13 Зашифрований пошук і метадані

- **FTS5 всередині SQLCipher зашифрований разом із базою.** Окремий «зашифрований пошук» не потрібен. Потрібні `secure-delete` і правило «секретні чати не індексуються». Індекс для секретних чатів, якщо знадобиться, — лише в пам'яті, поки розблоковано.
- **Метадані, що видно без ключа:**
  - розмір і час зміни `kilogram.db` і WAL (обсяг листування, години активності);
  - кількість і розміри медіафайлів;
  - час створення файлів;
  - розмір `inbox` (скільки приходило, поки заблоковано);
  - наявність `keyring_sc` і його розмір (кількість секретних чатів і кошиків).
- **Заходи:**
  - Padmé для медіа;
  - дрібне — у базу;
  - `keyring_sc` і `inbox` — фіксований розмір з доповненням;
  - випадкові імена файлів у плоскому каталозі;
  - ID повідомлень і чатів — ніде в іменах.
  - Час змін не приховати; так і пишемо.

---

## 4. Що ламає або ускладнює рішення власника

1. **Інваріант 16 неможливий як написано.**
   - Доказ: SQLCipher перешифровує сторінки тим самим ключем ([design](https://www.zetetic.net/sqlcipher/design/)); флеш лишає старі версії.
   - Потрібні ключі епох поза базою з апаратним стиранням (§3.7).
   - Android — без гарантованого `ROLLBACK_RESISTANCE` ([Tag.aidl](https://android.googlesource.com/platform/hardware/interfaces/+/refs/heads/main/security/keymint/aidl/android/hardware/security/keymint/Tag.aidl)). Linux без TPM — ніяк. Формулювання змінено в §5(б).
2. **Онлайн при блокуванні + купа Dart → два процеси.**
   - Доказ: `leak_vm = true`; обнулення купи не задокументоване.
   - Без двох процесів у режимі за замовчуванням розшифрований текст лишається в пам'яті заблокованого застосунку.
   - Ціна: міст `flutter_rust_bridge` стає in-process лише для UI-шару. UI говорить з ядром через IPC: Binder/AIDL на Android, сокет чи pipe на ПК. Це зміна архітектури, хоча рішення «Flutter + FRB» не скасовує.
3. **«У пам'яті лише ключ авторизації» — неправда** (§3.9). Список лишків має бути в `SECURITY.md`.
4. **Android може вбити процес онлайн-режиму.** Тоді дзвінки не приходять до розблокування — фактично суворий режим. Обхід через ключ без `UnlockedDeviceRequired` послаблює захист найціннішого активу.
5. **Захист від захоплення екрана (інваріанти 7 і 15) на Hyprland застосунок забезпечити не може.**
   - Правило вікна — конфіг користувача, змінюване через IPC. Стандартного протоколу немає.
   - Назва в брифі застаріла: `noscreenshare` → `no_screen_share` (0.53+), з 0.55 — Lua.
   - На Windows — «no guarantee», а за Signal — конфлікт із доступністю.
6. **Вбудовані декодери Flutter у процесі.** Будь-який віджет, що декодує недовірені байти, — zero-click поверхня. Треба дисципліна на рівні лінтів чи рев'ю (зона R2). Сторонні плеєри (`media_kit` = ffmpeg) — лише в ізольованому процесі.
7. **«Шрифти всередині файла дизайну»** = недовірений шрифт у C++ рушія в основному процесі (CVE-2025-27363). Пропоную лише вбудовані шрифти. Власник вирішує, чи прийнятна ця втрата свободи дизайну.
8. **Офіційні плагіни `image_picker` і `camera` пишуть відкриті файли в кеш** — суперечить інваріанту 1 і аргументу «плагіни платформи» на користь Flutter. Потрібен свій платформний код.
9. **C-код сховища через крейт одного власника** (`sqlcipher-src`) плюс OpenSSL. Ризик ланцюга постачання для «C-код у крейті сховища» більший, ніж видно з брифу. Потрібні pin, diff з upstream і `cargo-vet`, а запасний план — свій vendored-крейт.
10. **TPM на Linux потребує групи `tss`** (не за замовчуванням), тож «TPM де є» на Arch означає «TPM, якщо користувач свідомо додав себе в групу».
11. **Windows Hello як джерело ключа сумнівне** (PSS проти детермінованого підпису в KeePassXC; не перевірено).
12. **Навчання клавіатури — лише прохання:** Android-прапорець «not a guarantee»; GTK3 не має підказки private.
13. **Core dumps на Arch:** `PR_SET_DUMPABLE(0)` не вимикає дампи, бо там `fs.suid_dumpable=2`. Потрібен ще `RLIMIT_CORE=0`. Не ламає рішення, але інваріант 3 у брифі («без core dump») без цього не виконується.
14. **Секретні чати при блокуванні > 7 днів** втрачаються, якщо не робити скриньку (§3.9).

---

## 5. Рекомендація

### (а) Ієрархія ключів

```
пароль ──Argon2id(salt, m, t, p — калібровані під пристрій, у заголовку)──► P (32 Б)
                                       │
          апаратний «перець» H_hw (де є):
            Android: HMAC-SHA256(K_hw, P), K_hw у StrongBox (інакше TEE),
                     setUnlockedDeviceRequired(true) на API 35+,
                     на 31–34 — разом з setUserAuthenticationRequired(true);
                     новий alias при кожній зміні пароля, старий — deleteEntry
            Windows: секрет s_hw, розгорнутий PCP-ключем TPM (RSA)
                     [PIN-авторизація ключа PCP — не перевірено]
            Linux:   TPM2, запечатаний об'єкт з authValue = HKDF(P,"tpm") — лише з групою tss;
                     без TPM H_hw відсутній
                                       │
              KEK = HKDF-SHA256(ikm = P ‖ H_hw, salt = hdr_salt, info = "kg/kek/v1")
                                       │
   слоти заголовка (фіксована кількість, напр. 8, решта — випадкові байти):
     slot_i = XChaCha20-Poly1305(HKDF(KEK, "slot" ‖ i), MK  |  запис примусу  |  MK прихованого акаунта)
                                       │
                          MK — майстер-ключ, 256 біт, випадковий
                                       │  (підключі випадкові, загорнуті MK у keyring.bin — не виведені,
                                       │   щоб кожен ротувався окремо)
     ┌──────────┬──────────┬───────────┼────────────┬────────────────┬──────────────┐
   K_db      K_media    K_auth     K_inbox (X25519)  K_sc(c), E(c,b)   K_plugin_i     K_prefs
 SQLCipher   корінь     загортає   sk — під MK;      секретні чати    сховища        налаштування
 сирий ключ  FK файлів  ключ       pk — відкрито;    й епохи; окремий плагінів (R5) після
                        авторизації ротація після    keyring_sc +                    розблокування
                        MTProto    кожного імпорту   апаратне стирання
```

| Ключ | Де лежить | У пам'яті | Ротація і стирання |
|---|---|---|---|
| P, KEK | ніде | лише під час розблокування, потім `zeroize` | — |
| `K_hw` | Keystore / TPM | ніколи (лише операції) | Зміна пароля: новий alias, старий видалено. Стирання: видалити першим |
| MK | слоти заголовка | поки розблоковано (`memfd_secret`/`mlock`) | Зміна пароля — лише переобгортка. Підозра компрометації — нова MK + `sqlcipher_export` + переобгортка FK |
| `K_db` | `keyring.bin` під MK | поки база відкрита | Ротація через `sqlcipher_export` у нову базу |
| `K_auth` + ключ авторизації | `keyring.bin` під MK | онлайн-режим: так, у процесі ядра; суворий: ні | Вихід з акаунта: стерти |
| `sk_inbox` | `keyring.bin` під MK | лише при імпорті | Нова пара після кожного імпорту |
| `E(c,b)` | `keyring_sc` під MK + апаратна обгортка | поки розблоковано | §3.7 |

**Параметри Argon2id:**

- Калібрування на першому запуску: ціль ~1 с на Android (Molly цілиться в ~3 с), до ~2 с на ПК.
- Пам'ять: не менше 64 MiB, де можна (друга рекомендація [RFC 9106](https://www.rfc-editor.org/rfc/rfc9106): m = 64 MiB, t = 3, p = 4); на ПК — 256 MiB–1 GiB.
- Нижня межа — мінімуми [OWASP](https://cheatsheetseries.owasp.org/cheatsheets/Password_Storage_Cheat_Sheet.html) (m = 19 MiB, t = 2, p = 1).
- Параметри зберігаються в заголовку й перекалібровуються при зміні пароля.
- Без `H_hw` (Linux без TPM) — верхні значення і вимога сильнішого пароля.

**Стирання всього:**

1. Видалити `K_hw` і ключі епох у Keystore/TPM.
2. Перезаписати слоти.
3. Видалити файли.

Порядок важливий: апаратне — першим.

### (б) Уточнений текст інваріантів

| № | Що змінити | Новий текст (скорочено для `CLAUDE.md`, повний — у `SECURITY.md`) | Чому |
|---|---|---|---|
| 1 | Розширити | Нічого чутливого не пишеться на диск відкрито — і через нас, і через **плагіни платформи** (`image_picker`, `camera` — заборонені чи замінені), **тимчасові файли SQLite** (`SQLITE_TEMP_STORE` 2/3 + `temp_store=MEMORY`), **логи бібліотек** (`cipher_log_level = NONE`), **дампи** (§інв. 3). Swap і гібернація — чесне застереження в `SECURITY.md`; рекомендація користувачу — шифрований swap | §3.2.10, §3.6, §3.4 |
| 2 | Уточнити | MK випадковий, загорнутий `KEK = HKDF(Argon2id(пароль) ‖ H_hw)`; `H_hw` — HMAC у StrongBox/TEE (Android, `UnlockedDeviceRequired` на 15+), TPM (Windows; Linux — опційно). Параметри Argon2id калібруються, нижня межа фіксована. Без пароля — не розшифрувати; де є апаратний ключ — і з паролем, але без цього пристрою, теж ні | §3.2, §5(а) |
| 3 | Переписати виняток | Ключі — лише в пам'яті, поки розблоковано: `memfd_secret`/`mlock` + `MADV_DONTDUMP`, `RLIMIT_CORE=0` **і** `PR_SET_DUMPABLE(0)` на Linux, `WerRegisterExcludedMemoryBlock` на Windows; секретні типи без `Debug`/`Display`/`Clone`. Онлайн-режим: у процесі ядра лишаються **лише** перелічені в `SECURITY.md` елементи (ключі авторизації DC, стан сесії, `pts`/`qts`, конфіг DC, секрет пушів, `pk_inbox`); MK, `K_db`, ключі чатів стерто; **UI-процес убито**. Суворий режим — у пам'яті нічого, процеси вбито | §3.4.3, §3.9, §3.10 |
| 4 | Залишити, доповнити | + блокування при блокуванні ОС (екран Android, блокування сесії Windows/Linux) | Очевидний тригер; конкретні API — фаза 1 |
| 5 | Уточнити | Стирання: спершу апаратні ключі, потім слоти, потім файли. Чесно: на Android без `ROLLBACK_RESISTANCE` і на Linux без TPM видалення не гарантовано незворотне проти root + образу флешу | §3.2.1 |
| 6 | Залишити (рішення власника) | + слоти фіксованої кількості, однаковий час перевірки для всіх паролів | Не видати кількість паролів-примусів |
| 7 | Конкретизувати | Таблиця по платформах у `SECURITY.md`: Android — `FLAG_SECURE`, `setRecentsScreenshotEnabled(false)`, `dataExtractionRules` + `noBackupFilesDir`, сповіщення без вмісту, `EXTRA_IS_SENSITIVE`, `IME_FLAG_NO_PERSONALIZED_LEARNING` (прохання), `setAccessibilityDataSensitive`; Windows — `WDA_EXCLUDEFROMCAPTURE` (без гарантії), тости без вмісту, формати буфера, `IS_PRIVATE`; Linux — сповіщення без вмісту + `transient`, `x-kde-passwordManagerHint`, рецепт `no_screen_share` для користувача | «Де ОС дозволяє» має бути перелічено, інакше незрозуміло, що обіцяємо |
| 8 | Доповнити | + логи сторонніх бібліотек (SQLCipher, WebRTC) вимкнені в релізі; системні crash-звіти (systemd-coredump, WER, tombstones Android) не містять ключів і вмісту | §3.4.3; tombstones — не перевірено |
| 9 | Залишити | — | — |
| 10 | Конкретизувати | Жоден недовірений закодований файл (зображення, стікер, шрифт, відео, аудіо) не потрапляє в декодер на C/C++ в процесі ядра чи UI: зображення — Rust-декодери, у Flutter — лише пікселі; відео й аудіо — платформний декодер чи ізольований процес (seccomp + Landlock / `isolatedProcess` / AppContainer); ліміти розмірів до декодування; тип — за вмістом; фазинг кожного парсера | §3.11 |
| 11 | Доповнити | + `cargo-vet` для крейтів із C-кодом; `sqlcipher-src` і `openssl-src` закріплені й звірені з upstream; Flutter-плагіни з нативним кодом — через `dep-auditor` | §3.6 |
| 12 | Залишити | — | — |
| 13 | Залишити (R5) | — | — |
| 14 | Змінити | Дизайн — лише дані: **без жодних URL у схемі**, без власних шрифтів (лише вбудовані), зображення — через Rust-декодери з лімітами; ліміти розміру, глибини, кількості вузлів. Екрани безпеки — вбудована незмінна тема | §3.12 |
| 15 | Уточнити | «Не на диску» — наш код ніколи не пише; буфери — у заблокованій пам'яті, де влазить, і `zeroize` після закриття; декодування — Rust → пікселі; кеш зображень Flutter вичищається. Захист від захоплення: Android — так; Windows — без гарантії; Hyprland — лише з правилом користувача. Сповіщення про знімок — лише де ОС дає (Android 14+, апаратні кнопки) | §3.2.5, §3.3.4, §3.4.6 |
| 16 | Переписати | 16а: ключ секретного чату під MK, у пам'яті лише поки розблоковано; видалення чату — апаратне стирання його ключів. 16б: повідомлення з таймером зникає з бази, WAL і FTS (`secure_delete`); від відновлення зі старих сторінок флешу з ключем бази захищає лише апаратно стираний ключ епохи — Android так (без `ROLLBACK_RESISTANCE`), ПК з TPM — так (NV, не перевірено), Linux без TPM — **ні**. Секретні чати не індексуються | §3.7 |
| **17 (новий)** | Додати | **Межа процесів:** ключ авторизації й ключі сховища — лише в процесі ядра; UI-процес отримує лише показуване і вбивається при блокуванні; рушій дзвінків — окремий процес лише з ключем дзвінка; декодери недовіреного — окремий процес чи Rust | §3.10, розділ 4 |
| **18 (новий)** | Додати | **Мінімум метаданих:** випадкові імена файлів у плоскому каталозі; Padmé для медіа; дрібне — у базі; `inbox` і `keyring_sc` фіксованого розміру; ID чатів і повідомлень — ніде у відкритому вигляді | §3.13 |

Нічого не прибираю: кожен інваріант закриває окремий канал.

### (в) Модель загроз

**Активи:**

- ключ авторизації MTProto — вхід в акаунт без пароля, найцінніший;
- локальні повідомлення й медіа; секретні чати (існують лише тут);
- контакти, чернетки, пошуковий індекс;
- метадані (хто, коли, скільки).

| Противник / сценарій | Гарантуємо | Лише звужуємо | Не гарантуємо |
|---|---|---|---|
| Знайшов чи вкрав **заблокований** пристрій (Kilogram заблоковано) | Локальні дані без пароля не розшифровуються; де є апаратний ключ — перебір лише на цьому пристрої | — | — |
| **Криміналістична лабораторія**, пристрій вилучено, Kilogram заблоковано, ОС у AFU | Диск: як вище. Суворий режим: у RAM нічого | Онлайн-режим: ключ авторизації в RAM процесу ядра — експлойт ОС із читанням пам'яті дає **вхід в акаунт** (хмарні чати), але не локальну історію | Відновлення стертого з флешу на Linux без TPM; на Android — при відновленні блоба Keystore root-доступом |
| **Примус** розблокувати телефон | Kilogram має свій пароль, розблокування ОС його не відкриває | — | — |
| **Примус** назвати пароль Kilogram | Пароль-примус (якщо погоджено): дії без видимого сліду в UI | Заперечність обмежена: сам застосунок видає наявність функції | Що аналіз записів на флеш не виявить дії примусу |
| Пристрій вихопили з **розблокованим** Kilogram | — | Автоблокування, паніка | Видиме на екрані й у пам'яті до блокування |
| **Шкідник під тим самим користувачем** (ПК) / шкідливий застосунок (Android без root) | Android: пісочниця ОС + `FLAG_SECURE` + `setAccessibilityDataSensitive`. Linux: `PR_SET_DUMPABLE(0)` блокує читання пам'яті | Буфер обміну, сповіщення (без вмісту), захоплення екрана (Windows без гарантії; Hyprland — лише з правилом), IME | ПК: підміна лаунчера чи бінарника в домашньому каталозі й перехоплення пароля при наступному запуску; Windows: читання пам'яті процесом того самого користувача (не перевірено, вважаємо можливим) |
| **Root/ядро** на розблокованому пристрої, поки Kilogram розблоковано | — | Час: швидке блокування, ключі лише поки розблоковано, вбивство UI-процесу | Усе, що видно й що в пам'яті, — читається |
| **Захоплення акаунта** через SIM і код | Секретні чати (лише на пристроях) | 2FA (застосунок наполягає), сповіщення про новий вхід, контроль сесій | Хмарні чати |
| **Шкідливий вміст** (медіа, дизайни, плагіни) | Rust-декодери; ізольовані процеси для решти; дизайн — лише дані | Фазинг | Помилки в платформних декодерах і ядрі ОС |
| **Бекап / перенесення** | Виключено правилами; дані — у `no_backup` | — | OEM, що ігнорує правила (застереження документації) |
| **Ланцюг постачання** | `cargo-deny`/`audit`/`vet`, pin | Підписані релізи | Компрометація upstream до аудиту |
| **Cold boot / DMA** на ПК | — | `memfd_secret` (Linux) | Поза моделлю v1 |

### (г) Що може Flutter при блокуванні — і ціна

| Варіант | Що лишається в пам'яті | Ціна | Коли |
|---|---|---|---|
| 1. Скинути стан: навігація на екран блокування, `imageCache.clear()`, очистити контролери й провайдери, GC | Рядки й пікселі в купі Dart до перезапису (обнулення не задокументоване); кеші гліфів і GPU-текстури; дерево доступності платформи | Найдешевше, миттєво | Лише як перший крок у будь-якому варіанті |
| 2. Знищити й створити engine (Android `FlutterEngine.destroy()`) | Звільнені сторінки isolate (VM лишається, `leak_vm`); GPU | Холодний старт engine (не виміряно); на Linux/Windows підтримку **не перевірено** | Запасний, якщо (3) неможливий |
| 3. **Убити UI-процес** | Звільнені сторінки до перевикористання ядром (на Arch `init_on_alloc=1`, `init_on_free=0`); опційно Molly-подібне перезаписування | Два процеси (ядро + UI), IPC замість in-process FRB для даних; холодний старт UI після розблокування | **Рекомендую:** суворий режим — убити все; онлайн — убити UI, ядро живе |

**Як зменшити те, що взагалі потрапляє в Dart:**

- Ядро віддає лише видиме вікно повідомлень (пагінація), а не всю історію.
- Медіа — пікселями для поточного кадру.
- Пошук виконується в Rust.

---

## 6. Питання власнику

1. **Від кого захищаємось насамперед?**
   - (а) вилучений/вкрадений заблокований пристрій;
   - (б) + примус;
   - (в) + шкідник під користувачем;
   - (г) усе однаково.
   - Компроміси: (в) потребує найбільше платформного коду й дає найменше гарантій.
   - **Рекомендую (б):** вилучення й примус — головні; шкідник і root — лише звуження вікна (чесно в `SECURITY.md`).
2. **Пароль-примус:**
   - (а) немає;
   - (б) відкриває «порожній» чи прихований профіль і вмикає суворий режим після виходу;
   - (в) мовчки стирає локальні дані;
   - (г) налаштовувані дії, як у Partisan (стерти локально, вийти з сесії на сервері, завершити інші сесії, сховати акаунти, повідомлення довіреним).
   - Компроміси: видиме стирання може загострити ситуацію; серверні дії потребують мережі й видні в сесіях; заперечність обмежена.
   - **Рекомендую (г)** з безпечним набором за замовчуванням: локальне криптостирання + суворий режим. Серверні дії — опційні.
3. **Кнопка паніки:**
   - (а) лише миттєвий суворий режим;
   - (б) стирання;
   - (в) на вибір.
   - Де: дія в постійному сповіщенні, ярлик, плитка швидких налаштувань, гаряча клавіша на ПК.
   - Компроміс: випадкове натискання при (б) — втрата даних.
   - **Рекомендую (в)** з (а) за замовчуванням: без втрати даних, блокування до пароля.
4. **Віддалене стирання:**
   - (а) немає;
   - (б) кодова фраза з іншої своєї сесії (наприклад, у «Збережені»);
   - (в) SMS, як у Partisan.
   - Компроміси: працює лише онлайн; хто захопив акаунт, може стерти пристрій; (в) додає дозвіл SMS.
   - **Рекомендую (б)**, вимкнено за замовчуванням: фраза задається на пристрої й зберігається як хеш під MK, перевіряється лише в онлайн-режимі. Чи можна перевіряти без MK — у фазі 1.
5. **Приховані акаунти:**
   - (а) ні;
   - (б) так, у слотах заголовка (§5(а)).
   - Компроміси: складність; заперечність обмежена (функція відома, записи на флеш видні).
   - **Рекомендую (б), але пізніше.** Формат слотів — з фази 1, щоб не мігрувати.
6. **Біометрія:**
   - (а) немає;
   - (б) зручність поверх пароля: окремий ключ з інвалідацією при новій реєстрації; пароль обов'язково після перезавантаження, раз на N годин і після суворого режиму;
   - (в) як основний вхід.
   - Компроміс: біометрію можна примусити й вона обходить Argon2id; пароль-примус через біометрію неможливий.
   - **Рекомендую (б)**, вимкнено за замовчуванням; паніка видаляє ключ біометрії.
7. **Ліміт спроб зі стиранням:**
   - (а) лише зростаюча затримка;
   - (б) + стирання після N невдач;
   - (в) нічого.
   - Компроміси: (б) дає зловмиснику чи дитині кнопку «стерти»; root обходить лічильник застосунку. Справжній тротлінг — лише апаратний: блокування екрана Android через `UnlockedDeviceRequired`, DA-лічильник TPM.
   - **Рекомендую (а) + опційне (б)**, вимкнене за замовчуванням, і вимогу сильного пароля там, де немає апаратного ключа.
8. **Архітектура онлайн-режиму (з розділу 4):**
   - (а) два процеси, ядро + UI, на всіх платформах;
   - (б) один процес, лише скидання стану UI (текст лишається в пам'яті заблокованого застосунку);
   - (в) онлайн-режим лише на ПК, на Android — суворий.
   - **Рекомендую (а):** узгоджується з окремим процесом дзвінків, і лише так інваріант 3 чесний.
9. **Linux без TPM:**
   - (а) приймаємо слабший інваріант 16 і показуємо статус у налаштуваннях;
   - (б) вимагаємо TPM для секретних чатів на Linux.
   - **Рекомендую (а)** з явним попередженням у вікні секретного чату.

---

## 7. Джерела

**Референси**
- Molly: [репозиторій](https://github.com/mollyim/mollyim-android), [Data Encryption At Rest](https://github.com/mollyim/mollyim-android/wiki/Data-Encryption-At-Rest), [PassphraseBasedKdf.java](https://github.com/mollyim/mollyim-android/blob/HEAD/app/src/main/java/org/thoughtcrime/securesms/crypto/PassphraseBasedKdf.java), [Argon2Benchmark.java](https://github.com/mollyim/mollyim-android/blob/HEAD/app/src/main/java/org/thoughtcrime/securesms/crypto/Argon2Benchmark.java), [WipeMemoryService.java](https://github.com/mollyim/mollyim-android/blob/HEAD/app/src/main/java/org/thoughtcrime/securesms/service/WipeMemoryService.java)
- Partisan Telegram: [репозиторій](https://github.com/wrwrabbit/Partisan-Telegram-Android), [fakepasscode](https://github.com/wrwrabbit/Partisan-Telegram-Android/tree/master/TMessagesProj/src/main/java/org/telegram/messenger/fakepasscode), [fileprotection](https://github.com/wrwrabbit/Partisan-Telegram-Android/tree/master/TMessagesProj/src/main/java/org/telegram/messenger/partisan/fileprotection)
- Telegram Desktop: [storage_file_utilities.cpp](https://github.com/telegramdesktop/tdesktop/blob/dev/Telegram/SourceFiles/storage/details/storage_file_utilities.cpp)
- Telegram Android: [MessagesStorage.java](https://github.com/DrKLO/Telegram/blob/master/TMessagesProj/src/main/java/org/telegram/messenger/MessagesStorage.java), [SharedConfig.java](https://github.com/DrKLO/Telegram/blob/master/TMessagesProj/src/main/java/org/telegram/messenger/SharedConfig.java)
- Signal: [By Default, Signal Doesn't Recall](https://signal.org/blog/signal-doesnt-recall/), [коміт safeStorage](https://github.com/signalapp/Signal-Desktop/commit/e87eaff94824878ed432274bb598af9536709e9c); Electron [safeStorage](https://www.electronjs.org/docs/latest/api/safe-storage), [BaseWindow](https://www.electronjs.org/docs/latest/api/base-window)
- KeePassXC: [WindowsHello.cpp](https://github.com/keepassxreboot/keepassxc/blob/develop/src/quickunlock/WindowsHello.cpp)

**Android**
- [Keystore](https://developer.android.com/privacy-and-security/keystore), [KeyGenParameterSpec.Builder](https://developer.android.com/reference/android/security/keystore/KeyGenParameterSpec.Builder), [Keystore tags](https://source.android.com/docs/security/features/keystore/tags)
- [keystore2 super_key.rs](https://android.googlesource.com/platform/system/security/+/refs/heads/main/keystore2/src/super_key.rs), [KeyMint Tag.aidl](https://android.googlesource.com/platform/hardware/interfaces/+/refs/heads/main/security/keymint/aidl/android/hardware/security/keymint/Tag.aidl), [KeyStore2ParameterUtils.java](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/main/keystore/java/android/security/keystore2/KeyStore2ParameterUtils.java)
- [File-based encryption](https://source.android.com/docs/security/features/encryption/file-based), [Google Play services — нотатки випуску](https://support.google.com/product-documentation/answer/11412553), [GrapheneOS features](https://grapheneos.org/features), [Zinkus, Jois, Green — Data Security on Mobile Devices (2021)](https://securephones.io/main.pdf)
- [FLAG_SECURE](https://developer.android.com/reference/android/view/WindowManager.LayoutParams#FLAG_SECURE), [Activity](https://developer.android.com/reference/android/app/Activity), [View](https://developer.android.com/reference/android/view/View), [Screenshot detection (14)](https://developer.android.com/about/versions/14/features/screenshot-detection), [Screen recording detection (15)](https://developer.android.com/about/versions/15/features#screen-recording-detection)
- [Auto Backup / dataExtractionRules](https://developer.android.com/identity/data/autobackup), [Copy and paste](https://developer.android.com/develop/ui/views/touch-and-input/copy-paste), [EditorInfo](https://developer.android.com/reference/android/view/inputmethod/EditorInfo)
- [NotificationHistoryDatabase.java](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/main/services/core/java/com/android/server/notification/NotificationHistoryDatabase.java), [NotificationHistoryManager.java](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/main/services/core/java/com/android/server/notification/NotificationHistoryManager.java)
- [`<service>`](https://developer.android.com/guide/topics/manifest/service-element), [Foreground service types](https://developer.android.com/develop/background-work/services/fgs/service-types)
- Flutter packages: [image_picker FileUtils.java](https://github.com/flutter/packages/blob/main/packages/image_picker/image_picker_android/android/src/main/java/io/flutter/plugins/imagepicker/FileUtils.java), [camerax SystemServicesManager.java](https://github.com/flutter/packages/blob/main/packages/camera/camera_android_camerax/android/src/main/java/io/flutter/plugins/camerax/SystemServicesManager.java)

**Windows**
- [SetWindowDisplayAffinity](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowdisplayaffinity), [Recall для розробників](https://learn.microsoft.com/en-us/windows/apps/develop/windows-integration/recall/), [Recall: архітектура](https://blogs.windows.com/windowsexperience/2024/09/27/update-on-recall-security-and-privacy-architecture/), [Recall: приватність](https://support.microsoft.com/en-us/windows/privacy-and-control-over-your-recall-experience-d404f672-7647-41e5-886c-a3c59680af15)
- [CryptProtectData](https://learn.microsoft.com/en-us/windows/win32/api/dpapi/nf-dpapi-cryptprotectdata), [Chrome App-Bound Encryption](https://security.googleblog.com/2024/07/improving-security-of-chrome-cookies-on.html)
- [NCryptOpenStorageProvider](https://learn.microsoft.com/en-us/windows/win32/api/ncrypt/nf-ncrypt-ncryptopenstorageprovider), [NCryptCreatePersistedKey](https://learn.microsoft.com/en-us/windows/win32/api/ncrypt/nf-ncrypt-ncryptcreatepersistedkey), [Key storage property identifiers](https://learn.microsoft.com/en-us/windows/win32/seccng/key-storage-property-identifiers), [TPM fundamentals](https://learn.microsoft.com/en-us/windows/security/hardware-security/tpm/tpm-fundamentals)
- [KeyCredentialManager](https://learn.microsoft.com/en-us/uwp/api/windows.security.credentials.keycredentialmanager), [RequestSignAsync](https://learn.microsoft.com/en-us/uwp/api/windows.security.credentials.keycredential.requestsignasync)
- [WerRegisterExcludedMemoryBlock](https://learn.microsoft.com/en-us/windows/win32/api/werapi/nf-werapi-werregisterexcludedmemoryblock), [Clipboard formats](https://learn.microsoft.com/en-us/windows/win32/dataxchg/clipboard-formats), [InputScope](https://learn.microsoft.com/en-us/windows/win32/api/inputscope/ne-inputscope-inputscope), [AppContainer isolation](https://learn.microsoft.com/en-us/windows/win32/secauthz/appcontainer-isolation), [ToastNotificationHistory](https://learn.microsoft.com/en-us/uwp/api/windows.ui.notifications.toastnotificationhistory)
- wpndatabase.db: [kacos2000/Win10](https://github.com/kacos2000/Win10/blob/master/Notifications/readme.md), [Velociraptor](https://docs.velociraptor.app/exchange/artifacts/pages/windows.forensics.notificationsdatabase/)

**Linux / Hyprland**
- man: [PR_SET_DUMPABLE](https://man7.org/linux/man-pages/man2/PR_SET_DUMPABLE.2const.html), [prctl(2)](https://man7.org/linux/man-pages/man2/prctl.2.html), [ptrace(2)](https://man7.org/linux/man-pages/man2/ptrace.2.html), [core(5)](https://man7.org/linux/man-pages/man5/core.5.html), [proc_sys_fs(5)](https://man7.org/linux/man-pages/man5/proc_sys_fs.5.html), [mlock(2)](https://man7.org/linux/man-pages/man2/mlock.2.html), [madvise(2)](https://man7.org/linux/man-pages/man2/madvise.2.html), [memfd_secret(2)](https://man7.org/linux/man-pages/man2/memfd_secret.2.html)
- ядро: [Yama](https://docs.kernel.org/admin-guide/LSM/Yama.html), [Landlock](https://docs.kernel.org/userspace-api/landlock.html)
- systemd: [systemd-coredump](https://www.freedesktop.org/software/systemd/man/latest/systemd-coredump.html), [coredump.conf](https://www.freedesktop.org/software/systemd/man/latest/coredump.conf.html), [systemd-creds](https://www.freedesktop.org/software/systemd/man/latest/systemd-creds.html)
- [GNOME Keyring SecurityPhilosophy](https://wiki.gnome.org/Projects/GnomeKeyring/SecurityPhilosophy)
- сповіщення: [Notification spec hints](https://specifications.freedesktop.org/notification-spec/latest/hints.html), [mako](https://github.com/emersion/mako), [dunst](https://github.com/dunst-project/dunst), [SwayNotificationCenter](https://github.com/ErikReider/SwayNotificationCenter)
- Hyprland: [window rules](https://wiki.hypr.land/configuring/core/rules/window-rules/), [window rules 0.53](https://wiki.hypr.land/0.53.0/Configuring/Window-Rules/), [permissions](https://wiki.hypr.land/configuring/core/advanced-configuration/permissions/), [clipboard managers](https://wiki.hypr.land/useful-utilities/clipboard-managers/), [Hyprland](https://github.com/hyprwm/Hyprland), [пакет Arch](https://archlinux.org/packages/extra/x86_64/hyprland/)
- wayland-protocols: [MR !554](https://gitlab.freedesktop.org/wayland/wayland-protocols/-/merge_requests/554), [MR !450](https://gitlab.freedesktop.org/wayland/wayland-protocols/-/merge_requests/450), [text-input-v3](https://gitlab.freedesktop.org/wayland/wayland-protocols/-/blob/main/unstable/text-input/text-input-unstable-v3.xml)
- GTK: [GTK3 InputHints](https://docs.gtk.org/gtk3/flags.InputHints.html), [GTK4 InputHints](https://docs.gtk.org/gtk4/flags.InputHints.html)
- буфер обміну: [wl-clipboard](https://github.com/bugaevc/wl-clipboard), [cliphist](https://github.com/sentriz/cliphist)

**Rust**
- [zeroize](https://docs.rs/zeroize/latest/zeroize/), [secrecy](https://docs.rs/secrecy/latest/secrecy/), [RustCrypto AEADs](https://github.com/RustCrypto/AEADs), [RustCrypto argon2](https://github.com/RustCrypto/password-hashes/tree/master/argon2), [rust-hpke](https://github.com/rozbb/rust-hpke)
- [serde_json Deserializer](https://docs.rs/serde_json/latest/serde_json/struct.Deserializer.html), [image Limits](https://docs.rs/image/latest/image/struct.Limits.html), [image](https://github.com/image-rs/image), [image-webp](https://github.com/image-rs/image-webp), [rav1d](https://github.com/memorysafety/rav1d), [opus-decoder](https://crates.io/crates/opus-decoder)
- [cargo-fuzz](https://github.com/rust-fuzz/cargo-fuzz), [cargo-vet](https://github.com/mozilla/cargo-vet)
- Версії крейтів — [crates.io API](https://crates.io/api/v1/crates) на 09.12.2026

**SQLCipher / SQLite**
- [SQLCipher API](https://www.zetetic.net/sqlcipher/sqlcipher-api/), [SQLCipher design](https://www.zetetic.net/sqlcipher/design/), [CHANGELOG](https://github.com/sqlcipher/sqlcipher/blob/master/CHANGELOG.md)
- [SQLite PRAGMA](https://www.sqlite.org/pragma.html), [FTS5](https://www.sqlite.org/fts5.html)
- [libsqlite3-sys build.rs](https://github.com/rusqlite/rusqlite/blob/master/libsqlite3-sys/build.rs), [sqlcipher-src](https://crates.io/crates/sqlcipher-src)

**Криптографія**
- [age (C2SP)](https://github.com/C2SP/C2SP/blob/main/age.md), [STREAM — eprint 2015/189](https://eprint.iacr.org/2015/189), [Tink streaming AEAD](https://developers.google.com/tink/streaming-aead), [PURBs / Padmé](https://petsymposium.org/popets/2019/popets-2019-0056.pdf)
- [RFC 9106](https://www.rfc-editor.org/rfc/rfc9106), [RFC 9180](https://www.rfc-editor.org/rfc/rfc9180.html), [OWASP Password Storage](https://cheatsheetseries.owasp.org/cheatsheets/Password_Storage_Cheat_Sheet.html)

**Telegram API**
- [Updates](https://core.telegram.org/api/updates), [End-to-end](https://core.telegram.org/api/end-to-end), [messages.receivedQueue](https://core.telegram.org/method/messages.receivedQueue), [Push updates](https://core.telegram.org/api/push-updates)

**Flutter**
- [settings.h](https://github.com/flutter/flutter/blob/master/engine/src/flutter/common/settings.h), [FlutterEngine.java](https://github.com/flutter/flutter/blob/master/engine/src/flutter/shell/platform/android/io/flutter/embedding/engine/FlutterEngine.java), [CHANGELOG](https://github.com/flutter/flutter/blob/master/CHANGELOG.md), [issue #95903](https://github.com/flutter/flutter/issues/95903)

**Атаки й CVE**
- NVD: [CVE-2023-4863](https://nvd.nist.gov/vuln/detail/CVE-2023-4863), [CVE-2023-41064](https://nvd.nist.gov/vuln/detail/CVE-2023-41064), [CVE-2021-30860](https://nvd.nist.gov/vuln/detail/CVE-2021-30860), [CVE-2025-21042](https://nvd.nist.gov/vuln/detail/CVE-2025-21042), [CVE-2025-21043](https://nvd.nist.gov/vuln/detail/CVE-2025-21043), [CVE-2025-55177](https://nvd.nist.gov/vuln/detail/CVE-2025-55177), [CVE-2025-43300](https://nvd.nist.gov/vuln/detail/CVE-2025-43300), [CVE-2025-27363](https://nvd.nist.gov/vuln/detail/CVE-2025-27363), [CVE-2023-4969](https://nvd.nist.gov/vuln/detail/CVE-2023-4969)
- Дослідники: [Project Zero — FORCEDENTRY](https://googleprojectzero.blogspot.com/2021/12/a-deep-dive-into-nso-zero-click.html), [Citizen Lab — BLASTPASS](https://citizenlab.ca/2023/09/blastpass-nso-group-iphone-zero-click-zero-day-exploit-captured-in-the-wild/), [Unit 42 — LANDFALL](https://unit42.paloaltonetworks.com/landfall-is-new-commercial-grade-android-spyware/), [WhatsApp advisories 2025](https://www.whatsapp.com/security/advisories/2025), [ESET — EvilVideo](https://www.welivesecurity.com/en/eset-research/cursed-tapes-exploiting-evilvideo-vulnerability-telegram-android/)

**Дизайни**
- BetterDiscord: [Remote imports](https://docs.betterdiscord.app/themes/tutorials/remote), [Publishing guidelines](https://docs.betterdiscord.app/themes/publishing/guidelines)

**Перевірено на хості** (Arch, 09.12.2026)
- `ptrace_scope=1`, `RLIMIT_MEMLOCK` 8192 KiB, `CONFIG_SECRETMEM=y`, `CONFIG_HIBERNATION=y`, `CONFIG_INIT_ON_ALLOC_DEFAULT_ON=y`, `INIT_ON_FREE` вимкнено;
- `fs.suid_dumpable=2` і `core_pattern` → systemd-coredump (`/usr/lib/sysctl.d/50-coredump.conf`);
- `/dev/tpmrm0` `root:tss 0660`; tpm2-tss 4.2.0.
