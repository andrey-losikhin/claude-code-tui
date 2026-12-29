#!/usr/bin/env python3
"""Lessons from mistakes: Claude's answer led to an error or rework -> rule that prevents a repeat.

  lessons.py add <repo|global> "<что сделал не так>" "<почему, корневая причина>" "<правило на будущее>" [--cat <категория>] [--cwd <dir>]
      NEW L<n> | REPEAT L<n> x<count>  (similar rule already exists -> counter grows, it is a repeated mistake)
  lessons.py show [--cwd <dir>] [--limit N]   - compact rules: global + current repo, most repeated first
  lessons.py hook-start                        - SessionStart hook: prints rules as context
  lessons.py hook-prompt                       - UserPromptSubmit hook: detects user correction, asks to record a lesson
Storage: global ~/.claude/lessons/lessons.jsonl, repo <git root>/.docs/lessons.jsonl
Categories: question (лишний вопрос), memory (забыл решение), spec (не по ТЗ), code (ошибка в коде),
            review (ревью), process (флоу, порядок), tool (команда, инструмент), other
"""
import json
import re
import subprocess
import sys
from datetime import date
from pathlib import Path

GLOBAL = Path.home() / ".claude" / "lessons" / "lessons.jsonl"

CORRECTION = re.compile(
    r"не так|не то[\s,.!?]|переделай|передела|исправь (это|ошибк)|опять|снова (то же|одно)|по кругу|"
    r"я же (говорил|писал)|уже (обсуждали|говорил|писал|закрыли|решили)|смотри тз|см\. тз|как в коде|"
    r"зачем ты|почему ты|неправильно|неверно|сломал|ошибся|ошибка твоя|верни как было|откати|"
    r"не выдумывай|не додумывай|не спрашивай|сколько можно|прекрати|ты (забыл|пропустил|не учёл|не учел)",
    re.I,
)


def repo_root(cwd):
    try:
        out = subprocess.run(["git", "-C", cwd, "rev-parse", "--show-toplevel"],
                             capture_output=True, text=True, timeout=3)
        return Path(out.stdout.strip()) if out.returncode == 0 and out.stdout.strip() else None
    except Exception:
        return None


def store(scope, cwd):
    if scope == "global":
        return GLOBAL
    root = repo_root(cwd)
    return root / ".docs" / "lessons.jsonl" if root else GLOBAL


def load(p):
    rows = []
    if p.exists():
        for line in p.read_text(encoding="utf-8").splitlines():
            try:
                rows.append(json.loads(line))
            except Exception:
                pass
    return rows


def save(p, rows):
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text("".join(json.dumps(r, ensure_ascii=False) + "\n" for r in rows), encoding="utf-8")


def words(s):
    return {w[:5] for w in re.findall(r"\w{3,}", s.lower())}


def sim(a, b):
    wa, wb = words(a), words(b)
    if not wa or not wb:
        return 0.0
    return len(wa & wb) / min(len(wa), len(wb))


def opt(argv, name, default=None):
    return argv[argv.index(name) + 1] if name in argv else default


def rules(cwd, limit):
    rows = [("g", r) for r in load(GLOBAL)]
    root = repo_root(cwd)
    if root:
        rows += [("r", r) for r in load(root / ".docs" / "lessons.jsonl")]
    rows.sort(key=lambda x: (-x[1].get("count", 1), x[1].get("last", "")), reverse=False)
    return rows[:limit]


def fmt(rows):
    return "\n".join(f"- [{r.get('cat', 'other')}{' x' + str(r['count']) if r.get('count', 1) > 1 else ''}] {r['rule']}"
                     for _, r in rows)


def main(argv):
    if not argv:
        print(__doc__)
        return 2
    cmd = argv[0]
    if cmd == "add":
        scope, wrong, why, rule = argv[1:5]
        p = store(scope, opt(argv, "--cwd", "."))
        rows = load(p)
        for r in rows:
            if sim(rule, r["rule"]) >= 0.6:
                r["count"] = r.get("count", 1) + 1
                r["last"] = str(date.today())
                r.setdefault("cases", []).append(wrong[:200])
                r["cases"] = r["cases"][-5:]
                save(p, rows)
                print(f"REPEAT {r['id']} x{r['count']} ({p}): правило уже было и нарушено снова - усили его в тексте скилла")
                return 0
        lid = f"L{len(rows) + 1}"
        rows.append({"id": lid, "cat": opt(argv, "--cat", "other"), "rule": rule, "why": why,
                     "cases": [wrong[:200]], "count": 1, "date": str(date.today()), "last": str(date.today())})
        save(p, rows)
        print(f"NEW {lid} ({p})")
    elif cmd == "show":
        out = fmt(rules(opt(argv, "--cwd", "."), int(opt(argv, "--limit", "30"))))
        print(out or "уроков нет")
    elif cmd in ("hook-start", "hook-prompt"):
        try:
            inp = json.load(sys.stdin)
        except Exception:
            inp = {}
        cwd = inp.get("cwd") or "."
        if cmd == "hook-start":
            out = fmt(rules(cwd, 15))
            if out:
                print("[lessons] Правила из прошлых ошибок (не повторять):\n" + out)
        elif CORRECTION.search(inp.get("prompt", "")):
            print("[lessons] Похоже, пользователь исправляет прошлый ответ. Сначала исправь. Затем одной командой запиши урок "
                  "(корневая причина, а не симптом; правило проверяемое и общее): "
                  "python3 ~/.claude/scripts/lessons.py add <repo|global> \"<что сделал не так>\" \"<почему>\" \"<правило>\" "
                  "--cat <question|memory|spec|code|review|process|tool|other>. "
                  "repo - про этот проект, global - про поведение и флоу. Если это не исправление - ничего не записывай. "
                  "В ответе одна строка: \"Урок: <правило>\".")
    else:
        print(__doc__)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
