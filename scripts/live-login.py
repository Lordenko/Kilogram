#!/usr/bin/env python3
"""Жива перевірка входу в Telegram: збірка з власним api_id і сценарій.

    python3 scripts/live-login.py            сценарій: вхід, блокування, 48 годин за півтори хвилини
    python3 scripts/live-login.py --test-dc  він же на тестових серверах, без акаунта
    python3 scripts/live-login.py --app      застосунок: справжні сервери, вхід другим акаунтом
    python3 scripts/live-login.py --app --camera  він же, і в дзвінку можна ввімкнути камеру

Сценарій малює в терміналі QR-код: відскануй його телефоном, де відкрито другий акаунт. Наприкінці
він виходить з акаунта сам. Основним не входь: акаунти неофіційних клієнтів під наглядом Telegram.

Застосунок тримає дані в target/live-login, окремо від справжніх; каталог лишається для наступного
запуску. Збірка оптимізована, тож про плавність судити за нею можна, але це однаково збірка
розробника: файли — у теці людини, чипа вона не чіпає, вікно пам'яті не захищає, і про це каже рядок
у «Безпеці» (AUDIT.md D180). Основним акаунтом не входь. Дзвінки
працюють, якщо зібрано рушій (third_party/calls/UPSTREAM.md); мікрофон і динамік тоді справжні.

api_id і api_hash — з .secrets/telegram.env (KILOGRAM_API_ID, KILOGRAM_API_HASH). Скрипт передає їх
лише компілятору й ніде не друкує. Окремий каталог збірки: інакше кожна збірка без них, скажімо
check.py, перебирала б ядро наново. Запускає власник: агентам .secrets закрито (CLAUDE.md, «Секрети»).
"""

import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TARGET = ROOT / "target/with-api"
ENGINE = ROOT / "target/calls/kilogram-call"
NAMES = ("KILOGRAM_API_ID", "KILOGRAM_API_HASH")


def secrets() -> dict[str, str]:
    found = {name: os.environ[name] for name in NAMES if name in os.environ}
    file = ROOT / ".secrets" / "telegram.env"
    if len(found) < len(NAMES) and file.exists():
        for line in file.read_text(encoding="utf-8").splitlines():
            name, _, value = line.strip().removeprefix("export ").partition("=")
            if name.strip() in NAMES:
                found[name.strip()] = value.strip().strip("\"'")
    missing = [name for name in NAMES if not found.get(name)]
    if missing:
        sys.exit(f"немає {', '.join(missing)}: ні в середовищі, ні в .secrets/telegram.env")
    return found


def app() -> int:
    """Ядро з api_id і вікно Flutter. У середовищі запуску секретів уже немає: вони в бінарнику."""
    bundle = ROOT / "app/build/linux/x64/profile/bundle/kilogram-ui"
    subprocess.run(["flutter", "build", "linux", "--profile"], cwd=ROOT / "app", check=True)
    data = ROOT / "target/live-login"
    data.mkdir(mode=0o700, parents=True, exist_ok=True)
    environment = os.environ | {"XDG_DATA_HOME": str(data), "KG_DEV_UI": str(bundle)}
    if ENGINE.exists():
        environment["KG_DEV_CALL"] = str(ENGINE)
    else:
        print("Рушія дзвінків немає, тож дзвінок обірветься. Як зібрати — third_party/calls/UPSTREAM.md")
    # Без дозволу збірка розробника камери не відкриває (AUDIT.md W30).
    if "--camera" in sys.argv[1:]:
        environment["KG_DEV_CAMERA"] = "1"
    return subprocess.run([TARGET / "release/kilogram"], env=environment, check=False).returncode


def main() -> int:
    environment = os.environ | secrets() | {"CARGO_TARGET_DIR": str(TARGET)}
    if "--app" in sys.argv[1:]:
        # Оптимізовано, як реліз, але з фічею `dev`: без неї ядро не взяло б `KG_DEV_UI`.
        cargo = ["cargo", "build", "--release", "-p", "kg-core", "--features", "dev"]
        subprocess.run(cargo, cwd=ROOT, env=environment, check=True)
        return app()
    cargo = ["cargo", "test", "-p", "kg-core", "--features", "dev", "--test", "live"]
    environment["KG_LIVE_LOGIN"] = "test-dc" if "--test-dc" in sys.argv[1:] else "qr"
    return subprocess.run(cargo, cwd=ROOT, env=environment, check=False).returncode


if __name__ == "__main__":
    sys.exit(main())
