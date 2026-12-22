#!/usr/bin/env python3
"""Що рушій робить після ініціалізації: syscalls.py <файли strace -f>.

Мітка кінця ініціалізації — prctl(PR_SET_NO_NEW_PRIVS) у host/main.cpp: одразу після неї рушій
ставить фільтр seccomp. Друкує виклики після мітки з кількістю й варіантами аргументів, які фільтр
може звузити. Помилка — якщо рушій будь-коли створює файл, а після мітки — справді відкриває хоч
якийсь: на такі спроби фільтр відповідає ENOSYS.
"""
import collections
import re
import sys

LINE = re.compile(r'^(?P<pid>\d+)\s+(?:<\.\.\. )?(?P<name>[a-z_0-9]+)(?P<rest>.*)$')
FILES = re.compile(
    r'^(open|openat|openat2|creat|mkdir|mkdirat|rename|renameat|renameat2|link|linkat|symlink|symlinkat'
    r'|unlink|unlinkat|truncate|mknod|mknodat|chmod|fchmodat|execve|execveat|memfd_create)$'
)
# Чим скінчився виклик: число — вдалось. Під -f результат буває й окремим рядком «resumed».
DONE = re.compile(r'\) += \d+')
# Аргумент, що робить виклик широким: домен сокета, опція, дія.
DETAIL = {
    'openat': r'\(\w+, "([^"]+)"',
    'socket': r'\((\w+), ([\w|]+), ([\w]+|\d+)\)',
    'setsockopt': r'\(\d+, (\w+), (\w+)',
    'getsockopt': r'\(\d+, (\w+), (\w+)',
    'prctl': r'\((\w+)',
    'madvise': r'\([^,]+, \d+, (\w+)',
    'mmap': r'\([^,]+, \d+, ([\w|]+), ([\w|]+)',
    'mprotect': r'\([^,]+, \d+, ([\w|]+)',
    'futex': r'\([^,]+, (\w+)',
    'ioctl': r'\(\d+, (\w+)',
    'fcntl': r'\(\d+, (\w+)',
    'clone3': r'flags=([\w|]+)',
    'rt_sigprocmask': r'\((\w+)',
    'epoll_ctl': r'\(\d+, (\w+)',
}


def main() -> int:
    counts: collections.Counter[str] = collections.Counter()
    details: dict[str, collections.Counter[str]] = collections.defaultdict(collections.Counter)
    touched = []
    for path in sys.argv[1:]:
        armed = False
        with open(path, encoding='utf-8', errors='replace') as file:
            for line in file:
                match = LINE.match(line)
                if not match:
                    continue
                name, rest = match['name'], match['rest']
                if armed and FILES.match(name) and DONE.search(rest):
                    touched.append(f'{path}: {line.strip()}')
                if 'resumed>' in line:
                    continue
                if name == 'prctl' and 'PR_SET_NO_NEW_PRIVS' in rest:
                    armed = True
                    continue
                # Створення файла — помилка й до мітки; читання бібліотек при запуску — ні.
                if re.search(r'O_CREAT|O_WRONLY|O_TMPFILE', rest) and name.startswith('open'):
                    touched.append(f'{path}: {line.strip()}')
                if not armed:
                    continue
                counts[name] += 1
                if name in DETAIL and (found := re.search(DETAIL[name], rest)):
                    details[name][' '.join(found.groups())] += 1
        if not armed:
            print(f'FAIL: {path}: немає мітки кінця ініціалізації', file=sys.stderr)
            return 1

    for name, count in counts.most_common():
        print(f'{name:20} {count:8}  ' + '; '.join(f'{k} ×{v}' for k, v in details[name].most_common(24)))
    for line in touched:
        print('FAIL: файл:', line, file=sys.stderr)
    return 1 if touched else 0


if __name__ == '__main__':
    sys.exit(main())
