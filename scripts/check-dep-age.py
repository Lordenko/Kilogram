#!/usr/bin/env python3
"""Вік кожної версії з `Cargo.lock` і `pubspec.lock`: свіжішу за поріг не беремо (`AUDIT.md` W5).

Довіра публікатору в `cargo vet` приймає новий реліз одразу, а підмінений реліз зазвичай
помічають за дні. Скрипт питає crates.io чи pub.dev про дату публікації кожної зовнішньої версії й падає,
якщо якась молодша за `--min-days` (14). Кличе його `dep-auditor` і той, хто міняє залежності;
у CI його ще немає (`AUDIT.md` D28).

    python3 scripts/check-dep-age.py Cargo.lock fuzz/Cargo.lock app/pubspec.lock
"""

import argparse
import datetime
import json
import re
import sys
import time
import tomllib
import urllib.request

CRATES = 'https://crates.io/api/v1/crates/{}/{}'
PUB = 'https://pub.dev/api/packages/{}/versions/{}'
# crates.io просить автоматичних клієнтів назватись і не частіше запиту на секунду.
USER_AGENT = 'kilogram-dep-age-check'


def published(api, name, version):
    request = urllib.request.Request(api.format(name, version), headers={'User-Agent': USER_AGENT})
    with urllib.request.urlopen(request, timeout=30) as response:
        data = json.load(response)
    date = data['version']['created_at'] if api == CRATES else data['published']
    return datetime.date.fromisoformat(date[:10])


def versions(path):
    """`(реєстр, назва, версія)` кожної зовнішньої залежності; формат — за назвою файла."""
    if path.endswith('Cargo.lock'):
        with open(path, 'rb') as file:
            packages = tomllib.load(file).get('package', [])
        return [(CRATES, p['name'], p['version']) for p in packages
                if p.get('source', '').startswith('registry+')]
    # Парсера YAML у стандартній бібліотеці немає, а формат цього файла генерує pub: назва — з
    # відступом у два пробіли, її поля — у чотири.
    found = []
    text = open(path, encoding='utf-8').read()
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
    args = parser.parse_args()
    today = datetime.datetime.now(datetime.UTC).date()
    seen = set()
    fresh = []
    for path in args.lockfiles:
        for key in versions(path):
            if key in seen:
                continue
            seen.add(key)
            date = published(*key)
            age = (today - date).days
            if age < args.min_days:
                fresh.append(f'{key[1]} {key[2]}: опубліковано {date:%d/%m/%Y}, {age} дн.')
            time.sleep(1)
    for line in fresh:
        print(line)
    print(f'перевірено версій: {len(seen)}, свіжіших за {args.min_days} дн.: {len(fresh)}')
    return 1 if fresh else 0


if __name__ == '__main__':
    sys.exit(main())
