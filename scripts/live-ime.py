#!/usr/bin/env python3
"""Жива перевірка методу вводу: справжній fcitx5 з піньїнем, клавіші — через віртуальну клавіатуру.

    python3 scripts/live-ime.py target/live-ime

Пароль метод вводу мусить пропустити літерами й не записати (інваріант 7), а в нотатці — працювати:
preedit, вікно підказок, commit. Збірка — та сама, що й для `live-app.py`; потрібні `fcitx5`,
`fcitx5-chinese-addons` і `wtype`. Знімки — подивитись очима: підказки мусять стояти біля каретки.

fcitx5 бачить лише вкладений композитор: своя шина D-Bus без автозапуску служб, налаштування й
словники — у каталозі з аргументу. `cloudpinyin` вимкнено: він шле введене в мережу.
"""
import argparse
import importlib.util
import os
import pathlib
import re
import signal
import subprocess
import sys
import time

spec = importlib.util.spec_from_file_location("live_app", pathlib.Path(__file__).with_name("live-app.py"))
live = importlib.util.module_from_spec(spec)
spec.loader.exec_module(live)

# Піньїнь узяв би це за склади: якщо він бачить пароль, літери не дійдуть.
PASSWORD = "nihaopassword"
# hidden_text (64) | sensitive_data (128) і мета «пароль» із text-input-unstable-v3.
SECRET_FIELD = "192, 8"
PROFILE = """[Groups/0]
Name=Default
Default Layout=us
DefaultIM=pinyin

[Groups/0/Items/0]
Name=keyboard-us
Layout=

[Groups/0/Items/1]
Name=pinyin
Layout=

[GroupOrder]
0=Default
"""
BUS = """<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig><type>session</type><listen>unix:tmpdir=/tmp</listen><policy context="default">
<allow send_destination="*" eavesdrop="true"/><allow eavesdrop="true"/><allow own="*"/>
</policy></busconfig>
"""


class InputMethod:
    """Кожен запуск — новий процес із тими самими файлами: словник fcitx5 пише, лише коли виходить."""

    def __init__(self, base, desktop):
        self.base, self.home, self.process = base, base / "fcitx", None
        settings = self.home / "config/fcitx5"
        settings.mkdir(parents=True)
        (settings / "profile").write_text(PROFILE)
        (settings / "config").write_text("[Behavior]\nActiveByDefault=True\n")
        (base / "bus.conf").write_text(BUS)
        self.env = {k: os.environ[k] for k in ("HOME", "PATH", "LANG", "XDG_RUNTIME_DIR") if k in os.environ}
        self.env |= {"WAYLAND_DISPLAY": desktop.display}
        self.env |= {f"XDG_{kind.upper()}_HOME": str(self.home / kind) for kind in ("config", "data", "cache")}

    def start(self):
        log = open(self.base / "fcitx.log", "ab")
        self.process = subprocess.Popen(
            ["dbus-run-session", f"--config-file={self.base}/bus.conf", "--", "fcitx5",
             "--disable=cloudpinyin,xcb,xim,notifications,ibusfrontend,fcitx4frontend"],
            env=self.env, stdin=subprocess.DEVNULL, stdout=log, stderr=log, start_new_session=True)
        time.sleep(2)

    def wtype(self, *args):
        """Не `sendshortcut`: той віддає клавішу вікну, оминаючи метод вводу."""
        subprocess.run(["wtype", *args], env=self.env, check=True)
        time.sleep(0.4)

    def stop(self):
        """Чекає на всю групу, а не лише на `dbus-run-session`. Віддає словник, яким він став."""
        if self.process:
            process, self.process = self.process, None
            os.killpg(process.pid, signal.SIGTERM)
            process.wait(10)

            def gone():
                try:
                    os.killpg(process.pid, 0)
                except ProcessLookupError:
                    return True
            live.wait("вихід fcitx5", gone)
        words = self.home / "data/fcitx5/pinyin/user.history"
        return words.read_bytes() if words.exists() else b""


def check(base, desktop, method):
    def log():
        return (base / "log.txt").read_text(errors="replace")

    def told(event, since=0):
        return re.findall(rf"{event}\((.*?)\)", log()[since:])

    def password(what, *focus):
        """Набирає пароль у полі, до якого ведуть клавіші [focus]."""
        for keys in focus:
            method.wtype(*keys)
        method.wtype("-d", "40", PASSWORD)
        assert told("set_content_type")[-1] == SECRET_FIELD, f"{what}: поле пароля без захисту"

    # Словник порівнюється цілком: піньїнь пише не літери, а ієрогліфи з кодами складів, та ще й
    # стиснуті, тож пошук самого пароля нічого не знайшов би й після витоку.
    method.start()
    untouched = method.stop()

    method.start()
    app = live.App(base, desktop, False, KG_DEV_UI=str(base / "ui.sh"))
    try:
        app.next_screen()
        password("створення")
        password("підтвердження", ["-k", "Tab"], ["-k", "Tab"], ["-k", "space"],
                 ["-M", "shift", "-k", "Tab", "-m", "shift"])
        app.shot("1-password")
        method.wtype("-k", "Return")
        app.next_screen(40)
        for _ in range(live.LOCK):
            method.wtype("-k", "Tab")
        method.wtype("-k", "Return")
        app.next_screen()
        password("розблокування")
        app.shot("2-unlock")
        method.wtype("-k", "Return")
        app.next_screen()
        assert not told("preedit_string") and not told("commit_string"), "метод вводу взявся за пароль"
        assert method.stop() == untouched, "після пароля словник fcitx5 змінився"
        print("пароль: літерами, повз метод вводу; словник не змінився")

        method.start()
        since = len(log())
        for _ in range(live.NOTE_FIELD):
            method.wtype("-k", "Tab")
        method.wtype("-d", "40", "nihao")
        app.shot("3-preedit")
        assert told("preedit_string", since)[-1].startswith('"ni hao"'), "у нотатці методу вводу немає"
        method.wtype("-k", "space")
        app.shot("4-commit")
        assert told("commit_string", since)[-1] == '"你好"'
        # Звичайний текст fcitx5 запам'ятовує (`AUDIT.md` D61). Заразом це доказ, що порівняння бачить
        # витік: якщо словник не змінився й тут, то й для пароля воно нічого не варте.
        assert method.stop() != untouched, "fcitx5 не записав і нотатки: перевірка пароля нічого не доводить"
        print("нотатка: ni hao → 你好; на диску — словник fcitx5")
    finally:
        if app.core.poll() is None:
            app.core.terminate()
            app.core.wait(10)


def main():
    parser = argparse.ArgumentParser(description="Жива перевірка методу вводу")
    parser.add_argument("base", type=pathlib.Path, metavar="каталог", help="новий, на диску, а не на tmpfs")
    base = parser.parse_args().base.resolve()
    base.mkdir(parents=True)
    # Траса протоколу — єдиний доказ того, що сказано методу вводу. Паролі тут несправжні.
    ui = base / "ui.sh"
    ui.write_text("#!/bin/sh\nexport WAYLAND_DEBUG=client\n"
                  f"exec '{live.BUNDLES}/debug/bundle/kilogram-ui' \"$@\"\n")
    ui.chmod(0o755)
    desktop = live.Desktop(base)
    try:
        method = InputMethod(base, desktop)
        try:
            check(base, desktop, method)
        finally:
            method.stop()
    finally:
        desktop.stop()


if __name__ == "__main__":
    main()
