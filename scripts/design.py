#!/usr/bin/env python3
"""Генерує з таблиць `kg-theme` Dart (`app/lib/src/design/generated.dart`) і набір для нейронки
(`docs/design-kit.md`).

Запускай після зміни `crates/kg-theme/src/` чи `designs/`; результат — у той самий коміт. Свіжість
стережуть тести `generated_dart_is_fresh` і `the_kit_in_the_repository_is_fresh`.

`--watch` — робота над стандартним дизайном: щоразу, як міняється `designs/standard.json`, Dart
генерується наново, а `flutter run` показує це після `r` (гаряче перезавантаження, F202).
"""
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(subprocess.check_output(['git', 'rev-parse', '--show-toplevel'], text=True).strip())
DART = ROOT / 'app' / 'lib' / 'src' / 'design' / 'generated.dart'
KIT = ROOT / 'docs' / 'design-kit.md'


SOURCES = ROOT / 'crates' / 'kg-theme'


def write(what: str, path: Path) -> bool:
    made = subprocess.run(['cargo', 'run', '-q', '-p', 'kg-theme', '--bin', 'kg-design', '--', what],
                          cwd=ROOT, capture_output=True, text=True)
    if made.returncode != 0:
        print(made.stdout + made.stderr, file=sys.stderr)
        return False
    path.write_text(made.stdout, encoding='utf-8')
    print(path.relative_to(ROOT))
    return True


def dart() -> bool:
    if not write('dart', DART):
        return False
    subprocess.run(['dart', 'format', str(DART)], cwd=ROOT / 'app', check=True, stdout=subprocess.DEVNULL)
    return True


def newest() -> float:
    files = [*(SOURCES / 'src').glob('*.rs'), *(SOURCES / 'designs').rglob('*.json')]
    return max(file.stat().st_mtime for file in files)


def watch() -> None:
    seen = 0.0
    while True:
        now = newest()
        if now != seen:
            # Помилка в дизайні — не кінець роботи: наступне збереження її виправить.
            seen = now
            dart()
        time.sleep(0.5)


def main() -> None:
    if sys.argv[1:] == ['--watch']:
        try:
            watch()
        except KeyboardInterrupt:
            return
    if not (dart() and write('kit', KIT)):
        sys.exit(1)


if __name__ == '__main__':
    main()
