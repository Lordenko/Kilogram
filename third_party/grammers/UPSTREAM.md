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

Перший коміт із цим каталогом — незмінена копія upstream: усе, що відрізняється, видно з `git log -p -- third_party/grammers`.
