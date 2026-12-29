"""Flow installer in an isolated HOME, and no private data in the published flow."""
from pathlib import Path
import re
import subprocess
import sys
import tempfile

FLOW = Path(__file__).resolve().parents[1]/"flow"

private = re.compile(r"/home/(?!user\b)\w|glpat-|gh[pousr]_\w{20}|sk-[\w-]{20}|AKIA[0-9A-Z]{16}|"
                     r"-----BEGIN [A-Z ]*KEY-----|\w@[\w-]+\.(?:com|ru|org)\b|\b\d{11,}\b")
for path in FLOW.rglob("*"):
    if path.is_file() and "__pycache__" not in path.parts:
        text = path.read_text(encoding="utf-8")
        found = [match for match in private.findall(text) if match]
        assert not found, f"{path}: {found}"
        if path.suffix == ".py":
            compile(text, str(path), "exec")
        # Every referenced file is shipped.
        for name in re.findall(r"~/\.claude/((?:scripts|skills-ref|commands|agents|guides)/[\w./-]+\.(?:py|md))\b", text):
            assert (FLOW/"claude"/name).is_file(), f"{path}: {name}"

with tempfile.TemporaryDirectory() as temporary:
    home = Path(temporary)
    (home/".codex").mkdir()

    def install(*arguments, code=0):
        done = subprocess.run([str(FLOW/"install.sh"), *arguments], env={"HOME": str(home), "PATH": "/usr/bin:/bin"},
                              stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=60)
        assert done.returncode == code, done.stdout
        return done.stdout

    command = home/".claude/commands/z-flow.md"
    install("--dry-run")
    assert not command.exists()
    install()
    source = (FLOW/"claude/commands/z-flow.md").read_text()
    assert command.read_text() == source
    assert (home/".codex/skills/zc-flow/SKILL.md").is_file()
    assert "New: 0, updated: 0" in install()

    # An untouched file of an older version is updated, an edited one is kept.
    manifest = home/".claude/.vertuhai-flow.sha256"
    command.write_text("old version")
    old = subprocess.run(["sha256sum", str(command)], stdout=subprocess.PIPE, text=True, check=True).stdout
    kept = [line for line in manifest.read_text().splitlines() if not line.endswith("/z-flow.md")]
    manifest.write_text("\n".join([*kept, old]))
    assert "updated: 1" in install()
    assert command.read_text() == source
    command.write_text("mine")
    assert str(command) in install(code=1)
    assert command.read_text() == "mine"
    install("--force")
    assert command.read_text() == source
    backups = list((home/".claude/backups").glob("*/.claude/commands/z-flow.md"))
    assert [backup.read_text() for backup in backups] == ["mine"]

    checked = subprocess.run([sys.executable, str(home/".claude/scripts/flow_tools.py"), "branch-check", "t1234567890-fix-login"],
                             env={"HOME": str(home), "PATH": "/usr/bin:/bin"}, cwd=home,
                             stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=60)
    assert checked.returncode == 0, checked.stdout
print("PASS: flow installer keeps edited files; the published flow is complete and has no private data")
