# Звідки ця копія

| | |
|---|---|
| Upstream | https://github.com/superlistapp/super_sliver_list, гілка `main` |
| Коміт | `400a99ac8e397dd0337e5ee204e6d35a1d5600e1` (08/12/2026) |
| Git tree каталогу `lib` | `1b05e527320a48617a7b9323a4ae2031ca432a55` |
| Взято | 22/12/2026: `LICENSE`, `CHANGELOG.md`, `pubspec.yaml`, `lib/` |
| Ліцензія | MIT, `LICENSE` |

Версія в `pubspec.yaml` — `0.4.1`, як на pub.dev, але код новіший: у релізі від 26/03/2024 немає виправлень із `main`.

## Наші зміни

1. `lib/src/render_object.dart`: прибрано імпорт `package:flutter/material.dart`. Із нього нічого не вживалось, а Material виноситься з SDK в окремий пакет.
2. `pubspec.yaml`: без `dev_dependencies` — тестів тут немає, і зайві пакети не потрапляють у розв'язання залежностей.

Нова зміна — рядок сюди й окремий коміт. Форматування upstream не чіпаємо: інакше оновлення не порівняти.

## Оновлення

Новий коміт upstream — `git diff` його `lib/` з цим каталогом, вердикт `dep-auditor` (інваріант 11) і прогін `prototypes/chat/measure.py`.
