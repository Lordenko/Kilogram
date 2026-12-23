#!/usr/bin/env python3
"""Пакет Kilogram для Arch Linux: звірити дерево, зібрати, звірити пакет (PIPELINE.md, «Пакет для Arch»).

    python3 scripts/package.py --sign <ключ>            # випуск: чисте дерево на тегу v<версія>
    python3 scripts/package.py --without-api --engine D # перевірка пакета: без api_id, готовий рушій
    python3 scripts/package.py --check <пакет>          # лише звірити готовий

api_id і api_hash — із середовища або з .secrets/telegram.env, тож випуск робить власник; скрипт їх
не друкує. Пакет і підпис — у target/package/.

Збірка йде у власному просторі імен, де дерево лежить у /mnt/kilogram, а джерела крейтів — у
/mnt/cargo: makepkg, OpenSSL і Dart записують у пакет, де їх збирали, а домівка того, хто це робив,
людям ні до чого. З тієї ж причини
makepkg бачить лише ті встановлені пакети, що потрібні збірці.
"""

import argparse
import importlib.util
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "target/package"
ARCH = ROOT / "packaging/arch"
# Відкритий ключ, яким люди перевіряють підпис. Кладе його власник разом із першим випуском.
PUBLIC_KEY = ARCH / "kilogram.asc"
PACKAGER = "Kilogram <https://github.com/Lordenko/Kilogram>"
# Кеші розробника пам'ятають, де лежить дерево: у збірки вони свої.
CACHES = ("app/build", "app/.dart_tool", "app/linux/flutter/ephemeral")
# Монтувати може лише root простору імен, а makepkg від root не працює: звідси другий простір.
INSIDE = """
set -e
mount -t tmpfs tmpfs /mnt
mkdir /mnt/kilogram /mnt/cargo
mount --bind "$1" /mnt/kilogram
mount --bind "$4" /mnt/cargo
for cache in %s; do mount --bind "$1/target/package/caches/$cache" "/mnt/kilogram/$cache"; done
cd /mnt/kilogram/packaging/arch
user=$2 group=$3
shift 4
exec unshare --user --map-user="$user" --map-group="$group" makepkg "$@"
""" % " ".join(CACHES)
# makepkg пише в пакет усе, що показав `pacman -Qi`.
PACMAN = """#!/bin/sh
[ "$*" = -Qi ] && exec /usr/bin/pacman -Qi %s
exec /usr/bin/pacman "$@"
"""
PROGRAMS = {"kilogram", "ui/kilogram-ui", "call/kilogram-call"}
LICENSES = {"LICENSE", "fonts/OpenSans.OFL.txt", "fonts/NotoColorEmoji.OFL.txt", "tdesktop/README.md",
            "tdesktop/LEGAL", "tgcalls/LICENSE", "rust/OVERVIEW.txt"}
# Послаблення розробника: у релізі їх не мусить бути (tests/release.rs, CI).
DEVELOPER = (b"KG_DEV_", b"FakeCoreClient", b"NotePanel")


def said(*command, cwd=ROOT):
    return subprocess.run(command, cwd=cwd, check=True, capture_output=True, text=True).stdout.strip()


def version():
    found = {
        "Cargo.toml": re.search(r'^version = "([^"]+)"', (ROOT / "Cargo.toml").read_text(), re.M),
        "PKGBUILD": re.search(r"^pkgver=(\S+)", (ARCH / "PKGBUILD").read_text(), re.M),
        "pubspec.yaml": re.search(r"^version: ([^+\s]+)", (ROOT / "app/pubspec.yaml").read_text(), re.M),
    }
    found = {name: match[1] for name, match in found.items()}
    if len(set(found.values())) != 1:
        sys.exit(f"версії розійшлись: {found}")
    return found["PKGBUILD"]


def ready_for_release():
    """Випуск — рівно те, що під тегом: інакше ніхто не дізнається, з чого його зібрано."""
    wrong = []
    if said("git", "status", "--porcelain"):
        wrong.append("дерево не чисте")
    if f"v{version()}" not in said("git", "tag", "--points-at", "HEAD").split():
        wrong.append(f"на цьому коміті немає тега v{version()}")
    if not (ROOT / "third_party/calls/tg_owt/LICENSE").exists():
        wrong.append("рушія дзвінків не завантажено: third_party/calls/UPSTREAM.md")
    if not PUBLIC_KEY.exists():
        wrong.append(f"немає {PUBLIC_KEY.relative_to(ROOT)}: людям нема чим перевірити підпис")
    if wrong:
        sys.exit("\n".join(wrong))


def needs():
    """Пакети, з якими збирають і без яких не запустити."""
    recipe = said("makepkg", "--printsrcinfo", cwd=ARCH)
    return set(re.findall(r"^\t(?:make)?depends = ([\w.+-]+)", recipe, re.M))


def api():
    spec = importlib.util.spec_from_file_location("login", ROOT / "scripts/live-login.py")
    login = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(login)
    return login.secrets()


def build(options):
    environment = {name: value for name, value in os.environ.items()
                   if name not in ("KILOGRAM_API_ID", "KILOGRAM_API_HASH", "KILOGRAM_ENGINE")}
    if options.sign:
        ready_for_release()
    if not options.without_api:
        environment |= api()
    if options.engine:
        environment["KILOGRAM_ENGINE"] = str(options.engine.resolve())
    if options.sign:
        shutil.rmtree(OUT / "caches", ignore_errors=True)
    for cache in CACHES:
        (OUT / "caches" / cache).mkdir(parents=True, exist_ok=True)
        (ROOT / cache).mkdir(parents=True, exist_ok=True)
    pacman = OUT / "pacman"
    pacman.write_text(PACMAN % " ".join(sorted(needs())))
    pacman.chmod(0o755)
    out = "/mnt/kilogram/target/package"
    cargo = os.environ.get("CARGO_HOME", pathlib.Path.home() / ".cargo")
    environment |= {"BUILDDIR": out, "PKGDEST": out, "PACMAN": f"{out}/pacman", "PACKAGER": PACKAGER,
                    "CARGO_HOME": "/mnt/cargo", "LANG": "C.UTF-8"}
    subprocess.run(["unshare", "--user", "--map-root-user", "--mount", "sh", "-c", INSIDE, "package", ROOT,
                    str(os.getuid()), str(os.getgid()), cargo, "--force", "--nosign",
                    *(["--cleanbuild"] if options.sign else [])], env=environment, check=True)
    package = OUT / f"kilogram-{version()}-1-x86_64.pkg.tar.zst"
    check(package, release=bool(options.sign), borrowed=bool(options.engine))
    # Підпис — лише на тому, що звірено.
    if options.sign:
        subprocess.run(["gpg", "--yes", "--local-user", options.sign, "--detach-sign", package], check=True)


def files(package):
    """Вміст пакета: шлях → (права, власник, розмір)."""
    found = {}
    for line in said("bsdtar", "--numeric-owner", "-tvf", str(package)).splitlines():
        mode, _, user, group, size, _, _, _, path = line.split(None, 8)
        found[path.split(" -> ")[0].rstrip("/")] = (mode, f"{user}:{group}", int(size))
    return found


def check(package, release=False, borrowed=False):
    """`borrowed` — рушій дзвінків готовий, із дерева розробника: його шляхи в ньому лишаться."""
    found = files(package)
    wrong = [f"{path}: власник {owner}" for path, (_, owner, _) in found.items() if owner != "0:0"]
    wrong += [f"{path}: права {mode}" for path, (mode, _, _) in found.items()
              if mode[0] != "l" and (mode[5] == "w" or mode[8] == "w" or "s" in mode.lower())]
    for name in PROGRAMS:
        mode = found.get(f"usr/lib/kilogram/{name}", ("немає",))[0]
        if mode != "-rwx--x--x":
            wrong.append(f"{name}: {mode}, а мусить бути 0711 (AUDIT.md D30)")
    needed = LICENSES | ({"tg_owt/LICENSE"} if release else set())
    wrong += [f"немає ліцензії {name}" for name in sorted(needed)
              if f"usr/share/licenses/kilogram/{name}" not in found]
    told = subprocess.run(["bsdtar", "-xOf", package, ".BUILDINFO"], check=True, capture_output=True, text=True)
    if len(re.findall(r"^installed = ", told.stdout, re.M)) > len(needs()):
        wrong.append(".BUILDINFO: список усіх пакетів того, хто збирав")
    home = str(pathlib.Path.home()).encode()
    for path, (mode, _, _) in found.items():
        if mode[0] != "-":
            continue
        body = subprocess.run(["bsdtar", "-xOf", package, path], check=True, capture_output=True).stdout
        marks = DEVELOPER if borrowed and "/call/" in path else (home, *DEVELOPER)
        wrong += [f"{path}: {mark.decode()}" for mark in marks if mark in body]
    if wrong:
        sys.exit("пакет не годиться:\n  " + "\n  ".join(wrong))
    size = package.stat().st_size // 1_000_000
    print(f"пакет годиться: {package}, {size} МБ, файлів — {len(found)}")


def licenses(target):
    """Ліцензії крейтів, що потрапили в програму, з їхніх же джерел."""
    metadata = json.loads(said("cargo", "metadata", "--format-version=1", "--locked",
                               "--filter-platform=x86_64-unknown-linux-gnu"))
    packages = {package["id"]: package for package in metadata["packages"]}
    nodes = {node["id"]: node["deps"] for node in metadata["resolve"]["nodes"]}
    waiting = [id for id, package in packages.items() if package["name"] in ("kg-core", "kg-bridge")]
    used = set()
    while waiting:
        id = waiting.pop()
        if id not in used:
            used.add(id)
            # Лише те, що лінкується: ні тести, ні збірка до програми не потрапляють. А от крейти
            # з вихідним кодом C (OpenSSL) — саме залежності збірки.
            waiting += [dep["pkg"] for dep in nodes[id]
                        if any(kind["kind"] is None for kind in dep["dep_kinds"])
                        or packages[dep["pkg"]]["name"].endswith("-src")]
    overview = []
    for package in sorted((packages[id] for id in used), key=lambda p: (p["name"], p["version"])):
        if package["source"] is None and package["name"].startswith("kg-"):
            continue
        source = pathlib.Path(package["manifest_path"]).parent
        # Форк ліцензію тримає одну на всі свої крейти.
        if package["name"].startswith("grammers-"):
            source = source.parent
        name = f"{package['name']}-{package['version']}"
        texts = [path for path in source.rglob("*")
                 if re.match(r"(LICEN[CS]E|COPYING|NOTICE)", path.name, re.I) and path.is_file()
                 and path.suffix not in (".rs", ".toml", ".h", ".c") and len(path.relative_to(source).parts) <= 2]
        overview.append(f"{name}: {package['license'] or 'see the text'}, {package['repository'] or 'no address'}")
        for path in texts:
            place = target / name / "-".join(path.relative_to(source).parts)
            place.parent.mkdir(parents=True, exist_ok=True)
            place.write_bytes(path.read_bytes())
    target.mkdir(parents=True, exist_ok=True)
    (target / "OVERVIEW.txt").write_text("\n".join(overview) + "\n", encoding="utf-8")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--sign", metavar="КЛЮЧ", help="випуск, підписаний цим ключем GPG")
    parser.add_argument("--without-api", action="store_true", help="без api_id: увійти таким не вийде")
    parser.add_argument("--engine", type=pathlib.Path, help="каталог із готовим рушієм дзвінків")
    parser.add_argument("--check", metavar="ПАКЕТ", type=pathlib.Path, help="лише звірити готовий пакет")
    parser.add_argument("--licenses", metavar="КАТАЛОГ", type=pathlib.Path, help="для PKGBUILD")
    options = parser.parse_args()
    if options.sign and (options.without_api or options.engine):
        parser.error("випуск — лише з api_id і з власноруч зібраним рушієм")
    if options.licenses:
        licenses(options.licenses)
    elif options.check:
        check(options.check)
    else:
        build(options)


if __name__ == "__main__":
    main()
