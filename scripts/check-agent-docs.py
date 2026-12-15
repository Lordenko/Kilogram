#!/usr/bin/env python3
"""Звіряє документацію, яку читають агенти Kilogram (CLAUDE.md, «Документація»).

- розмір кореневого `CLAUDE.md` і файлів правил;
- зміст `CLAUDE.md` проти файлів `.claude/rules/` і проти інваріантів `SECURITY.md`;
- поля `.claude/agents/*.md` і те, що кожен агент є в пайплайні;
- кожен `paths` у правилах щось знаходить (глоб без збігів мовчки вимикає правило);
- відносні посилання в markdown ведуть у наявні файли;
- номери `AUDIT.md`, на які посилається код, існують;
- кожен крейт у `crates/` вмикає лінти workspace і, якщо його немає в списку `unsafe`, має
  `#![forbid(unsafe_code)]` (`CLAUDE.md`, «Стиль»; інваріант 11).

Запуск із будь-якого каталогу репозиторію; не нуль на виході — є що виправити.
Порожній `.claude/rules/` — не помилка: правила зон з'являються разом із крейтами.
"""
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(subprocess.check_output(['git', 'rev-parse', '--show-toplevel'], text=True).strip())

# Кореневий файл вантажиться в кожну сесію.
CLAUDE_CHAR_LIMIT = 15000
LINE_LIMIT = 200  # рекомендація документації Claude Code
# Файл на вимогу в сесії з вікном 200K ріжеться на 40 000 символів; тримаємо запас.
RULE_CHAR_LIMIT = 15000

# Розділ змісту в CLAUDE.md -> вид пункту; у файлах правил ті самі види живуть під своїми назвами.
CLAUDE_RULE_SECTIONS = {'Правила зон': 'правило', 'Пастки': 'пастка'}
RULE_FILE_SECTIONS = {'Правила': 'правило', 'Пастки': 'пастка'}
INVARIANT_SECTION_CLAUDE = 'Інваріанти безпеки'
INVARIANT_SECTION_SECURITY = 'Інваріанти'

# `| 3 | текст | `зона/файл` |` — файл відносно `.claude/rules/`, без `.md`.
RULE_INDEX_ROW = re.compile(r'^\| (\d+) \|.*\| `([\w./-]+)` \|$')
INVARIANT_INDEX_ROW = re.compile(r'^\| (\d+) \|')
NUMBERED_HEADING = re.compile(r'^### (\d+)\.')
RULE_LINK = re.compile(r'`(\.claude/rules/[\w./-]+\.md)`')
MD_LINK = re.compile(r'\]\(([^)\s]+)\)')

AGENT_MODELS = {'haiku', 'sonnet', 'opus', 'fable'}
AGENT_EFFORTS = {'low', 'medium', 'high', 'xhigh', 'max'}

# Префікси AUDIT.md (див. його початок): безпека, ядро, UI, плагіни, платформи, процес, борг.
AUDIT_PREFIXES = 'SCUXPWD'
AUDIT_ID = rf'[{AUDIT_PREFIXES}]\d+'
AUDIT_DEFINED = re.compile(rf'^(?:#{{2,4}} |\| \*\*)({AUDIT_ID})\b', re.M)
AUDIT_REFERENCE = re.compile(rf'AUDIT\.md((?:[ ,]+{AUDIT_ID})+)')
# Крейти, яким `CLAUDE.md` («Стиль») дозволяє `unsafe`. Змінити список — ризиковий клас:
# правиться тут і в `CLAUDE.md` разом.
UNSAFE_ALLOWED_CRATES = {
    'kg-secmem', 'kg-vfs', 'kg-platform-linux', 'kg-platform-android', 'kg-platform-windows',
    'kg-plugin', 'kg-bridge',
}
WORKSPACE_LINTS = re.compile(r'^\[lints\]\s*\nworkspace\s*=\s*true\s*$', re.M)
CODE_SUFFIXES = {'.rs', '.dart', '.kt', '.kts', '.java', '.toml', '.yml', '.yaml', '.wit', '.sh', '.py'}

problems = []


def git_files(*pathspec):
    out = subprocess.check_output(
        ['git', 'ls-files', '--cached', '--others', '--exclude-standard', '--', *pathspec],
        cwd=ROOT, text=True)
    return out.splitlines()


def rel(path):
    return path.relative_to(ROOT)


def frontmatter(text):
    match = re.match(r'---\n(.*?)\n---\n', text, re.S)
    return match.group(1) if match else None


def sections(text, names):
    """Рядки поза блоками коду з видом розділу `## …`, у якому вони стоять."""
    kind = None
    fence = False
    for line in text.split('\n'):
        if line.startswith('```'):
            fence = not fence
            continue
        if fence:
            continue
        if line.startswith('## '):
            kind = names.get(line[3:].strip())
            continue
        if kind:
            yield kind, line


def check_agents(pipeline_text):
    # Невідоме поле Claude Code мовчки ігнорує, тож одруківка в `model` чи `effort` —
    # це тихо модель основної сесії, а без `tools` агент отримує все.
    for file in sorted((ROOT / '.claude/agents').glob('*.md')):
        fm = frontmatter(file.read_text())
        fields = dict(re.findall(r'^(\w+):\s*(.+)$', fm, re.M)) if fm else {}
        if fields.get('name') != file.stem:
            problems.append(f'{rel(file)}: `name` має збігатися з назвою файла')
        if fields.get('model') not in AGENT_MODELS:
            problems.append(f'{rel(file)}: `model` має бути одним із {sorted(AGENT_MODELS)}')
        if fields.get('effort') not in AGENT_EFFORTS:
            problems.append(f'{rel(file)}: `effort` має бути одним із {sorted(AGENT_EFFORTS)}')
        if not fields.get('tools'):
            problems.append(f'{rel(file)}: без `tools` агент отримує всі інструменти')
        if not fields.get('description'):
            problems.append(f'{rel(file)}: немає `description`')
        # Сам за описом агент не запуститься: маршрут задає пайплайн.
        if f'`{file.stem}`' not in pipeline_text:
            problems.append(f'{rel(file)}: агента немає в пайплайні (CLAUDE.md чи PIPELINE.md)')


def check_claude_size(text):
    if len(text) > CLAUDE_CHAR_LIMIT:
        problems.append(f'CLAUDE.md: {len(text)} символів, межа {CLAUDE_CHAR_LIMIT}. '
                        'Текст — у файл правил чи PIPELINE.md, сюди — рядок')
    lines = text.count('\n')
    if lines > LINE_LIMIT:
        problems.append(f'CLAUDE.md: {lines} рядків, межа {LINE_LIMIT}')
    for link in RULE_LINK.findall(text):
        if not (ROOT / link).exists():
            problems.append(f'CLAUDE.md: посилання на файл, якого немає: {link}')


def check_invariants(claude_text):
    security = ROOT / 'SECURITY.md'
    if not security.exists():
        problems.append('SECURITY.md: файла немає, а зміст інваріантів у CLAUDE.md посилається на нього')
        return
    indexed = []
    for _, line in sections(claude_text, {INVARIANT_SECTION_CLAUDE: 'інваріант'}):
        if match := INVARIANT_INDEX_ROW.match(line):
            indexed.append(int(match.group(1)))
    defined = []
    for _, line in sections(security.read_text(), {INVARIANT_SECTION_SECURITY: 'інваріант'}):
        if match := NUMBERED_HEADING.match(line):
            defined.append(int(match.group(1)))
    for name, numbers in (('CLAUDE.md', indexed), ('SECURITY.md', defined)):
        for n in sorted({n for n in numbers if numbers.count(n) > 1}):
            problems.append(f'{name}: інваріант №{n} двічі')
    for n in sorted(set(indexed) - set(defined)):
        problems.append(f'CLAUDE.md: інваріант №{n} є в змісті, але не в SECURITY.md')
    for n in sorted(set(defined) - set(indexed)):
        problems.append(f'SECURITY.md: інваріант №{n} немає в змісті CLAUDE.md')


def check_rules(claude_text):
    rules_dir = ROOT / '.claude/rules'
    rule_files = sorted(rules_dir.rglob('*.md')) if rules_dir.exists() else []
    defined = {}
    for file in rule_files:
        text = file.read_text()
        name = str(file.relative_to(rules_dir).with_suffix(''))
        if len(text) > RULE_CHAR_LIMIT:
            problems.append(f'{rel(file)}: {len(text)} символів, межа {RULE_CHAR_LIMIT}. Поділи на два файли')
        fm = frontmatter(text)
        if not fm or 'paths:' not in fm:
            # Без `paths` файл вантажився б у кожну сесію, тобто назад у той самий об'єм.
            problems.append(f'{rel(file)}: немає frontmatter із `paths`')
        else:
            patterns = re.findall(r'''^\s+-\s+['"]?(.+?)['"]?\s*$''', fm, re.M)
            if not patterns:
                problems.append(f'{rel(file)}: `paths` порожній або не блочним списком, його глобів не перевірити')
            for pattern in patterns:
                if not git_files(f':(glob){pattern}'):
                    problems.append(f'{rel(file)}: `paths` без жодного збігу, правило не вантажиться: {pattern}')
        for kind, line in sections(text, RULE_FILE_SECTIONS):
            if match := NUMBERED_HEADING.match(line):
                key = (kind, int(match.group(1)))
                if key in defined:
                    problems.append(f'{key[0]} №{key[1]} є і в {defined[key]}, і в {name}')
                defined[key] = name

    indexed = {}
    for kind, line in sections(claude_text, CLAUDE_RULE_SECTIONS):
        if match := RULE_INDEX_ROW.match(line):
            key = (kind, int(match.group(1)))
            if key in indexed:
                problems.append(f'CLAUDE.md: {key[0]} №{key[1]} у змісті двічі')
            indexed[key] = match.group(2)
    for key, name in indexed.items():
        if key not in defined:
            problems.append(f'CLAUDE.md: {key[0]} №{key[1]} є в змісті, але не в файлах правил')
        elif defined[key] != name:
            problems.append(f'CLAUDE.md: {key[0]} №{key[1]} веде в `{name}`, а лежить у `{defined[key]}`')
    for key, name in defined.items():
        if key not in indexed:
            problems.append(f'{key[0]} №{key[1]} із `{name}` немає в змісті CLAUDE.md')
    return len(rule_files)


def check_links(files):
    # Текст, перенесений в інший каталог, тягне за собою посилання, відносні до старого.
    for name in files:
        file = ROOT / name
        fence = False
        for line in file.read_text().split('\n'):
            if line.startswith('```'):
                fence = not fence
            if fence:
                continue
            for link in MD_LINK.findall(line):
                if re.match(r'^[a-z][a-z0-9+.-]*:', link) or link.startswith('#'):
                    continue
                target = link.split('#', 1)[0]
                if target and not (file.parent / target).exists():
                    problems.append(f'{name}: відносне посилання нікуди не веде: {link}')


def check_audit_references(files):
    audit = ROOT / 'AUDIT.md'
    defined_list = AUDIT_DEFINED.findall(audit.read_text()) if audit.exists() else []
    defined = set(defined_list)
    for item in sorted({i for i in defined_list if defined_list.count(i) > 1}):
        problems.append(f'AUDIT.md: номер {item} визначено двічі')
    for name in files:
        if Path(name).suffix not in CODE_SUFFIXES:
            continue
        try:
            text = (ROOT / name).read_text()
        except (UnicodeDecodeError, FileNotFoundError):
            continue
        for number, line in enumerate(text.split('\n'), 1):
            for group in AUDIT_REFERENCE.findall(line):
                for item in re.findall(AUDIT_ID, group):
                    if item not in defined:
                        problems.append(f'{name}:{number}: посилання на AUDIT.md {item}, якого там немає')


def check_crates():
    # Крейт без `[lints] workspace = true` мовчки вимикає всі лінти, а без атрибута — ще й
    # заборону unsafe: ні clippy, ні компілятор про це не скажуть.
    for manifest in sorted((ROOT / 'crates').glob('*/Cargo.toml')):
        crate = manifest.parent.name
        if not WORKSPACE_LINTS.search(manifest.read_text()):
            problems.append(f'{rel(manifest)}: немає `[lints]` з `workspace = true`')
        if crate in UNSAFE_ALLOWED_CRATES:
            continue
        roots = [r for r in (manifest.parent / 'src/lib.rs', manifest.parent / 'src/main.rs') if r.exists()]
        if not roots:
            problems.append(f'{rel(manifest)}: немає src/lib.rs чи src/main.rs')
        for root in roots:
            if '#![forbid(unsafe_code)]' not in root.read_text():
                problems.append(f'{rel(root)}: немає `#![forbid(unsafe_code)]`, а крейта немає в списку `unsafe`')


def main():
    claude_text = (ROOT / 'CLAUDE.md').read_text()
    pipeline = ROOT / 'PIPELINE.md'
    pipeline_text = claude_text + (pipeline.read_text() if pipeline.exists() else '')

    check_agents(pipeline_text)
    check_claude_size(claude_text)
    check_invariants(claude_text)
    rule_count = check_rules(claude_text)

    files = git_files()
    check_links([f for f in files if f.endswith('.md')])
    check_audit_references(files)
    check_crates()

    for problem in problems:
        print(problem)
    if problems:
        # Перевіряється весь репозиторій, а не діф, тож поломку, що вже в `main`,
        # побачить і гілка, яка її не робила.
        print('\nЯкщо ця гілка не чіпала `CLAUDE.md`, `.claude/` чи названих файлів, '
              'поломка вже в `main`: виправ її окремим комітом.')
        return 1
    print(f'OK: {rule_count} файлів правил, зміст збігається з правилами й SECURITY.md, '
          'агенти й посилання на місці')
    return 0


if __name__ == '__main__':
    sys.exit(main())
