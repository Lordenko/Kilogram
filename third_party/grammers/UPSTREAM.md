# Форк grammers

Реалізація MTProto на Rust, з якої виросла наша (`ARCHITECTURE.md` §7, §1.10). Форк — назавжди: upstream не приймає код, написаний із ШІ (`AUDIT.md` C1).

| Що | Значення |
|---|---|
| Upstream | <https://codeberg.org/Lonami/grammers> |
| Коміт | `b2840bdc1db78047a874ea9dab8996b566097bc4` (20/12/2026) |
| Шар TL | 237 |
| Ліцензія | MIT або Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`) |
| Взято | `grammers-crypto`, `-mtproto`, `-mtsender`, `-session`, `-tl-gen`, `-tl-parser`, `-tl-types` |
| Не взято | `grammers-client` (високорівневий клієнт: наш — `kg-core`), `grammers` |

Перший коміт із цим каталогом — незмінена копія upstream: усе, що відрізняється, видно з `git log -p -- third_party/grammers`. Наші коментарі — українською, коментарі upstream лишено як є.

## Чим відрізняється

| Де | Що змінено | Чому |
|---|---|---|
| Усі | Фіч і необов'язкових залежностей немає (`proxy`, `sqlite-storage`, `serde`); версії — з кореневого `Cargo.toml` | Менше коду поруч із ключами (`AUDIT.md` D26) |
| `crypto` | `crypto-bigint` і `crypto-primes` замість `num-bigint` і `glass_pumpkin`; власний PBKDF2-HMAC-SHA512; `dh.rs` | Показники — секретні, один похідний від пароля 2FA (S63) |
| `crypto` | `AuthKey` тримає ключ там, де скаже викликач (`KeyBytes`), і не віддає копій | Ключ живе в заблокованій пам'яті ядра |
| `crypto` | `seal_v2` і `open_v2` — серце MTProto 2.0 з ключем і стороною від викликача; `encrypt_data_v2` і `decrypt_data_v2` кличуть їх | Секретні чати шифрують тим самим способом, але ключем, якого сервер не знає |
| `crypto` | `factorize` повертає `None`, а не паніку чи нескінченний цикл; `msg_key` порівнюється за сталий час; `encrypt_data_v1` | C4; прив'язка ключа |
| `mtproto` | Перевірки Security Guidelines: парність, вікно й повтори `msg_id`, `session_id`, padding, g_a і g_b, один рівень вкладення, межі gzip і контейнера | D7 |
| `mtproto` | `pfs.rs`, `KeyRequest`: тимчасові ключі й прив'язка, підписана наперед | `ARCHITECTURE.md` §1.10 |
| `mtproto` | `Abridged`: статус — лише пакет на 4 байти. Upstream брав за статус кожен пакет до 508 байтів, якщо id ключа від'ємний | Половина ключів не працювала б |
| `mtproto` | Паніки на даних мережі — помилки; розшифрований пакет стирається з буфера читання | C4, S64 |
| `crypto` | `hmac_sha256`; `ObfuscatedCipher::with_secret` | MTProxy (F131) |
| `mtproto` | `transport`: `ProxyLink` — розбір посилання, `Padded`, `Wire`, секрет і номер датацентру в заголовку `Obfuscated` | MTProxy. Upstream знає лише SOCKS5 і HTTP |
| `mtsender` | `ServerAddr::Tls` і `net/tls.rs`: з'єднання, схоже на TLS 1.3, для секретів `ee`; `ServerAddr` без `Debug` | Те саме. У `ServerAddr` тепер лежить секрет (інваріант 8) |
| `mtsender` | Ping без відповіді за хвилину — розрив | Після сну TCP мовчав би ще 15 хвилин |
| `mtproto` | Після `bad_msg_notification` 17 номери повідомлень рахуються заново від часу сервера | Годинник, переведений уперед, інакше лишав би кожен повтор «із майбутнього», і так по колу |
| `mtproto` | `new_session_created` доходить нагору як `updatesTooLong` | Сервер забув сесію разом із недоставленими оновленнями: без різниці вони губились (C7) |
| `mtsender` | Лишився `Sender`; `SenderPool`, `UpdatesReceiver` і `ConnectionParams` прибрано | Ключі й з'єднання тримає ядро; пул губив оновлення, коли канал повний |
| `mtsender` | `Sender::forget_requests` | Запит без відповіді лежить у черзі відкритим, а з'єднання переживає блокування (S65) |
| `session` | Лишились `MessageBoxes` і `PeerId`; `Session` і сховища прибрано | Ключ авторизації лежав у структурі з `Debug` і `Clone` |
| `session` | `updateChannelTooLong` не заступає відомого `pts` каналу; паніки й переповнення на числах сервера — порівняння в `i64` чи відмова | Повідомлення каналу губились мовчки (C6) |
| `session` | Різницю каналу питаємо, лише коли про нього сказав сервер (`updateChannelTooLong`), а не про кожен канал на старті й після 15 хв тиші; хто відстав, зберігається в стані (`ChannelState::behind`) | Так просить [api/updates](https://core.telegram.org/api/updates): сотні каналів — сотні запитів і `FLOOD_WAIT`. Сервер каже про відсталий канал раз |
| `session` | «Звичайне» оновлення про канал (`updateNewMessage`, `updateEditMessage`, `updateReadHistoryInbox`, `updateReadHistoryOutbox`, `updatePinnedMessages`) рахується за `pts` каналу, а не зупиняє процес `assert!` | Так виглядає й наша відповідь на надсилання в канал (C6) |
| `tl-types`, `tl-gen` | Глибина вкладення — не більше `MAX_DEPTH` | C4 |
| `tl-types` | `Buffer`, `Cursor::enter` і `Cursor::leave` — `pub` | Типи секретних чатів генеруються в `kg-e2e` тим самим `tl-gen`, з тією самою межею глибини |

## Як злити новий upstream

1. `git fetch https://codeberg.org/Lonami/grammers`, переглянути зміни від коміта з таблиці вгорі в узятих каталогах.
2. Перенести потрібне, оновити SHA, дату й шар TL тут і в `ARCHITECTURE.md` §7.
3. `cargo test` для семи крейтів, `scripts/fuzz.sh`, вхід на тестовому датацентрі (`PIPELINE.md`).
