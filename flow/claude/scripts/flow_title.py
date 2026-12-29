#!/usr/bin/env python3
"""Хук UserPromptSubmit: при `/z-flow <задача> ...` даёт чату название "<название задачи из monday> <N>".

N - порядковый номер окна задачи, как "окон" в usage_report.py (task_usage: candidate_files + is_task_window).
Задача берётся из ключа `name:<slug>`, из токена вида t<id>-<slug> или из токена с каталогом .docs/tasks/<токен>
в cwd или выше. Название - первый заголовок `# ` в .docs/tasks/<задача>/tz.md (туда этап 0 пишет название из monday);
нет файла или заголовок служебный ("ТЗ: <имя>") - slug задачи. Задача не найдена или любая ошибка - хук молчит.
"""
import json
import re
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from task_usage import TASK_RE, candidate_files, is_task_window  # noqa: E402

PROMPT_RE = re.compile(r"^\s*/z-flow\b(.*)", re.S)
DAYS = 120
TITLE_MAX = 60


def task_name(args: str, cwd: str) -> str | None:
    tokens = args.split()
    for tok in tokens:
        if tok.startswith("name:") and len(tok) > 5:
            return tok[5:]
    for tok in tokens:
        m = TASK_RE.fullmatch(tok.rstrip("."))
        if m:
            return m.group(0)
    if tokens and cwd and re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._-]*", tokens[0]):
        p = Path(cwd)
        if any((d / ".docs" / "tasks" / tokens[0]).is_dir() for d in [p, *list(p.parents)[:4]]):
            return tokens[0]
    return None


def tz_file(name: str, cwd: str) -> Path | None:
    if cwd:
        p = Path(cwd)
        for d in [p, *list(p.parents)[:4]]:
            f = d / ".docs" / "tasks" / name / "tz.md"
            if f.is_file():
                return f
    try:
        out = subprocess.run(["find", str(Path.home() / "Projects"), "-maxdepth", "12", "-path",
                              f"*/.docs/tasks/{name}/tz.md"], capture_output=True, text=True, timeout=10).stdout
    except (OSError, subprocess.TimeoutExpired):
        return None
    first = out.splitlines()[:1]
    return Path(first[0]) if first else None


def task_title(name: str, cwd: str) -> str:
    slug = re.sub(r"^t\d+-", "", name)
    f = tz_file(name, cwd)
    if f:
        try:
            with f.open(encoding="utf-8", errors="ignore") as fh:
                for line in fh:
                    if line.startswith("# "):
                        title = line[2:].strip()
                        if title and name not in title:
                            return title if len(title) <= TITLE_MAX else title[:TITLE_MAX - 3].rstrip() + "..."
                        break
        except OSError:
            pass
    return slug


def window_number(name: str, session_id: str) -> int:
    ids = [p.stem for p in candidate_files(name, DAYS) if p.stem == session_id or is_task_window(p, name)]
    if session_id in ids:
        return ids.index(session_id) + 1
    return len(ids) + 1


def main() -> None:
    data = json.load(sys.stdin)
    m = PROMPT_RE.match(data.get("prompt") or "")
    if not m:
        return
    cwd = data.get("cwd") or ""
    name = task_name(m.group(1), cwd)
    if not name:
        return
    n = window_number(name, data.get("session_id") or "")
    print(json.dumps({"hookSpecificOutput": {"hookEventName": "UserPromptSubmit",
                                             "sessionTitle": f"{task_title(name, cwd)} {n}"}}, ensure_ascii=False))


if __name__ == "__main__":
    try:
        main()
    except Exception:
        pass
