#!/usr/bin/env python3
"""Состояние программы из нескольких подзадач (режим program в /z-flow). Читает и правит только program.md.

program_tools.py status   <program_dir>               компактная сводка: подзадачи, статус, готовность к старту
program_tools.py next     <program_dir>               подзадачи, готовые к запуску (зависимости done), и их входные файлы
program_tools.py show     <program_dir> <id>          одна строка подзадачи и пути входных файлов (остальное не читать)
program_tools.py validate <program_dir>               зависимости существуют, циклов нет, статусы допустимые
program_tools.py set      <program_dir> <id> <статус> [--name <t<id>-...>] [--verified "<что проверено>"]
                                                      смена статуса (todo|active|done|blocked); для done обязателен
                                                      --verified (что именно проверено по критериям выхода), запись в журнал

Разделы program.md: "Общие решения", "RAID" (риски, допущения, проблемы, зависимости), "Критерии выхода" (строки `- <id>: ...`),
"Подзадачи" (таблица), "Журнал решений". Подзадача не закрывается без проверки по критериям выхода (--verified).
Формат: в program.md таблица подзадач (заголовок начинается с `| id |`), колонки по порядку:
id | название | режим | зависит | статус | name | вход | выход
`зависит` - id через запятую или `-`; `вход`/`выход` - пути относительно program_dir через запятую или `-`.
"""
import re
import sys
from datetime import date
from pathlib import Path

STATUSES = ("todo", "active", "done", "blocked")
COLS = ["id", "title", "mode", "deps", "status", "name", "inp", "out"]


def load(pdir: Path):
    path = pdir / "program.md"
    lines = path.read_text(encoding="utf-8").splitlines()
    rows, start = [], None
    for i, line in enumerate(lines):
        if re.match(r"^\|\s*id\s*\|", line):
            start = i
            continue
        if start is not None and i > start + 1:
            if not line.startswith("|"):
                break
            cells = [c.strip() for c in line.strip().strip("|").split("|")]
            if len(cells) >= len(COLS):
                rows.append((i, dict(zip(COLS, cells[: len(COLS)]))))
    return path, lines, rows


def split(v):
    return [x.strip() for x in v.split(",") if x.strip() and x.strip() != "-"]


def ready(row, by_id):
    return row["status"] == "todo" and all(by_id.get(d, {}).get("status") == "done" for d in split(row["deps"]))


def validate(rows):
    errs, by_id = [], {r["id"]: r for _, r in rows}
    if len(by_id) != len(rows):
        errs.append("повторяющиеся id")
    for _, r in rows:
        if r["status"] not in STATUSES:
            errs.append(f"{r['id']}: недопустимый статус `{r['status']}`")
        for d in split(r["deps"]):
            if d not in by_id:
                errs.append(f"{r['id']}: зависимость `{d}` не найдена")
    state = {}

    def dfs(n, stack):
        if state.get(n) == 2:
            return
        if state.get(n) == 1:
            errs.append("цикл зависимостей: " + " -> ".join(stack + [n]))
            return
        state[n] = 1
        for d in split(by_id[n]["deps"]):
            if d in by_id:
                dfs(d, stack + [n])
        state[n] = 2

    for n in by_id:
        dfs(n, [])
    return errs


def exit_criteria_warnings(lines, rows):
    """Предупреждения: у подзадач нет строки `- <id>:` в разделе "Критерии выхода"."""
    text = "\n".join(lines)
    m = re.search(r"^## Критерии выхода\s*$(.*?)(?=^## |\Z)", text, re.S | re.M)
    body = m.group(1) if m else ""
    return [f"{r['id']}: нет критерия выхода (раздел 'Критерии выхода', строка `- {r['id']}: ...`)"
            for _, r in rows if not re.search(rf"^- {re.escape(r['id'])}:\s*\S", body, re.M)]


def main():
    a = sys.argv[1:]
    if len(a) < 2 or a[0] not in ("status", "next", "show", "validate", "set"):
        print(__doc__)
        return 64
    pdir = Path(a[1])
    path, lines, rows = load(pdir)
    by_id = {r["id"]: r for _, r in rows}
    if a[0] == "validate":
        errs = validate(rows)
        print("OK" if not errs else "ПРОБЛЕМЫ:\n- " + "\n- ".join(errs))
        warns = exit_criteria_warnings(lines, rows)
        if warns:
            print("ПРЕДУПРЕЖДЕНИЯ:\n- " + "\n- ".join(warns))
        return 1 if errs else 0
    if a[0] == "status":
        done = sum(1 for _, r in rows if r["status"] == "done")
        print(f"Подзадач: {len(rows)}, готово: {done}")
        for _, r in rows:
            mark = "ГОТОВА К СТАРТУ" if ready(r, by_id) else ""
            print(f"{r['id']:>3} | {r['status']:<7} | {r['mode']:<10} | зависит: {r['deps']:<8} | {r['title']} {mark}".rstrip())
        return 0
    if a[0] == "next":
        found = [r for _, r in rows if ready(r, by_id)]
        for r in found:
            print(f"{r['id']} [{r['mode']}] {r['title']}\n  вход: {r['inp']}")
        if not found:
            print("нет подзадач, готовых к старту (проверь blocked/active)")
        return 0
    if a[0] == "show":
        r = by_id.get(a[2]) if len(a) > 2 else None
        if not r:
            print("подзадача не найдена")
            return 1
        for k, v in r.items():
            print(f"{k}: {v}")
        for p in split(r["inp"]):
            print(f"вход-файл: {pdir / p}")
        return 0
    if a[0] == "set":
        if len(a) < 4 or a[3] not in STATUSES or a[2] not in by_id:
            print("нужны <id> и статус из: " + ", ".join(STATUSES))
            return 64
        if a[3] == "done" and "--verified" not in a:
            print('для done нужен --verified "<что проверено по критериям выхода>"')
            return 64
        i, r = next((i, r) for i, r in rows if r["id"] == a[2])
        r["status"] = a[3]
        if "--name" in a:
            r["name"] = a[a.index("--name") + 1]
        lines[i] = "| " + " | ".join(r[c] for c in COLS) + " |"
        if a[3] == "done":
            lines.append(f"- {date.today()} {a[2]} done, проверено: {a[a.index('--verified') + 1]}")
        path.write_text("\n".join(lines) + "\n", encoding="utf-8")
        print(f"{a[2]} -> {a[3]}")
        return 0


if __name__ == "__main__":
    sys.exit(main())
