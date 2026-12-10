#!/usr/bin/env python3
"""Вік кожної версії з `Cargo.lock` на crates.io: свіжішу за поріг не беремо (`AUDIT.md` W5).

Довіра публікатору в `cargo vet` приймає новий реліз одразу, а підмінений реліз зазвичай
помічають за дні. Скрипт питає crates.io про дату публікації кожної зовнішньої версії й падає,
якщо якась молодша за `--min-days` (14). Кличе його `dep-auditor` і той, хто міняє залежності;
у CI його ще немає (`AUDIT.md` D28).

    python3 scripts/check-dep-age.py Cargo.lock fuzz/Cargo.lock
"""

import argparse
import datetime
import json
import sys
import time
import tomllib
import urllib.request

API = 'https://crates.io/api/v1/crates/{}/{}'
# crates.io просить автоматичних клієнтів назватись і не частіше запиту на секунду.
USER_AGENT = 'kilogram-dep-age-check'


def published(name, version):
    request = urllib.request.Request(API.format(name, version), headers={'User-Agent': USER_AGENT})
    with urllib.request.urlopen(request, timeout=30) as response:
        data = json.load(response)
    return datetime.date.fromisoformat(data['version']['created_at'][:10])


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('lockfiles', nargs='+')
    parser.add_argument('--min-days', type=int, default=14)
    args = parser.parse_args()
    today = datetime.datetime.now(datetime.UTC).date()
    seen = set()
    fresh = []
    for path in args.lockfiles:
        with open(path, 'rb') as file:
            lock = tomllib.load(file)
        for package in lock.get('package', []):
            if not package.get('source', '').startswith('registry+'):
                continue
            key = (package['name'], package['version'])
            if key in seen:
                continue
            seen.add(key)
            date = published(*key)
            age = (today - date).days
            if age < args.min_days:
                fresh.append(f'{key[0]} {key[1]}: опубліковано {date:%d/%m/%Y}, {age} дн.')
            time.sleep(1)
    for line in fresh:
        print(line)
    print(f'перевірено версій: {len(seen)}, свіжіших за {args.min_days} дн.: {len(fresh)}')
    return 1 if fresh else 0


if __name__ == '__main__':
    sys.exit(main())
