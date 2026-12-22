#!/usr/bin/env python3
"""Заміри прототипу екрана чату: три списки, сценарії S1–S5 (docs/research/ui.md §8).

    python3 prototypes/chat/measure.py                    # збірка profile, усі списки
    python3 prototypes/chat/measure.py super --no-build   # один список, уже зібране
    python3 prototypes/chat/measure.py --repeat 3         # три проходи, у таблиці — медіани
    python3 prototypes/chat/measure.py --cycles 10        # чи насичується пам'ять

Запускати перед кожним оновленням Flutter (ARCHITECTURE.md §9.1) і порівнювати з таблицею в §8. Один
прохід — хвилина-півтори на список. Таблиця, сирі рядки й знімки — у `build/measure/`.

Вікна — у вкладеному Hyprland, як у `scripts/live-app.py`: сесії власника вони не чіпають. Інші збірки
на цій машині псують заміри, тож у звіті є навантаження на початку й у кінці.
"""
import argparse
import importlib.util
import json
import os
import pathlib
import signal
import statistics
import subprocess
import sys
import threading
import time

HERE = pathlib.Path(__file__).resolve().parent
OUT = HERE / "build/measure"
APP = HERE / "build/linux/x64/profile/bundle/chat-prototype"
CLASS = "io.github.lordenko.kilogram.prototype"
LISTS = {"super": "super_sliver_list", "observer": "scrollview_observer", "center": "SDK, `center`"}
# Застосунок довше не працює: найдовший список гортає до цілі по 12 с кілька разів.
LIMIT = 600
BUDGET_BOTH, BUDGET_LATE, BUDGET_GROWTH = 8.0, 1.0, 5.0

spec = importlib.util.spec_from_file_location("live_app", HERE.parents[1] / "scripts/live-app.py")
live = importlib.util.module_from_spec(spec)
spec.loader.exec_module(live)


def client(desktop, pid):
    for window in json.loads(desktop.hypr("-j", "clients")):
        if window["pid"] == pid:
            return window


def size(desktop, address, width):
    desktop.dispatch(f"window.resize({{ x = {width}, y = 800, window = 'address:{address}' }})")


def resize(desktop, address):
    """Ширина 900 → 360 → 900 → 360, 30 кроків за 4 с. Бульбашка — до 480 px, тож нижче цього кожен крок
    переносить рядки й міняє висоту повідомлень."""
    for step in range(30):
        width = 900 - 54 * (step % 10 if step // 10 % 2 == 0 else 10 - step % 10)
        size(desktop, address, width)
        time.sleep(0.13)
    size(desktop, address, 900)


def shot(desktop, name):
    env = os.environ | {"WAYLAND_DISPLAY": desktop.display}
    subprocess.run(["grim", "-o", "kilogram", OUT / f"{name}.png"], check=True, env=env)


def measure(desktop, kind, cycles):
    """Один прохід: рядки звіту застосунку."""
    env = {k: os.environ[k] for k in ("HOME", "PATH", "LANG", "XDG_RUNTIME_DIR") if k in os.environ}
    env |= {"WAYLAND_DISPLAY": desktop.display, "GDK_BACKEND": "wayland"}
    lines = []
    with open(OUT / f"{kind}.log", "w") as log, open(OUT / f"{kind}.jsonl", "w", buffering=1) as raw:
        app = subprocess.Popen([APP, kind, str(cycles)], env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                               stderr=log, text=True)
        killer = threading.Timer(LIMIT, app.kill)
        killer.start()
        try:
            window = live.wait("вікно", lambda: client(desktop, app.pid))
            assert window["class"] == CLASS and not window["xwayland"], "не те вікно"
            desktop.dispatch(f"window.float({{ action = 'enable', window = 'address:{window['address']}' }})")
            size(desktop, window["address"], 900)
            for text in app.stdout:
                if not text.startswith("{"):
                    continue
                raw.write(text)
                line = json.loads(text)
                if line.get("started") == "S2":
                    shot(desktop, kind)
                if line.get("started") == "S5":
                    threading.Thread(target=resize, args=(desktop, window["address"])).start()
                if "started" not in line:
                    lines.append(line)
            assert app.wait() == 0, f"застосунок упав: {OUT / kind}.log"
            narrowest = [line["narrowest"] for line in lines if line.get("scenario") == "S5"]
            assert narrowest and narrowest[0] < 480, f"вікно не звужувалось: {narrowest}"
        finally:
            killer.cancel()
            if app.poll() is None:
                app.kill()
                app.wait()
    return lines


def median(runs, pick):
    """Медіана проходів; `None` хоч в одному — `None`: «не дійшов» не можна усереднити."""
    values = [pick(run) for run in runs]
    return None if None in values else statistics.median(values)


def number(value, digits=1):
    return "—" if value is None else f"{value:.{digits}f}".replace(".", ",")


def verdict(good):
    return "✅" if good else "❌"


def tables(results):
    out = ["| Список | Сценарій | Кадрів, FPS | build p50/p90/p99/макс, мс | raster p50/p90/p99/макс, мс "
           "| build+raster p90, мс | > 16,6 мс |", "|---|---|---|---|---|---|---|"]
    for kind, runs in results.items():
        by_name = [{r["scenario"]: r for r in run if "scenario" in r} for run in runs]
        for name in by_name[0]:
            if name in ("S3-few", "S4-burst", "S6-window", "S6"):
                continue
            rows = [run[name] for run in by_name]

            def spread(what):
                return "/".join(number(median(rows, lambda r, i=i: r[what][i])) for i in range(4))
            p90 = median(rows, lambda r: r["both"][1])
            late = median(rows, lambda r: 100 * r["late"] / r["frames"])
            out.append(f"| {LISTS[kind]} | {name} | {median(rows, lambda r: r['frames']):.0f}, "
                       f"{median(rows, lambda r: r['frames'] / r['seconds']):.0f} "
                       f"| {spread('build')} | {spread('raster')} "
                       f"| {number(p90)} {verdict(p90 < BUDGET_BOTH)} "
                       f"| {number(late, 2)}% {verdict(late < BUDGET_LATE)} |")
    out += ["", "| Список | S3: до цілі, мс / хибних кадрів / похибка, px | S3, 2 непрочитані: порожнеча внизу, px "
            "| S2: до цілі, мс / хибних кадрів / похибка, px | S1: повідомлень за с "
            "| S4: найбільший / кінцевий зсув, px | S4, 30 вхідних разом: найбільший / кінцевий зсув, px | S5: найбільший зсув верху / низу, px "
            "| Pss до S1 і після кожного циклу, МіБ | Ріст за останні два "
            "| S6, 40 000 px: найдовший кадр, мс / приріст Pss, МіБ | S6, 100 000 px: те саме |",
            "|---|---|---|---|---|---|---|---|---|---|---|---|"]
    for kind, runs in results.items():
        by_name = [{r["scenario"]: r for r in run if "scenario" in r} for run in runs]
        pss = [{r["pss"]: r["kib"] / 1024 for r in run if "pss" in r} for run in runs]

        def of(name, key):
            return median(by_name, lambda run: run[name][key])

        def reach(name):
            return f"{number(of(name, 'ms'), 0)} / {number(of(name, 'wrong'), 0)} / {number(of(name, 'error'), 2)}"
        memory = "/".join(number(median(pss, lambda p, i=i: p[i]), 0) for i in pss[0])
        last = max(pss[0])
        growth = median(pss, lambda p: 100 * (p[last] / p[last - 2] - 1))
        speed = median(by_name, lambda run: run["S1-1"]["passed"] / run["S1-1"]["seconds"])
        out.append(f"| {LISTS[kind]} | {reach('S3')} | {number(of('S3-few', 'gap'))} | {reach('S2')} | {number(speed, 0)} "
                   f"| {number(of('S4', 'drift'), 2)} / {number(of('S4', 'driftEnd'), 2)} "
                   f"| {number(of('S4-burst', 'drift'), 2)} / {number(of('S4-burst', 'driftEnd'), 2)} "
                   f"| {number(of('S5', 'drift'))} / {number(of('S5', 'driftBottom'))} | {memory} "
                   f"| {number(growth)}% {verdict(growth < BUDGET_GROWTH)} "
                   f"| {number(of('S6-window', 'lurch'), 0)} / {number(of('S6-window', 'grown') / 1024, 0)} "
                   f"| {number(of('S6', 'lurch'), 0)} / {number(of('S6', 'grown') / 1024, 0)} |")
    return "\n".join(out)


def main():
    parser = argparse.ArgumentParser(description="Заміри прототипу екрана чату")
    parser.add_argument("lists", nargs="*", metavar="список", help=f"з {', '.join(LISTS)}; типово — усі")
    parser.add_argument("--no-build", action="store_true", help="узяти вже зібране")
    parser.add_argument("--repeat", type=int, default=1, help="скільки проходів")
    parser.add_argument("--cycles", type=int, default=3, help="скільки разів пройти S1, від 3; "
                        "пам'ять насичується близько шостого, тож витік шукати з 10")
    options = parser.parse_args()
    if options.cycles < 3:
        parser.error("циклів мало: ріст рахується за останні два")
    if unknown := set(options.lists) - set(LISTS):
        parser.error(f"немає такого списку: {', '.join(unknown)}")
    if not options.no_build:
        subprocess.run(["flutter", "build", "linux", "--profile"], cwd=HERE, check=True)
    OUT.mkdir(parents=True, exist_ok=True)
    # Інакше SIGTERM обходить `finally`, і вкладений композитор лишається жити.
    signal.signal(signal.SIGTERM, lambda *_: sys.exit("перервано"))
    load = [os.getloadavg()[0]]
    results = {kind: [] for kind in options.lists or LISTS}
    # Типовий масштаб тут — 2, а на хості — 1. Лише до старту: екран, якому його змінили на ходу, далі
    # каже клієнтам старий, і вікно займає чверть своєї площі.
    live.NESTED += "hl.monitor({ output = '', mode = '1920x1080@60', position = 'auto', scale = 1 })\n"
    desktop = live.Desktop(OUT)
    try:
        # Списки по черзі в кожному проході, а не проходи підряд: чуже навантаження ділиться на всіх.
        for turn in range(options.repeat):
            for kind, runs in results.items():
                print(f"{turn + 1}/{options.repeat} {LISTS[kind]}…", file=sys.stderr, flush=True)
                runs.append(measure(desktop, kind, options.cycles))
    finally:
        desktop.stop()
    load.append(os.getloadavg()[0])
    text = tables(results) + "\n\nНавантаження за хвилину до замірів і після: " \
        + " і ".join(number(x) for x in load) + f" на {os.cpu_count()} потоків.\n"
    (OUT / "raw.json").write_text(json.dumps(results, ensure_ascii=False, indent=1))
    (OUT / "table.md").write_text(text)
    print(text)


if __name__ == "__main__":
    main()
