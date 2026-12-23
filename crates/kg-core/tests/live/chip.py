"""Чип для одного ядра: емулятор `swtpm` за псевдотерміналом.

Першим рядком каже шлях термінала. Далі слухає рядки: `mute` — чип на все відповідає збоєм,
`speak` — знову працює, `replace` — інший чип, порожній. На кожен відповідає `ok`.
"""
import os
import pathlib
import shutil
import socket
import subprocess
import sys
import threading
import time
import tty

# TPM_RC_FAILURE: чип зламався й чекає на перезавантаження.
FAILURE = bytes.fromhex("80010000000a00000101")
base = pathlib.Path(sys.argv[1]).resolve()
lock = threading.Lock()
mute = False
chip = link = None


def start():
    """Новий чип: порожній стан і нове з'єднання."""
    global chip, link
    if chip:
        chip.kill()
        chip.wait()
        link.close()
    shutil.rmtree(base, ignore_errors=True)
    base.mkdir()
    # Відносний: шлях у глибокому worktree не вліз би в `sockaddr_un`.
    path = "sock"
    chip = subprocess.Popen(
        ["swtpm", "socket", "--tpm2", "--server", f"type=unixio,path={path}",
         "--flags", "not-need-init,startup-clear", "--tpmstate", "dir=."],
        cwd=base, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    link = socket.socket(socket.AF_UNIX)
    os.chdir(base)
    for _ in range(200):
        try:
            return link.connect(path)
        except OSError:
            time.sleep(0.02)
    sys.exit("swtpm мовчить")


def whole(read):
    """Одна команда чи відповідь: її довжина — у байтах 2–5."""
    data = b""
    while len(data) < 6 or len(data) < int.from_bytes(data[2:6], "big"):
        data += read(4096)
    return data


def serve(master):
    while True:
        command = whole(lambda size: os.read(master, size))
        with lock:
            answer = FAILURE
            if not mute:
                link.sendall(command)
                answer = whole(link.recv)
        os.write(master, answer)


start()
# Свій кінець термінала лишаємо відкритим: без жодного читача він «кладе слухавку».
master, slave = os.openpty()
tty.setraw(slave)
print(os.ttyname(slave), flush=True)
threading.Thread(target=serve, args=(master,), daemon=True).start()
for line in sys.stdin:
    with lock:
        if line.strip() == "replace":
            start()
        else:
            mute = line.strip() == "mute"
    print("ok", flush=True)
chip.kill()
