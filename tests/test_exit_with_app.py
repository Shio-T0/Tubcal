"""TUBCAL_PARENT: a server the desktop app started on macOS or Linux ends once the
app has gone (main._exit_with_parent), however the app went."""

import os
import subprocess
import sys
import time
from pathlib import Path

import pytest

REPO = Path(__file__).resolve().parents[1]

pytestmark = pytest.mark.skipif(os.name == "nt", reason="Windows uses a job object instead")

# the "server": what main.main() does first, then waits as app.run() would
SERVER = "import main, time; main._exit_with_parent(); print('up', flush=True); time.sleep(60)"

# the "app": starts the server with its own pid as TUBCAL_PARENT, says the
# server's pid, then ends without stopping it (as a crash would)
APP = f"""
import os, subprocess, sys
env = dict(os.environ, TUBCAL_PARENT=str(os.getpid()))
server = subprocess.Popen([sys.executable, "-c", {SERVER!r}], env=env, cwd={str(REPO)!r},
                          stdout=subprocess.PIPE, text=True)
assert server.stdout.readline().strip() == "up"
print(server.pid, flush=True)
os._exit(0)
"""


def alive(pid):
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    # a zombie no one has reaped yet has ended too
    stat = Path(f"/proc/{pid}/stat")
    return not (stat.exists() and stat.read_text().split(")")[-1].split()[0] == "Z")


def test_the_server_ends_when_the_app_is_gone():
    out = subprocess.run([sys.executable, "-c", APP], capture_output=True, text=True, timeout=60, cwd=REPO)
    assert out.returncode == 0, out.stderr
    pid = int(out.stdout.strip())
    deadline = time.time() + 10
    while alive(pid) and time.time() < deadline:
        time.sleep(0.2)
    if alive(pid):
        os.kill(pid, 9)
        pytest.fail("the server outlived the app that started it")


def test_without_it_nothing_watches(monkeypatch):
    import threading

    import main

    monkeypatch.delenv("TUBCAL_PARENT", raising=False)
    before = {t.name for t in threading.enumerate()}
    main._exit_with_parent()
    assert "exit-with-app" not in {t.name for t in threading.enumerate()} - before
