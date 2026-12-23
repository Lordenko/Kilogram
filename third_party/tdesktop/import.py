#!/usr/bin/env python3
"""Іконки й візерунок тла Telegram Desktop — у `app/assets/` (ARCHITECTURE.md §1.11).

Перелік іконок — таблиця `ICONS` у `crates/kg-theme/src/words.rs`, коміт — нижче. Зразок зберігає
маски білим на чорному, а Flutter фарбує за прозорістю, тож яскравість стає альфою; візерунок —
SVG у gzip — стає такою ж маскою, без паперового літачка на чашці: лого Telegram — не наше
(умови API, п. 2.4). Більше нічого не змінено (GPLv3 §5a: `README.md` поруч).

    python3 third_party/tdesktop/import.py            # завантажити коміт і звірити з SHA256SUMS
    python3 third_party/tdesktop/import.py --update   # новий коміт чи іконка: переписати SHA256SUMS

Потрібні Pillow і rsvg-convert — лише тут, не для збірки застосунку.
"""
import argparse
import gzip
import hashlib
import io
import re
import subprocess
import sys
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from PIL import Image

# v7.5.1 від 04/12/2026: зразок — v7.5.4, але ці файли в ньому ті самі, а тут старші за 14 днів
# (правило 6).
COMMIT = 'ba156448df18114601c1ede75cfc7a654a553ed1'
SOURCE = f'https://raw.githubusercontent.com/telegramdesktop/tdesktop/{COMMIT}/'
RESOURCES = 'Telegram/Resources/'
PATTERN = RESOURCES + 'art/background.tgv'
# Початок фігури, яку з візерунка прибрано.
PLANE = '<path d="M1301.3,786.2c'
# Ширина візерунка в пікселях: зразок малює його заввишки з вікно, а не точка в точку.
PATTERN_WIDTH = 1080
SCALES = {'': '', '@2x': '2.0x/', '@3x': '3.0x/'}

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
ASSETS = ROOT / 'app' / 'assets'
SUMS = HERE / 'SHA256SUMS'
SIZES = ROOT / 'app' / 'lib' / 'src' / 'design' / 'icon_sizes.dart'
WORDS = ROOT / 'crates' / 'kg-theme' / 'src' / 'words.rs'


def icons() -> list[tuple[str, str]]:
    found = re.findall(r'\bicon\(\s*"(\w+)",\s*"([\w/]+)"', WORDS.read_text(encoding='utf-8'))
    if len(found) < 100:
        sys.exit('таблиці ICONS у words.rs не впізнано')
    return found


def fetch(path: str) -> bytes:
    with urllib.request.urlopen(SOURCE + path, timeout=60) as answer:
        return answer.read()


def mask(data: bytes) -> bytes:
    """Білий малюнок, прозорий там, де в масці чорне."""
    picture = Image.open(io.BytesIO(data)).convert('RGBA')
    light, alpha = picture.convert('L'), picture.getchannel('A')
    if alpha.getextrema() != (255, 255):
        sys.exit('маска з прозорістю: такого зразок досі не мав')
    return save(light)


def save(alpha: Image.Image) -> bytes:
    out = io.BytesIO()
    white = Image.new('L', alpha.size, 255)
    Image.merge('LA', (white, alpha)).save(out, 'PNG', optimize=True)
    return out.getvalue()


def sizes(files: dict[str, bytes]) -> str:
    """Розміри іконок для Dart: картинка вантажиться не одразу, а місце під неї потрібне з першого
    кадру."""
    lines = []
    for key, source in icons():
        width, height = Image.open(io.BytesIO(files[f'{RESOURCES}icons/{source}.png'])).size
        lines.append(f"  '{key}': ({width}, {height}),\n")
    return ('// Згенеровано third_party/tdesktop/import.py, руками не правити.\n\n'
            '/// Розмір іконки в пікселях за назвою файла.\n'
            'const Map<String, (double, double)> iconSizes = <String, (double, double)>{\n'
            + ''.join(lines) + '};\n')


def pattern(data: bytes) -> bytes:
    svg = gzip.decompress(data).decode('utf-8')
    start = svg.find(PLANE)
    if start < 0 or svg.count(PLANE) != 1:
        sys.exit('літачка у візерунку не впізнано')
    svg = (svg[:start] + svg[svg.index('/>', start) + 2:]).encode('utf-8')
    drawn = subprocess.run(['rsvg-convert', '-w', str(PATTERN_WIDTH)], input=svg,
                           capture_output=True, check=True).stdout
    # 16 відтінків: візерунок однаково ледь видно, а файл учетверо менший.
    alpha = Image.open(io.BytesIO(drawn)).convert('RGBA').getchannel('A')
    return save(alpha.point([round(value / 17) * 17 for value in range(256)]))


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument('--update', action='store_true', help='переписати SHA256SUMS')
    options = parser.parse_args()

    # Файл зразка -> куди; одна іконка може мати кілька ключів.
    places: dict[str, list[str]] = {PATTERN: ['pattern.png']}
    for key, source in icons():
        for scale, folder in SCALES.items():
            path = f'{RESOURCES}icons/{source}{scale}.png'
            places.setdefault(path, []).append(f'icons/{folder}{key}.png')
    with ThreadPoolExecutor(16) as pool:
        files = dict(zip(places, pool.map(fetch, places)))

    sums = ''.join(f'{hashlib.sha256(files[path]).hexdigest()}  {path}\n' for path in sorted(files))
    if options.update:
        SUMS.write_text(sums, encoding='utf-8')
    elif not SUMS.exists() or SUMS.read_text(encoding='utf-8') != sums:
        sys.exit('файли не ті, що в SHA256SUMS: новий коміт чи іконка — з --update')

    # Первинний файл візерунка їде з вихідним кодом (GPLv3 §6).
    (HERE / Path(PATTERN).name).write_bytes(files[PATTERN])

    wanted = set()
    for path, targets in places.items():
        data = pattern(files[path]) if path == PATTERN else mask(files[path])
        for target in targets:
            place = ASSETS / target
            place.parent.mkdir(parents=True, exist_ok=True)
            place.write_bytes(data)
            wanted.add(place)
    # Прибране з таблиці не лишається у пакеті.
    for old in (ASSETS / 'icons').rglob('*.png'):
        if old not in wanted:
            old.unlink()
    SIZES.write_text(sizes(files), encoding='utf-8')
    size = sum(place.stat().st_size for place in wanted)
    print(f'{len(wanted)} файлів, {size // 1024} КіБ')


if __name__ == '__main__':
    main()
