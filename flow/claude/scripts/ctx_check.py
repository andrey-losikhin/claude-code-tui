#!/usr/bin/env python3
"""Размер контекста текущего диалога и рекомендация сменить диалог.

Контекст = input + cache_creation + cache_read последнего ответа ассистента (то, что
перечитывается на каждом ходу). Пороги: Z_CTX_WARN (по умолчанию 120000), Z_CTX_MAX (170000).

  ctx_check.py hook            хук UserPromptSubmit: читает JSON со stdin, молчит ниже порога
  ctx_check.py [--cwd <dir>]   вывод JSON для оркестратора (самый свежий диалог проекта)
"""
import glob
import json
import os
import sys
import tempfile
import time

WARN = int(os.environ.get("Z_CTX_WARN", "120000"))
MAXC = int(os.environ.get("Z_CTX_MAX", "170000"))
TAIL = 600_000


def last_context(path):
    try:
        size = os.path.getsize(path)
        with open(path, "rb") as fh:
            fh.seek(max(0, size - TAIL))
            data = fh.read().decode("utf-8", errors="ignore")
    except OSError:
        return None
    for line in reversed(data.split("\n")):
        if '"usage"' not in line or '"assistant"' not in line:
            continue
        try:
            d = json.loads(line)
        except Exception:
            continue
        if d.get("isSidechain") or d.get("type") != "assistant":
            continue
        u = (d.get("message") or {}).get("usage")
        if u:
            return (u.get("input_tokens", 0) + u.get("cache_creation_input_tokens", 0)
                    + u.get("cache_read_input_tokens", 0))
    return None


def level(tokens):
    if tokens >= MAXC:
        return "switch"
    if tokens >= WARN:
        return "warn"
    return "ok"


def newest_transcript(cwd):
    key = cwd.replace("/", "-").replace(".", "-")
    files = [f for f in glob.glob(os.path.expanduser(f"~/.claude/projects/{key}/*.jsonl"))]
    return max(files, key=os.path.getmtime) if files else None


FLOW_FRESH = 12 * 3600


def active_flow(cwd):
    """Имя задачи /z-flow, у которой flow-state.md менялся недавно (иначе None)."""
    cur = os.path.abspath(cwd or "")
    for _ in range(4):
        files = glob.glob(os.path.join(cur, ".docs", "tasks", "*", "flow-state.md"))
        if files:
            newest = max(files, key=os.path.getmtime)
            if time.time() - os.path.getmtime(newest) < FLOW_FRESH:
                return os.path.basename(os.path.dirname(newest))
            return None
        parent = os.path.dirname(cur)
        if parent == cur:
            break
        cur = parent
    return None


def message(tokens, path=None, cwd=None):
    k = tokens // 1000
    sid = os.path.basename(path)[:8] if path else "<id>"
    flow = active_flow(cwd)
    if flow:
        resume = f"`/z-flow {flow}` в новом диалоге (пересказ этого чата, если нужен: `/z-resume {sid}`)"
    else:
        resume = f"`/z-resume {sid}` (в новом диалоге подтянет выжимку этого; для задачи из флоу - `/z-flow <name>`)"
    if tokens >= MAXC:
        return (f"[ctx] Контекст диалога {k}k токенов: каждый ход перечитывает его целиком, расход лимита растёт. "
                "ПЕРВОЙ строкой ответа скажи пользователю, что пора начать новый диалог, и дай готовую команду: "
                f"{resume}. Если идёт /z-flow - сначала обнови flow-state.md (Следующее действие) и не начинай новый этап. "
                "Новую большую работу в этом диалоге не начинай.")
    return (f"[ctx] Контекст диалога {k}k токенов (порог смены {MAXC // 1000}k). Не перечитывай большие файлы, "
            f"отвечай кратко. Один раз кратко предупреди пользователя и сразу дай команду для нового диалога: {resume}.")


def hook():
    try:
        inp = json.load(sys.stdin)
    except Exception:
        return 0
    path = inp.get("transcript_path")
    if not path:
        return 0
    tokens = last_context(path)
    if tokens is None or level(tokens) == "ok":
        return 0
    state = os.path.join(tempfile.gettempdir(), f"z-ctx-{os.path.basename(path)[:36]}")
    try:
        prev = int(open(state).read() or 0)
    except Exception:
        prev = 0
    lvl_prev = level(prev) if prev else "ok"
    if level(tokens) == lvl_prev and tokens - prev < 15000:
        return 0
    try:
        open(state, "w").write(str(tokens))
    except OSError:
        pass
    print(message(tokens, path, inp.get("cwd")))
    return 0


def cli(argv):
    cwd = os.getcwd()
    if "--cwd" in argv:
        cwd = argv[argv.index("--cwd") + 1]
    path = newest_transcript(cwd)
    tokens = last_context(path) if path else None
    if tokens is None:
        print(json.dumps({"tokens": None, "level": "unknown"}))
        return 0
    print(json.dumps({"tokens": tokens, "level": level(tokens), "warn": WARN, "max": MAXC,
                      "advice": "" if level(tokens) == "ok" else message(tokens, path, cwd)}, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    sys.exit(hook() if len(sys.argv) > 1 and sys.argv[1] == "hook" else cli(sys.argv[1:]))
