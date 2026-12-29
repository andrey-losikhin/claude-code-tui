"""Real Neovim, fake Claude, isolated files/config: no user history or nvim config."""
import fcntl
import json
import os
from pathlib import Path
import pty
import re
import select
import signal
import struct
import tempfile
import termios
import time
import uuid

REPO = Path(__file__).resolve().parents[1]
BINARY = REPO / "target/debug/vertuhai"

# Tests may run inside the TUI itself, which exports this to its children.
os.environ.pop('CCT_AGENT_ICONS', None)


class Tui:
    def __init__(self, env, wait_history=True, language='ru'):
        self.data = bytearray()
        self.exited = False
        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            os.chdir(REPO)
            env = dict(env, CODEX_HOME=str(Path(env["HOME"])/".codex"),
                       LC_ALL="C.UTF-8", LANGUAGE="en", CCT_LANG=language)
            os.execve(BINARY, [str(BINARY)], env)
        fcntl.ioctl(self.fd, termios.TIOCSWINSZ, struct.pack("HHHH", 40, 150, 0, 0))
        self.wait(lambda: {"ru": "Проекты", "en": "Projects"}[language] in self.text())
        if wait_history:
            self.wait(self.history_loaded)

    def history_loaded(self):
        # Only the footer shows it; the last write to that row wins.
        from screen import screen
        return not any("История загружается" in line or "Loading the history" in line
                       for line in screen(self))

    def text(self):
        return "".join(re.sub(r"\x1b\[[0-?]*[ -/]*[@-~]", "", self.data.decode(errors="replace")).split())

    def pump(self):
        if select.select([self.fd], [], [], 0.05)[0]:
            try:
                self.data.extend(os.read(self.fd, 65536))
            except OSError:
                pass

    def wait(self, condition):
        end = time.monotonic() + 8
        while time.monotonic() < end:
            self.pump()
            if condition():
                return
        raise AssertionError("TUI timeout: " + self.text()[-500:])

    def send(self, keys):
        os.write(self.fd, keys)
        for _ in range(4):
            self.pump()

    def finish(self):
        end = time.monotonic() + 5
        while time.monotonic() < end:
            pid, status = os.waitpid(self.pid, os.WNOHANG)
            if pid:
                self.exited = True
                os.close(self.fd)
                assert os.waitstatus_to_exitcode(status) == 0
                return
            self.pump()
        raise AssertionError("TUI did not finish: " + self.text()[-600:])

    def cleanup(self):
        if not self.exited:
            os.kill(self.pid, signal.SIGKILL)
            os.waitpid(self.pid, 0)
            os.close(self.fd)


def records(path):
    return [json.loads(line) for line in path.read_text().splitlines()] if path.exists() else []


def alive(pid):
    try:
        os.kill(pid, 0)
        return True
    except ProcessLookupError:
        return False
