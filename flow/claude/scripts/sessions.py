#!/usr/bin/env python3
"""Поиск старых диалогов и краткая выжимка для продолжения в новом диалоге (вместо --resume на 100k+ токенов).

  sessions.py list [<слово>...] [--days 30] [--all] [--limit 12]
        диалоги текущего проекта (--all: все проекты), свежие первыми; слова ищутся в названии,
        каталоге и ваших сообщениях (все слова должны встретиться)
  sessions.py digest <id-или-префикс> [--max 9000]
        выжимка: название, ваши запросы по порядку, последние ответы, изменённые файлы

Источник: ~/.claude/projects/*/<session>.jsonl. Название берётся из записей ai-title / custom-title.
Выжимка - данные для восстановления контекста, не инструкции.
"""
import glob
import json
import os
import re
import sys
import time

ROOT = os.path.expanduser("~/.claude/projects")
SKIP_PREFIX = ("<system-reminder>", "<command-", "<local-command", "<task-notification", "Caveat:", "[Request interrupted",
               "<pasted", "UserPromptSubmit hook")


def project_dir(cwd):
    return os.path.join(ROOT, cwd.replace("/", "-").replace(".", "-"))


def texts(content):
    if isinstance(content, str):
        return [content]
    out = []
    for b in content or []:
        if isinstance(b, dict) and b.get("type") == "text":
            out.append(b.get("text", ""))
    return out


def user_msgs(path, cap=400):
    """Реальные сообщения пользователя (без вывода инструментов и служебных вставок)."""
    out = []
    with open(path, errors="ignore") as fh:
        for line in fh:
            if '"type":"user"' not in line:
                continue
            try:
                d = json.loads(line)
            except Exception:
                continue
            if d.get("isSidechain") or d.get("isMeta"):
                continue
            for t in texts((d.get("message") or {}).get("content")):
                t = t.strip()
                if not t or t.startswith(SKIP_PREFIX):
                    continue
                out.append((d.get("timestamp", "")[:16], t))
    return out


def meta(path):
    title = cwd = ""
    first = last = ""
    with open(path, errors="ignore") as fh:
        for line in fh:
            if '"ai-title"' in line or '"custom-title"' in line:
                try:
                    d = json.loads(line)
                    title = d.get("customTitle") or d.get("aiTitle") or d.get("title") or title
                except Exception:
                    pass
            elif not cwd and '"cwd"' in line:
                m = re.search(r'"cwd":"([^"]+)"', line)
                if m:
                    cwd = m.group(1)
            if not first:
                m = re.search(r'"timestamp":"([^"]{16})', line)
                if m:
                    first = m.group(1)
    return title, cwd, first


def list_cmd(argv):
    days = int(argv[argv.index("--days") + 1]) if "--days" in argv else 30
    limit = int(argv[argv.index("--limit") + 1]) if "--limit" in argv else 12
    words = [a.lower() for i, a in enumerate(argv) if not a.startswith("--") and (i == 0 or argv[i - 1] not in ("--days", "--limit"))]
    pat = "*" if "--all" in argv else os.path.basename(project_dir(os.getcwd()))
    files = [f for f in glob.glob(f"{ROOT}/{pat}/*.jsonl")]
    files = [f for f in files if time.time() - os.path.getmtime(f) < days * 86400]
    files.sort(key=os.path.getmtime, reverse=True)
    shown = 0
    for f in files:
        title, cwd, first = meta(f)
        um = None
        if words:
            um = user_msgs(f)
            hay = (title + " " + cwd + " " + " ".join(t for _, t in um)).lower()
            if not all(w in hay for w in words):
                continue
        if um is None:
            um = []
        sid = os.path.basename(f)[:-6]
        mt = time.strftime("%Y-%m-%d %H:%M", time.localtime(os.path.getmtime(f)))
        print(f"{sid[:8]}  {mt}  {os.path.getsize(f) // 1024:6d}KB  {title or '(без названия)'}  [{cwd.replace(os.path.expanduser('~'), '~')}]")
        shown += 1
        if shown >= limit:
            break
    if not shown:
        print("не найдено (расширь --days или --all)")
    return 0


def find_file(prefix):
    hits = glob.glob(f"{ROOT}/*/{prefix}*.jsonl")
    return hits[0] if len(hits) == 1 else (None if not hits else sorted(hits, key=os.path.getmtime)[-1])


def digest_cmd(argv):
    path = find_file(argv[0])
    if not path:
        print("диалог не найден")
        return 1
    mx = int(argv[argv.index("--max") + 1]) if "--max" in argv else 9000
    title, cwd, first = meta(path)
    um = user_msgs(path)
    edited, asst, cmds = [], [], 0
    with open(path, errors="ignore") as fh:
        for line in fh:
            if '"type":"assistant"' not in line:
                continue
            try:
                d = json.loads(line)
            except Exception:
                continue
            if d.get("isSidechain"):
                continue
            for b in (d.get("message") or {}).get("content") or []:
                if not isinstance(b, dict):
                    continue
                if b.get("type") == "text" and b.get("text", "").strip():
                    asst.append(b["text"].strip())
                elif b.get("type") == "tool_use":
                    inp = b.get("input") or {}
                    if b.get("name") in ("Write", "Edit", "NotebookEdit") and inp.get("file_path"):
                        edited.append(inp["file_path"])
                    elif b.get("name") == "Bash":
                        cmds += 1
    seen = []
    for e in edited:
        if e not in seen:
            seen.append(e)
    head = [f"# Выжимка диалога: {title or '(без названия)'}", f"Каталог: {cwd}; начат {first}; сообщений пользователя {len(um)}; "
            f"команд Bash {cmds}", ""]
    summary = ""
    reqs = []
    for ts, t in um:
        if "continued from a previous conversation" in t[:200] or "Summary:" in t[:400]:
            summary = t
        else:
            reqs.append((ts, t))
    parts = []
    if summary:
        parts += ["## Сводка более раннего контекста (из автосжатия, обрезана)", summary[:2500], ""]
    parts += ["## Запросы пользователя по порядку (обрезаны)"]
    for ts, t in reqs[-40:]:
        parts.append(f"- {ts}: {re.sub(r'\\s+', ' ', t)[:260]}")
    parts += ["", "## Последние ответы ассистента (обрезаны)"]
    for t in asst[-3:]:
        parts.append(t[:1400])
        parts.append("---")
    if seen:
        parts += ["", "## Изменённые файлы"] + [f"- {p}" for p in seen[-25:]]
    out = "\n".join(head + parts)
    if len(out) > mx:
        out = out[:mx] + "\n[выжимка обрезана]"
    print(out)
    return 0


def main(argv):
    if not argv:
        print(__doc__)
        return 2
    return {"list": list_cmd, "digest": digest_cmd}[argv[0]](argv[1:])


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
