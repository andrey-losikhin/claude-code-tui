"""English interface and switching the language from the command palette."""
import json
import os
from pathlib import Path
import re
import tempfile

from screen import screen
from support import Tui

with tempfile.TemporaryDirectory() as temporary:
    root = Path(temporary)
    for folder in ("home", "config/claude-code-tui", "bin", "project"):
        (root/folder).mkdir(parents=True)
    config = root/"config/claude-code-tui/config.json"
    config.write_text(json.dumps({"projects": [str(root/"project")]}))
    fake = root/"bin/claude"
    fake.write_text("#!/bin/sh\nexec sleep 60\n")
    fake.chmod(0o755)
    env = dict(os.environ, HOME=str(root/"home"), XDG_CONFIG_HOME=str(root/"config"),
               XDG_RUNTIME_DIR=str(root), PATH=f"{root}/bin:/usr/bin:/bin")
    tui = Tui(env, language="en")
    try:
        def shown():
            return "\n".join(screen(tui))

        assert not re.search("[А-Яа-яЁё]", shown()), shown()
        # Every section of the help is reachable and has no Russian left.
        tui.send(b"\x1bh")
        tui.wait(lambda: "Keyboard help" in shown())
        seen = ""
        for _ in range(12):
            seen += shown()
            tui.send(b"\x1b[B" * 5)
        assert "Leave terminal input mode" in seen, seen[-3000:]
        assert not re.search("[А-Яа-яЁё]", seen), seen
        tui.send(b"\x1b")
        tui.wait(lambda: "Keyboard help" not in shown())
        # Alt+K, the entry is found by its name in either language.
        tui.send(b"\x1bk")
        tui.wait(lambda: "Command palette" in shown())
        tui.send("язык".encode())
        tui.wait(lambda: "Language / Язык" in shown() and "Command palette" not in shown())
        tui.send(b"\r")
        tui.wait(lambda: "Язык интерфейса: русский" in shown())
        assert json.loads(config.read_text())["language"] == "ru"
        assert "Проекты" in shown()
        tui.send(b"\x1bq")
        tui.finish()
    finally:
        tui.cleanup()
print("PASS: English interface, help and palette; the language switch is saved")
