#!/usr/bin/env python3
"""Звіряє амальгамацію крейта `sqlcipher-src` з першоджерелами (AUDIT.md D34).

Нічого не збирає й не запускає з джерел: лише порівнює текст. Блок кожного файла в
амальгамації (`Begin file X` … `End of X`, вкладені заголовки — окремо) має збігтися з `X`
з тегу SQLCipher після механічних перетворень `mksqlite3c.tcl`: закоментовані `#include`,
`SQLITE_API`/`SQLITE_PRIVATE`, без відступів і порожніх рядків. Згенеровані файли (`parse.c`,
`opcodes.*`, `fts5.c`, `keywordhash.h`, `pragma.h`, `ctime.c`, `sqlite3.h`) звіряються з
офіційною амальгамацією SQLite тієї ж версії; різниця там — доповнення SQLCipher, її видно.

Скрипт друкує всю різницю — її читає людина; очікувана для 4.20.0 описана в AUDIT.md D34.
Ненульовий код — якщо щось звірити не вдалося зовсім (блок без джерела, повтор згенерованого
файла, жодного збігу).

Використання:
  git clone --depth 1 --branch v<версія> https://github.com/sqlcipher/sqlcipher.git <repo>
  завантаж sqlite-amalgamation-<NNNNNNN>.zip з sqlite.org і розпакуй
  python3 -I scripts/verify-sqlcipher-src.py <repo> <sqlite3.c SQLite> <sqlcipher.c крейта>
"""
import difflib
import os
import re
import sys

BEGIN = re.compile(r'^/\*+ Begin file (\S+) \*+/$')
END = re.compile(r'^/\*+ End of (\S+) \*+/$')
GENERATED = ['ctime.c', 'fts5.c', 'keywordhash.h', 'opcodes.c', 'opcodes.h', 'parse.c',
             'parse.h', 'pragma.h', 'sqlite3.h']


def blocks(path):
    """Блоки файлів (вкладені — окремо) і текст поза всіма блоками."""
    stack, out, outside = [], {}, []
    for line in open(path, encoding='latin-1').read().splitlines():
        m = BEGIN.match(line)
        if m:
            stack.append((m.group(1), []))
            continue
        m = END.match(line)
        if m and stack and stack[-1][0] == m.group(1):
            name, body = stack.pop()
            out.setdefault(name, []).append(body)
            continue
        (stack[-1][1] if stack else outside).append(line)
    if stack:
        sys.exit(f'незакритий блок {stack[-1][0]}')
    return out, outside


def norm(lines):
    out = []
    for line in lines:
        s = line.rstrip()
        if re.match(r'^\s*#\s*include\s+"', s) or re.match(r'^/\* #include "', s):
            continue
        if re.match(r'^/\*+ (Continuing where we left off|Include) ', s):
            continue
        s = re.sub(r'\b(SQLITE_API|SQLITE_PRIVATE|SQLITE_EXTERN|extern)\s+', '', s).strip()
        if re.match(r'^(/\* )?#\s*include\s*<', s) or re.match(r'^/\* # ?include "', s):
            continue
        if s.startswith('#ifdef __cplusplus') or s.startswith('#if defined(__cplusplus)'):
            s = '#if 0'
        s = re.sub(r'\s+', ' ', s)
        if s:
            out.append(s)
    return out


def diff(a, b):
    return [d for d in difflib.unified_diff(a, b, lineterm='', n=0)
            if d[:1] in '+-' and d[:3] not in ('+++', '---')]


def main():
    repo, sqlite_amalg, crate_amalg = sys.argv[1:4]
    ours, ours_outside = blocks(crate_amalg)
    theirs, theirs_outside = blocks(sqlite_amalg)
    # Джерела — за шляхом відносно repo: каталоги тестів і інструментів не беремо, а ім'я, що
    # трапляється двічі, — помилка, а не перший-ліпший збіг.
    sources, failures = {}, []
    for root, dirs, files in os.walk(repo):
        rel = os.path.relpath(root, repo).split(os.sep)
        if rel[0] in ('.git', 'test', 'tool', 'doc', 'autosetup'):
            dirs[:] = []
            continue
        for f in files:
            sources.setdefault(f, []).append(os.path.join(root, f))
    same, differ = 0, []
    for name, bodies in sorted(ours.items()):
        if name in GENERATED:
            continue
        found = sources.get(name, [])
        if len(found) != 1:
            failures.append(f'{name}: джерел у тезі {len(found)}')
            continue
        src = norm(open(found[0], encoding='latin-1').read().splitlines())
        for n, body in enumerate(bodies):
            d = diff(src, norm(body))
            if d:
                differ.append((f'{name}#{n}' if len(bodies) > 1 else name, d))
            else:
                same += 1
    print(f'блоків із джерелом: однакових {same}, з різницею {len(differ)}')
    for name, d in differ:
        print(f'== {name}')
        print('\n'.join(d[:20]))
    for name in GENERATED:
        if len(ours.get(name, [])) != 1:
            failures.append(f'{name}: блоків у крейті {len(ours.get(name, []))}')
            continue
        d = diff(theirs.get(name, [[]])[0], ours[name][0])
        print(f'== згенерований {name}: рядків різниці з SQLite {len(d)}')
        print('\n'.join(x[:160] for x in d[:60]))
    d = diff(theirs_outside, ours_outside)
    print(f'== поза блоками: рядків різниці з SQLite {len(d)}')
    print('\n'.join(x[:160] for x in d))
    if same == 0:
        failures.append('жодного блока не звірено — не той каталог тегу?')
    for f in failures:
        print(f'ПОМИЛКА: {f}')
    # Різниця вище — для людини: очікувана для 4.20.0 — в AUDIT.md D34. Код виходу — лише за
    # тим, що звірити не вдалося зовсім.
    sys.exit(1 if failures else 0)


if __name__ == '__main__':
    main()
