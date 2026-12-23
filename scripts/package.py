#!/usr/bin/env python3
"""Пакет Kilogram для Arch Linux: звірити дерево, зібрати, звірити пакет (PIPELINE.md, «Пакет для Arch»).

    python3 scripts/package.py --sign <ключ>            # випуск: чисте дерево на тегу v<версія>
    python3 scripts/package.py --without-api --engine D # перевірка пакета: без api_id, готовий рушій
    python3 scripts/package.py --check <пакет>          # лише звірити готовий

api_id і api_hash — із середовища або з .secrets/telegram.env, тож випуск робить власник; скрипт їх
не друкує. Пакет і підпис — у target/package/.
"""

import argparse
import importlib.util
import json
import os
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "target/package"
ARCH = ROOT / "packaging/arch"
# Відкритий ключ, яким люди перевіряють підпис. Кладе його власник разом із першим випуском.
PUBLIC_KEY = ARCH / "kilogram.asc"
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
    OUT.mkdir(parents=True, exist_ok=True)
    environment |= {"BUILDDIR": str(OUT), "PKGDEST": str(OUT), "LANG": "C.UTF-8"}
    signing = ["--sign", "--key", options.sign] if options.sign else ["--nosign"]
    subprocess.run(["makepkg", "--force", *signing], cwd=ARCH, env=environment, check=True)
    package = OUT / f"kilogram-{version()}-1-x86_64.pkg.tar.zst"
    check(package, release=bool(options.sign))
    return package


def files(package):
    """Вміст пакета: шлях → (права, власник, розмір)."""
    found = {}
    for line in said("bsdtar", "--numeric-owner", "-tvf", str(package)).splitlines():
        mode, _, user, group, size, _, _, _, path = line.split(None, 8)
        found[path.split(" -> ")[0].rstrip("/")] = (mode, f"{user}:{group}", int(size))
    return found


def check(package, release=False):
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
    home = str(pathlib.Path.home()).encode()
    for path, (mode, _, _) in found.items():
        if mode[0] != "-":
            continue
        body = subprocess.run(["bsdtar", "-xOf", package, path], check=True, capture_output=True).stdout
        wrong += [f"{path}: {mark.decode()}" for mark in (home, *DEVELOPER) if mark in body]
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
