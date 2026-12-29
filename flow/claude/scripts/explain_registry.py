#!/usr/bin/env python3
"""Реестр замеров EXPLAIN (ANALYZE, BUFFERS): один файл explain.md на задачу, просьба к пользователю один раз.

Каталог <dir>: .docs/tasks/<name> (задача флоу) или .docs/review/<slug> (без флоу). Файл <dir>/explain.md, выводы замеров в <dir>/load/.

  explain_registry.py add <dir> <json|->     кандидат от z-sql-auditor (объект или массив queries); печатает статус каждого:
                                              new | known | changed | assumed | rejected(unsafe sql)
  explain_registry.py ask <dir>              одна фраза-просьба, только если есть new/changed, ещё не запрошенные; иначе пусто
  explain_registry.py status <dir>           счётчики по статусам
  explain_registry.py result <dir> <id> <файл> [--ctx cron|ui]   привязать вывод из load/ и сверить с порогом (done | failed | review):
                                              --ctx берёт threshold_ms_cron/threshold_ms_ui (нет - threshold_ms);
                                              без --ctx - самый строгий из заданных порогов
  explain_registry.py accept <dir> <id> "<причина>"  принимаю риск (пишет decision)
  explain_registry.py gate <dir>             код 1, если есть открытые запросы (для z-ship и этапа 6)

Кандидат (JSON): file, line, code (цитата запроса), table, explain_required, why, explain_sql, threshold_ms, bad_plan;
необязательно: threshold_ms_cron, threshold_ms_ui (запрос вызывается и из крона, и из UI/API), pick_sql (read-only SELECT-подборщик
значений для плейсхолдеров explain_sql; выполняется первым).
Статусы: new, asked, done, failed, review, accepted, assumed. Закрыты: done, accepted, assumed.
"""
import hashlib
import json
import re
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
CLOSED = {"done", "accepted", "assumed"}
FIELDS = ("fp", "file", "table", "status", "why", "threshold_ms", "threshold_ms_cron", "threshold_ms_ui", "bad_plan", "result")
THRESHOLDS = ("threshold_ms", "threshold_ms_cron", "threshold_ms_ui")


def num(v):
    v = str(v if v is not None else "").strip()
    return float(v) if re.fullmatch(r"\d+(?:\.\d+)?", v) else None


def norm_hash(sql: str) -> str:
    s = re.sub(r"--[^\n]*|/\*.*?\*/", " ", sql, flags=re.S)
    s = re.sub(r"'(?:[^'\\]|\\.)*'", "?", s)
    s = re.sub(r"\b\d+\b", "?", s)
    return hashlib.sha1(re.sub(r"\s+", " ", s).strip().lower().encode()).hexdigest()[:10]


def load(path: Path):
    if not path.exists():
        return []
    items = []
    for blk in re.split(r"(?m)^## ", path.read_text(encoding="utf-8"))[1:]:
        head, _, body = blk.partition("\n")
        it = {"id": head.strip()}
        for f in FIELDS:
            m = re.search(rf"(?m)^- {f}: ?(.*)$", body)
            it[f] = m.group(1).strip() if m else ""
        m = re.search(r"```sql\n(.*?)\n```", body, re.S)
        it["sql"] = m.group(1) if m else ""
        m = re.search(r"```sql pick\n(.*?)\n```", body, re.S)
        it["pick_sql"] = m.group(1) if m else ""
        it["hash"] = (re.search(r"#([0-9a-f]{10})", it["fp"]) or [None, ""])[1]
        items.append(it)
    return items


def save(path: Path, items):
    out = ["# Замеры EXPLAIN (ANALYZE, BUFFERS)",
           "Выполните read-only SQL из блоков, вывод положите в `load/` и впишите в поле result (или `explain_registry.py result`).", ""]
    for it in items:
        out.append(f"## {it['id']}")
        for f in FIELDS:
            out.append(f"- {f}: {it[f]}")
        if it.get("pick_sql"):
            out += ["Подборщик значений (выполнить первым, подставить в замер):", "```sql pick", it["pick_sql"], "```"]
        out += ["```sql", it["sql"], "```", ""]
    path.write_text("\n".join(out), encoding="utf-8")


def safe(sql: str):
    sys.path.insert(0, str(HERE))
    import detect_tools
    return detect_tools.check_sql(sql)


def decision(d: Path, what: str, why: str):
    subprocess.run([sys.executable, str(HERE / "flow_tools.py"), "decision", str(d), what, why, "замер EXPLAIN"],
                   capture_output=True, text=True)


def cmd_add(a):
    d = Path(a[0])
    d.mkdir(parents=True, exist_ok=True)
    raw = sys.stdin.read() if a[1] == "-" else a[1]
    data = json.loads(raw)
    data = data if isinstance(data, list) else [data]
    f = d / "explain.md"
    items = load(f)
    for c in data:
        fp_file = c.get("file", "")
        h = norm_hash(c.get("code") or c.get("explain_sql") or "")
        fp = f"{fp_file}:{c.get('line', '?')} #{h}"
        if not c.get("explain_required"):
            if any(i["hash"] == h and i["file"] == fp_file for i in items):
                print(f"{fp}: known")
                continue
            n = f"A{sum(1 for i in items if i['id'].startswith('A')) + 1}"
            items.append({"id": n, "fp": fp, "file": fp_file, "table": c.get("table", ""), "status": "assumed",
                          "why": c.get("why", ""), **{k: "" for k in THRESHOLDS}, "bad_plan": "", "result": "", "sql": c.get("code", ""), "hash": h})
            decision(d, f"замер не нужен: {fp}", c.get("why", "простая выборка или малая таблица"))
            print(f"{fp}: assumed")
            continue
        sql = c.get("explain_sql", "")
        err = safe(sql) if sql else "нет explain_sql"
        if err:
            print(f"{fp}: rejected ({err})")
            continue
        pick = c.get("pick_sql") or ""
        perr = safe(pick) if pick else None
        if perr:
            print(f"{fp}: rejected (pick_sql: {perr})")
            continue
        same = [i for i in items if i["file"] == fp_file and i["hash"] == h]
        if same:
            print(f"{fp}: known ({same[0]['id']}, {same[0]['status']})")
            continue
        old = [i for i in items if i["file"] == fp_file and i["table"] == c.get("table", "") and i["status"] != "assumed"]
        rec = {"fp": fp, "file": fp_file, "table": c.get("table", ""), "status": "new", "why": c.get("why", ""),
               **{k: str(c.get(k) or "") for k in THRESHOLDS}, "bad_plan": c.get("bad_plan", ""), "result": "", "sql": sql,
               "pick_sql": pick, "hash": h}
        if old:
            rec["id"] = old[0]["id"]
            items[items.index(old[0])] = rec
            print(f"{fp}: changed ({rec['id']})")
        else:
            rec["id"] = f"Q{sum(1 for i in items if i['id'].startswith('Q')) + 1}"
            items.append(rec)
            print(f"{fp}: new ({rec['id']})")
    save(f, items)
    return 0


def cmd_ask(a):
    d = Path(a[0])
    f = d / "explain.md"
    items = load(f)
    todo = [i for i in items if i["status"] == "new"]
    if not todo:
        return 0
    for i in todo:
        i["status"] = "asked"
    save(f, items)
    pick = " Где есть подборщик значений - выполните его первым и подставьте значения в замер." if any(i.get("pick_sql") for i in todo) else ""
    print(f"Замеры: файл {f} ({len(todo)} шт.). Выполните read-only SQL из файла и положите вывод в {d}/load/.{pick} "
          "Этапы не ждут: блок только на выкате.")
    return 0


def cmd_status(a):
    items = load(Path(a[0]) / "explain.md")
    cnt = {}
    for i in items:
        cnt[i["status"]] = cnt.get(i["status"], 0) + 1
    print(json.dumps({"total": len(items), **cnt}, ensure_ascii=False))
    return 0


def cmd_result(a):
    d = Path(a[0])
    f = d / "explain.md"
    items = load(f)
    it = next((i for i in items if i["id"] == a[1]), None)
    if not it:
        print("нет такого id")
        return 2
    ctx = a[a.index("--ctx") + 1] if "--ctx" in a and a.index("--ctx") + 1 < len(a) else None
    if ctx not in (None, "cron", "ui"):
        print("--ctx: cron или ui")
        return 2
    txt = Path(a[2]).read_text(encoding="utf-8", errors="ignore")
    m = re.search(r"Execution Time:\s*([\d.]+)\s*ms", txt)
    it["result"] = a[2]
    flags = [k for k in ("Seq Scan", "Rows Removed by Filter") if k in txt]
    thrs = {k: num(it.get(k)) for k in THRESHOLDS if num(it.get(k)) is not None}
    if ctx:
        key = f"threshold_ms_{ctx}" if f"threshold_ms_{ctx}" in thrs else "threshold_ms"
        thr = thrs.get(key)
    else:
        key = min(thrs, key=thrs.get) if thrs else None
        thr = thrs.get(key) if key else None
    if not m or thr is None:
        it["status"] = "review"
        print(f"{a[1]}: review (нет Execution Time или порога); признаки: {flags}; bad_plan: {it['bad_plan']}")
    else:
        t = float(m.group(1))
        it["status"] = "done" if t <= thr else "failed"
        print(f"{a[1]}: {it['status']} ({t} ms, порог {thr} ms по {key}; все пороги: {thrs}); сверьте bad_plan: {it['bad_plan']}; признаки: {flags}")
    save(f, items)
    return 0


def cmd_accept(a):
    d = Path(a[0])
    f = d / "explain.md"
    items = load(f)
    it = next((i for i in items if i["id"] == a[1]), None)
    if not it:
        print("нет такого id")
        return 2
    it["status"] = "accepted"
    save(f, items)
    decision(d, f"принимаю риск без замера {a[1]} ({it['fp']})", a[2] if len(a) > 2 else "решение пользователя")
    print(f"{a[1]}: accepted")
    return 0


def cmd_gate(a):
    items = load(Path(a[0]) / "explain.md")
    open_ = [i for i in items if i["status"] not in CLOSED]
    for i in open_:
        print(f"{i['id']} {i['fp']} [{i['status']}]")
    return 1 if open_ else 0


def main():
    cmds = {"add": cmd_add, "ask": cmd_ask, "status": cmd_status, "result": cmd_result, "accept": cmd_accept, "gate": cmd_gate}
    if len(sys.argv) < 3 or sys.argv[1] not in cmds:
        print(__doc__)
        return 64
    return cmds[sys.argv[1]](sys.argv[2:])


if __name__ == "__main__":
    sys.exit(main())
