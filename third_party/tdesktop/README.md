# Ресурси Telegram Desktop

Іконки інтерфейсу й візерунок тла чату — з [Telegram Desktop](https://github.com/telegramdesktop/tdesktop), коміт `ba156448df18114601c1ede75cfc7a654a553ed1` (`v7.5.1`, 04/12/2026). У `v7.5.4`, який ми повторюємо, ці файли ті самі. Рішення власника — `ARCHITECTURE.md` §1.11.

- **Ліцензія:** GNU GPL версії 3 або новішої, з винятком для OpenSSL; Copyright (c) 2014-2026 The Telegram Desktop Authors. Текст ліцензії — `LICENSE` у корені, повідомлення авторів — `LEGAL` поруч.
- **Що змінено (GPLv3 §5a), 23/12/2026:** маски «біле на чорному» перетворено на прозорі PNG, імена файлів — ключі з `crates/kg-theme/src/words.rs`; візерунок `art/background.tgv` намальовано з SVG у PNG завширшки 1080 px, 16 відтінків, без паперового літачка на чашці. Решти форм не змінено.
- **Де лежить:** `app/assets/icons/` (1x, 2x, 3x) і `app/assets/pattern.png`. Первинний файл візерунка — `background.tgv` поруч. Перелік файлів зразка з хешами — `SHA256SUMS`.
- **Чого немає:** лого й паперового літачка (умови Telegram API, п. 2.4), емодзі, знаків інших компаній. Значок папки `folder_airplane` — вибір користувача для його папки; деінде його не вживати.

Оновити чи додати іконку: рядок у `ICONS`, далі `python3 third_party/tdesktop/import.py --update`.
