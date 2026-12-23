#!/usr/bin/env python3
"""Жива перевірка пакета Arch: встановити, запустити, видалити — поверх системи, а не в ній.

    python3 scripts/live-package.py target/package/kilogram-0.1.0-1-x86_64.pkg.tar.zst

Усе діється у власному просторі імен: корінь — overlay, де нижній шар — справжня система, а верхній —
у пам'яті. Система нічого не помічає, і прав адміністратора не треба. Вікна тут немає: ядро мусить
дійти до запуску UI, а UI — до GTK (сценарії у вікні — `live-app.py --release`).
"""

import os
import pathlib
import subprocess
import sys

STAGE = "KG_LIVE_PACKAGE"
LIB = "/usr/lib/kilogram"


def run(*command, **more):
    return subprocess.run(command, capture_output=True, text=True, **more)


def outside(package):
    environment = os.environ | {STAGE: "inside"}
    command = ["unshare", "--user", "--map-root-user", "--mount", "--pid", "--fork", "--net",
               sys.executable, __file__, package]
    return subprocess.run(command, env=environment, check=False).returncode


def enter():
    """Підмінює корінь: далі все, що пишеться, лишається в пам'яті."""
    work = pathlib.Path("/tmp")
    subprocess.run(["mount", "-t", "tmpfs", "tmpfs", work], check=True)
    for name in ("upper", "work", "root"):
        (work / name).mkdir()
    root = work / "root"
    options = f"lowerdir=/,upperdir={work}/upper,workdir={work}/work,userxattr"
    subprocess.run(["mount", "-t", "overlay", "overlay", "-o", options, root], check=True)
    subprocess.run(["mount", "-t", "proc", "proc", root / "proc"], check=True)
    subprocess.run(["mount", "--rbind", "/dev", root / "dev"], check=True)
    subprocess.run(["mount", "-t", "tmpfs", "tmpfs", root / "tmp"], check=True)
    return root


def inside(package):
    package = pathlib.Path(package).resolve()
    body = package.read_bytes()
    root = enter()
    (root / "tmp" / package.name).write_bytes(body)
    os.chroot(root)
    os.chdir("/")
    pacman = ("pacman", "--noconfirm", "--disable-sandbox")
    done = run(*pacman, "-U", f"/tmp/{package.name}")
    print(done.stdout.strip()[-900:])
    assert done.returncode == 0, done.stderr
    assert "tss" in done.stdout, "підказки про чип немає"
    lost = run("pacman", "-Qk", "kilogram")
    assert "0 missing files" in lost.stdout, lost.stdout + lost.stderr
    needs = run("ldd", f"{LIB}/ui/kilogram-ui", f"{LIB}/call/kilogram-call", f"{LIB}/kilogram",
                f"{LIB}/ui/lib/libkg_bridge.so", f"{LIB}/call/libkilogram_calls.so")
    assert "not found" not in needs.stdout, needs.stdout

    # Посилання веде на ядро, а чужого аргументу воно не бере.
    usage = run("/usr/bin/kilogram", "--help")
    assert (usage.returncode, usage.stderr.strip()) == (2, "usage: kilogram [--panic]"), usage
    nobody = run("/usr/bin/kilogram", "--panic", env={"HOME": "/tmp", "XDG_RUNTIME_DIR": "/tmp"})
    assert "is not running" in nobody.stderr, nobody
    # Без сокета ядра вікно виходить ще до GTK.
    lonely = run(f"{LIB}/ui/kilogram-ui", env={})
    assert lonely.returncode == 64, lonely

    data = pathlib.Path("/tmp/home/.local/share/kilogram")
    data.mkdir(parents=True)
    done = run(*pacman, "-R", "kilogram")
    print(done.stdout.strip()[-700:])
    assert done.returncode == 0 and "stays" in done.stdout, done.stderr
    left = [path for path in (LIB, "/usr/bin/kilogram", "/usr/share/doc/kilogram",
                              "/usr/share/licenses/kilogram") if os.path.lexists(path)]
    assert not left and data.is_dir(), left
    print("пакет ставиться, запускається й видаляється")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    if os.environ.get(STAGE):
        inside(sys.argv[1])
    else:
        sys.exit(outside(sys.argv[1]))
