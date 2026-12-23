#!/usr/bin/env python3
"""Генерує `app/lib/src/design/generated.dart` зі словника й стандартного дизайну `kg-theme`.

Запускай після зміни `crates/kg-theme/src/words.rs` чи `designs/standard.json`; результат — у той
самий коміт. Свіжість стереже тест `generated_dart_is_fresh`.
"""
import subprocess
import sys
from pathlib import Path

ROOT = Path(subprocess.check_output(['git', 'rev-parse', '--show-toplevel'], text=True).strip())
OUT = ROOT / 'app' / 'lib' / 'src' / 'design' / 'generated.dart'


def main() -> None:
    made = subprocess.run(['cargo', 'run', '-q', '-p', 'kg-theme', '--bin', 'kg-design', '--', 'dart'],
                          cwd=ROOT, capture_output=True, text=True)
    if made.returncode != 0:
        sys.exit(made.stdout + made.stderr)
    OUT.write_text(made.stdout, encoding='utf-8')
    subprocess.run(['dart', 'format', str(OUT)], cwd=ROOT / 'app', check=True, stdout=subprocess.DEVNULL)
    print(OUT.relative_to(ROOT))


if __name__ == '__main__':
    main()
