#!/usr/bin/env python3
"""Жива перевірка застосунку: справжнє ядро, справжнє вікно Flutter, клавіші через Hyprland.

Створює сховище в тимчасовому каталозі, записує нотатку, блокує й шукає її в пам'яті ядра, у
файлах сховища й у всьому, що змінилось у домівці. Далі — тригери: втрата фокуса, справжній
`hyprlock`, `kilogram --panic`, а в збірці розробника ще й бездіяльність. Скрипт — предок ядра, тож
пам'ять читає без прав адміністратора.

    python3 scripts/live-app.py target/live-app            # збірка розробника: нотатка й пам'ять
    python3 scripts/live-app.py target/live-app --release  # релізна: сувора пісочниця, Argon2id
    python3 scripts/live-app.py target/live-app --chats    # чати з підставним сервером Telegram
    python3 scripts/live-app.py target/live-app --chats --chip  # те саме зі справжнім TPM
    python3 scripts/live-app.py target/live-app --notes    # сповіщення зі справжнім dunst
    python3 scripts/live-app.py target/live-app --accounts # кілька акаунтів, резервний і примус
    python3 scripts/live-app.py target/live-app --design   # дизайн із буфера: приклад, проба, скидання
    python3 scripts/live-app.py target/live-app --calls    # дзвінок зі справжнім рушієм з обох боків
    python3 scripts/live-app.py target/live-app --media    # стікери, альбом, голосові; потрібні ffmpeg і PipeWire
    python3 scripts/live-app.py target/live-app --films    # GIF, відео, кружечок, одноразове відео; те саме
    python3 scripts/live-app.py target/live-app --acts     # цитата мишею, вибір, пересилання, звук, видалення
    python3 scripts/live-app.py target/live-app --bots     # кнопки, inline, картка й карта, коментарі, запрошення
    python3 scripts/live-app.py target/live-app --focus    # затиснуте мишею повідомлення: реакція, меню, Esc
    python3 scripts/live-app.py target/live-app --panel    # стікери, буфер, перетягування, перегляд; те саме й GTK 3
    python3 scripts/live-app.py target/live-app --looks    # «у мережі», тема, шпалери, риска, видалене

Спершу зібрати: `cargo build -p kg-core --features dev` і `flutter build linux --debug` у `app/`, а
для релізу — `cargo build --release -p kg-core` і `flutter build linux --release`. Релізне ядро
пам'яті не показує нікому, тож там перевіряється лише шлях екранів і файли. Справжній чип воно бере
саме: сховище там без прив'язки, а місце ключів секретних чатів скрипт наприкінці звільняє.
`--chip` займає місця в чипі цього комп'ютера й наприкінці звільняє саме їх: місця там буває на одне
сховище, тож зі справжнім сховищем поруч ключ не запускай. Потрібні `tpm2-tools` і група `tss`.
Знімки вікна лишаються в каталозі з аргументу: подивитись очима. Каталог — на диску, не на `tmpfs`.

Усе йде у вкладеному Hyprland на прихованому робочому столі, з власним віртуальним екраном: вікно
не забирає фокуса, а знімок не бачить чужих вікон. У сесії власника так робити не можна: він міг
перемкнути стіл, і на знімку опинилось би не те.
"""
import argparse
import concurrent.futures
import gzip
import json
import os
import pathlib
import queue
import re
import shutil
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
BUNDLES = ROOT / "app/build/linux/x64"
CLASS = "io.github.lordenko.kilogram"
# Лише цифри: від розкладки вони не залежать.
PASSWORD = "739104826517"
DURESS = "840251739604"
NOTE = "58203917465029"
# Лише всередині одноразового фото.
ONCE = "71940385526174"
# Закріплений канал і чат, який Telegram позначив шахрайським.
NEWS = -1_000_000_000_004
LIAR = -1_000_000_000_003
# Бот і канал, у який лише запрошують.
BOT = 900
FAR = -1_000_000_000_060
# Група з темами.
CLUB = -1_000_000_000_050
# Код кнопки з `linux/input-event-codes.h`.
RIGHT_BUTTON = 273
KEYS = {d: 10 + (int(d) - 1) % 10 for d in "0123456789"} | {
    "enter": 36, "tab": 23, "space": 65, "up": 111, "down": 116, "left": 113, "right": 114, "menu": 135, "esc": 9,
    "c": 54, "d": 40, "v": 55, "pageup": 112, "pagedown": 117,
    # Ім'я inline-бота: «@» і «_» — із Shift.
    "b": 56, "i": 31, "l": 46, "n": 57, "o": 32, "t": 28, "_": 20}
# Елементи екрана сесії за Tab: фокус одразу в полі телефону, далі — кнопки QR-коду, проксі,
# блокування, безпеки й нотатка. Кнопка «Далі» з порожнім номером вимкнена, тож фокус її минає.
LOCK, SECURITY, NOTE_FIELD = 3, 4, 5
# За цією позначкою менеджери буфера не пишуть скопійоване в історію.
SECRET_HINT = "x-kde-passwordManagerHint"
# Скільки поспіль байтів мітки вважати витоком.
MARKS = [NOTE.encode(), PASSWORD.encode(), NOTE.encode("utf-16-le"), PASSWORD.encode("utf-16-le")]


NESTED = """
hl.config({
  misc = { disable_hyprland_logo = true, disable_splash_rendering = true, disable_watchdog_warning = true },
  ecosystem = { no_update_news = true, no_donation_nag = true },
  xwayland = { enabled = false },
  animations = { enabled = false },
})
"""


def hypr(*args, instance=None):
    where = ["-i", instance] if instance else []
    return subprocess.run(["hyprctl", *where, *args], capture_output=True, text=True, check=True).stdout


def dispatch(call, instance=None):
    """`hyprctl` виходить із нулем і тоді, коли команди не зрозумів чи не виконав."""
    said = hypr("dispatch", f"hl.dsp.{call}", instance=instance).strip()
    assert said == "ok", f"{call}: {said}"


class Desktop:
    """Вкладений композитор. Змінні HYPRLAND_NO_* — щоб він не перезаписав середовища сесії."""

    def __init__(self, base):
        self.base = base
        config, start, log = base / "hypr.lua", base / "hypr.sh", base / "hypr.log"
        config.write_text(NESTED)
        start.write_text("#!/bin/sh\nunset HYPRLAND_INSTANCE_SIGNATURE DISPLAY\n"
                         "export HYPRLAND_NO_SD_VARS=1 HYPRLAND_NO_SD_NOTIFY=1 "
                         "HYPRLAND_NO_CRASHREPORTER=1 HYPRLAND_NO_RT=1\n"
                         f"exec Hyprland -c '{config}' > '{log}' 2>&1\n")
        start.chmod(0o755)
        dispatch(f"exec_cmd('{start}', {{ workspace = 'special:kilogram silent' }})")

        def started():
            # За конфігом, а не «новий у списку»: поруч може стартувати ще одна перевірка.
            for i in json.loads(hypr("-j", "instances")):
                command = pathlib.Path(f"/proc/{i['pid']}/cmdline")
                if command.exists() and os.fsencode(config) in command.read_bytes().split(b"\0"):
                    return i
        found = wait("вкладений Hyprland", started)
        self.instance, self.pid, self.display = found["instance"], found["pid"], found["wl_socket"]
        self.pointer = None
        time.sleep(1)
        try:
            # Кадри прихованого вікна зупиняє зовнішній композитор, а віртуальний екран малює сам.
            self.hypr("output", "create", "headless", "kilogram")
            self.dispatch("focus({ monitor = 'kilogram' })")
        except BaseException:
            # `stop` ще нікому викликати: композитор лишився б у сесії власника.
            self.stop()
            raise

    def hypr(self, *args):
        return hypr(*args, instance=self.instance)

    def dispatch(self, call):
        dispatch(call, instance=self.instance)

    @property
    def mouse(self):
        self.pointer = self.pointer or Mouse(self)
        return self.pointer

    def lock_screen(self):
        """Блокує екран лише цього композитора.

        PAM вимкнено: перерваний запит пароля `pam_faillock` рахує як невдалу спробу, а три такі
        замикають обліковий запис власника (`AUDIT.md` W11). Другий спосіб входу, відбиток, мусить
        бути ввімкнений, але системної шини `hyprlock` не дано: вона спільна із сесією власника.
        """
        config = self.base / "hyprlock.conf"
        config.write_text("auth {\n  pam {\n    enabled = false\n  }\n  fingerprint {\n    enabled = true\n  }\n}\n"
                          "background {\n  monitor =\n  color = rgb(202020)\n}\n")
        env = os.environ | {"WAYLAND_DISPLAY": self.display,
                            "DBUS_SYSTEM_BUS_ADDRESS": "unix:path=/nonexistent"}
        env.pop("HYPRLAND_INSTANCE_SIGNATURE", None)
        log = open(self.base / "hyprlock.log", "wb")
        return subprocess.Popen(["hyprlock", "-c", config, "--immediate-render", "--no-fade-in"],
                                env=env, stdin=subprocess.DEVNULL, stdout=log, stderr=log)

    def pasted(self, *args):
        """Що в буфері обміну цього композитора; порожньо — нічого."""
        env = os.environ | {"WAYLAND_DISPLAY": self.display}
        return subprocess.run(["wl-paste", *args], env=env, capture_output=True, text=True, timeout=5).stdout

    def copy(self, text):
        """Кладе текст у буфер обміну цього композитора."""
        subprocess.run(["wl-copy"], input=text, text=True, check=True, timeout=5,
                       env=os.environ | {"WAYLAND_DISPLAY": self.display})

    def copy_file(self, path, kind):
        """Кладе в буфер обміну байти файла під видом `kind`."""
        with open(path, "rb") as data:
            subprocess.run(["wl-copy", "--type", kind], stdin=data, check=True, timeout=5,
                           env=os.environ | {"WAYLAND_DISPLAY": self.display})

    def stop(self):
        os.kill(self.pid, signal.SIGTERM)


class Mouse:
    """Миша вкладеного композитора: `zwlr_virtual_pointer_v1` без бібліотек. Перетягування інакше не
    почати: композитор дає його лише тому, хто тримає натиснуту кнопку. Місця — у точках знімка."""

    MANAGER = "zwlr_virtual_pointer_manager_v1"

    def __init__(self, desktop):
        self.desktop = desktop
        monitor = next(m for m in json.loads(desktop.hypr("-j", "monitors")) if m["name"] == "kilogram")
        self.left, self.top, self.scale = monitor["x"], monitor["y"], monitor["scale"]
        self.socket = socket.socket(socket.AF_UNIX)
        self.socket.connect(f"{os.environ['XDG_RUNTIME_DIR']}/{desktop.display}")
        # Реєстр — об'єкт 2, кінець переліку — 3.
        self.send(1, 1, struct.pack("I", 2))
        self.send(1, 0, struct.pack("I", 3))
        name = self.find()
        text = self.MANAGER.encode() + b"\0"
        text += b"\0" * (-len(text) % 4)
        self.send(2, 0, struct.pack("II", name, len(self.MANAGER) + 1) + text + struct.pack("II", 1, 4))
        self.send(4, 0, struct.pack("II", 0, 5))

    def send(self, to, what, body=b""):
        self.socket.sendall(struct.pack("II", to, (8 + len(body)) << 16 | what) + body)

    def find(self):
        data, found = b"", None
        while True:
            data += self.socket.recv(65536)
            while len(data) >= 8:
                who, head = struct.unpack_from("II", data)
                if len(data) < head >> 16:
                    break
                body, data = data[8:head >> 16], data[head >> 16:]
                if who == 3:
                    assert found is not None, "композитор не дає віртуальної миші"
                    return found
                if who == 2 and head & 0xFFFF == 0:
                    name, length = struct.unpack_from("II", body)
                    if body[8:7 + length].decode() == self.MANAGER:
                        found = name

    def now(self):
        return int(time.monotonic() * 1000) & 0xFFFFFFFF

    def to(self, x, y):
        """Кроками: перетягування й наведення бачать лише рух."""
        x, y, steps = self.left + x / self.scale, self.top + y / self.scale, 8
        for n in range(1, steps + 1):
            at = json.loads(self.desktop.hypr("-j", "cursorpos"))
            left = steps + 1 - n
            dx, dy = (x - at["x"]) / left, (y - at["y"]) / left
            self.send(5, 0, struct.pack("Iii", self.now(), int(dx * 256), int(dy * 256)))
            self.send(5, 4)
            time.sleep(0.03)

    def button(self, down, code=0x110):
        self.send(5, 2, struct.pack("III", self.now(), code, int(down)))
        self.send(5, 4)
        time.sleep(0.06)

    def click(self, x, y, times=1):
        self.to(x, y)
        for _ in range(times):
            self.button(True)
            self.button(False)
        pause(0.5)

    def drag(self, one, two):
        self.to(*one)
        self.button(True)
        self.to(*two)
        pause(0.5)

    def drop(self):
        self.button(False)


def pause(seconds):
    """Чекає довше, коли комп'ютер зайнятий сусідніми збірками: кадр і фокус тоді теж спізнюються."""
    time.sleep(seconds * min(max(os.getloadavg()[0] / os.cpu_count(), 1), 3))


def wait(what, probe, seconds=15.0):
    end = time.monotonic() + seconds * 2
    while time.monotonic() < end:
        if found := probe():
            return found
        time.sleep(0.05)
    sys.exit(f"НЕ ДОЧЕКАВСЯ: {what}")


class App:
    def __init__(self, shots, desktop, release, **more):
        self.shots, self.desktop = shots, desktop
        env = {k: os.environ[k] for k in ("HOME", "PATH", "LANG", "XDG_RUNTIME_DIR",
               "DBUS_SESSION_BUS_ADDRESS") if k in os.environ}
        # Показати вікно ядро просить вкладений композитор, а сповіщень людині не шле: шини немає.
        env |= {"WAYLAND_DISPLAY": desktop.display, "XDG_DATA_HOME": str(shots / "data"),
                "HYPRLAND_INSTANCE_SIGNATURE": desktop.instance,
                "KG_DEV_SESSION_BUS": str(shots / "no-session-bus")}
        core = ROOT / "target/debug/kilogram"
        if release:
            # Як у пакеті: UI — у каталозі `ui` поруч із ядром.
            core = shots / "app/kilogram"
            if not core.exists():
                shutil.copytree(BUNDLES / "release/bundle", core.parent / "ui")
                shutil.copy(ROOT / "target/release/kilogram", core)
                # І так само нечитабельні: у пакеті власник — root, а людині лишається виконання
                # (`AUDIT.md` D30).
                for program in (core, core.parent / "ui/kilogram-ui"):
                    program.chmod(0o111)
        else:
            env |= {"KG_DEV_DUMPABLE": "1", "KG_DEV_FAST": "1",
                    "KG_DEV_UI": str(BUNDLES / "debug/bundle/kilogram-ui")}
        log = open(shots / "log.txt", "ab")
        self.program, self.env = core, env | more
        self.core = subprocess.Popen([core], env=self.env, stdin=subprocess.DEVNULL, stdout=log, stderr=log)
        self.window = self.ui = None

    def painter(self):
        """pid процесу, який зараз малює у вікні; `None` — ніхто."""
        for stat in pathlib.Path("/proc").glob("[0-9]*/stat"):
            try:
                pid, rest = stat.read_text().split(" (", 1)
            except OSError:
                continue
            name, rest = rest.rsplit(")", 1)
            state, parent = rest.split()[:2]
            if name == "kilogram-ui" and state != "Z" and int(parent) == self.core.pid:
                return int(pid)
        return None

    def next_screen(self, seconds=15.0):
        """Новий екран — новий процес у тому самому вікні: старий екран блокування не переживає."""
        old = self.ui

        def fresh():
            pid = self.painter()
            return pid if pid != old else None
        self.ui = wait("новий екран", fresh, seconds)
        if old is not None:
            wait("смерть старого UI", lambda: not pathlib.Path(f"/proc/{old}").exists(), 5)

        def probe():
            for c in json.loads(self.desktop.hypr("-j", "clients")):
                if c["class"] == CLASS:
                    return c
        window = wait("вікно", probe, seconds)
        assert not window["xwayland"], "вікно через XWayland"
        same = self.window is None or (window["address"], window["pid"]) == (self.window["address"], self.window["pid"])
        assert same, "вікно відкрилось заново"
        self.window = window
        # Вікно те саме, тож доки новий процес малює, на екрані порожнє тло або кадр попереднього:
        # перше, що змінилось, — уже від нового. Швидкий міг намалювати й раніше, ніж ми подивились:
        # тоді блимає курсор у полі. Вікно на іншому столі не малюється зовсім.
        here = json.loads(self.desktop.hypr("-j", "activeworkspace")).get("name")
        if old is not None and window["workspace"]["name"] == here:
            before = self.picture()

            def drawn():
                now = self.picture()
                return len(set(now)) > 1 and now != before
            wait("перший кадр", drawn, seconds)
        # І фокус поля: раніша клавіша губиться.
        pause(1.5 if old else 7)

    def picture(self):
        """Точки лівої частини вікна: вказівник стоїть посередині. Порожнє вікно — один колір."""
        (x, y), (width, height) = self.window["at"], self.window["size"]
        env = os.environ | {"WAYLAND_DISPLAY": self.desktop.display}
        ppm = subprocess.run(["grim", "-s", "1", "-t", "ppm", "-g", f"{x},{y} {width * 9 // 20}x{height}", "-"],
                             capture_output=True, check=True, env=env).stdout
        pixels = ppm.split(b"\n", 3)[3]
        return [pixels[i:i + 3] for i in range(0, len(pixels), 3)]

    def keys(self, *keys, mods=""):
        for key in keys:
            self.desktop.dispatch(f"send_shortcut({{ mods = '{mods}', key = 'code:{KEYS[key]}', "
                                  f"window = 'address:{self.window['address']}' }})")
            time.sleep(0.03)

    def focus(self, *tabs, mods=""):
        """Веде фокус і чекає на нього: він наздоганяє клавіші лише з кадром, і раніший пробіл
        влучив би в попередній елемент. Так само й набране: останній знак дійде до поля пізніше за
        клавішу, що забирає з нього фокус."""
        pause(0.2)
        self.keys(*tabs, mods=mods)
        pause(0.3)

    def point(self, x, y):
        """Веде вказівник: від лівого верхнього кута вікна, у логічних пікселях."""
        mouse, (left, top) = self.desktop.mouse, self.window["at"]
        mouse.to((left + x - mouse.left) * mouse.scale, (top + y - mouse.top) * mouse.scale)

    def click(self, x, y, code=272):
        self.point(x, y)
        self.desktop.mouse.button(True, code)
        self.desktop.mouse.button(False, code)
        pause(0.4)

    def choose(self, x, y, item):
        """Меню правою кнопкою і пункт у ньому, від нуля: меню відкривається під вказівником."""
        self.click(x, y, RIGHT_BUTTON)
        self.click(x + 60, y + 18 + 24 * item)

    def drag(self, start, end):
        """Веде з натиснутою кнопкою."""
        self.point(*start)
        self.desktop.mouse.button(True)
        self.point(*end)
        self.desktop.mouse.button(False)
        pause(0.4)

    def hold(self, x, y):
        """Затискає й тримає на місці, поки повідомлення не підніметься."""
        self.point(x, y)
        self.desktop.mouse.button(True)
        pause(1)
        self.desktop.mouse.button(False)
        pause(0.4)

    def crisp(self, left, top, right, bottom):
        """Наскільки чітка частина вікна, у логічних пікселях від його кута: скільки в ній різких меж."""
        width, pixels = self.screen()
        mouse, (x, y) = self.desktop.mouse, self.window["at"]
        left, right = (int((x - mouse.left + at) * mouse.scale) for at in (left, right))
        top, bottom = (int((y - mouse.top + at) * mouse.scale) for at in (top, bottom))
        rows = (pixels[(row * width + left) * 3 + 1:(row * width + right) * 3 + 1:3] for row in range(top, bottom))
        return sum(abs(one - two) > 40 for row in rows for one, two in zip(row, row[1:]))

    def unlock(self):
        self.keys(*PASSWORD, "enter")
        self.next_screen()

    def shot(self, name):
        time.sleep(0.4)
        env = os.environ | {"WAYLAND_DISPLAY": self.desktop.display}
        subprocess.run(["grim", "-o", "kilogram", self.shots / f"{name}.png"], check=True, env=env)

    def screen(self):
        """Ширина екрана й пікселі, по три байти."""
        env = os.environ | {"WAYLAND_DISPLAY": self.desktop.display}
        ppm = subprocess.run(["grim", "-t", "ppm", "-o", "kilogram", "-"], capture_output=True, check=True,
                             env=env).stdout
        _, size, _, pixels = ppm.split(b"\n", 3)
        return int(size.split()[0]), pixels

    def history(self):
        """Рядки пікселів самої історії: без списку, шапки й поля вводу (масштаб — 2)."""
        width, pixels = self.screen()
        row = width * 3
        return [pixels[at + row // 2:at + row] for at in range(160 * row, len(pixels) - 150 * row, row)]

    def lines(self):
        """Те саме, але лише де в рядку чорнило: шпалера стоїть, коли текст гортають. Стовпці — праворуч
        від вказівника миші й ліворуч від кнопки «вниз»."""
        ink = bytes(by < 90 for by in range(256))
        return [row[420:2370][1::3].translate(ink) for row in self.history()]

    def share(self, *colors):
        """Яка частка вікна точно одного з кольорів `#rrggbb`."""
        _, pixels = self.screen()
        wanted = {bytes.fromhex(color[1:]) for color in colors}
        count = sum(pixels[i:i + 3] in wanted for i in range(0, len(pixels), 3))
        return count / (len(pixels) // 3)

    def leaks(self, pid=None, marks=MARKS):
        """Де в пам'яті ядра й тримача вікна лишились мітки: через тримача йшло все набране, а
        блокування він переживає. Арени `memfd_secret` не прочитає й предок."""
        if pid is None:
            holder = self.leaks(self.window["pid"], marks) if self.window else []
            return self.leaks(self.core.pid, marks) + [f"тримач вікна: {place}" for place in holder]
        found = []
        with open(f"/proc/{pid}/mem", "rb", buffering=0) as mem:
            for line in open(f"/proc/{pid}/maps"):
                a, b, perms = re.match(r"(\w+)-(\w+) (\S+)", line).groups()
                if not perms.startswith("r"):
                    continue
                at, end, data = int(a, 16), int(b, 16), bytearray()
                while at < end:
                    try:
                        part = os.pread(mem.fileno(), min(end - at, 1 << 26), at)
                    except (OSError, OverflowError):
                        part = b""
                    # Недоступну сторінку минаємо: захисна сторінка стека лежить у тій самій ділянці
                    # (`AUDIT.md` W261).
                    data += part
                    at += len(part) or 4096
                found += [line.split()[-1] for m in marks if m in data]
        return found


class Server:
    """Підставний Telegram: `crates/kg-core/src/bin/fake_telegram`."""

    def __init__(self, log, calls=False):
        program, env = [ROOT / "target/debug/kilogram-fake-telegram"], None
        if calls:
            # Той самий сервер, а перед ним — співрозмовник із власним рушієм.
            built = subprocess.run(["cargo", "test", "-p", "kg-core", "--features", "dev,engine", "--test", "calls",
                                    "--no-run"], cwd=ROOT, capture_output=True, text=True, check=True).stderr
            program = [ROOT / re.search(r"Executable .*\((.+)\)", built)[1]]
            env = os.environ | {"KG_LIVE_ONLY": "table"}
        self.process = subprocess.Popen(program, text=True, env=env, cwd=ROOT / "crates/kg-core",
                                        stdin=subprocess.PIPE, stdout=subprocess.PIPE, bufsize=1)
        self.lines = queue.Queue()
        threading.Thread(target=self.listen, args=(log,), daemon=True).start()
        self.port = self.expect("port ")

    def listen(self, log):
        with open(log, "w", buffering=1) as log:
            for line in self.process.stdout:
                self.lines.put(line.rstrip("\n"))
                print(f"{time.strftime('%X')} {line[:200].rstrip()}", file=log)

    def say(self, line):
        print(line, file=self.process.stdin, flush=True)

    def expect(self, start, seconds=15.0):
        end = time.monotonic() + seconds
        while (left := end - time.monotonic()) > 0:
            try:
                line = self.lines.get(timeout=left)
            except queue.Empty:
                break
            if line.startswith(start):
                return line.removeprefix(start)
        sys.exit(f"НЕ ДОЧЕКАВСЯ від сервера: {start}")

    def said(self, start):
        """Що вже сказано й не прочитано."""
        lines = [self.lines.get() for _ in range(self.lines.qsize())]
        return [line for line in lines if line.startswith(start)]


class Notices:
    """Справжній `dunst` вкладеного композитора на власній шині: у сесії власника — чужі сповіщення."""

    def __init__(self, desktop):
        self.base = pathlib.Path(tempfile.mkdtemp(prefix="kg-bus-", dir=os.environ["XDG_RUNTIME_DIR"]))
        self.socket = self.base / "bus"
        config, log = self.base / "dunstrc", open(desktop.base / "dunst.txt", "wb")
        config.write_text("[global]\n    monitor = 0\n    history_length = 20\n")
        self.env = os.environ | {"DBUS_SESSION_BUS_ADDRESS": f"unix:path={self.socket}",
                                 "WAYLAND_DISPLAY": desktop.display}
        for name in ("DISPLAY", "HYPRLAND_INSTANCE_SIGNATURE"):
            self.env.pop(name, None)

        def start(*command):
            return subprocess.Popen(command, env=self.env, stdin=subprocess.DEVNULL, stdout=log, stderr=log)
        self.processes = [start("dbus-daemon", "--session", "--nofork", "--nopidfile",
                                f"--address=unix:path={self.socket}")]
        wait("шина", self.socket.exists)
        self.processes.append(start("dunst", "-config", config))
        wait("dunst", lambda: self.ctl("count", "displayed") == "0")

    def ctl(self, *args):
        return subprocess.run(["dunstctl", *args], env=self.env, capture_output=True, text=True).stdout.strip()

    def shown(self, what):
        wait(what, lambda: self.ctl("count", "displayed") == "1")

    def gone(self, what):
        """Зникло і з екрана, і з історії: її `dunst` покаже кожному, хто сяде за комп'ютер."""
        wait(what, lambda: self.ctl("count", "displayed") == "0" and self.ctl("count", "history") == "0")

    def stop(self):
        for process in reversed(self.processes):
            process.terminate()
            process.wait(5)
        shutil.rmtree(self.base, ignore_errors=True)


class Room:
    """Місця сховища в чипі: де саме — каже сіль заголовка (`kg-platform-linux/src/tpm.rs` — ключі
    секретних чатів, `tpm/key.rs` — ключ самого сховища)."""

    def __init__(self, header):
        salt = header.read_bytes()[16:48]
        self.places = {name: 0x0180_0000 | int.from_bytes(salt[at:at + 4]) & 0x003F_FFFF
                       for name, at in (("секретні чати", 0), ("сховище", 4))}

    def taken(self):
        listed = subprocess.run(["tpm2_getcap", "handles-nv-index"], capture_output=True, text=True, check=True)
        now = [int(line.split()[-1], 16) for line in listed.stdout.splitlines()]
        return [name for name, index in self.places.items() if index in now]

    def free(self):
        for name in self.taken():
            subprocess.run(["tpm2_nvundefine", "-C", "o", f"0x{self.places[name]:X}"], check=True, capture_output=True)
        assert not self.taken(), "місце в чипі лишилось зайнятим"


def enter(app, server, row=1, chat=5):
    """Вхід, список і чат — без іншого слова з Олею: він у рядку [row], перший — закріплений канал."""
    app.keys(*"380000000000", "enter")
    pause(1.5)
    app.shot("c1-code")
    app.keys(*"12345", "enter")
    server.expect("log-in")
    server.expect("asked dialogs Some(1)")
    # Список ще має дійти до вікна: клавіша, що випередила його, не вибере нічого. Поки його немає,
    # на екрані біжить смужка; скільки це триває, залежить від сусідніх збірок.
    pause(1.5)
    wait("список чатів", lambda: not moving(app, "c2-list"))
    app.focus(*["down"] * row)
    app.keys("enter")
    server.expect(f"asked history {chat} ")
    app.shot("c3-chat")


def log_in(app, server, account):
    """Вхід в один із трьох акаунтів підставного сервера: котрий, каже остання цифра."""
    app.keys(*f"38000000000{account}")
    app.focus()
    app.keys("enter")
    pause(1.5)
    app.keys(*"12345")
    app.focus()
    app.keys("enter")
    server.expect("log-in")
    server.expect("asked dialogs Some(1)")
    pause(1.5)


def menu_row(page):
    """Котрий рядок головного меню веде на `page`. Порядок — зі списку екранів: лічений тут руками
    відкривав би сусідній екран після кожного нового пункту."""
    source = pathlib.Path(__file__).parent.parent.joinpath("app/lib/src/screens/pages.dart").read_text()
    rows = source.split("appPages = <AppPage>[\n", 1)[1].split("\n];", 1)[0]
    rows = re.split(r"^  (?=\w*Page\b)", rows, flags=re.M)[1:]
    return next(place for place, row in enumerate(rows) if re.search(rf"\b{page}\b", row))


def page(app, place):
    """Рядок головного меню від списку чатів: нагадування про хмарний пароль, замок, пошук, меню."""
    app.focus("tab", "tab", "tab", "tab", mods="SHIFT")
    app.keys("enter")
    pause(1)
    for _ in range(place):
        app.focus("tab")
    app.keys("enter")
    pause(1)


def accounts(app, server, report):
    """Два акаунти, резервний, пароль-примус — і від решти не лишилось нічого."""
    def security(place):
        """Рядок екрана безпеки. Екран довгий, і збірка розробника малює його довше за решту:
        клавіша, що випередила перший кадр, губиться."""
        page(app, menu_row("securityPage"))
        pause(2)
        for _ in range(place):
            app.focus("tab")
        app.keys("enter")
        pause(1)

    def account():
        page(app, 0)

    log_in(app, server, 0)
    account()
    # Вийти, додати.
    app.focus("tab", "tab")
    app.keys("enter")
    pause(1)
    log_in(app, server, 1)
    long = " ".join([NOTE] * 250)
    for _ in range(8):
        server.say(f"say 5 {long}")
    server.say("say 5 Поки ви в іншому акаунті")
    pause(1)
    app.shot("a1-badge")
    # Резервний — з екрана безпеки основного профілю; кожна дія з паролем міняє вікно.
    security(2)
    app.keys(*PASSWORD)
    app.focus()
    app.keys("enter")
    app.next_screen()
    app.shot("a2-reserve")
    log_in(app, server, 2)
    security(3)
    app.keys(*PASSWORD)
    for _ in range(2):
        app.focus("tab")
        app.keys(*DURESS)
    app.focus()
    app.shot("a3-duress")
    app.keys("enter")
    app.next_screen()
    app.shot("a4-done")
    # Відповідь, а тоді й сам екран безпеки.
    app.focus("tab")
    app.keys("enter")
    pause(1)
    app.focus("tab", mods="SHIFT")
    app.keys("enter")
    pause(1)
    # Вікно свіже, і списку в ньому ще не торкались: фокус спершу треба туди поставити.
    app.focus("tab", mods="SHIFT")
    account()
    app.shot("a5-accounts")
    # Вийти, перший у списку.
    app.focus("tab", "tab")
    app.keys("enter")
    pause(1.5)
    app.focus("down")
    app.keys("enter")
    pause(1.5)
    app.shot("a6-back")
    assert app.leaks(), "пошук не бачить повідомлення в пам'яті ядра, поки воно на екрані"
    marks = [*MARKS, DURESS.encode(), DURESS.encode("utf-16-le")]
    subprocess.run([app.program, "--panic"], env=app.env, check=True)
    app.next_screen()
    report("ядро після блокування", app.leaks(marks=marks))
    app.keys(*DURESS, "enter")
    app.next_screen()
    pause(1.5)
    app.shot("a7-after")
    account()
    app.shot("a8-alone")
    report("ядро після примусу", app.leaks(marks=marks))


def chats(app, desktop, server, report):
    """Надсилання, копіювання й блокування — очима людини."""
    server.say(f"scam {LIAR}")
    server.say(f"forum {CLUB} Гурток")
    server.say(f"topic {CLUB} Книжки")
    books = server.expect(f"topic {CLUB} ")
    faces(app, server, 5, CLUB)
    # Щойно створена тема — остання подія, тож група стоїть над Олею, доки та не напише.
    enter(app, server, row=2)
    app.keys(*NOTE, "enter")
    assert server.expect("sent 5 ").endswith(f" {NOTE}"), "надіслано не те"
    # Довга мітка: коротку в пам'яті стер би й сам `free` (`AUDIT.md` W8).
    for _ in range(8):
        server.say(f"say 5 {' '.join([NOTE] * 250)}")
    server.say("say 5 Дякую!")
    # Поки не прочитано, у шлях фокуса потрапляє ще й кнопка «вниз»: чекаємо на саму подію.
    while int(server.expect("read 5 ")) < 709:
        pass
    time.sleep(1)
    app.shot("c4-sent")
    assert app.leaks(), "пошук не бачить повідомлення в пам'яті ядра, поки воно на екрані"
    # З поля повз кнопку вкладення — до історії, на своє повідомлення; меню — з клавіатури.
    app.focus("tab", "tab", mods="SHIFT")
    app.focus("up", "up")
    app.keys("menu")
    app.shot("c5-menu")
    app.focus("down")
    app.keys("enter")
    time.sleep(0.5)
    kinds = desktop.pasted("--list-types").split()
    assert NOTE in desktop.pasted("--no-newline"), "у буфері не те, що скопійовано"
    assert desktop.pasted("--no-newline", "--type", SECRET_HINT) == "secret", f"буфер без позначки: {kinds}"
    print("буфер: з позначкою для менеджерів")
    pictures(app, server, report)
    # Незакінчене в полі теж не мусить пережити блокування.
    app.focus("tab", "tab")
    app.keys(*NOTE)
    app.shot("c6-typed")
    subprocess.run([app.program, "--panic"], env=app.env, check=True)
    app.next_screen()
    app.shot("c7-locked")
    report("ядро після блокування", app.leaks())
    report("буфер після блокування", [kind for kind in [desktop.pasted("--no-newline")] if NOTE in kind])
    # Заблоковане ядро лишається на зв'язку: надійшле тим часом у ньому не осідає.
    server.say(f"say 5 {' '.join([NOTE] * 250)}")
    server.say("say 5 Поки ви спали")
    time.sleep(1)
    report("ядро, поки заблоковане отримує", app.leaks())
    server.said("")
    app.unlock()
    app.shot("c8-unlocked")
    app.focus("down")
    app.keys("enter")
    time.sleep(1)
    app.shot("c9-again")
    asked = server.said("gave-face")
    assert not asked, f"аватари після пароля завантажено знову: {asked}"
    print("аватари після пароля: зі сховища")
    returned(app)
    secret(app, server, report)
    talks(app, server, report, books)
    duties(app, server, report)
    resumed(app, desktop, report)


def looks(app, server, report):
    """Вигляд і рух: хто в мережі, згадка й реакція, тема й шпалери, риска, видалене (§1.20)."""
    wall = app.shots / "wall.jpg"
    subprocess.run(["magick", "-size", "1200x900", "plasma:navy-orange", wall], check=True)
    subprocess.run(["magick", wall, "-resize", "40x30", f"{wall}.x"], check=False, capture_output=True)
    faces(app, server, 5, 7)
    server.say("online 5 900")
    server.say(f"crowd {CLUB} 7")
    server.say(f"wallpaper 0 1200x900 {wall}")
    enter(app, server)
    pause(1)
    app.shot("l1-online")
    plain = app.history()

    def changed(what, before, least=0.3):
        now = app.history()
        share = sum(a != b for a, b in zip(before, now, strict=True)) / len(before)
        assert share > least, f"{what}: змінилось лише {share:.0%} рядків пікселів"
        return now
    server.say("worn 5 🎄")
    pause(1)
    app.shot("l2-theme")
    themed = changed("тема чату", plain)
    server.say("hung 5 1000")
    pause(1.5)
    app.shot("l3-wallpaper")
    changed("шпалери", themed)
    # Видалене розсипається, а за секунду на екрані те саме, що й до нього.
    before = app.history()
    server.say("say 5 Мене зараз не стане")
    gone = server.expect("said 5 ")
    pause(1)
    changed("нове повідомлення", before, 0.05)
    server.say(f"remove 5 {gone}")
    app.shot("l4-dust")
    pause(1)
    app.shot("l5-gone")
    other = sum(a != b for a, b in zip(before, app.history(), strict=True))
    assert other == 0, f"після видаленого лишився слід: інших рядків пікселів — {other}"
    print("видалене: сліду на екрані немає")
    # До каналу, а тим часом Оля пише й згадує. Чат у кінці, тож кнопки «вниз» дорогою до списку немає.
    app.focus(*["tab"] * 7, mods="SHIFT")
    app.focus("up")
    app.keys("enter")
    pause(1)
    server.say("away 5 125")
    for text in ("Ти тут?", "Подивись, коли зможеш"):
        server.say(f"say 5 {text}")
    server.say("mention 5 І ти, @you")
    pause(1)
    app.shot("l6-stirred")
    app.focus("down")
    app.keys("enter")
    pause(1)
    app.shot("l7-line")
    subprocess.run([app.program, "--panic"], env=app.env, check=True)
    app.next_screen()
    app.shot("l8-locked")
    report("ядро після блокування", app.leaks())
    # Паніка блокує суворо, і з закритим вікном вийшло б і ядро: далі перевіряємо те, що лишається.
    app.unlock()
    pause(1)
    app.shot("l9-again")


def returned(app):
    """Чат, у який вернулись, — той самий, що залишили: прогорнутий, до пікселя (`AUDIT.md` U180)."""
    # З поля повз вкладення — до історії, а звідти повз «вниз» і чотири кнопки шапки — до списку.
    app.focus("tab", "tab", mods="SHIFT")
    app.focus("pageup", "pageup")
    app.focus(*["tab"] * 6, mods="SHIFT")
    time.sleep(1)
    app.shot("r1-left")
    before = app.history()
    app.focus("up")
    app.keys("enter")
    time.sleep(1)
    app.shot("r2-other")
    other = sum(a != b for a, b in zip(before, app.history(), strict=True))
    assert other > len(before) // 2, f"інший чат не відкрився: інших рядків пікселів — {other}"
    app.focus("down")
    app.keys("enter")
    time.sleep(1)
    app.shot("r3-back")
    other = sum(a != b for a, b in zip(before, app.history(), strict=True))
    assert other == 0, f"чат вернувся не таким: інших рядків пікселів — {other}"
    print("повернення в чат: той самий кадр")


def apart(one, two, by):
    """Яка частка рядків пікселів інша, коли друге зсунуто вниз на `by`."""
    pairs = list(zip(one[max(-by, 0):], two[max(by, 0):]))
    return sum(a != b for a, b in pairs) / len(pairs)


def resumed(app, desktop, report):
    """Після пароля чат відкривається сам і там, де його прогорнули (F446, F447). Останнім: паніка
    місць не пише, тож доти після кожного пароля стояв список."""
    system_lock(app, desktop)
    app.unlock()
    pause(1)
    # Поле — у чаті, якого ніхто не відкривав: звідти шлях той самий, що й у `returned`.
    app.focus("tab", "tab", mods="SHIFT")
    app.focus("pageup", "pageup")
    pause(1.5)
    before = app.lines()
    # У довгому повідомленні всі рядки однакові, і чуже місце виглядало б своїм: гортаємо до його краю.
    for _ in range(8):
        if min(apart(before, before, by) for by in range(8, 200)) > 0.05:
            break
        app.focus("pageup")
        pause(1.5)
        before = app.lines()
    else:
        sys.exit("місця, яке ні з чим не сплутати, в історії немає")
    app.shot("r4-left")
    system_lock(app, desktop)
    report("ядро після блокування з прогорнутим чатом", app.leaks())
    app.unlock()
    pause(1)
    app.shot("r5-resumed")
    now = app.lines()
    # Місце — у цілих логічних пікселях, а гортає й на частки: рядок пікселів угору чи вниз — воно.
    others = [apart(before, now, by) for by in (-1, 0, 1)]
    assert min(others) < 0.05, f"після пароля чат стоїть не там: інших рядків пікселів — {others}"
    print("після пароля: той самий чат на тому самому місці")


def talks(app, server, report, books):
    """Папки, тема, чернетка, приховане й пошук. Останніми: нові рядки посунули б список решті."""
    server.say(f"folder 2 Робота 5 {CLUB}")
    server.say(f"talk {CLUB} {books} Нова книга")
    subprocess.run([app.program, "--panic"], env=app.env, check=True)
    app.next_screen()
    app.unlock()
    pause(1)
    app.shot("t1-folders")
    # Під закріпленим каналом — група, якій щойно написали; у ній перша — та сама тема.
    app.focus("down")
    app.keys("enter")
    pause(1)
    app.keys("enter")
    pause(1)
    app.keys(*NOTE, "enter")
    server.expect(f"sent {CLUB} ")
    pause(1)
    app.keys(*NOTE)
    assert server.expect(f"draft {CLUB} ") == f"{books} {NOTE}", "чернетка не та"
    app.shot("t2-topic")
    subprocess.run([app.program, "--panic"], env=app.env, check=True)
    app.next_screen()
    report("ядро після блокування з чернеткою", app.leaks())
    app.unlock()
    # Приховане показує лише дотик: на знімку має бути пляма, і крізь неї не видно й емодзі.
    server.say("hidden 5 🎉 Убивця — садівник 🎉")
    pause(1)
    # Зі списку назад: хрестик нагадування про хмарний пароль, замок, поле пошуку.
    app.focus("tab", "tab", "tab", mods="SHIFT")
    app.keys(*NOTE)
    # Без цього фокус міг стояти деінде, і «чисто» після блокування не означало б нічого.
    assert server.expect("asked names ") == NOTE, "шукає не те"
    pause(1.5)
    app.shot("t3-found")
    assert app.leaks(), "пошук не бачить знайденого в пам'яті ядра"
    app.focus("esc")
    # З поля пошуку: замок, хрестик і список; під каналом тепер Оля.
    app.focus("tab", "tab", "tab")
    app.focus("down")
    app.keys("enter")
    pause(1)
    app.shot("t4-hidden")
    subprocess.run([app.program, "--panic"], env=app.env, check=True)
    app.next_screen()
    report("ядро після блокування з пошуком", app.leaks())
    app.unlock()


def duties(app, server, report):
    """Реклама, опитування з реакцією й картка чату."""
    server.say(f"ad {NEWS} https://example.org/ Купіть слона {' '.join([NOTE] * 60)}")
    app.focus("down", "up")
    app.keys("enter")
    # Показано цілою — і це пораховано раз.
    server.expect("ad-seen ")
    pause(1)
    app.shot("d1-ad")
    assert app.leaks(), "пошук не бачить реклами в пам'яті ядра"
    subprocess.run([app.program, "--panic"], env=app.env, check=True)
    app.next_screen()
    report("ядро після блокування з рекламою", app.leaks())
    app.unlock()
    server.say("poll 5 Підете в гори?|так|ні|ще не знаю")
    server.say(f"react 5 {server.expect('said 5 ')} 🔥")
    pause(1)
    app.focus("down")
    app.keys("enter")
    pause(1.5)
    app.shot("d2-poll")
    # З поля повз кнопку вкладення й історію — до меню в шапці; перший пункт — картка.
    app.focus("tab", "tab", "tab", mods="SHIFT")
    app.keys("enter")
    pause(0.4)
    app.focus("down")
    app.keys("enter")
    pause(1)
    app.shot("d3-card")
    app.focus("esc")


def secret(app, server, report):
    """Секретний чат із відкритого звичайного: ключ, листування й листи до заблокованого ядра."""
    def menu(*before):
        """З поля повз [before] й історію — до меню в шапці; перший пункт бере стрілка."""
        app.focus(*before, "tab", "tab", mods="SHIFT")
        app.keys("enter")
        time.sleep(0.4)
        app.focus("down")

    # Чат відкрився на непрочитаному або в кінці — залежно від того, хто встиг. Власне повідомлення
    # завжди веде в кінець, і кнопки «вниз» дорогою до меню немає.
    app.keys(*NOTE, "enter")
    server.expect("sent 5 ")
    time.sleep(2)
    # Дорогою ще кнопка вкладення.
    menu("tab")
    # Перші — картка чату і його вигляд.
    app.focus("down", "down")
    app.shot("s1-menu")
    app.keys("enter")
    time.sleep(0.5)
    app.shot("s2-question")
    # Фокус на «Скасувати»: випадковий Enter нікого не запрошує.
    app.focus("tab")
    app.keys("enter")
    server.expect("secret ")
    time.sleep(1.5)
    app.keys(*NOTE, "enter")
    assert server.expect("heard ") == NOTE, "співрозмовник розшифрував не те"
    long = " ".join([NOTE] * 250)
    server.say(f"whisper {long}")
    server.say("whisper Лише для вас")
    time.sleep(1)
    app.shot("s3-chat")
    assert app.leaks(), "пошук не бачить секретного повідомлення, поки воно на екрані"
    # Одноразове: у сховищі — лише ключ до нього, і відкрити його можна раз.
    once = app.shots / "secret-once.jpg"
    picture(once, "cyan", ONCE)
    server.say(f"whisper-file 30 photo:640x400 {once}")
    time.sleep(1)
    app.shot("s6-once")
    # З поля назад: вкладення, без чипа — ще й кнопка застереження, а за ними історія.
    back = ["tab"] * (2 if "KG_DEV_CHIP" in app.env else 3)
    app.focus(*back, mods="SHIFT")
    app.focus(*["down"] * 4)
    app.keys("menu")
    time.sleep(0.4)
    app.keys("enter")
    # Співрозмовник дізнається, щойно ядро записало, що відкрито.
    assert server.expect("heard-opened ") == "1"
    time.sleep(1)
    app.shot("s7-once-open")
    app.focus("esc")
    time.sleep(1)
    app.shot("s8-once-gone")
    report("ядро після одноразового із секретного чату", app.leaks(marks=[ONCE.encode()]))
    app.focus(*back)
    app.keys(*NOTE, "enter")
    server.expect("heard ")
    time.sleep(1)
    menu(*back[1:])
    app.keys("enter")
    time.sleep(0.5)
    app.shot("s4-key")
    app.focus("esc")
    subprocess.run([app.program, "--panic"], env=app.env, check=True)
    app.next_screen()
    report("ядро після блокування секретного чату", app.leaks())
    server.say(f"whisper {long}")
    server.say("whisper Поки ви спали")
    time.sleep(1)
    report("ядро, поки заблоковане отримує секретне", app.leaks())
    app.unlock()
    app.focus("down")
    app.keys("enter")
    time.sleep(1)
    app.shot("s5-unlocked")


def acts(app, desktop, server, report):
    """Переслати десять у два чати, процитувати виділене мишею, вимкнути, очистити й видалити."""
    for n in range(1, 11):
        server.say(f"say 5 {n}. {NOTE} о шостій біля парку")
    enter(app, server)
    # Чат відкрився на рисці «непрочитані», і десяте не влізло: кругла кнопка веде в кінець.
    app.click(886, 420)
    while int(server.expect("read 5 ")) < 709:
        pass
    pause(1)
    app.shot("a0-chat")
    # Перше повідомлення — через меню «Вибрати», решта — натиском; рядок від рядка — 36 пікселів.
    app.choose(490, 104, 5)
    for n in range(1, 10):
        app.click(490, 104 + 36 * n)
    app.shot("a1-ten")
    app.click(779, 28)
    app.click(160, 118)
    # Дві групи: над списком стоїть смуга пересилання.
    app.click(180, 339)
    app.click(180, 401)
    app.shot("a2-where")
    server.said("")
    app.click(160, 118)
    gone = [server.expect("forwarded 5 ").split() for _ in range(20)]
    for chat in (LIAR, -6):
        ids = [int(id) for id, to, _ in gone if to == f"{chat}/0"]
        assert ids == list(range(700, 710)), f"у чат {chat} переслано не те: {ids}"
    app.shot("a3-forwarded")
    print("десять повідомлень — у двох чатах")
    # «о шостій» у п'ятому повідомленні; зайвий пробіл у цитату не йде.
    app.drag((461.5, 248), (519.5, 248))
    app.shot("a4-words")
    app.keys("c", mods="CTRL")
    time.sleep(0.5)
    copied = desktop.pasted("--no-newline")
    assert copied.strip() == "о шостій", f"у буфері не виділене: {copied!r}"
    app.click(490, 248, RIGHT_BUTTON)
    app.shot("a5-menu")
    app.keys("down", "enter")
    pause(0.5)
    app.keys("1", "enter")
    said = server.expect("quoted ")
    assert said == "5 704 18 о шостій", f"процитовано не те: {said}"
    pause(0.5)
    app.shot("a6-quoted")
    print("виділене скопійовано й процитовано")
    # Після відповіді Оля — другий рядок, під закріпленим.
    app.choose(180, 192, 1)
    app.shot("a7-mute")
    app.click(320, 398)
    assert server.expect("muted ") == f"5 {2**31 - 1}", "вимкнено не те"
    app.choose(180, 192, 5)
    app.shot("a8-clear")
    app.click(496, 309)
    assert server.expect("cleared ") == "5 false", "очищено не те"
    server.expect("asked peek [5]")
    pause(1)
    app.shot("a9-cleared")
    app.choose(180, 192, 6)
    app.shot("b1-delete")
    app.click(496, 309)
    assert server.expect("dropped ") == "5 false", "видалено не те"
    pause(1)
    app.shot("b2-deleted")
    print("чат вимкнено, очищено й видалено")
    for _ in range(8):
        server.say(f"say -6 {' '.join([NOTE] * 250)}")
    pause(1)
    app.click(180, 192)
    pause(1)
    app.drag((461.5, 248), (700, 300))
    app.shot("b3-long")
    assert app.leaks(), "пошук не бачить повідомлення в пам'яті ядра, поки воно на екрані"
    subprocess.run([app.program, "--panic"], env=app.env, check=True)
    app.next_screen()
    app.shot("b4-locked")
    report("ядро після блокування", app.leaks())
    # Паніка блокує суворо, і з закритим вікном вийшло б і ядро: далі перевіряємо те, що лишається.
    app.unlock()


def bots(app, server, report):
    """Кнопка бота, inline-відповідь, картка, карта й контакт; коментарі до допису; вступ за посиланням."""
    cover, map_ = app.shots / "cover.jpg", app.shots / "map.png"
    picture(cover, "orange", NOTE)
    subprocess.run(["magick", "-size", "800x440", "xc:#d8e6c8", "-stroke", "white", "-strokewidth", "14",
                    "-draw", "line 0,300 800,120", "-draw", "line 260,0 420,440", f"PNG24:{map_}"], check=True)
    for line in (f"map {map_}", f"cover 2 640x400 {cover}", f"bot {BOT} clinic_bot Клініка",
                 f"commands {BOT} start=Почати help=Допомога", f"inline-bot {BOT} Кого шукаємо?",
                 f"stranger {FAR} far_news Далекі вісті", f"invitation AbCdEf {FAR}",
                 f"buttons {BOT} Коли прийдете?"):
        server.say(line)
    enter(app, server, chat=BOT)
    pause(1)
    app.shot("b1-buttons")
    app.click(400, 264)
    server.expect(f"pressed {BOT} ")
    pause(0.5)
    app.shot("b2-pressed")
    # Клац по кнопці не забирає фокуса в поля.
    app.keys("7", "enter")
    said = server.expect(f"sent {BOT} ")
    assert said.endswith(" 7"), f"надіслано не те: {said}"
    print("кнопка дійшла до бота, а набирати можна далі")

    # Смужка з відповіддю бота зникає сама, і поле стає на своє місце.
    pause(6)
    app.keys("2", mods="SHIFT")
    app.keys("c", "l", "i", "n", "i", "c")
    app.keys("_", mods="SHIFT")
    app.keys("b", "o", "t", "space")
    pause(1.5)
    app.shot("b3-consent")
    assert not server.said(f"asked inline {BOT}"), "бот отримав набране без згоди"
    app.click(615, 426.5)
    server.expect(f'asked inline {BOT} ""')
    app.keys("4", "2")
    server.expect(f'asked inline {BOT} "42"')
    pause(1)
    app.shot("b4-found")
    app.click(400, 380)
    server.expect(f"handed {BOT} ")
    pause(1)
    app.shot("b5-picked")
    print("inline-бот отримує набране лише після згоди")

    server.say(f"card {BOT} https://example.org/story {' '.join([NOTE] * 8)}")
    pause(2)
    app.shot("b6-card")
    server.say(f"place {BOT} 50.4501 30.5234 Золоті ворота")
    server.expect("asked map ")
    server.say(f"contact {BOT} 0 380501112233 Марія")
    pause(1.5)
    app.shot("b7-place")
    print("картка, карта й контакт — від сервера Telegram")

    server.say(f"discussed {NEWS} {LIAR} Відкрили нову станцію")
    pause(1)
    app.click(130, 130)
    pause(1.5)
    app.shot("b8-post")
    app.click(420, 439)
    server.expect(f"asked discussion {NEWS} ")
    pause(1.5)
    app.keys("8", "enter")
    said = server.expect(f"sent {LIAR} ")
    assert said.endswith(" 8"), f"прокоментовано не те: {said}"
    pause(1)
    app.shot("b9-comments")
    app.click(342, 28)
    pause(1.5)
    app.shot("b10-back")
    print("коментар пішов у групу обговорення")

    server.say("linked 5 https://t.me/+AbCdEf сюди")
    pause(1)
    app.click(130, 192)
    pause(1.5)
    app.click(355, 428)
    server.expect("asked invitation AbCdEf")
    pause(1)
    app.shot("b11-invitation")
    assert not server.said("knocked "), "вступ без згоди"
    app.click(497, 332)
    server.expect(f"joined {FAR}")
    pause(1.5)
    app.shot("b12-joined")
    print("запрошення: спершу картка чату, тоді вступ")

    assert app.leaks(), "пошук не бачить картки в пам'яті ядра"
    subprocess.run([app.program, "--panic"], env=app.env, check=True)
    app.next_screen()
    app.shot("b13-locked")
    report("ядро після блокування", app.leaks())
    app.unlock()


def focused(app, desktop, server, report):
    """Повідомлення у фокусі: чітке воно й розмите решта, реакція, дія з меню, Esc і виділення тексту."""
    for n in range(1, 7):
        server.say(f"say 5 {n}. {NOTE} о шостій біля парку")
    ids = [int(server.expect("said 5 ")) for _ in range(6)]
    enter(app, server)
    server.expect("read 5 ")
    pause(1)
    app.shot("e0-chat")

    def names():
        """Чіткість списку чатів: він розмивається разом з усім вікном."""
        return app.crisp(20, 130, 300, 480)

    # Рядок від рядка — 36 пікселів, останній — на 428.
    clear, words = names(), app.crisp(330, 304, 630, 336)
    app.hold(430, 320)
    app.shot("e1-focus")
    hazed, lifted = names(), app.crisp(330, 200, 630, 232)
    assert hazed < clear / 5, f"вікно не розмите: {hazed} проти {clear}"
    assert lifted > words * 0.9, f"повідомлення не чітке: {lifted} проти {words}"
    # Третя реакція в рядку над повідомленням.
    app.click(442, 165)
    said = server.expect("reacted 5 ")
    assert said == f"{ids[2]} 🔥", f"реакція не там: {said}"
    pause(1)
    app.shot("e2-reacted")
    assert names() > clear * 0.8, "після реакції вікно лишилось розмите"
    print("третє повідомлення чітке, решта розмита; реакція дійшла")
    app.hold(430, 428)
    app.shot("e3-menu")
    # Другий пункт — «Копіювати».
    app.click(430, 280)
    pause(0.5)
    copied = desktop.pasted("--no-newline")
    assert copied == f"6. {NOTE} о шостій біля парку", f"скопійовано не те: {copied!r}"
    print("дія з меню — про затиснуте")
    app.hold(430, 428)
    server.said("")
    server.say("say 5 Прийшло під розмиттям")
    pause(2)
    app.shot("e4-hazed")
    assert not server.said("read 5 "), "розмите прочитано"
    app.focus("esc")
    server.expect("read 5 ")
    app.shot("e5-closed")
    assert names() > clear * 0.8, "після Esc вікно лишилось розмите"
    # Фокус — знову в полі.
    app.keys("7", "enter")
    said = server.expect("sent 5 ")
    assert said.endswith(" 7"), f"надіслано не те: {said}"
    pause(1)
    print("Esc закриває, і лише тоді нове прочитано; друкувати можна одразу")
    app.shot("e6-typed")
    # «о шостій» у шостому повідомленні: над ним уже два нових.
    app.drag((461.5, 356), (519.5, 356))
    app.shot("e7-words")
    app.keys("c", mods="CTRL")
    time.sleep(0.5)
    copied = desktop.pasted("--no-newline")
    assert copied.strip() == "о шостій", f"виділено не те: {copied!r}"
    assert names() > clear * 0.8, "виділення відкрило фокус"
    print("виділення тексту мишею працює")
    server.say(f"say 5 {' '.join([NOTE] * 250)}")
    pause(2)
    app.hold(430, 200)
    app.keys(*["pagedown"] * 5)
    pause(1)
    app.shot("e8-long")
    assert app.leaks(), "пошук не бачить повідомлення в пам'яті ядра, поки воно у фокусі"
    subprocess.run([app.program, "--panic"], env=app.env, check=True)
    app.next_screen()
    app.shot("e9-locked")
    report("ядро після блокування", app.leaks())
    app.unlock()


def design(app, desktop, server, report):
    """Дизайн від «нейронки»: приклад, проба, яку ніхто не підтвердив, лишений — і після блокування."""
    file = json.loads((ROOT / "crates/kg-theme/designs/examples/sand.json").read_text())
    # Мітка — у назві: файл цілим лежить у пам'яті ядра, доки профіль відкрито.
    file["name"] = " ".join([NOTE] * 4)
    backs = [file["tokens"][theme]["window_bg"] for theme in ("light", "dark")]
    app.keys(*"380000000000", "enter")
    pause(1.5)
    app.keys(*"12345", "enter")
    server.expect("asked dialogs Some(1)")
    pause(1.5)

    def shown(name, expected):
        app.shot(name)
        share = app.share(*backs)
        assert (share > 0.1) == expected, f"{name}: кольорів дизайну {share:.0%}"

    def look():
        """«Вигляд» з меню; у ньому три теми, п'ять перемикачів руху, два дизайни й екран блокування,
        далі побажання."""
        app.focus("tab")
        app.keys("enter")
        pause(1)
        app.focus(*["tab"] * menu_row("_look"))
        app.keys("enter")
        pause(1)

    def attempt():
        desktop.copy("Ось ваш дизайн:\n```json\n" + json.dumps(file) + "\n```\nГарного дня!")
        look()
        app.focus(*["tab"] * 14)
        app.keys("enter")
        pause(2)
        app.shot("d2-preview")
        app.focus("tab", "tab")
        app.shot("d3-try")
        app.keys("enter")
        pause(1)
        shown("d4-trial", True)

    shown("d1-standard", False)
    attempt()
    assert app.leaks(), "пошук не бачить дизайну в пам'яті ядра, поки він на пробі"
    time.sleep(15)
    shown("d5-expired", False)
    attempt()
    # Питання — перше у вікні, і «Лишити» в ньому — перша кнопка.
    app.focus("tab")
    app.keys("enter")
    time.sleep(16)
    shown("d6-kept", True)
    subprocess.run([app.program, "--panic"], env=app.env, check=True)
    app.next_screen()
    shown("d7-locked", False)
    report("ядро після блокування", app.leaks())
    app.unlock()
    shown("d8-unlocked", True)
    # Ті самі кольори — й на екран блокування: після свого дизайну, його копії й стандартного
    # вигляду. Перша кнопка попередження — «Скасувати».
    look()
    app.focus(*["tab"] * 13)
    app.keys("enter")
    pause(1)
    app.shot("d9-lock-asked")
    app.focus("tab")
    app.keys("enter")
    pause(1)
    app.shot("d10-lock-own")
    subprocess.run([app.program, "--panic"], env=app.env, check=True)
    app.next_screen()
    shown("d11-locked-own", True)
    # Відкрито лежать лише кольори.
    record = (pathlib.Path(app.env["XDG_DATA_HOME"]) / "kilogram/lock-look").read_bytes()
    assert len(record) == 209, f"запис кольорів: {len(record)} байтів"
    report("ядро після блокування зі своїми кольорами", app.leaks())
    app.unlock()
    app.keys("d", mods="CTRL ALT SHIFT")
    pause(1)
    shown("d12-reset", False)


def calls(app, desktop, server):
    """Дзвінок в обидва боки. Мікрофона, динаміка й камери людини застосунок тут не бачить."""
    enter(app, server)
    server.say("ring")
    server.expect("peer Ringing")
    pause(1)
    app.shot("k1-incoming")
    # Фокус лишився в полі; далі — мікрофон, останній на екрані, а тоді рядок дзвінка: він сам і
    # «Відповісти».
    app.focus("tab", "tab", "tab")
    app.keys("enter")
    server.expect("peer Talking")
    pause(1.5)
    app.shot("k2-talk")
    server.say("film")
    pause(4)
    app.shot("k3-video")
    app.focus("esc")
    app.shot("k4-row")
    system_lock(app, desktop)
    app.shot("k5-locked")
    pause(2)
    app.unlock()
    pause(1)
    app.shot("k6-again")
    system_lock(app, desktop)
    said = server.said("peer ")
    assert not said, f"розмова не пережила блокування: {said}"
    print("блокування: розмова триває")
    # Перед полем пароля — «Покласти слухавку».
    app.focus("tab", mods="SHIFT")
    app.keys("enter")
    assert server.expect("peer ", 5) == "Ended(HungUp)", "слухавку не покладено"
    app.shot("k7-hung-up")
    print("екран блокування: слухавку покладено")
    app.unlock()
    app.focus("down")
    app.keys("enter")
    pause(1)
    server.say("pick up")
    # З поля назад: вкладення, історія, меню чату, дзвінок із камерою і без неї. Схибить на одну
    # кнопку — справжня камера однаково закрита: дозволу `KG_DEV_CAMERA` тут не дають ніколи.
    app.focus(*["tab"] * 5, mods="SHIFT")
    app.keys("enter")
    server.expect("peer Talking")
    pause(1.5)
    app.shot("k8-dialed")
    # Фокус — на «Згорнути»; далі по колу мікрофон, камера, «покласти».
    app.focus(*["tab"] * 2)
    app.keys("enter")
    pause(1)
    app.shot("k9-no-camera")
    app.focus("tab")
    app.keys("enter")
    assert server.expect("peer ", 5) == "Ended(HungUp)", "слухавку не покладено"
    app.shot("k10-ended")
    print("дзвінок звідси: розмова й кінець")


def filmed(app, desktop, server):
    """Своя камера (намальована) проти бездіяльності; п'ять хвилин тут — п'ять секунд."""
    def camera():
        """Процес камери цього ядра."""
        for stat in pathlib.Path("/proc").glob("[0-9]*/stat"):
            try:
                name, rest = stat.read_text().split("(", 1)[1].rsplit(")", 1)
            except OSError:
                continue
            if name == "kilogram-camera" and int(rest.split()[1]) == app.core.pid:
                return True
        return False

    app.next_screen()
    app.unlock()
    app.focus("down")
    app.keys("enter")
    pause(1)
    server.say("pick up")
    # З поля назад: вкладення, історія, меню чату, дзвінок із камерою.
    app.focus(*["tab"] * 4, mods="SHIFT")
    app.keys("enter")
    server.expect("peer Talking")
    wait("камера", camera)
    pause(1)
    app.shot("v1-own-camera")
    # Людина дивиться в інше вікно: це, якого не видно, мусить лишатись живим.
    home = json.loads(desktop.hypr("-j", "activeworkspace"))["name"]
    desktop.dispatch("focus({ workspace = 'name:other' })")
    ui = app.ui
    time.sleep(12)
    said = server.said("peer ")
    assert pathlib.Path(f"/proc/{ui}").exists() and camera() and not said, f"камера згасла: {said}"
    print("своя камера: 12 с без дій, вікна не видно — розмова й камера живі")
    os.kill(ui, signal.SIGSTOP)
    app.next_screen(10)
    assert not camera(), "вікно зависло, а камера знімає"
    print("зависле вікно: заблоковано, камера згасла")
    # Вікно лишилось на своєму столі, тож і людина мусить повернутись до нього.
    desktop.dispatch(f"focus({{ workspace = '{home}' }})")
    pause(1)
    app.shot("v2-hung")
    app.focus("tab", mods="SHIFT")
    app.keys("enter")
    assert server.expect("peer ", 5) == "Ended(HungUp)", "слухавку не покладено"


def moves(desktop, seen):
    """Що коїться з вікнами композитора: відкрились, закрились, переїхали."""
    where = pathlib.Path(os.environ["XDG_RUNTIME_DIR"], "hypr", desktop.instance, ".socket2.sock")
    events = socket.socket(socket.AF_UNIX)
    events.connect(str(where))

    def listen():
        for line in events.makefile(errors="replace"):
            if line.startswith(("openwindow>>", "closewindow>>", "movewindow>>")) and "dunst" not in line:
                seen.append(line.split(">>")[0])
    threading.Thread(target=listen, daemon=True).start()


def notes(app, desktop, server, notices, report):
    """Сповіщення без тексту, їхній слід в історії `dunst` і вікно, яке нікуди не дівається."""
    enter(app, server)
    seen = []
    moves(desktop, seen)

    def place():
        return next(c["workspace"]["name"] for c in json.loads(desktop.hypr("-j", "clients"))
                    if c["pid"] == app.window["pid"])

    def here():
        return json.loads(desktop.hypr("-j", "activeworkspace"))["name"]

    def stayed(how):
        """Вікно не ворухнулось, а людина — там, де була."""
        assert place() == home, f"{how}: вікно на столі {place()}, а було на {home}"
        assert here() == "other", f"{how}: вікно забрало людину з її столу"
        assert not seen, f"{how}: {seen}"
        print(f"{how}: вікно те саме, на своєму столі, фокус не зачеплено")
    home = place()
    server.say(f"say 5 {NOTE}")
    time.sleep(2)
    assert notices.ctl("count", "displayed") == "0", "сповіщення про чат, який людина читає"
    desktop.dispatch("focus({ workspace = 'name:other' })")
    server.say(f"say 5 {NOTE}")
    notices.shown("сповіщення")
    app.shot("n1-note")
    desktop.dispatch(f"focus({{ workspace = '{home}' }})")
    notices.gone("сповіщення прибрано, щойно людина повернулась")
    desktop.dispatch("focus({ workspace = 'name:other' })")
    # Сповіщень ядро не шле частіше, ніж раз на 3 с.
    time.sleep(3.5)
    server.say(f"say 5 {NOTE}")
    notices.shown("друге сповіщення")
    seen.clear()
    system_lock(app, desktop)
    stayed("hyprlock")
    notices.gone("сповіщення прибрано при блокуванні")
    time.sleep(3.5)
    server.say(f"say 5 {NOTE}")
    notices.shown("сповіщення заблокованого ядра")
    app.shot("n2-locked")
    said = notices.ctl("history")
    # Натиснути так само, як людина мишею: перша дія сповіщення.
    notices.ctl("action", "0")
    wait("вікно після натискання", lambda: here() == home)
    notices.gone("натиснуте сповіщення")
    pause(2)
    app.shot("n3-raised")
    report("історія dunst", [m for m in (NOTE, PASSWORD) if m in said + notices.ctl("history")])
    app.unlock()
    app.shot("n4-unlocked")
    # Паніка замінює й саме ядро: вікно мусить пережити і це.
    desktop.dispatch("focus({ workspace = 'name:other' })")
    time.sleep(1)
    seen.clear()
    subprocess.run([app.program, "--panic"], env=app.env, check=True)
    app.next_screen()
    stayed("--panic")
    # Вікно на прихованому столі клавіш не бере: до нього йде людина.
    desktop.dispatch(f"focus({{ window = 'address:{app.window['address']}' }})")
    pause(1)
    app.unlock()


def picture(path, color, mark):
    """Справжній JPEG, повний міток: довга мітка доводить більше за коротку (`AUDIT.md` W8)."""
    subprocess.run(["magick", "-size", "640x400", f"gradient:{color}-black", "-set", "comment",
                    " ".join([mark] * 3000), path], check=True)


def faces(app, server, *chats):
    """Фото чатам, з міткою, як і решта. До 64 КіБ: більшого аватара не буває."""
    for chat, color in zip(chats, ("purple", "green")):
        path = app.shots / f"face{chat}.jpg"
        subprocess.run(["magick", "-size", "160x160", f"radial-gradient:{color}-white", "-set", "comment",
                        " ".join([NOTE] * 500), path], check=True)
        server.say(f"face {chat} {chat & 0xFFFF} {path}")


def pictures(app, server, report):
    """Фото в бульбашці й на все вікно, одноразове: до кінця відліку й закрите людиною."""
    paths = {name: app.shots / f"{name}.jpg" for name in ("photo", "once")}
    picture(paths["photo"], "orange", NOTE)
    picture(paths["once"], "cyan", ONCE)
    marks = [ONCE.encode()]

    def open_last():
        """«Відкрити» — перший пункт меню, і фокус уже на ньому."""
        app.keys("menu")
        time.sleep(0.4)
        app.keys("enter")

    def last():
        """Найновіше повідомлення: завантажується лише те, що видно."""
        time.sleep(0.5)
        app.focus(*["down"] * 4)

    server.say(f"photo 5 2 640x400 {paths['photo']}")
    last()
    server.expect("gave ")
    time.sleep(1)
    app.shot("p1-photo")
    open_last()
    time.sleep(1)
    app.shot("p2-full")
    app.focus("esc")
    for name, seconds, closes in (("p3-once", 4, False), ("p4-once", 60, True)):
        server.say(f"once 5 {seconds} 2 640x400 {paths['once']}")
        last()
        open_last()
        # «Відкрито» каже ядро, і лише після того, як файл прийшов увесь.
        server.expect("opened 5 ")
        time.sleep(1)
        app.shot(name)
        if closes:
            app.focus("esc")
        else:
            time.sleep(seconds)
        time.sleep(1)
        app.shot(f"{name}-gone")
        report(f"ядро після одноразового ({'закрила людина' if closes else 'минув час'})", app.leaks(marks=marks))
    kept = subprocess.run(["grep", "-rlaF", "-e", ONCE, app.shots / "data"], capture_output=True, text=True)
    report("файли сховища після одноразового", kept.stdout.split())


class Sound:
    """Приватний PipeWire з однією віртуальною картою: мікрофона й динаміків людини тут немає."""

    CONFIG = """
context.properties = { core.daemon = true core.name = pipewire-0 support.dbus = false log.level = 0 }
context.spa-libs = { audio.convert.* = audioconvert/libspa-audioconvert support.* = support/libspa-support }
context.modules = [
  { name = libpipewire-module-protocol-native }
  { name = libpipewire-module-access }
  { name = libpipewire-module-spa-node-factory }
  { name = libpipewire-module-client-node }
  { name = libpipewire-module-adapter }
  { name = libpipewire-module-link-factory }
  { name = libpipewire-module-metadata }
]
context.objects = [
  { factory = spa-node-factory args = {
      factory.name = support.node.driver node.name = clock priority.driver = 20000 } }
  { factory = adapter args = {
      factory.name = support.null-audio-sink node.name = card media.class = Audio/Duplex
      audio.position = [ MONO ] object.linger = true } }
]
"""

    def __init__(self, run):
        self.env = os.environ | {
            "XDG_RUNTIME_DIR": str(run), "DBUS_SESSION_BUS_ADDRESS": "disabled:",
            "XDG_STATE_HOME": str(run / "state"), "XDG_CONFIG_HOME": str(run / "config")}
        # Сильніші за XDG_RUNTIME_DIR: з ними все пішло б у звук людини.
        for name in ("PIPEWIRE_REMOTE", "PIPEWIRE_RUNTIME_DIR"):
            self.env.pop(name, None)
        (run / "server.conf").write_text(self.CONFIG)
        self.programs = []
        try:
            self.programs.append(self.start("pipewire", "-c", run / "server.conf"))
            wait("сокет PipeWire", (run / "pipewire-0").exists)
            # Лише правила з'єднання: профіль `main` узявся б і за пристрої людини.
            self.programs.append(self.start("wireplumber", "-p", "policy"))
            wait("звукова карта", lambda: "card:" in self.links("-o"))
        except BaseException:
            self.stop()
            raise

    def start(self, *command):
        return subprocess.Popen(command, env=self.env, stdin=subprocess.DEVNULL,
                                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

    def links(self, what):
        return subprocess.run(["timeout", "2", "pw-link", what], env=self.env, capture_output=True, text=True).stdout

    def busy(self, port):
        """Чи з'єднаний хтось із цим боком карти."""
        lines = iter(self.links("-l").splitlines())
        return port in lines and next(lines, "").startswith(" ")

    def plays(self):
        return self.busy("card:playback_MONO")

    def listens(self):
        return self.busy("card:capture_MONO")

    def stop(self):
        for program in reversed(self.programs):
            program.kill()
            program.wait()


def made(path, line):
    """Файл від FFmpeg: вміст — намальований чи зіграний ним самим."""
    subprocess.run(["ffmpeg", "-v", "error", "-y", *line.split(), path], check=True, stdin=subprocess.DEVNULL)
    return path


def vector(path):
    """Векторний стікер: зелений квадрат, що їздить туди й сюди."""
    def still(value):
        return {"a": 0, "k": value}

    way = {"a": 1, "k": [{"t": t, "s": [x, 256], "i": {"x": 1, "y": 1}, "o": {"x": 0, "y": 0}}
                         for t, x in ((0, 100), (30, 412), (60, 100))]}
    shapes = [{"ty": "gr", "it": [
        {"ty": "rc", "p": still([0, 0]), "s": still([160, 160]), "r": still(20)},
        {"ty": "fl", "c": still([0.1, 0.8, 0.3, 1]), "o": still(100), "r": 1},
        {"ty": "tr", "p": still([0, 0]), "a": still([0, 0]), "s": still([100, 100]), "r": still(0), "o": still(100)},
    ]}]
    layer = {"ty": 4, "ind": 1, "ip": 0, "op": 60, "st": 0, "sr": 1, "shapes": shapes, "ks": {
        "p": way, "a": still([0, 0]), "s": still([100, 100]), "r": still(0), "o": still(100)}}
    path.write_bytes(gzip.compress(json.dumps({
        "tgs": 1, "v": "5.5.2", "fr": 60, "ip": 0, "op": 60, "w": 512, "h": 512, "layers": [layer]}).encode()))
    return path


def helpers(app):
    """Декодери й програма звуку, які зараз запустило ядро."""
    found = []
    for stat in pathlib.Path("/proc").glob("[0-9]*/stat"):
        try:
            name, rest = stat.read_text().split("(", 1)[1].rsplit(")", 1)
        except OSError:
            continue
        if name in ("ffmpeg", "pw-cat") and int(rest.split()[1]) == app.core.pid:
            found.append(name)
    return found


def moving(app, name):
    """Два знімки поспіль різні: на екрані щось рухається."""
    app.shot(f"{name}-1")
    time.sleep(0.25)
    app.shot(f"{name}-2")
    one, two = (app.shots / f"{name}-{n}.png" for n in (1, 2))
    # Скільки пікселів різниться, каже `stderr`; код 1 — що такі є.
    said = subprocess.run(["magick", "compare", "-metric", "AE", one, two, "null:"], capture_output=True, text=True)
    return float(said.stderr.split()[0]) > 100


def media(app, server, sound, report):
    """Стікери рухаються, альбом — одне повідомлення, голосове грає й записується."""
    def last():
        time.sleep(1)
        app.focus(*["down"] * 6)

    enter(app, server)
    # Анімованих стікерів ще немає, тож однакові знімки тут — доказ, що рух нижче — їхній. Курсор
    # у полі блимає, тому фокус — в історії.
    app.focus("tab", "tab", mods="SHIFT")
    pause(1)
    assert not moving(app, "m0-still"), "на порожньому екрані щось рухається"
    server.say(f"special 5 2 image/webp 512x512 {ROOT / 'fuzz/seeds/stickers/alpha.webp'}")
    last()
    assert not moving(app, "m1-still-sticker"), "нерухомий стікер рухається"
    server.say(f"special 5 2 application/x-tgsticker 512x512 {vector(app.shots / 'vector.tgs')}")
    last()
    pause(1)
    assert moving(app, "m2-vector"), "векторний стікер стоїть"
    clip = made(app.shots / "clip.webm", "-f lavfi -i testsrc2=s=512x288:r=30:d=2 -c:v libvpx-vp9 -f webm")
    server.say(f"special 5 2 video/webm 512x288 {clip}")
    last()
    pause(1.5)
    assert moving(app, "m3-clip"), "відеостікер стоїть"
    print("стікери: рухаються")
    # Те, що пішло з екрана, не малюється; найновіше — вище за вікно.
    photo = app.shots / "album.jpg"
    picture(photo, "orange", NOTE)
    server.say(f"album 5 5 2 640x400 {photo}")
    last()
    pause(1.5)
    app.shot("m4-album")

    voice = made(app.shots / "voice.ogg", "-f lavfi -i sine=frequency=440:duration=30 -c:a libopus -ac 1")
    server.say(f"special 5 2 audio/ogg 30 {voice}")
    last()
    # Меню чужого голосового: зберегти, відповісти, переслати, у збережене, закріпити, прослухати.
    app.keys("menu")
    time.sleep(0.4)
    app.shot("m5-menu")
    app.focus(*["down"] * 5)
    app.keys("enter")
    wait("звук голосового", sound.plays)
    server.expect("heard 5 ")
    pause(1)
    app.shot("m6-plays")

    # Далі — кнопка «вниз», вкладення, поле, панель емодзі, а за нею мікрофон.
    app.focus(*["tab"] * 5)
    app.keys("enter")
    wait("мікрофон", sound.listens)
    assert not sound.plays(), "запис іде, а голосове грає"
    time.sleep(2)
    app.shot("m7-record")
    assert "pw-cat" in helpers(app), "пошук не бачить програм звуку"
    subprocess.run([app.program, "--panic"], env=app.env, check=True)
    app.next_screen()
    assert not helpers(app) and not sound.listens(), "мікрофон слухає після блокування"
    print("голосове: грає; запис блокування обриває")
    report("ядро після блокування посеред запису", app.leaks())
    app.unlock()
    app.focus("down")
    app.keys("enter")
    pause(2)
    app.shot("m8-again")
    server.said("")
    app.focus("tab", "tab")
    app.keys("enter")
    wait("мікрофон", sound.listens)
    time.sleep(1.5)
    app.shot("m8-record")
    # Поки пишеться, мікрофон вимкнено й фокус — знову в полі: Enter надсилає записане.
    app.keys("enter")
    server.expect("media voice ")
    wait("тиша", lambda: not sound.listens())
    pause(1.5)
    app.shot("m9-sent")
    print("голосове: записано й надіслано")


def films(app, server, sound, report):
    """GIF рухається сам, відео — на все вікно, кружечок — у чаті, а одноразове не лишає сліду."""
    def film(kind, name, seconds, ttl=""):
        path = app.shots / f"{name}.mp4"
        # Мітка — в індексі файла: він проходить через ядро цілим.
        subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", f"testsrc2=s=640x360:r=30:d={seconds}",
                        "-f", "lavfi", "-i", f"sine=frequency=440:duration={seconds}", "-c:v", "libx264",
                        "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac",
                        *(["-an"] if kind == "gif" else []), "-movflags", "+use_metadata_tags",
                        "-metadata", "comment=" + " ".join([ONCE if ttl else NOTE] * 3000), path],
                       check=True, stdin=subprocess.DEVNULL)
        picture(pathlib.Path(f"{path}.jpg"), "purple", ONCE if ttl else NOTE)
        server.say(f"special 5 2 video/mp4 {kind}:640x360:{seconds}{ttl} {path}")
        time.sleep(1)
        app.focus(*["down"] * 6)
        pause(1)

    def first():
        """«Дивитися» й «Відкрити» — перший пункт меню, і фокус уже на ньому."""
        app.keys("menu")
        time.sleep(0.4)
        app.keys("enter")

    faces(app, server, 5)
    enter(app, server)
    # З поля стрілки повідомлень не вибирають: фокус — в історії, і туди ж він вертається після відео.
    app.focus("tab", "tab", mods="SHIFT")
    film("gif", "gif", 3)
    pause(1)
    assert moving(app, "f1-gif"), "анімація стоїть"
    assert not sound.plays(), "анімація зі звуком"
    print("анімація: рухається сама")

    film("film", "film", 20)
    app.shot("f2-cover")
    first()
    wait("звук відео", sound.plays)
    pause(0.5)
    assert moving(app, "f3-film"), "відео стоїть"
    assert "ffmpeg" in helpers(app), "пошук не бачить декодера"
    # Далі за «Закрити» — «попереднє», «грати», а за ним — місце.
    app.focus("tab", "tab")
    app.keys("space")
    wait("пауза", lambda: not sound.plays())
    pause(0.5)
    assert not moving(app, "f4-paused"), "спинене відео рухається"
    app.keys("space")
    wait("звук після паузи", sound.plays)
    app.focus("tab")
    app.keys("right")
    pause(1)
    app.shot("f5-moved")
    app.focus("esc")
    wait("тиша", lambda: not sound.plays())
    print("відео: грає, спиняється й мотається")

    film("round", "round", 20)
    first()
    wait("звук кружечка", sound.plays)
    server.expect("heard 5 ")
    pause(0.5)
    assert moving(app, "f6-round"), "кружечок стоїть"
    print("кружечок: грає в чаті")

    marks = [ONCE.encode()]
    film("film", "once", 4, ":2147483647")
    first()
    server.expect("opened 5 ")
    wait("звук одноразового", sound.plays)
    pause(0.5)
    assert moving(app, "f7-once"), "одноразове відео стоїть"
    wait("кінець одноразового", lambda: not sound.plays())
    pause(1)
    app.shot("f8-once-gone")
    report("ядро після одноразового відео", app.leaks(marks=marks))
    film("film", "once", 20, ":30")
    first()
    wait("звук одноразового", sound.plays)
    subprocess.run([app.program, "--panic"], env=app.env, check=True)
    app.next_screen()
    assert not helpers(app) and not sound.plays(), "відео грає після блокування"
    report("ядро після блокування посеред одноразового", app.leaks(marks=marks) + app.leaks())
    kept = subprocess.run(["grep", "-rlaF", "-e", ONCE, app.shots / "data"], capture_output=True, text=True)
    report("файли сховища після одноразового", kept.stdout.split())
    # Паніка блокує суворо, і з закритим вікном вийшло б і ядро: далі перевіряємо те, що лишається.
    app.unlock()
    # Скільки що займає: фото, відео й аватари — кожне своїм рядком.
    app.focus("tab", mods="SHIFT")
    page(app, menu_row("_storage"))
    app.shot("f9-storage")


# Чужа програма, з якої тягнуть файли: GTK 3, бо в ній це п'ять рядків.
DRAGGED = """
import sys, gi
gi.require_version("Gdk", "3.0")
gi.require_version("Gtk", "3.0")
from gi.repository import Gdk, Gtk
window, box = Gtk.Window(title="drag"), Gtk.EventBox()
window.add(box)
box.drag_source_set(Gdk.ModifierType.BUTTON1_MASK, [Gtk.TargetEntry.new("text/uri-list", 0, 0)], Gdk.DragAction.COPY)
box.connect("drag-data-get", lambda _w, _c, data, _i, _t: data.set_uris(sys.argv[1:]))
box.connect("drag-end", lambda *_: Gtk.main_quit())
window.show_all()
Gtk.main()
"""


def throw(app, desktop, path, name):
    """Перетягує файл у вікно з чужої програми: діалогу вибору тут немає."""
    shots = app.shots
    (shots / "drag.py").write_text(DRAGGED)
    env = {k: os.environ[k] for k in ("HOME", "PATH", "XDG_RUNTIME_DIR") if k in os.environ}
    env |= {"WAYLAND_DISPLAY": desktop.display, "GDK_BACKEND": "wayland", "GTK_USE_PORTAL": "0"}
    with open(shots / "drag.log", "wb") as log:
        source = subprocess.Popen(["python3", shots / "drag.py", f"file://{path}"], env=env,
                                  stdin=subprocess.DEVNULL, stdout=log, stderr=log)
    try:
        wait("чуже вікно", lambda: len(json.loads(desktop.hypr("-j", "clients"))) == 2)
        pause(1)
        desktop.mouse.drag((1400, 500), (500, 500))
        # Перетягування починає чужа програма, і доки вона просила, миша вже спинилась: вікно під
        # нею чує про нього лише з рухом.
        desktop.mouse.to(400, 500)
        pause(0.5)
        app.shot(name)
        desktop.mouse.drop()
        assert source.wait(10) == 0, "чужа програма не дочекалась кінця перетягування"
    finally:
        source.kill()
    pause(1.5)


def panel(app, desktop, server, sound, report):
    """Стікери, GIF і емодзі з панелі, картинка з буфера, файл із чужого вікна, перегляд."""
    shots = app.shots

    def doc(where, mime, size, path):
        server.say(f"doc {where} 2 {mime} {size} {path}")
        return int(server.expect(f"doc {where} "))

    def face(name, color, side=512):
        path = shots / f"{name}.webp"
        subprocess.run(["magick", "-size", f"{side}x{side}", "xc:none", "-fill", color, "-draw",
                        f"circle {side // 2},{side // 2} {side // 2},{side // 12}", path], check=True)
        return path

    def size():
        return next(c["size"] for c in json.loads(desktop.hypr("-j", "clients")) if c["class"] == CLASS)

    server.say("set 70 stickers added Котики")
    server.say("set 72 emoji added Личка")
    doc(70, "image/webp", "512x512", face("cat", "orange"))
    doc(70, "application/x-tgsticker", "512x512", vector(shots / "vector.tgs"))
    doc(72, "image/webp", "100x100", face("face", "red", 100))
    gif = made(shots / "gif.mp4", "-f lavfi -i testsrc2=s=320x180:r=30:d=2 -c:v libx264 -preset ultrafast "
                                  "-pix_fmt yuv420p")
    server.say(f"kept saved {doc(0, 'video/mp4', 'gif:320x180:2', gif)}")
    enter(app, server)
    mouse = desktop.mouse

    # Смайлик — праворуч у полі, над ним — вкладки, а під ними набори.
    mouse.click(1746, 993)
    server.expect("asked set 72")
    pause(1)
    app.shot("n1-panel")
    mouse.click(896, 618)
    server.expect("asked saved ")
    pause(0.5)
    mouse.click(760, 760)
    server.expect("sent 5 ")
    pause(1.5)
    assert moving(app, "n2-gif"), "надісланий GIF стоїть"
    mouse.click(808, 618)
    server.expect("asked set 70")
    pause(0.5)
    mouse.click(880, 702)
    pause(1)
    app.shot("n3-set")
    mouse.click(905, 878)
    server.expect("sent 5 ")
    mouse.to(1500, 300)
    pause(1.5)
    assert moving(app, "n4-sticker"), "надісланий стікер стоїть"
    # Після вибору мишею людина пише далі: фокус лишається в полі.
    mouse.click(720, 618)
    mouse.click(1440, 702)
    mouse.click(727, 842)
    app.keys("5", "8", "enter")
    said = server.expect("sent 5 ")
    assert said.endswith("58") and not said.endswith(" 58"), f"емодзі й текст: {said}"
    pause(1)
    app.shot("n5-face")
    # Набране в пошуку не мусить лишитись після блокування.
    mouse.click(1300, 618)
    app.keys(*NOTE)
    pause(1)
    mouse.click(1822, 618)
    print("панель: GIF, стікер і власний емодзі надіслано")

    pasted, dropped = shots / "paste.png", shots / "dropped.jpg"
    picture(pasted, "orange", NOTE)
    picture(dropped, "green", NOTE)
    desktop.copy_file(pasted, "image/png")
    mouse.click(1000, 993)
    app.keys("v", mods="CTRL")
    pause(1.5)
    app.shot("n6-pasted")
    # Четверта позначка — спойлер.
    mouse.click(1284, 906)
    app.shot("n7-spoiler")
    mouse.click(1835, 993)
    server.expect("covered 5 ")
    print("буфер: картинку вставлено й надіслано під спойлером")

    throw(app, desktop, dropped, "n8-over")
    app.shot("n9-dropped")
    mouse.click(1835, 993)
    server.expect("sent 5 ")
    pause(1)
    print("перетягування: файл дійшов до ядра й пішов у чат")

    # Два фото: відкрити друге, перегорнути на перше, збільшити, скопіювати.
    for name, color in (("one", "orange"), ("two", "cyan")):
        picture(shots / f"{name}.jpg", color, NOTE)
        server.say(f"photo 5 2 640x400 {shots / name}.jpg")
        server.expect("gave ")
        pause(1)
    mouse.click(1000, 700)
    pause(0.7)
    app.shot("n10-second")
    app.keys("left")
    pause(0.7)
    app.shot("n11-first")
    mouse.click(700, 500, times=2)
    app.shot("n12-zoom")
    mouse.click(1526, 100)
    kinds = desktop.pasted("-l").split()
    assert kinds == ["image/png", SECRET_HINT], f"у буфері {kinds}"
    before = size()
    mouse.click(1727, 100)
    wait("повний екран", lambda: size() != before)
    mouse.to(960, 540)
    pause(0.5)
    app.keys("esc")
    wait("знову у вікні", lambda: size() == before)
    print("фото: гортається, збільшується, копіюється, на повний екран")

    film = shots / "film.mp4"
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=s=640x360:r=30:d=120",
                    "-f", "lavfi", "-i", "sine=frequency=440:duration=120", "-c:v", "libx264", "-preset",
                    "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac", film], check=True, stdin=subprocess.DEVNULL)
    picture(pathlib.Path(f"{film}.jpg"), "purple", NOTE)
    server.say(f"special 5 2 video/mp4 film:640x360:120 {film}")
    pause(2)
    mouse.click(1000, 720)
    wait("звук відео", sound.plays)
    pause(1)
    # Праворуч унизу — швидкість, лівіше — гучність; угорі — маленьке вікно.
    mouse.click(1544, 962)
    wait("звук швидшого", sound.plays)
    mouse.click(1350, 962)
    wait("звук тихішого", sound.plays)
    app.shot("n13-faster")
    mouse.click(1630, 100)
    mouse.to(500, 700)
    pause(1)
    assert sound.plays() and moving(app, "n14-small"), "у маленькому вікні відео стоїть"
    print("відео: швидше, тихіше й у маленькому вікні")

    # Блокування посеред відео, панелі й вставленої картинки.
    mouse.click(1746, 993)
    desktop.copy_file(pasted, "image/png")
    mouse.click(1000, 993)
    app.keys("v", mods="CTRL")
    pause(1.5)
    app.shot("n15-before")
    assert app.leaks(), "пошук не бачить картинки, яку щойно вставлено"
    subprocess.run([app.program, "--panic"], env=app.env, check=True)
    app.next_screen()
    app.shot("n16-locked")
    assert not helpers(app) and not sound.plays(), "відео грає після блокування"
    report("ядро після блокування посеред відео й вкладення", app.leaks())
    app.unlock()


def studio(app, desktop, server, sound, bus, report):
    """Редактор фото, обрізання відео, відкладений файл, кружечок і музика з медіаклавішами."""
    shots, mouse = app.shots, desktop.mouse

    def camera():
        """Процес камери, який запустило ядро."""
        for stat in pathlib.Path("/proc").glob("[0-9]*/stat"):
            try:
                pid, rest = stat.read_text().split(" (", 1)
            except OSError:
                continue
            name, rest = rest.rsplit(")", 1)
            if name == "kilogram-camera" and int(rest.split()[1]) == app.core.pid:
                return int(pid)
        return None

    def panels(*command):
        """Те, що каже й бачить інша програма на шині сеансу."""
        return subprocess.run(["busctl", f"--address=unix:path={bus}", *command], capture_output=True, text=True)

    def played():
        """Властивості програвача; порожньо — його на шині немає."""
        return panels("call", "org.mpris.MediaPlayer2.kilogram", "/org/mpris/MediaPlayer2",
                      "org.freedesktop.DBus.Properties", "GetAll", "s", "org.mpris.MediaPlayer2.Player").stdout

    def press(key):
        done = panels("call", "org.mpris.MediaPlayer2.kilogram", "/org/mpris/MediaPlayer2",
                      "org.mpris.MediaPlayer2.Player", key)
        assert done.returncode == 0, done.stderr

    enter(app, server)
    # Фото з буфера: обрізати кут, провести риску, написати й повернути.
    pasted = shots / "paste.png"
    picture(pasted, "orange", NOTE)
    desktop.copy_file(pasted, "image/png")
    mouse.click(1000, 993)
    app.keys("v", mods="CTRL")
    pause(1.5)
    mouse.click(1726, 770)
    pause(1)
    app.shot("s1-editor")
    mouse.drag((1522, 874), (1300, 700))
    mouse.drop()
    pause(0.5)
    app.shot("s2-cropped")
    mouse.click(710, 958)
    mouse.drag((800, 400), (1100, 500))
    mouse.drop()
    mouse.click(854, 958)
    mouse.click(960, 846)
    app.keys(*NOTE)
    pause(0.5)
    app.shot("s3-written")
    mouse.click(979, 958)
    pause(0.5)
    app.shot("s4-turned")
    mouse.click(1380, 958)
    pause(1.5)
    app.shot("s5-ready")
    server.said("")
    mouse.click(1835, 993)
    sent = server.expect("media ")
    assert sent.startswith("photo "), f"пішло не фото: {sent}"
    pause(1.5)
    app.shot("s6-sent")
    print("редактор: фото обрізано, підписано й надіслано")

    # Те саме, але відкладене, доки людини немає в мережі.
    desktop.copy_file(pasted, "image/png")
    mouse.click(1000, 993)
    app.keys("v", mods="CTRL")
    pause(1.5)
    app.click(*((at - 42) / 2 for at in (1835, 993)), RIGHT_BUTTON)
    pause(0.5)
    app.shot("s7-send-menu")
    mouse.click(1729, 896)
    pause(1)
    app.shot("s8-later")
    mouse.click(998, 404)
    server.expect("postponed 5 ")
    pause(1)
    app.shot("s9-waits")
    server.say("online 5 300")
    server.expect("in-time 5 ")
    pause(1)
    app.keys("esc")
    pause(0.5)
    print("відкладене: фото пішло, щойно людина з'явилась у мережі")

    film = shots / "film.mp4"
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=s=640x360:r=30:d=8",
                    "-f", "lavfi", "-i", "sine=frequency=440:duration=8", "-c:v", "libx264", "-preset", "ultrafast",
                    "-g", "30", "-pix_fmt", "yuv420p", "-c:a", "aac", "-movflags", "+use_metadata_tags", "-metadata",
                    "comment=" + " ".join([NOTE] * 3000), film], check=True, stdin=subprocess.DEVNULL)
    throw(app, desktop, film, "s10-over")
    pause(1)
    app.shot("s11-film")
    mouse.click(1726, 770)
    pause(2)
    app.shot("s12-trimmer")
    # Правий кінець — на половину: лишається менше за пів відео.
    mouse.drag((1455, 725), (960, 725))
    mouse.drop()
    pause(1.5)
    app.shot("s13-trimmed")
    mouse.click(1262, 958)
    pause(1)
    server.said("")
    mouse.click(1835, 993)
    sent = server.expect("media ")
    assert sent.startswith("video ") and int(sent.split()[1]) < film.stat().st_size * 2 // 3, f"не обрізано: {sent}"
    pause(1.5)
    app.shot("s14-film-sent")
    print("відео: обрізано й надіслано")

    # Кружечок: з меню кнопки запису; далі вона сама показує камеру.
    app.click(*((at - 42) / 2 for at in (1835, 993)), RIGHT_BUTTON)
    pause(0.5)
    app.shot("s15-record-menu")
    mouse.click(1704, 896)
    wait("камера", camera)
    wait("мікрофон", sound.listens)
    pause(2)
    assert moving(app, "s16-lens"), "камеру не видно"
    server.said("")
    # «Надіслати» — у рядку запису: кнопка в полі тим часом спить.
    mouse.click(1820, 823)
    sent = server.expect("media ")
    assert sent.startswith("round "), f"пішов не кружечок: {sent}"
    wait("камеру вимкнено", lambda: camera() is None)
    pause(2)
    app.shot("s17-round")
    print("кружечок: записано й надіслано")

    title = " ".join([NOTE] * 4)
    for number, seconds in ((1, 4), (2, 60)):
        song = made(shots / f"song{number}.mp3", f"-f lavfi -i sine=frequency=440:duration={seconds} -c:a libmp3lame")
        server.say(f"special 5 2 audio/mpeg song:{title.replace(' ', '_')}_{number}:{seconds} {song}")
        time.sleep(1)
    pause(1)
    app.shot("s18-songs")
    mouse.click(762, 710)
    wait("звук пісні", sound.plays)
    pause(1)
    app.shot("s19-plays")
    # Чотири секунди минуть, і далі грає друга — сама.
    pause(4)
    mouse.click(1742, 82)
    pause(0.5)
    app.shot("s20-queue")
    assert sound.plays(), "друга пісня сама не почалась"
    seen = played()
    assert "Playing" in seen and "NoTrack" in seen, f"на шині: {seen}"
    assert NOTE not in seen and "xesam" not in seen, "назва пісні на шині"
    press("PlayPause")
    wait("тиша", lambda: not sound.plays())
    assert "Paused" in played(), "шина не знає про паузу"
    press("PlayPause")
    wait("звук після паузи", sound.plays)
    print("музика: черга йде сама, медіаклавіша спиняє, назви на шині немає")

    # Блокування посеред кружечка: знятого й назви пісні немає ніде.
    assert app.leaks(), "пошук не бачить назви пісні"
    mouse.click(1835, 993)
    wait("камера", camera)
    pause(1.5)
    app.shot("s21-before")
    subprocess.run([app.program, "--panic"], env=app.env, check=True)
    app.next_screen()
    app.shot("s22-locked")
    assert camera() is None and not helpers(app) and not sound.listens(), "запис іде після блокування"
    assert not played(), "програвач лишився на шині після блокування"
    report("ядро після блокування посеред кружечка", app.leaks())
    app.unlock()


def background(app, ui, report):
    """З акаунтом закрите вікно лишає заблоковане ядро у фоні, а другий запуск повертає екран."""
    wait("смерть UI закритого вікна", lambda: not pathlib.Path(f"/proc/{ui}").exists(), 5)
    wait("закрите вікно", lambda: CLASS not in app.desktop.hypr("-j", "clients"), 5)
    app.window = None
    time.sleep(1)
    assert app.core.poll() is None, "ядро з акаунтом вийшло разом із вікном"
    report("ядро у фоні", app.leaks())
    subprocess.run([app.program], env=app.env, check=True, timeout=10)
    app.next_screen()
    app.shot("c10-back")
    print("закриття вікна: ядро у фоні, другий запуск показав екран")
    app.core.send_signal(signal.SIGTERM)


def changed_files(since):
    """Файли домівки, змінені від початку перевірки, з міткою всередині."""
    places = [pathlib.Path.home() / p for p in (".cache", ".local/share", ".local/state", ".config")]
    places += [pathlib.Path(os.environ["XDG_RUNTIME_DIR"]), pathlib.Path("/tmp")]

    def look(place):
        hits, looked = [], 0
        listed = subprocess.run(["find", place, "-xdev", "-type", "f", "-newermt", f"@{since}",
                                 "-size", "-64M", "-print0"], capture_output=True).stdout
        for name in filter(None, listed.split(b"\0")):
            try:
                data = open(name, "rb").read()
            except OSError:
                continue
            looked += 1
            hits += [os.fsdecode(name) for m in MARKS if m in data]
        return hits, looked

    # Чекаємо диска, а не процесора: у /tmp і ~/.cache бувають сотні тисяч файлів.
    with concurrent.futures.ThreadPoolExecutor(len(places)) as pool:
        found = list(pool.map(look, places))
    return [hit for hits, _ in found for hit in hits], sum(looked for _, looked in found)


def system_lock(app, desktop):
    """Блокування екрана системою, яке не обриває ні зв'язку, ні розмови."""
    locker, ui = desktop.lock_screen(), pathlib.Path(f"/proc/{app.ui}")
    try:
        wait("блокування від hyprlock", lambda: not ui.exists())
        print("hyprlock: заблоковано")
    finally:
        # Так `hyprlock` знімає блокування сам; убитий лишив би екран замкненим. Мить — щоб він
        # домалював: сигнал посеред малювання він обробляє з уже взятим замком і зависає назавжди
        # (`AUDIT.md` W31).
        pause(1)
        locker.send_signal(signal.SIGUSR1)
        try:
            locker.wait(10)
        except subprocess.TimeoutExpired:
            locker.kill()
            raise
    app.next_screen()


def stuck_window(app, desktop):
    """Тримач вікна завис: чат не сміє лишитись на екрані, хоч прибрати його нікому (`AUDIT.md` S202)."""
    old = app.window["address"]
    os.kill(app.window["pid"], signal.SIGSTOP)
    begin = time.monotonic()
    subprocess.run([app.program, "--panic"], env=app.env, check=True)
    wait("завислого вікна немає", lambda: old not in desktop.hypr("-j", "clients"), 5)
    took = time.monotonic() - begin
    # Той, хто малював би в ньому, пішов разом із ним.
    pause(0.5)
    app.window = None
    app.next_screen()
    app.shot("8-stuck")
    print(f"завислий тримач вікна: чат зник за {took:.1f} с, екран блокування в новому вікні")


def triggers(app, desktop):
    """Кожен тригер мусить дати новий екран — блокування."""
    system_lock(app, desktop)
    app.unlock()
    app.focus(*["tab"] * SECURITY)
    app.keys("enter")
    # Екран довгий, і збірка розробника малює його довше за решту.
    pause(3)
    app.shot("7-security")
    # Після чотирьох дій із паролями, сповіщень, проксі й п'яти варіантів часу — «блокувати, коли ви
    # виходите з вікна».
    # По одному: кожен крок ще й гортає екран, і клавіша посеред гортання губиться.
    for _ in range(12):
        app.focus("tab")
    app.keys("space")
    app.shot("7-on-blur")
    desktop.dispatch("focus({ workspace = 'name:other' })")
    app.next_screen()
    # Вікно лишилось на своєму столі, тож іде до нього людина.
    desktop.dispatch(f"focus({{ window = 'address:{app.window['address']}' }})")
    pause(1)
    app.shot("8-blurred")
    print("втрата фокуса: заблоковано")
    app.unlock()
    subprocess.run([app.program, "--panic"], env=app.env, check=True)
    app.next_screen()
    app.shot("8-panic")
    print("kilogram --panic: заблоковано")
    app.unlock()
    stuck_window(app, desktop)
    app.unlock()


def session(app, desktop, shots, release, report):
    """Екран сесії без акаунта: нотатка, блокування, хибний пароль, тригери."""
    if not release:
        assert not app.leaks(), "пароль у пам'яті ядра після створення"
        app.focus(*["tab"] * NOTE_FIELD)
        app.keys(*NOTE, "enter")
        app.shot("3-note")
        # Далі фокус іде по колу, знову до поля телефону.
        app.focus("tab")
    # Без цього «нічого не знайдено» нічого не доводило б.
    header = (shots / "data/kilogram/header").exists()
    assert header, "сховища немає"
    app.focus(*["tab"] * LOCK)
    app.keys("enter")
    app.next_screen()
    app.shot("4-locked")
    if not release:
        report("ядро після блокування", app.leaks())
    # Хибний пароль: попередження мусить бути на першому вході після нього і зникнути з другого.
    app.keys(*PASSWORD[1:], "enter")
    # Argon2id бере гігабайт: коли пам'яті бракує, він довший, а набране до відповіді поле не бере.
    pause(8)
    app.shot("5-wrong")
    app.unlock()
    app.shot("5-warned")
    app.focus(*["tab"] * LOCK)
    app.keys("enter")
    app.next_screen()
    app.unlock()
    app.shot("6-unlocked")
    triggers(app, desktop)


def main():
    parser = argparse.ArgumentParser(description="Жива перевірка застосунку")
    parser.add_argument("shots", type=pathlib.Path, metavar="каталог", help="для знімків і логів, на диску")
    parser.add_argument("--release", action="store_true", help="релізна збірка замість збірки розробника")
    parser.add_argument("--chats", action="store_true", help="чати з підставним сервером; збірка розробника")
    parser.add_argument("--notes", action="store_true", help="сповіщення зі справжнім dunst; збірка розробника")
    parser.add_argument("--accounts", action="store_true", help="кілька акаунтів і примус; збірка розробника")
    parser.add_argument("--design", action="store_true", help="дизайн із буфера; збірка розробника")
    parser.add_argument("--chip", action="store_true", help="зі справжнім TPM; збірка розробника")
    parser.add_argument("--calls", action="store_true", help="дзвінок із рушієм target/calls; збірка розробника")
    parser.add_argument("--media", action="store_true", help="стікери, альбом і голосові; збірка розробника")
    parser.add_argument("--films", action="store_true", help="відео, кружечок і GIF; збірка розробника")
    parser.add_argument("--acts", action="store_true", help="дії над повідомленнями й чатами; збірка розробника")
    parser.add_argument("--bots", action="store_true", help="боти, картки, коментарі, запрошення; збірка розробника")
    parser.add_argument("--focus", action="store_true", help="повідомлення у фокусі; збірка розробника")
    parser.add_argument("--panel", action="store_true", help="стікери, вкладення й перегляд; збірка розробника")
    parser.add_argument("--studio", action="store_true", help="редактор, кружечок і музика; збірка розробника")
    parser.add_argument("--looks", action="store_true", help="вигляд і рух чату; збірка розробника")
    options = parser.parse_args()
    release, shots = options.release, options.shots.resolve()
    shots.mkdir(parents=True, exist_ok=True)
    if (shots / "data").exists():
        sys.exit(f"{shots}/data уже є: дай порожній каталог")
    build = "релізна збірка" if release else "збірка розробника"
    print(build)
    leaked = []
    # Спинений ззовні (`timeout`) теж мусить прибрати за собою: інакше вкладений композитор і
    # сховище лишаються.
    signal.signal(signal.SIGTERM, lambda *_: sys.exit("СПИНЕНО"))

    def report(place, found):
        print(f"{place}:", found or "чисто")
        if found:
            leaked.append(place)

    begin = time.time()
    talks = options.chats or options.accounts or options.design or options.calls or options.notes
    heard = options.media or options.films or options.panel or options.studio
    talks = talks or heard or options.acts or options.bots or options.focus or options.looks
    server = Server(shots / "server.txt", options.calls) if talks else None
    desktop, app, room, notices, run, sound, more = Desktop(shots), None, None, None, None, None, {}
    if server:
        more["KG_DEV_SERVER"] = server.port
    if options.chip:
        more["KG_DEV_CHIP"] = "1"
    if options.calls:
        more["KG_DEV_CALL"] = str(ROOT / "target/calls/kilogram-call")
    if options.calls or heard:
        # Власний каталог сеансу: у ньому є вікно, але немає PipeWire людини.
        run = pathlib.Path(tempfile.mkdtemp(prefix="kg-live-", dir=os.environ["XDG_RUNTIME_DIR"]))
        (run / desktop.display).symlink_to(run.parent / desktop.display)
        more["XDG_RUNTIME_DIR"] = str(run)
    try:
        if heard:
            sound = Sound(run)
        if options.studio:
            more["KG_DEV_DRAWN_CAMERA"] = "1"
        if options.notes or options.studio:
            notices = Notices(desktop)
            more["KG_DEV_SESSION_BUS"] = str(notices.socket)
        app = App(shots, desktop, release, **more)
        assert app.leaks(os.getpid()), "пошук не бачить міток навіть у власній пам'яті"
        app.next_screen()
        app.shot("1-setup")
        if release:
            # Релізне ядро бере справжній чип, а місця в ньому людини: без прив'язки. Перемикач —
            # останній на екрані, доки кнопку вимкнено.
            app.focus("tab", mods="SHIFT")
            app.keys("space")
            app.shot("1-unbound")
            app.focus("tab")
        # Найменший розмір — перший у ряду під полями.
        app.keys(*PASSWORD)
        app.focus("tab", "tab")
        app.keys("space")
        app.focus("tab", mods="SHIFT")
        app.keys(*PASSWORD)
        app.shot("1-typed")
        app.keys("enter")
        app.shot("1-creating")
        app.next_screen(40)
        app.shot("2-session")
        if release and pathlib.Path("/dev/tpmrm0").exists():
            # Ключі секретних чатів беруть своє місце в чипі й без прив'язки, тож звільняти є що.
            room = Room(shots / "data/kilogram/header")
            assert "сховище" not in room.taken(), "сховище без прив'язки зайняло місце в чипі"
        if options.chip:
            room = Room(shots / "data/kilogram/header")
            assert "сховище" in room.taken(), "сховище не прив'язалось до чипа"
            print("чип, зайнято:", ", ".join(room.taken()))
        if options.calls:
            calls(app, desktop, server)
        elif options.notes:
            notes(app, desktop, server, notices, report)
        elif options.accounts:
            accounts(app, server, report)
        elif options.design:
            design(app, desktop, server, report)
        elif options.media:
            media(app, server, sound, report)
        elif options.films:
            films(app, server, sound, report)
        elif options.acts:
            acts(app, desktop, server, report)
        elif options.bots:
            bots(app, server, report)
        elif options.focus:
            focused(app, desktop, server, report)
        elif options.panel:
            panel(app, desktop, server, sound, report)
        elif options.studio:
            studio(app, desktop, server, sound, notices.socket, report)
        elif options.looks:
            looks(app, server, report)
        elif server:
            chats(app, desktop, server, report)
        else:
            session(app, desktop, shots, release, report)
        ui = app.ui
        desktop.dispatch(f"window.close({{ window = 'address:{app.window['address']}' }})")
        if server:
            background(app, ui, report)
        assert app.core.wait(10) == 0, "ядро після закриття вікна вийшло з помилкою"
        print("закриття вікна: ядро вийшло" if not server else "SIGTERM: ядро вийшло")
        assert not pathlib.Path(f"/proc/{ui}").exists(), "UI пережив ядро"
        if options.calls:
            app = App(shots, desktop, release, KG_DEV_HASTE="1", KG_DEV_DRAWN_CAMERA="1", **more)
            filmed(app, desktop, server)
        if not release and not server:
            # П'ять хвилин із налаштувань тут — п'ять секунд.
            app = App(shots, desktop, release, KG_DEV_HASTE="1")
            app.next_screen()
            app.unlock()
            app.next_screen(8)
            app.shot("9-idle")
            print("бездіяльність: заблоковано")
        hits, looked = changed_files(begin)
        # Власні логи й знімки змінились щойно: нуль означає, що пошук нічого не бачить.
        assert looked, "жодного зміненого файла в домівці"
        report(f"домівка, {looked} змінених файлів", hits)
        data = subprocess.run(["grep", "-rlaF", "-e", NOTE, "-e", PASSWORD, shots / "data"],
                              capture_output=True, text=True).stdout.split()
        report("файли сховища", data)
        journal = subprocess.run(["journalctl", "--user", "--since", f"@{int(begin)}", "-o", "cat"],
                                 capture_output=True, text=True).stdout
        report("журнал", [m for m in (NOTE, PASSWORD) if m in journal])
        for history in (["cliphist", "list"], ["dunstctl", "history"]):
            if shutil.which(history[0]):
                said = subprocess.run(history, capture_output=True).stdout
                report(history[0], [m for m in MARKS if m in said])
    except SystemExit:
        if app and app.window:
            app.shot("failed")
        raise
    finally:
        try:
            if app and app.core.poll() is None:
                app.core.send_signal(signal.SIGTERM)
                app.core.wait(10)
        finally:
            if server:
                server.process.kill()
            if notices:
                notices.stop()
            desktop.stop()
            # Сценарій міг спинитись і до того, як місця пораховано.
            header = shots / "data/kilogram/header"
            if (options.chip or release) and not room and header.exists():
                room = Room(header)
            if room:
                print("чип наприкінці, зайнято:", ", ".join(room.taken()) or "нічого")
                room.free()
            if sound:
                sound.stop()
            if run:
                shutil.rmtree(run, ignore_errors=True)
            shutil.rmtree(shots / "data", ignore_errors=True)
            shutil.rmtree(shots / "app", ignore_errors=True)
    if leaked:
        sys.exit(f"ВИТІК: {', '.join(leaked)}")
    print(f"{build}: витоків немає")


if __name__ == "__main__":
    main()
