#!/usr/bin/env python3
"""Вік кожної версії з `Cargo.lock` і `pubspec.lock`: свіжішу за поріг не беремо (`AUDIT.md` W5).

Довіра публікатору в `cargo vet` приймає новий реліз одразу, а підмінений реліз зазвичай
помічають за дні. Скрипт питає crates.io чи pub.dev про дату публікації кожної зовнішньої версії й падає,
якщо якась молодша за `--min-days` (14).

    python3 scripts/check-dep-age.py --base origin/main Cargo.lock fuzz/Cargo.lock app/pubspec.lock

З `--base` питає лише про версії, яких у тому коміті ще немає: решту перевірено, коли їх додавали,
а дата публікації не міняється. Вік — від дня запуску, тож червоний PR зі свіжою версією за
кілька днів стає зеленим сам. Версія, що закриває advisory, чекати не може: вона — у
`supply-chain/fresh.toml`, з причиною.
"""

import argparse
import datetime
import json
import re
import subprocess
import sys
import time
import tomllib
import urllib.request

CRATES = 'https://crates.io/api/v1/crates/{}/{}'
PUB = 'https://pub.dev/api/packages/{}/versions/{}'
# crates.io просить автоматичних клієнтів назватись і не частіше запиту на секунду.
USER_AGENT = 'kilogram-dep-age-check'
ALLOWED = 'supply-chain/fresh.toml'


def published(api, name, version):
    request = urllib.request.Request(api.format(name, version), headers={'User-Agent': USER_AGENT})
    with urllib.request.urlopen(request, timeout=30) as response:
        data = json.load(response)
    date = data['version']['created_at'] if api == CRATES else data['published']
    return datetime.date.fromisoformat(date[:10])


def allowed():
    with open(ALLOWED, 'rb') as file:
        entries = tomllib.load(file).get('allow', [])
    for entry in entries:
        if 'RUSTSEC-' not in entry['reason'] and 'GHSA-' not in entry['reason'] and 'CVE-' not in entry['reason']:
            sys.exit(f'{ALLOWED}: {entry["name"]}: причина без номера advisory')
    return {(entry['name'], entry['version']) for entry in entries}


def in_commit(commit, path):
    """Версії з файла в тому коміті. Файла чи коміту немає — порожньо: тоді перевіряємо все."""
    shown = subprocess.run(['git', 'show', f'{commit}:{path}'], capture_output=True, text=True)
    return versions(path, shown.stdout) if shown.returncode == 0 else []


def versions(path, text):
    """`(реєстр, назва, версія)` кожної зовнішньої залежності; формат — за назвою файла."""
    if path.endswith('Cargo.lock'):
        packages = tomllib.loads(text).get('package', [])
        return [(CRATES, p['name'], p['version']) for p in packages
                if p.get('source', '').startswith('registry+')]
    # Парсера YAML у стандартній бібліотеці немає, а формат цього файла генерує pub: назва — з
    # відступом у два пробіли, її поля — у чотири.
    found = []
    for name, body in re.findall(r'^  (\w+):\n((?:    .*\n)+)', text, re.MULTILINE):
        if '    source: hosted\n' in body:
            found.append((PUB, name, re.search(r'^    version: "(.+)"$', body, re.MULTILINE).group(1)))
    if not found:
        sys.exit(f'{path}: жодної залежності не прочитано')
    return found


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('lockfiles', nargs='+')
    parser.add_argument('--min-days', type=int, default=14)
    parser.add_argument('--base', metavar='КОМІТ', help='питати лише про версії, яких там немає')
    args = parser.parse_args()
    today = datetime.datetime.now(datetime.UTC).date()
    known = {key for path in args.lockfiles for key in in_commit(args.base, path)} if args.base else set()
    excused = allowed()
    seen = set()
    fresh = []
    for path in args.lockfiles:
        with open(path, encoding='utf-8') as file:
            found = versions(path, file.read())
        for key in found:
            if key in known:
                continue
            if key in seen:
                continue
            seen.add(key)
            date = published(*key)
            age = (today - date).days
            if age < args.min_days:
                line = f'{key[1]} {key[2]}: опубліковано {date:%d/%m/%Y}, {age} дн.'
                if key[1:] in excused:
                    print(f'{line} — виняток, {ALLOWED}')
                else:
                    fresh.append(line)
            time.sleep(1)
    for line in fresh:
        print(line)
    print(f'перевірено версій: {len(seen)}, відомих раніше: {len(known)}, свіжіших за {args.min_days} дн.: {len(fresh)}')
    return 1 if fresh else 0


if __name__ == '__main__':
    sys.exit(main())
