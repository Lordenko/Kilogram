#!/usr/bin/env python3
"""Перелік емодзі для панелі: `app/lib/src/content/emoji_list.dart`.

    python3 scripts/emoji.py <тека>

У теці — файли Unicode, названі в SUMS; адреси — у ADDRESSES. Мережі скрипт не торкається: файли
качає людина, а суми не дають підмінити їх іншими. Тони шкіри не беремо (`AUDIT.md` D242).
"""

import hashlib
import re
import sys
import xml.etree.ElementTree as ElementTree
from pathlib import Path

ADDRESSES = """
https://www.unicode.org/Public/emoji/16.0/emoji-test.txt
https://raw.githubusercontent.com/unicode-org/cldr/release-46/common/annotations/<мова>.xml
https://raw.githubusercontent.com/unicode-org/cldr/release-46/common/annotationsDerived/<мова>.xml → d-<мова>.xml
"""
SUMS = {
    "emoji-test.txt": "24f0c534e86cf142e2496953e8f0e46a3e702392911eddcd29c6cced85139697",
    "en.xml": "7d491f1782480d50ee953d3943e8a65eacaa4394b41af9e9f89c9be418256ade",
    "d-en.xml": "461d1578079c5ebc947e506df6b5a55c93f006160e8dff3f05dcf917ce081604",
    "uk.xml": "7f1a5754aa269f89c204db0d4bbe7872127a9a90b8aa20b2ccb6a381e478cb60",
    "d-uk.xml": "25aa443e3ed2f55da4ef49414ef19623203480a154f1fb2c3685d8b19c19afc5",
    "ru.xml": "4f41046217ab82526cbfda2aea9d174bb19010546b090af12498d667108405f7",
    "d-ru.xml": "7532ab16dca25f11d92ed9aed4467d3d1a5f07fb043c09eb6c5a1ea824244226",
}
GROUPS = {
    "Smileys & Emotion": "smileys",
    "People & Body": "people",
    "Animals & Nature": "nature",
    "Food & Drink": "food",
    "Travel & Places": "travel",
    "Activities": "activity",
    "Objects": "objects",
    "Symbols": "symbols",
    "Flags": "flags",
}
TONES = {chr(code) for code in range(0x1F3FB, 0x1F400)}
OUT = Path(__file__).resolve().parent.parent / "app/lib/src/content/emoji_list.dart"
HEAD = """\
// Згенеровано scripts/emoji.py з даних Unicode (NOTICE): руками не правити.
// Рядки довші за межу: перелік читає лише машина.
// dart format off

/// Розділ панелі.
enum EmojiGroup { %s }

/// Емодзі розділів, через пробіл.
const Map<EmojiGroup, String> emojiOfGroup = <EmojiGroup, String>{
%s
};

/// Як їх звуть і за якими ще словами шукають: рядок на кожен, у тому ж порядку.
const Map<String, String> emojiWords = <String, String>{
%s
};
"""


def read(folder: Path) -> dict[str, str]:
    files = {}
    for name, expected in SUMS.items():
        data = (folder / name).read_bytes()
        if hashlib.sha256(data).hexdigest() != expected:
            sys.exit(f"{name}: це не той файл")
        files[name] = data.decode()
    return files


def groups(test: str) -> dict[str, list[str]]:
    found: dict[str, list[str]] = {}
    group = ""
    for line in test.splitlines():
        if line.startswith("# group: "):
            group = line.removeprefix("# group: ")
        elif match := re.match(r"([0-9A-F ]+?) *; fully-qualified", line):
            text = "".join(chr(int(code, 16)) for code in match[1].split())
            if not TONES & set(text):
                found.setdefault(group, []).append(text)
    return found


def named(locale: str, files: dict[str, str]) -> dict[str, list[str]]:
    known: dict[str, list[str]] = {}
    for name in (f"{locale}.xml", f"d-{locale}.xml"):
        for one in ElementTree.fromstring(files[name]).iter("annotation"):
            # Назва — першою: її каже зчитувач екрана.
            told = known.setdefault(one.attrib["cp"], [])
            said = [part.strip() for part in (one.text or "").split("|")]
            told[:] = said + told if one.get("type") == "tts" else told + said
    return known


def words(known: dict[str, list[str]], emoji: list[str]) -> list[str]:
    lines = []
    for text in emoji:
        told = known[text.replace("\ufe0f", "")]
        seen = set(told[0].lower().split())
        more = []
        for word in " ".join(told[1:]).lower().split():
            if word not in seen and len(word) > 1:
                seen.add(word)
                more.append(word)
        line = "|".join([told[0], " ".join(more)]) if more else told[0]
        lines.append(re.sub(r"(['$\\])", r"\\\1", line))
    return lines


def main() -> None:
    if len(sys.argv) != 2:
        sys.exit((__doc__ or "") + ADDRESSES)
    files = read(Path(sys.argv[1]))
    found = groups(files["emoji-test.txt"])
    if list(found) != list(GROUPS):
        sys.exit("розділи інші")
    known = {locale: named(locale, files) for locale in ("en", "uk", "ru")}
    # Найновіші ще не мають назви в котрійсь із мов: без неї їх не знайти й не прочитати вголос.
    for group in found.values():
        group[:] = [
            text
            for text in group
            if all(text.replace("\ufe0f", "") in names for names in known.values())
        ]
    emoji = [text for group in found.values() for text in group]
    order = ", ".join(GROUPS.values())
    listed = "\n".join(
        f"  EmojiGroup.{name}: '{' '.join(found[group])}'," for group, name in GROUPS.items()
    )
    told = "\n".join(
        f"  '{locale}': '{'\\n'.join(words(names, emoji))}'," for locale, names in known.items()
    )
    OUT.write_text(HEAD % (order, listed, told))


if __name__ == "__main__":
    main()
