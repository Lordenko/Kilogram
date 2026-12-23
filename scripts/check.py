#!/usr/bin/env python3
"""Усі перевірки кроку «Перевірки» однією командою (CLAUDE.md, «Пайплайн задачі»).

    python3 scripts/check.py             # fmt, clippy, тести, ланцюг постачання, документація, app/
    python3 scripts/check.py --fuzz 20   # ще й кожна ціль фазингу по 20 с

Незалежне йде паралельно, як і тестові бінарники: `cargo test` запускає їх по черзі. На перевірку —
один рядок, повний вивід — у `target/check/<назва>.log`, у термінал — лише кінець того, що впало.
Нічого не виправляє. Чого не вдалось запустити, те вважається збоєм, а не пропуском.
"""
import argparse
import json
import os
import subprocess
import sys
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(subprocess.check_output(['git', 'rev-parse', '--show-toplevel'], text=True).strip())
LOGS = ROOT / 'target/check'
TAIL = 60
# Його тести вимагають саме `memfd_secret`, а бюджет цієї пам'яті спільний для всіх процесів
# користувача (AUDIT.md S11): поруч із сховищем вони падали б випадково.
ALONE = 'kg-secmem'
# Процес ядра з послабленнями для розробки: лише так збирається його живий тест.
DEV = ['-p', 'kg-core', '-p', 'kg-ipc', '-p', 'kg-bridge', '--features', 'kg-core/dev,kg-bridge/dev']
MARKERS = 'test-kg-core-release'
# Заміри списку чату: свій workspace і свій застосунок, тож кореневі команди його не бачать.
CHAT = ROOT / 'prototypes/chat'

failed = []
printing = threading.Lock()


def run(name, command, cwd=ROOT, env=None):
    """Одна перевірка; `True` — пройшла."""
    started = time.monotonic()
    log = LOGS / f'{name}.log'
    try:
        with log.open('wb') as out:
            code = subprocess.run(command, cwd=cwd, env=env, stdout=out, stderr=subprocess.STDOUT).returncode
    except OSError as error:
        log.write_text(f'не запустилось: {error}\n')
        code = 127
    with printing:
        print(f'{"ok  " if code == 0 else "FAIL"}  {name}  {time.monotonic() - started:.0f} с', flush=True)
        if code != 0:
            failed.append(name)
            print('\n'.join(log.read_text(errors='replace').splitlines()[-TAIL:]), flush=True)
    return code == 0


def test_binaries(what, prefix='test'):
    """Збирає тести; `(назва, каталог крейта, файл)` або `None`, якщо не зібрались."""
    command = ['cargo', 'test', *what, '--locked', '--no-run', '--message-format=json']
    built = subprocess.run(command, cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
    binaries = []
    for line in built.stdout.splitlines():
        message = json.loads(line)
        if message.get('reason') != 'compiler-artifact' or not message['profile']['test']:
            continue
        if message.get('executable'):
            crate = Path(message['manifest_path']).parent
            binaries.append((f'{prefix}-{crate.name}-{message["target"]["name"]}', crate, message['executable']))
    return binaries if built.returncode == 0 and binaries else None


def test(built):
    name, crate, binary = built
    # Те, що дав би `cargo test`: за цією змінною тест запуску UI бачить витік середовища ядра.
    env = {**os.environ, 'CARGO_MANIFEST_DIR': str(crate), 'CARGO_PKG_NAME': crate.name}
    run(name, [binary], crate, env)


def rust(pool):
    run('fmt', ['cargo', 'fmt', '--all', '--', '--check'])
    strict = ['--all-targets', '--locked', '--', '-D', 'warnings']
    if not run('clippy', ['cargo', 'clippy', '--workspace', *strict]):
        return
    if not run('clippy-dev', ['cargo', 'clippy', *DEV, *strict]):
        return
    # Обидві збірки кладуть бінарник ядра в те саме місце. Тест, що шукає в ньому послаблення, іде
    # до збірки з `dev`, а живий тест — після: йому потрібен саме її бінарник.
    binaries = test_binaries(['--workspace']) or []
    for first in [b for b in binaries if b[0] == MARKERS]:
        test(first)
        binaries.remove(first)
    dev = test_binaries(DEV, 'test-dev')
    if not binaries or not dev:
        # Вдруге — заради читабельної помилки замість JSON.
        run('test-build', ['cargo', 'test', '--workspace', '--locked', '--no-run'])
        run('test-build-dev', ['cargo', 'test', *DEV, '--locked', '--no-run'])
        with printing:
            if not {'test-build', 'test-build-dev'} & set(failed):
                failed.append('test-build')
                print('FAIL  test-build: тестових бінарників не знайдено', flush=True)
        return
    jobs = []
    for built in sorted(binaries + dev, key=lambda item: item[1].name != ALONE):
        if built[1].name == ALONE:
            test(built)
        else:
            jobs.append(pool.submit(test, built))
    jobs.append(pool.submit(run, 'test-doc', ['cargo', 'test', '--workspace', '--locked', '--doc']))
    for job in jobs:
        job.result()


def app():
    # Тексти з ARB не в git, і пише їх лише `pub get`: без нього аналіз іде без них або зі старими.
    if not run('flutter-pub-get', ['flutter', 'pub', 'get', '--enforce-lockfile'], ROOT / 'app'):
        return
    run('dart-format', ['dart', 'format', '--output=none', '--set-exit-if-changed', '.'], ROOT / 'app')
    run('flutter-analyze', ['flutter', 'analyze'], ROOT / 'app')
    run('flutter-test', ['flutter', 'test'], ROOT / 'app')


def chat():
    """Прототип мусить збиратись і з наступним Flutter: перед кожним оновленням ним міряють."""
    rust = CHAT / 'rust'
    run('chat-fmt', ['cargo', 'fmt', '--', '--check'], rust)
    run('chat-clippy', ['cargo', 'clippy', '--all-targets', '--locked', '--', '-D', 'warnings'], rust)
    run('chat-test', ['cargo', 'test', '--locked'], rust)
    if run('chat-pub-get', ['flutter', 'pub', 'get', '--enforce-lockfile'], CHAT):
        run('chat-format', ['dart', 'format', '--output=none', '--set-exit-if-changed', '.'], CHAT)
        run('chat-analyze', ['flutter', 'analyze'], CHAT)


def bridge(name, rust, dart):
    """Згенероване лежить у git, тож мусить збігатися з `api.rs`. Єдина перевірка, що пише в дерево: генератор інакше не вміє."""
    files = [ROOT / rust / 'src/frb_generated.rs', *(ROOT / dart / 'lib/src/rust' / name for name in
             ('api.dart', 'frb_generated.dart', 'frb_generated.io.dart'))]
    before = [path.read_bytes() for path in files]
    if run(name, ['flutter_rust_bridge_codegen', 'generate'], ROOT / dart) \
            and before != [path.read_bytes() for path in files]:
        failed.append(name)
        print(f'FAIL  {name}: згенероване було старим; тепер оновлене — додай у коміт', flush=True)


def changed(*paths):
    diff = subprocess.run(['git', 'diff', '--name-only', 'origin/main', '--', *paths],
                          cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
    return diff.returncode != 0 or bool(diff.stdout.strip())


def main():
    parser = argparse.ArgumentParser(description='Усі локальні перевірки Kilogram')
    parser.add_argument('--fuzz', type=int, metavar='СЕКУНД', help='фазити кожну ціль стільки секунд')
    options = parser.parse_args()
    LOGS.mkdir(parents=True, exist_ok=True)
    started = time.monotonic()

    # Першим і сам: він переписує файли, які решта перевірок читає.
    if changed('crates/kg-bridge', 'app/lib/src/rust', 'app/flutter_rust_bridge.yaml'):
        bridge('bridge-codegen', 'crates/kg-bridge', 'app')
    if changed('prototypes/chat/rust', 'prototypes/chat/lib/src/rust', 'prototypes/chat/flutter_rust_bridge.yaml'):
        bridge('chat-codegen', 'prototypes/chat/rust', 'prototypes/chat')
    with ThreadPoolExecutor(max_workers=16) as pool:
        jobs = [
            pool.submit(run, 'deny', ['cargo', 'deny', '--locked', 'check']),
            pool.submit(run, 'audit', ['cargo', 'audit']),
            # `fuzz/` — окремий workspace, і в реліз він не йде: ліцензії й `vet` йому не потрібні.
            pool.submit(run, 'deny-fuzz', ['cargo', 'deny', '--manifest-path', 'fuzz/Cargo.toml', '--locked',
                                           'check', 'advisories', 'sources']),
            pool.submit(run, 'audit-fuzz', ['cargo', 'audit', '--file', 'fuzz/Cargo.lock']),
            pool.submit(run, 'deny-chat', ['cargo', 'deny', '--manifest-path', 'prototypes/chat/rust/Cargo.toml',
                                           '--locked', 'check', 'advisories', 'sources']),
            pool.submit(run, 'audit-chat', ['cargo', 'audit', '--file', 'prototypes/chat/rust/Cargo.lock']),
            pool.submit(run, 'vet', ['cargo', 'vet', '--locked']),
            pool.submit(run, 'docs', [sys.executable, 'scripts/check-agent-docs.py']),
            pool.submit(run, 'call-versions', [sys.executable, '-m', 'unittest', 'discover', '-s',
                                               'tools/call-versions']),
        ]
        if changed('*Cargo.lock', '*pubspec.lock'):
            jobs.append(pool.submit(run, 'dep-age', [sys.executable, 'scripts/check-dep-age.py', '--base',
                                                     'origin/main', 'Cargo.lock', 'fuzz/Cargo.lock', 'app/pubspec.lock',
                                                     'prototypes/chat/rust/Cargo.lock', 'prototypes/chat/pubspec.lock']))
        if changed('prototypes', 'rust-toolchain.toml'):
            jobs.append(pool.submit(chat))
        if (ROOT / 'app/pubspec.yaml').exists():
            jobs.append(pool.submit(app))
        rust(pool)
        for job in jobs:
            job.result()
    # Після тестів, а не разом: і ті, й ті займають усі ядра.
    if options.fuzz:
        run('fuzz', ['bash', 'scripts/fuzz.sh', str(options.fuzz), '6'])

    spent = f'{time.monotonic() - started:.0f} с'
    if failed:
        print(f'\nУпало: {", ".join(sorted(failed))} ({spent}). Логи — {LOGS.relative_to(ROOT)}/')
        return 1
    print(f'\nУсе зелене ({spent}).')
    return 0


if __name__ == '__main__':
    sys.exit(main())
