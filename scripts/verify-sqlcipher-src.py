#!/usr/bin/env python3
"""Звіряє амальгамацію крейта `sqlcipher-src` з першоджерелами (AUDIT.md D34).

Нічого не збирає й не запускає з джерел: лише порівнює текст. Блок кожного файла в
амальгамації (`Begin file X` … `End of X`, вкладені заголовки — окремо) має збігтися з `X`
з тегу SQLCipher після механічних перетворень `mksqlite3c.tcl`: закоментовані `#include`,
`SQLITE_API`/`SQLITE_PRIVATE`, без відступів і порожніх рядків. Згенеровані файли (`parse.c`,
`opcodes.*`, `fts5.c`, `keywordhash.h`, `pragma.h`, `ctime.c`, `sqlite3.h`) звіряються з
офіційною амальгамацією SQLite тієї ж версії; різниця там — доповнення SQLCipher, її видно.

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
    stack, out = [], {}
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
        if stack:
            stack[-1][1].append(line)
    return out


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
    ours = blocks(crate_amalg)
    sources = {}
    for root, _, files in os.walk(repo):
        if '/.git' in root or '/test' in root:
            continue
        for f in files:
            sources.setdefault(f, os.path.join(root, f))
    same, differ = 0, []
    for name, bodies in sorted(ours.items()):
        if name in GENERATED or name not in sources:
            continue
        d = diff(norm(open(sources[name], encoding='latin-1').read().splitlines()),
                 norm(bodies[0]))
        if d:
            differ.append((name, d))
        else:
            same += 1
    print(f'файлів із джерела: однакових {same}, з різницею {len(differ)}')
    for name, d in differ:
        print(f'== {name}')
        print('\n'.join(d[:20]))
    theirs = blocks(sqlite_amalg)
    for name in GENERATED:
        d = diff(theirs.get(name, [[]])[0], ours.get(name, [[]])[0])
        print(f'== згенерований {name}: рядків різниці з SQLite {len(d)}')
        print('\n'.join(x[:160] for x in d[:60]))


if __name__ == '__main__':
    main()
