#!/usr/bin/env python3
"""Щоденна перевірка версій протоколу дзвінків (`AUDIT.md` D8, `docs/research/core.md` §8).

    python3 tools/call-versions/check.py            # 0 — без змін, 3 — є зміни, 1 — не спрацювала
    python3 tools/call-versions/check.py --update   # прийняти побачене: переписати known.json

Знімок — те, що зараз у `tgcalls`, в офіційних клієнтах і в advisories вкладених бібліотек.
Звіт — його різниця з `known.json` і те, що ламає нас прямо, хоч би що там було записано.
Завантажене — недовірені дані: лише регулярні вирази й JSON, з межею на розмір. Порожній результат
розбору — збій, а не «нічого немає»: тиха перевірка гірша за відсутню.
"""
import argparse
import http.client
import json
import os
import re
import sys
import tomllib
import urllib.request
from functools import cache
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
KNOWN = Path(__file__).with_name('known.json')
CHANGED = 3
LIMIT = 4 << 20
API = 'https://api.github.com/repos/'
RAW = 'https://raw.githubusercontent.com/'
OSV = 'https://api.osv.dev/v1/query'
TGCALLS = 'TelegramMessenger/tgcalls'
# libsrtp 2.4.2, для якої OSV знає OSV-2021-1224. На незнайомий commit OSV теж відповідає `{}`, тож
# порожня відповідь про наш commit щось означає, лише поки на цей приходить непорожня.
OSV_CANARY = '90d05bf8980d16e4ac3f16c19b77e296c4bc207b'
# Рушії та все, що читає `custom_parameters`. Групові дзвінки (`group/`) нас не стосуються.
SOURCES = re.compile(r'tgcalls/(?:(?:v\d\w*|av1)/[^/]+|\w*Instance\w*Impl)\.(?:cpp|h)(?<!Test\.cpp)')
# Клієнт: репозиторій, гілка, файл із `Register<X>` і submodule з його копією tgcalls.
CLIENTS = {
    'Android': {'repo': 'TelegramMessenger/Telegram-Android', 'ref': 'master',
                'file': 'TMessagesProj/jni/voip/org_telegram_messenger_voip_Instance.cpp',
                'submodule': 'TMessagesProj/jni/tgcalls'},
    'Desktop': {'repo': 'telegramdesktop/tdesktop', 'ref': 'dev',
                'file': 'Telegram/SourceFiles/calls/calls_call.cpp',
                'submodule': 'Telegram/ThirdParty/tgcalls'},
    'iOS': {'repo': 'TelegramMessenger/Telegram-iOS', 'ref': 'master',
            'file': 'submodules/TgVoipWebrtc/Sources/OngoingCallThreadLocalContext.mm',
            'submodule': 'submodules/TgVoipWebrtc/tgcalls'},
}


class Broken(Exception):
    """Перевірка не може прочитати джерело: файл переїхав, формат змінився, сервіс не відповів."""


@cache
def fetch(url, data=None, accept=None):
    request = urllib.request.Request(url, data=data, headers={'User-Agent': 'call-versions-check'})
    if accept:
        request.add_header('Accept', accept)
    token = os.environ.get('GITHUB_TOKEN')
    if token and url.startswith(API):
        # Не переходить за перенаправленням на чужий хост.
        request.add_unredirected_header('Authorization', f'Bearer {token}')
    try:
        with urllib.request.urlopen(request, timeout=30) as response:
            body = response.read(LIMIT + 1)
    except (OSError, http.client.HTTPException) as error:
        raise Broken(f'{url}: {error}') from None
    if len(body) > LIMIT:
        raise Broken(f'{url}: відповідь понад {LIMIT} байтів')
    return body.decode('utf-8', 'replace')


def found(items, what):
    if not items:
        raise Broken(f'{what}: нічого не знайдено')
    return items


def commit(text, what):
    if not re.fullmatch(r'[0-9a-f]{40}', text):
        raise Broken(f'{what}: замість SHA прийшло інше')
    return text


def order(version):
    return tuple(int(part) for part in version.split('.'))


def code(text):
    """Без коментарів: закоментована реєстрація — не реєстрація. Рядки лишаються як є."""
    return re.sub(r'("(?:\\.|[^"\\\n])*")|//[^\n]*|/\*.*?\*/', lambda match: match[1] or ' ', text, flags=re.S)


def engines(text):
    """`{клас: версії й max_layer}` для кожного рушія, визначеного в цьому файлі."""
    text = code(text)
    result = {}
    for name, body in re.findall(r'std::vector<std::string>\s+(\w+)::GetVersions\(\)\s*\{(.*?)^\}', text,
                                 re.M | re.S):
        versions = found(re.findall(r'"(\d+(?:\.\d+)+)"', body), f'{name}::GetVersions()')
        layer = re.search(rf'int\s+{name}::GetConnectionMaxLayer\(\)\s*\{{\s*return\s+(\d+)\s*;', text)
        if not layer:
            raise Broken(f'{name}::GetConnectionMaxLayer(): нічого не знайдено')
        result[name] = {'versions': sorted(versions, key=order), 'max_layer': int(layer[1])}
    return result


def registrations(text, what):
    names = re.findall(r'\bRegister<\s*(?:tgcalls::)?(\w+)\s*>\s*\(\)', code(text))
    return found(sorted(set(names)), what)


def parameters(text):
    """Ключі `custom_parameters`: сервер вмикає ними прапорці, зокрема й ті, що міняють формат пакетів."""
    return set(re.findall(r'"((?:network|audio|video)_[a-z0-9_]+)"', code(text)))


def our_versions(text):
    body = re.search(r'pub const VERSIONS: \[&str; \d+\] = \[(.*?)\];', text, re.S)
    return found(re.findall(r'"([\d.]+)"', body[1]) if body else [], 'kg-calls: VERSIONS')


def head(pin):
    repo = pin['url'].removeprefix('https://github.com/')
    return commit(fetch(f'{API}{repo}/commits/{pin["branch"]}', accept='application/vnd.github.sha'),
                  f'{repo}, {pin["branch"]}')


def submodule(client):
    entry = json.loads(fetch(f'{API}{client["repo"]}/contents/{client["submodule"]}?ref={client["ref"]}'))
    source = entry.get('submodule_git_url')
    if entry.get('type') != 'submodule' or source not in ('../tgcalls.git', f'https://github.com/{TGCALLS}.git'):
        raise Broken(f'{client["repo"]}: {client["submodule"]} — вже не submodule з {TGCALLS}')
    return commit(entry['sha'], client['repo'])


def osv(revision):
    answer = json.loads(fetch(OSV, data=json.dumps({'commit': revision}).encode()))
    if not isinstance(answer, dict) or answer.keys() - {'vulns', 'next_page_token'}:
        raise Broken('OSV: незнайома відповідь')
    return [entry['id'] for entry in answer.get('vulns', [])]


def clean(text):
    """Вільний текст із мережі — у звіт лише коротким рядком друкованих символів."""
    return re.sub(r'[^\x20-\x7e]+', ' ', str(text))[:80]


def advisories(pins):
    """`(те, що OSV має для наших commit; усі advisories libsrtp)`. libsrtp ми веземо самі."""
    found(osv(OSV_CANARY), 'OSV: контрольний запит')
    affected = [f'{name} {pins[name]["commit"][:10]}: {clean(entry)}'
                for name in ('libsrtp', 'libyuv') for entry in osv(pins[name]['commit'])]
    listed = json.loads(fetch(f'{API}cisco/libsrtp/security-advisories?per_page=100'))
    known = {}
    for entry in found(listed, 'advisories libsrtp'):
        ranges = '; '.join(f'уражені {clean(v["vulnerable_version_range"])}, виправлено {clean(v["patched_versions"])}'
                           for v in entry['vulnerabilities'])
        withdrawn = ', відкликано' if entry.get('withdrawn_at') else ''
        known[clean(entry['ghsa_id'])] = f'libsrtp, {clean(entry["severity"])}{withdrawn}: {ranges}'
    return affected, known


def snapshot(pins):
    heads = {name: head(pins[name]) for name in ('tgcalls', 'tg_owt')}
    base = f'{RAW}{TGCALLS}/{heads["tgcalls"]}/'
    tree = json.loads(fetch(f'{API}{TGCALLS}/git/trees/{heads["tgcalls"]}?recursive=1'))
    if tree.get('truncated'):
        raise Broken('tgcalls: перелік файлів обрізано')
    keys, latest, where = set(), {}, {}
    for path in found([e['path'] for e in tree['tree'] if SOURCES.fullmatch(e['path'])], 'tgcalls: джерела рушіїв'):
        text = fetch(base + path)
        keys |= parameters(text)
        for name, engine in engines(text).items():
            latest[name], where[name] = engine, path
    found(latest, 'tgcalls: GetVersions()')

    clients, subs = {}, {}
    for title, client in CLIENTS.items():
        source = f'{RAW}{client["repo"]}/{client["ref"]}/'
        names = registrations(fetch(source + client['file']), f'{title}: Register<X>')
        subs[title] = submodule(client)
        copy = f'{RAW}{TGCALLS}/{subs[title]}/'
        versions, layer = set(), 0
        for name in names:
            if name not in where:
                raise Broken(f'{title} реєструє {name}, а в tgcalls такого рушія немає')
            text = fetch(copy + where[name])
            keys |= parameters(text)
            engine = engines(text).get(name)
            if not engine:
                raise Broken(f'{title}: у {where[name]} немає {name}::GetVersions()')
            versions.update(engine['versions'])
            layer = max(layer, engine['max_layer'])
        clients[title] = {'engines': names, 'versions': sorted(versions, key=order), 'max_layer': layer}

    affected, listed = advisories(pins)
    return {'heads': heads, 'desktop_tgcalls': subs['Desktop'], 'engines': latest, 'clients': clients,
            'parameters': sorted(found(keys, 'ключі custom_parameters')), 'affected': affected,
            'advisories': listed}


def difference(old, new):
    """`додано …, прибрано …` або порожньо."""
    parts = [(title, [item for item in left if item not in right])
             for title, left, right in (('додано', new, old), ('прибрано', old, new))]
    return ', '.join(f'{title} {" ".join(items)}' for title, items in parts if items)


def report(now, known, ours, pins):
    """`(важливе, інше)` — рядки звіту."""
    important, other = [], []
    top = max(ours, key=order)

    # Те, що ламає нас прямо: повторюється, доки не виправимо, а не доки не прийнято в known.json.
    for title, client in now['clients'].items():
        missing = [version for version in ours if version not in client['versions']]
        if len(missing) == len(ours):
            important.append(f'{title}: жодної з наших версій — дзвінки з ним не підуть')
        elif missing:
            important.append(f'{title}: немає наших версій {" ".join(missing)}')
    important += [f'advisory для нашого commit — {entry}' for entry in now['affected']]

    def everywhere(state):
        places = {'tgcalls': [v for engine in state['engines'].values() for v in engine['versions']]}
        places |= {title: client['versions'] for title, client in state['clients'].items()}
        return places

    seen = {version for versions in everywhere(known).values() for version in versions}
    places = everywhere(now)
    fresh = {version for versions in places.values() for version in versions
             if order(version) > order(top) and version not in seen}
    for version in sorted(fresh, key=order):
        where = ', '.join(title for title, versions in places.items() if version in versions)
        important.append(f'нова версія {version}, вища за наш максимум {top} ({where})')

    for name, text in now['advisories'].items():
        if known['advisories'].get(name) != text:
            important.append(f'новий чи змінений advisory {name} — {text}')
    for title, client in now['clients'].items():
        before = known['clients'].get(title, {'engines': [], 'versions': [], 'max_layer': 0})
        for field, label in (('versions', 'версії'), ('engines', 'рушії')):
            if change := difference(before[field], client[field]):
                important.append(f'{title}, {label}: {change}')
        if before['max_layer'] != client['max_layer']:
            important.append(f'{title}: max_layer {before["max_layer"]} → {client["max_layer"]}')
    if added := [key for key in now['parameters'] if key not in known['parameters']]:
        important.append(f'нові ключі custom_parameters (можуть міняти формат пакетів): {" ".join(added)}')

    if removed := [key for key in known['parameters'] if key not in now['parameters']]:
        other.append(f'зникли ключі custom_parameters: {" ".join(removed)}')
    for name in sorted(now['engines'].keys() | known['engines'].keys()):
        before, after = known['engines'].get(name), now['engines'].get(name)
        if before != after:
            shown = [f'{" ".join(e["versions"])} (layer {e["max_layer"]})' if e else 'немає'
                     for e in (before, after)]
            other.append(f'tgcalls, {name}: {shown[0]} → {shown[1]}')
    if known['desktop_tgcalls'] != now['desktop_tgcalls']:
        other.append(f'tgcalls у Desktop dev: {known["desktop_tgcalls"][:10]} → {now["desktop_tgcalls"][:10]}'
                     f' (у нас {pins["tgcalls"]["commit"][:10]})')
    for name, revision in now['heads'].items():
        if known['heads'].get(name) != revision:
            other.append(f'{name}: гілка {pins[name]["branch"]} тепер на {revision[:10]}'
                         f' (у нас {pins[name]["commit"][:10]})')
    # Різниця, для якої рядка вище немає, теж не має губитись.
    if not important and not other and now != known:
        other.append('знімок відрізняється від known.json: '
                     + ' '.join(key for key in now if now[key] != known.get(key)))
    return important, other


def render(important, other):
    if not important and not other:
        return 'Дзвінки: без змін.'
    lines = ['Дзвінки: зміни у версіях протоколу']
    for title, entries in (('ВАЖЛИВО', important), ('Інше', other)):
        if entries:
            lines += ['', title, *(f'- {entry}' for entry in entries)]
    lines += ['', 'Переглянуто — python3 tools/call-versions/check.py --update і коміт known.json.']
    return '\n'.join(lines)


def main():
    parser = argparse.ArgumentParser(description='Версії протоколу дзвінків')
    parser.add_argument('--update', action='store_true', help='переписати known.json побаченим')
    update = parser.parse_args().update
    try:
        with (ROOT / 'third_party/calls/versions.toml').open('rb') as file:
            pins = tomllib.load(file)
        ours = our_versions((ROOT / 'crates/kg-calls/src/lib.rs').read_text())
        now = snapshot(pins)
        known = now if update and not KNOWN.exists() else json.loads(KNOWN.read_text())
        important, other = report(now, known, ours, pins)
    # Будь-який збій, зокрема несподівана форма JSON, мусить дійти до людини текстом.
    except Exception as error:
        print(f'Дзвінки: перевірка версій не спрацювала.\n{type(error).__name__}: {str(error)[:500]}')
        return 1
    print(render(important, other))
    if update:
        KNOWN.write_text(json.dumps(now, indent=2, sort_keys=True, ensure_ascii=False) + '\n')
        return 0
    return CHANGED if important or other else 0


if __name__ == '__main__':
    sys.exit(main())
