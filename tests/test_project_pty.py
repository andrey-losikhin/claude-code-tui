"""Project panel with isolated Neovim, fake CLI and a disposable Git repository."""
from pathlib import Path
import subprocess
exec((Path(__file__).parent / "support.py").read_text())
exec((Path(__file__).parent / "screen.py").read_text())

with tempfile.TemporaryDirectory(prefix="cct-project-") as directory:
    root = Path(directory)
    project = root / "project with spaces"
    config = root / "config/claude-code-tui/config.json"
    for folder in (project, root/"home", root/"bin", config.parent):
        folder.mkdir(parents=True)
    env = dict(HOME=str(root/"home"), XDG_CONFIG_HOME=str(root/"config"),
               XDG_DATA_HOME=str(root/"data"), XDG_STATE_HOME=str(root/"state"),
               XDG_CACHE_HOME=str(root/"cache"), SHELL="/bin/sh", TERM="xterm-256color",
               PATH=f"{root}/bin:/usr/bin", LANG="C.UTF-8", GIT_CONFIG_NOSYSTEM="1")
    config.write_text(json.dumps({"projects":[str(project)]}))
    fake = root/"bin/claude"
    fake.write_text("#!/bin/sh\necho CHAT_ALIVE example.txt:2\nexec cat\n")
    fake.chmod(0o755)
    def git(*args):
        subprocess.run(["git", *args], cwd=project, env=env, check=True)
    git("init", "-q", "-b", "fixture")
    file = project/"example.txt"
    file.write_text("STAGED_LINE\n")
    git("add", "example.txt")
    file.write_text("WORKING_LINE\n\tINDENT\n")
    tui = Tui(env)
    try:
        def see(token):
            tui.wait(lambda: token in "\n".join(screen(tui)))
        tui.send(b"n\r")
        see("CHAT_ALIVE")
        init = root/"config/nvim/init.vim"
        init.parent.mkdir()
        init.write_text("nnoremap Q IUSER_CONFIG_<Esc>\n")
        row, line = next((y, line) for y, line in enumerate(screen(tui), 1) if "CHAT_ALIVE" in line)
        col = line.index("example.txt") + 2
        tui.send(f"\x1b[<16;{col};{row}M\x1b[<16;{col};{row}m".encode())
        see("WORKING_LINE")
        tui.send(b"Q:wq\r")
        see("CHAT_ALIVE")
        assert file.read_text() == "WORKING_LINE\n\tUSER_CONFIG_INDENT\n"
        file.write_text("WORKING_LINE\n\tINDENT\n")
        tui.send("\x1bп".encode())
        see("Files Git Diff Index")
        see("example.txt")
        def click(x,y):
            tui.send(f"\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m".encode())
        click(127,2)
        see("AM example.txt")
        click(131,2)
        see("+WORKING_LINE")
        see(r"+\tINDENT")
        click(136,2)
        see("+STAGED_LINE")
        click(121,2)
        see("example.txt")
        click(124,3)
        see("WORKING_LINE")
        tui.send(b":q\r")
        see("CHAT_ALIVE")
        tui.send(b"\x1b[<0;119;6M\x1b[<32;108;6M\x1b[<0;108;6m")
        tui.wait(lambda: json.loads(config.read_text())["layout"]["right_width"] == 43)
        tui.send(b"\x1bg")
        tui.send("\x1bз".encode())
        see("example.txt")
        tui.send(b" 1")
        see("example.txt")
        tui.send(b" 2")
        see("AM example.txt")
        tui.send(b" 3")
        see("+WORKING_LINE")
        tui.send(b" 7")
        see("+STAGED_LINE")
        tui.send(b" 4echo TEST_'OK'\r")
        see("TEST_OK")
        tui.send(b" 6")
        see("[fixture]")
        tui.send(b" 8")
        see(":terminal git worktree add --")
        tui.send(b"\x1b")
        tui.send(b" 5")
        tui.send(b"echo SHELL_'OK'\r")
        see("SHELL_OK")
        tui.send(b"\x1bp")
        see("CHAT_ALIVE")
        tui.send(b"\x1bn\r")
        see("CHAT_ALIVE")
        tui.send(b"\x1bp")
        see("example.txt")
        assert "SHELL_OK" not in "\n".join(screen(tui))
        tui.send(b":qa\r")
        see("CHAT_ALIVE")
        tui.send(b"\x1bj")
        tui.send(b"\x1bp")
        see("SHELL_OK")
        tui.send(b"exit\r")
        # Older Neovim keeps the finished terminal open until a key is pressed.
        def shell_screen():
            return "\n".join(screen(tui))
        tui.wait(lambda: "Process exited" in shell_screen() or "SHELL_OK" not in shell_screen())
        tui.send(b"\x1b")
        tui.wait(lambda: "SHELL_OK" not in shell_screen())
        tui.send(b":tabedit example.txt\r")
        see("WORKING_LINE")
        tui.send(b"GoEDIT_OK\x1b")
        see("EDIT_OK")
        tui.send(b":qa\r")
        see("EDIT_OK")
        assert "EDIT_OK" not in file.read_text()
        tui.send(b"\x1b:wqa\r")
        see("CHAT_ALIVE")
        assert "EDIT_OK" in file.read_text()
        tui.send("\x1bn\x1bц".encode())
        see("не удалось создать")
        git("-c","user.name=Test","-c","user.email=test@example.invalid","commit","-qm","fixture")
        # Stall Git so Esc is processed while the picker is waiting.
        wrapper = root/"bin/git"
        wrapper.write_text("#!/bin/sh\nsleep 0.6\nexec /usr/bin/git \"$@\"\n")
        wrapper.chmod(0o755)
        tui.send(b"\x1bw\x1b")
        see("Git продолжает работу")
        tui.wait(lambda: any(root.glob("cct-*/example.txt")))
        see("Git продолжает работу")
        wrapper.unlink()
        tui.send(b"\x1bn")
        tui.send(b"\x1bw")
        tui.wait(lambda: len(list(root.glob("cct-*/example.txt")))==2)
        see("CHAT_ALIVE")
        tui.send(b"\x1bp")
        see("cct-")
        tui.send(b":tabedit example.txt\r")
        see("STAGED_LINE")
        tui.send(b"GoORPHAN_BUFFER\x1b")
        see("ORPHAN_BUFFER")
        tui.send(b"\x1bp")
        see("CHAT_ALIVE")
        tui.send(b"\x03")
        see("CLI завершён")
        tui.send(b"\x1bo")
        see("ORPHAN_BUFFER")
        tui.send(b":qa!\r")
        see("Проекты")
        tui.send(b"\x1bq")
        tui.finish()
        print("PASS: project files, Git status and both diffs, test command, dirty buffer and return")
    finally:
        tui.cleanup()

# Alt+Space B binds a chat without a task; the binding survives a restart until removed.
with tempfile.TemporaryDirectory(prefix="cct-bind-") as directory:
    root = Path(directory)
    project = root / "project"
    config = root / "config/claude-code-tui/config.json"
    history = root / "home/.claude/projects/demo"
    tasks = project / ".docs/tasks"
    for folder in (history, root/"bin", config.parent, tasks/"orders", tasks/"zc-orders",
                   tasks/"bad name", root/"outside"):
        folder.mkdir(parents=True)
    (tasks/"linked-away").symlink_to(root/"outside", target_is_directory=True)
    config.write_text(json.dumps({"projects": [str(project)]}))
    sid = str(uuid.uuid4())
    (history/(sid+".jsonl")).write_text(json.dumps(dict(type="user", sessionId=sid, cwd=str(project),
        aiTitle="Loose", message=dict(content="hello"))) + "\n")
    log = root / "launches"
    fake = root / "bin/claude"
    fake.write_text('#!/bin/sh\necho started >> "$LOG"\nexec /bin/cat\n')
    fake.chmod(0o755)
    env = dict(HOME=str(root/"home"), XDG_CONFIG_HOME=str(root/"config"), XDG_DATA_HOME=str(root/"data"),
               PATH=str(root/"bin"), LOG=str(log), CCT_USAGE="0", TERM="xterm-256color")

    def shown(text):
        return any(text in line for line in screen(tui))

    def bindings():
        return json.loads(config.read_text()).get("session_flows", {})

    def quit():
        tui.send(b"\x1bq")
        tui.finish()

    tui = Tui(env)
    try:
        tui.wait(lambda: shown("Loose"))
        # The project row is selected and no chat is open.
        tui.send(b"\x1b b")
        tui.wait(lambda: shown("Выберите чат"))
        tui.send(b"\x1b[B")
        tui.send(b"\x1b b")
        tui.wait(lambda: shown("Привязать чат: Loose") and shown("orders"))
        assert not shown("linked-away") and not shown("bad name") and not shown("zc-orders")
        assert not shown("Отвязать")
        tui.send(b"\r")
        tui.wait(lambda: shown("Чат привязан к orders") and shown("▾ [1] orders"))
        assert bindings() == {sid: "orders"}
        quit()
    finally:
        tui.cleanup()

    tui = Tui(env)
    try:
        tui.wait(lambda: shown("▾ [1] orders") and shown("Loose"))
        tui.send(b"\x1b[B")
        tui.send(b"\x1b[B")
        tui.send(b"\x1b b")
        tui.wait(lambda: shown("Отвязать"))
        tui.send(b"\x1b[B")
        tui.send(b"\r")
        tui.wait(lambda: shown("Привязка снята") and not shown("▾ [1] orders"))
        assert shown("Loose") and bindings() == {}
        quit()
    finally:
        tui.cleanup()

    tui = Tui(env)
    try:
        tui.wait(lambda: shown("Loose"))
        assert not shown("[1] orders")
        quit()
    finally:
        tui.cleanup()
    assert not log.exists()
    print("PASS: a chat is bound to a task by hand, keeps it over a restart and is unbound")
