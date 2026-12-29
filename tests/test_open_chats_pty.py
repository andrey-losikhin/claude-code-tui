"""Open chats grouped by project and task, driven by h/j/k/l instead of arrows."""
from pathlib import Path
exec((Path(__file__).parent / "support.py").read_text())
exec((Path(__file__).parent / "screen.py").read_text())

with tempfile.TemporaryDirectory(prefix="open-chats-") as directory:
    root = Path(directory)
    for folder in ("home/.claude/projects/test", "config/claude-code-tui", "bin", "alpha", "beta"):
        (root / folder).mkdir(parents=True)
    ids = {name: str(uuid.uuid4()) for name in ("FREE_ONE", "TASK_ONE", "BETA_ONE")}
    for name, id in ids.items():
        folder = root / ("beta" if name == "BETA_ONE" else "alpha")
        (root/"home/.claude/projects/test"/f"{id}.jsonl").write_text(
            json.dumps({"sessionId": id, "cwd": str(folder), "aiTitle": name}) + "\n")
    (root/"config/claude-code-tui/config.json").write_text(json.dumps({
        "projects": [str(root/"alpha"), str(root/"beta")],
        "session_flows": {ids["TASK_ONE"]: "demo-task"}}))
    fake = root/"bin/claude"
    fake.write_text(r"""#!/usr/bin/python3
import json, os, shlex, subprocess, sys, tty
tty.setraw(0)
id = next(a.split('=',1)[1] for a in sys.argv if a.startswith(('--session-id=','--resume=')))
settings = json.loads(sys.argv[sys.argv.index('--settings')+1])
def hook(name):
    subprocess.run(shlex.split(settings['hooks'][name][0]['hooks'][0]['command']),
                   input=json.dumps(dict(session_id=id, hook_event_name=name)).encode(), check=True)
os.write(1, f"SCREEN_{id}".encode())
while True:
    data = os.read(0, 4096)
    with open(os.environ["LOG"], "ab") as out:
        out.write(data)
    if b'!' in data:
        hook('UserPromptSubmit')
        subprocess.Popen(['sleep', '1']).wait()
        hook('Stop')
""")
    fake.chmod(0o755)
    tui = Tui(dict(HOME=str(root/"home"), PATH=str(root/"bin")+":/usr/bin:/bin", TERM="xterm-256color",
                   XDG_CONFIG_HOME=str(root/"config"), LOG=str(root/"keys")))
    def rows():
        """Rows of the open-chats panel without its border."""
        lines = [line[:48] for line in screen(tui)]
        top = next((i for i, line in enumerate(lines) if "3 · Открытые" in line), None)
        return [] if top is None else lines[top:]
    def at(text):
        return next((i for i, line in enumerate(rows()) if text in line), None)
    def active(name):
        tui.wait(lambda: any(f"SCREEN_{ids[name]}" in line for line in screen(tui)))
    def open_chat(name):
        tui.send(b"\x1b1f" + name.encode() + b"\r")
        for _ in range(8):
            if any(f"SCREEN_{ids[name]}" in line for line in screen(tui)):
                return
            tui.send(b"j\r")
        active(name)
    try:
        open_chat("FREE_ONE")
        tui.wait(lambda: at("FREE_ONE") is not None)
        assert at("без задачи") is None and at("alpha · 1") is None
        open_chat("BETA_ONE")
        open_chat("TASK_ONE")
        order = ("alpha · 2", "demo-task", "TASK_ONE", "без задачи", "FREE_ONE", "beta · 1", "BETA_ONE")
        tui.wait(lambda: all(at(text) is not None for text in order))
        places = [at(text) for text in order]
        assert places == sorted(places), rows()

        # j/k skip headings, in both layouts.
        tui.send(b"\x1b3")
        for key, name in (("j", "FREE_ONE"), ("о", "BETA_ONE"), ("k", "FREE_ONE"), ("л", "TASK_ONE")):
            tui.send(key.encode())
            active(name)
        # A click on a heading keeps the chat, a click on a chat opens it.
        top = next(i for i, line in enumerate(screen(tui)) if "3 · Открытые" in line)
        def click(text):
            tui.send(f"\x1b[<0;10;{top + at(text) + 1}M\x1b[<0;10;{top + at(text) + 1}m".encode())
        click("beta · 1")
        active("TASK_ONE")
        click("BETA_ONE")
        active("BETA_ONE")

        # Anything typed while opening the chats is not under test.
        (root/"keys").unlink(missing_ok=True)
        # Alt+Shift+L moves to the dialogue; the reply arrives while another chat is shown.
        tui.send(b"\x1bL!")
        tui.send(b"\x1b[5;3~")
        active("FREE_ONE")
        tui.wait(lambda: at("beta · 1 · ждут 1") is not None and at("ждут 1: Alt+W") == 0)
        tui.send("\x1bц".encode())
        active("BETA_ONE")
        tui.wait(lambda: at("ждут") is None)
        assert (root/"keys").read_bytes() == b"!", (root/"keys").read_bytes()

        # The preview list has the same headings.
        tui.send(b"\x1b t")
        tui.wait(lambda: any("Чаты 3/3" in line for line in screen(tui)))
        text = "\n".join(line[:50] for line in screen(tui))
        assert text.index("alpha · 2") < text.index("demo-task") < text.index("beta · 1")
        tui.send(b"q")
        tui.wait(lambda: at("demo-task") is not None)

        # Letters type in search and Ctrl+J/K move.
        tui.send(b"\x1bsONE")
        tui.wait(lambda: sum("_ONE" in line[30:] for line in screen(tui)) >= 3)
        tui.send(b"\x0a\x0b\x1b")
        tui.send(b"\x1bq")
        tui.finish()
    finally:
        tui.cleanup()
    print("PASS: grouped open chats, waiting counter, h/j/k/l and heading clicks")
