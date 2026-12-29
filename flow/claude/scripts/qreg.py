#!/usr/bin/env python3
"""Реестр вопросов задачи: один вопрос задаётся один раз.

  qreg.py add <dir> "<вопрос>" [--stage N] [--default "<предположение>"] [--src code|user|tz|agent]
      NEW <id>                      - вопроса не было, добавлен (open)
      DUP <id> open                 - уже задан и ждёт ответа: не спрашивать повторно, объединить
      DUP <id> answered: <ответ>    - уже есть ответ: не спрашивать, применить ответ
  qreg.py answer <dir> <id> "<ответ>" [--by user|code|default]
  qreg.py list <dir> [--open]
  qreg.py count <dir>               - JSON: всего, открытых, отвеченных
Хранилище: <dir>/questions.jsonl
"""
import json
import re
import sys
from datetime import date
from pathlib import Path


def words(s):
    return {w[:5] for w in re.findall(r"[\w]{3,}", s.lower())}


def sim(a, b):
    wa, wb = words(a), words(b)
    if not wa or not wb:
        return 0.0
    inter = len(wa & wb)
    return max(inter / len(wa | wb), inter / min(len(wa), len(wb)) * 0.9)


def load(d):
    p = Path(d) / "questions.jsonl"
    rows = []
    if p.exists():
        for line in p.read_text().splitlines():
            try:
                rows.append(json.loads(line))
            except Exception:
                pass
    return rows


def save(d, rows):
    Path(d).mkdir(parents=True, exist_ok=True)
    (Path(d) / "questions.jsonl").write_text("\n".join(json.dumps(r, ensure_ascii=False) for r in rows) + "\n")


def opt(argv, name, default=None):
    return argv[argv.index(name) + 1] if name in argv else default


def main(argv):
    if len(argv) < 2:
        print(__doc__)
        return 2
    cmd, d = argv[0], argv[1]
    rows = load(d)
    if cmd == "add":
        text = argv[2]
        for r in rows:
            if sim(text, r["q"]) >= 0.6:
                print(f"DUP {r['id']} " + (f"answered: {r['a']}" if r.get("a") else "open"))
                return 0
        qid = f"Q{len(rows) + 1}"
        # Answered questions of sibling tasks (subtasks of one program share decisions).
        for other in sorted(Path(d).resolve().parent.glob("*/questions.jsonl")):
            if other.parent == Path(d).resolve():
                continue
            for r in load(other.parent):
                if r.get("a") and sim(text, r["q"]) >= 0.7:
                    rows.append({"id": qid, "q": text, "stage": opt(argv, "--stage"), "default": opt(argv, "--default"),
                                 "src": "other", "date": str(date.today()), "a": r["a"],
                                 "by": f"other:{other.parent.name}/{r['id']}"})
                    save(d, rows)
                    print(f"DUP {qid} answered (other:{other.parent.name}/{r['id']}): {r['a']}")
                    return 0
        rows.append({"id": qid, "q": text, "stage": opt(argv, "--stage"), "default": opt(argv, "--default"),
                     "src": opt(argv, "--src", "agent"), "date": str(date.today()), "a": None})
        save(d, rows)
        print(f"NEW {qid}")
    elif cmd == "answer":
        for r in rows:
            if r["id"] == argv[2]:
                r["a"] = argv[3]
                r["by"] = opt(argv, "--by", "user")
                save(d, rows)
                print("ok")
                return 0
        print("not found")
        return 1
    elif cmd == "list":
        for r in rows:
            if "--open" in argv and r.get("a"):
                continue
            print(f"{r['id']} [{'ответ: ' + r['a'] if r.get('a') else 'открыт'}] {r['q']}"
                  + (f" (по умолчанию: {r['default']})" if r.get("default") and not r.get("a") else ""))
    elif cmd == "count":
        op = sum(1 for r in rows if not r.get("a"))
        print(json.dumps({"total": len(rows), "open": op, "answered": len(rows) - op}))
    else:
        print(__doc__)
        return 2
    return 0


sys.exit(main(sys.argv[1:]))
