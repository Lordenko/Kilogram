#!/usr/bin/env python3
"""Заміри чатів застосунку: повернення в чат, перехід між чатами, гортання (ARCHITECTURE.md §12.4).

    python3 scripts/measure-chats.py before          # збірка profile і три проходи, у таблиці — медіани
    python3 scripts/measure-chats.py after --repeat 5
    python3 scripts/measure-chats.py before --no-build   # уже зібране під цією назвою

Екран справжній (`app/measure/chats.dart`), ядро підставне зі сталим часом відповіді: числа — про UI, а не про
диск. Назва — тека в `target/measure/`: збірка, сирі рядки й таблиця лишаються там, тож «до» можна повторити
поруч із «після». Вікно — у вкладеному Hyprland, як у `scripts/live-app.py`: сесії власника не чіпає. Інші
збірки на цій машині псують заміри, тож у звіті є навантаження.
"""
import argparse
import importlib.util
import json
import os
import pathlib
import re
import shutil
import signal
import statistics
import subprocess
import sys
import threading

ROOT = pathlib.Path(__file__).resolve().parent.parent
BUNDLE = ROOT / "app/build/linux/x64/profile/bundle"
LIMIT = 180
WIDTH, HEIGHT = 1200, 900

spec = importlib.util.spec_from_file_location("live_app", ROOT / "scripts/live-app.py")
live = importlib.util.module_from_spec(spec)
spec.loader.exec_module(live)


def client(desktop, pid):
    for window in json.loads(desktop.hypr("-j", "clients")):
        if window["pid"] == pid:
            return window


def measure(desktop, out):
    """Один прохід: рядки звіту застосунку."""
    env = {k: os.environ[k] for k in ("HOME", "PATH", "LANG", "XDG_RUNTIME_DIR") if k in os.environ}
    env |= {"WAYLAND_DISPLAY": desktop.display, "GDK_BACKEND": "wayland"}
    with open(out / "log.txt", "ab") as log:
        app = subprocess.Popen([out / "bundle/kilogram-ui"], env=env, stdin=subprocess.DEVNULL,
                               stdout=subprocess.PIPE, stderr=log, text=True)
    killer = threading.Timer(LIMIT, app.kill)
    killer.start()
    try:
        window = live.wait("вікно", lambda: client(desktop, app.pid))
        assert not window["xwayland"], "вікно через XWayland"
        address = f"window = 'address:{window['address']}'"
        desktop.dispatch(f"window.float({{ action = 'enable', {address} }})")
        desktop.dispatch(f"window.resize({{ x = {WIDTH}, y = {HEIGHT}, {address} }})")
        lines = [json.loads(line) for line in app.stdout if line.startswith("{")]
        assert app.wait() == 0, f"застосунок упав: {out / 'log.txt'}"
        return lines
    finally:
        killer.cancel()
        if app.poll() is None:
            app.kill()
            app.wait()


def number(value, digits=1):
    return "—" if value is None else f"{value:.{digits}f}".replace(".", ",")


def table(runs):
    def middle(line, pick):
        values = [pick(run[line]) for run in runs]
        return None if None in values else statistics.median(values)

    back = runs[0][0]
    out = [f"| Повернення в чат ({back['times']} разів) | Значення |", "|---|---|",
           f"| Першим же кадром на тому самому місці | {number(middle(0, lambda r: r['atOnce']), 0)} |",
           f"| Не на тому місці й за секунду | {number(middle(0, lambda r: r['lost']), 0)} |"]
    for key, what in (("shown", "Повідомлення видно"), ("placed", "На своєму місці"), ("sharp", "Фото різкі")):
        at = [middle(0, lambda r, i=i: r[key] and r[key][i]) for i in range(2)]
        out.append(f"| {what}, мс від натиску: медіана/найгірше | {number(at[0], 0)}/{number(at[1], 0)} |")
    out += ["", "| Сценарій | Кадрів | build p50/p90/p99/макс, мс | raster p50/p90/p99/макс, мс | разом p99, мс "
            "| Вклались у 16,7 мс |", "|---|---|---|---|---|---|"]
    for line in range(1, len(runs[0])):
        def spread(key):
            return "/".join(number(middle(line, lambda r, i=i: r[key][i])) for i in range(4))
        good = middle(line, lambda r: 100 * (1 - r["late"] / r["frames"]))
        out.append(f"| {runs[0][line]['scenario']} | {number(middle(line, lambda r: r['frames']), 0)} | {spread('build')} "
                   f"| {spread('raster')} | {number(middle(line, lambda r: r['both'][2]))} | {number(good, 2)}% |")
    return "\n".join(out)


def main():
    parser = argparse.ArgumentParser(description="Заміри чатів")
    parser.add_argument("name", help="тека результату в target/measure/")
    parser.add_argument("--no-build", action="store_true", help="узяти вже зібране")
    parser.add_argument("--repeat", type=int, default=3, help="скільки проходів")
    options = parser.parse_args()
    # Теку буде стерто: назва не мусить вести кудись іще.
    if not re.fullmatch(r"[\w-]+", options.name):
        parser.error("назва — лише літери, цифри, «-» і «_»")
    out = ROOT / "target/measure" / options.name
    if not options.no_build:
        subprocess.run(["flutter", "build", "linux", "--profile", "-t", "measure/chats.dart"], cwd=ROOT / "app",
                       check=True)
        shutil.rmtree(out, ignore_errors=True)
        shutil.copytree(BUNDLE, out / "bundle")
        # Інакше звідси ж узяли б застосунок, який лише міряє себе.
        shutil.rmtree(BUNDLE)
    # Інакше SIGTERM обходить `finally`, і вкладений композитор лишається жити.
    signal.signal(signal.SIGTERM, lambda *_: sys.exit("перервано"))
    load = [os.getloadavg()[0]]
    live.NESTED += "hl.monitor({ output = '', mode = '1920x1080@60', position = 'auto', scale = 1 })\n"
    desktop = live.Desktop(out)
    runs = []
    try:
        for turn in range(options.repeat):
            print(f"{turn + 1}/{options.repeat}…", file=sys.stderr, flush=True)
            runs.append(measure(desktop, out))
    finally:
        desktop.stop()
    load.append(os.getloadavg()[0])
    text = table(runs) + "\n\nНавантаження за хвилину до замірів і після: " \
        + " і ".join(number(x) for x in load) + f" на {os.cpu_count()} потоків.\n"
    (out / "raw.json").write_text(json.dumps(runs, ensure_ascii=False, indent=1))
    (out / "table.md").write_text(text)
    print(text)


if __name__ == "__main__":
    main()
