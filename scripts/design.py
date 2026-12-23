#!/usr/bin/env python3
"""Генерує з таблиць `kg-theme` Dart (`app/lib/src/design/generated.dart`) і набір для нейронки
(`docs/design-kit.md`).

Запускай після зміни `crates/kg-theme/src/` чи `designs/`; результат — у той самий коміт. Свіжість
стережуть тести `generated_dart_is_fresh` і `the_kit_in_the_repository_is_fresh`.
"""
import subprocess
import sys
from pathlib import Path

ROOT = Path(subprocess.check_output(['git', 'rev-parse', '--show-toplevel'], text=True).strip())
DART = ROOT / 'app' / 'lib' / 'src' / 'design' / 'generated.dart'
KIT = ROOT / 'docs' / 'design-kit.md'


def write(what: str, path: Path) -> None:
    made = subprocess.run(['cargo', 'run', '-q', '-p', 'kg-theme', '--bin', 'kg-design', '--', what],
                          cwd=ROOT, capture_output=True, text=True)
    if made.returncode != 0:
        sys.exit(made.stdout + made.stderr)
    path.write_text(made.stdout, encoding='utf-8')
    print(path.relative_to(ROOT))


def main() -> None:
    write('dart', DART)
    subprocess.run(['dart', 'format', str(DART)], cwd=ROOT / 'app', check=True, stdout=subprocess.DEVNULL)
    write('kit', KIT)


if __name__ == '__main__':
    main()
