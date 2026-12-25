"""Keyboard-only preview and close against disposable Claude stand-ins."""
from pathlib import Path
import signal
exec((Path(__file__).parent / "support.py").read_text())
exec((Path(__file__).parent / "screen.py").read_text())

with tempfile.TemporaryDirectory(prefix="chat-panel-") as directory:
    root = Path(directory)
    for folder in ("home", "config/claude-code-tui", "bin", "project"):
        (root / folder).mkdir(parents=True)
    (root/"config/claude-code-tui/config.json").write_text(json.dumps({"projects":[str(root/"project")]}))
    launches = root/"launches"
    fake = root/"bin/claude"
    fake.write_text(r"""#!/usr/bin/python3
import os, tty, json
tty.setraw(0)
pid = os.getpid()
with open(os.environ["LOG"], "a") as out:
    out.write(json.dumps(pid) + "\n")
os.write(1, f"PREVIEW_{pid}".encode())
while True:
    with open(os.environ["LOG"]+".keys", "ab") as out:
        out.write(os.read(0, 4096))
""")
    fake.chmod(0o755)
    tui = Tui(dict(HOME=str(root/"home"), PATH=str(root/"bin"), TERM="xterm-256color",
                   XDG_CONFIG_HOME=str(root/"config"), LOG=str(launches)))
    def see(text):
        tui.wait(lambda: any(text in row for row in screen(tui)))
    def send(keys):
        tui.send(keys.encode())
    try:
        for i in range(3):
            send("\x1bn\r" if i else "n\r")
            tui.wait(lambda: len(records(launches)) == i+1)
            see(f"PREVIEW_{records(launches)[i]}")
        a,b,c = records(launches)
        send("\x1b Е")
        see("Чаты 3/3")
        send(" ")
        tui.wait(lambda: "Чаты 3/3" not in "\n".join(screen(tui)))
        send("k")
        see(f"PREVIEW_{b}")
        send(" ")
        see("Чаты 2/3")
        for keys, pid in [("пп",a), ("о",b), ("П",c), ("k",b), ("gg",a), ("G",c),
                          ("г",a), ("в",c), ("л",b), ("gj",c), ("u",a), ("d",c)]:
            send(keys)
            see(f"PREVIEW_{pid}")
        send("ggй")
        see(f"PREVIEW_{c}")
        send("\x1b tggд")
        tui.wait(lambda: "Чаты 1/3" not in "\n".join(screen(tui)))
        see(f"PREVIEW_{a}")
        send("\x1b tjч")
        see("Чаты 2/2")
        tui.wait(lambda: not alive(b))
        assert alive(a) and alive(c)
        send("р")
        see(f"PREVIEW_{a}")
        send("\x1b tG")
        see(f"PREVIEW_{c}")
        os.kill(c, signal.SIGKILL)
        see("Чат завершён")
        send("xj")
        see("Чаты 1/1")
        assert alive(a)
        send("x")
        tui.wait(lambda: not alive(a))
        assert not (root/"launches.keys").stat().st_size
        send("\x1bq")
        tui.finish()
    finally:
        tui.cleanup()
    print("PASS: live previews, EN/RU Vim keys, selected close and native exit")
