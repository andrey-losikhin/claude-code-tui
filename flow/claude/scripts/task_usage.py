#!/usr/bin/env python3
"""Фактические время и токены задачи по транскриптам Claude Code, без ручных записей.

Usage:
  task_usage.py <name> [--cap 900] [--days 90] [--json]
  task_usage.py <name> --estimates <repo_root>   - заполнить строку задачи в .docs/estimates/log.md

Как считается:
- Диалоги: все ~/.claude/projects/*/*.jsonl, где встречается имя задачи (за --days дней по mtime).
- Привязка к задаче: событие считается, если git-ветка диалога = имя задачи, либо задача активна (последняя
  упомянутая t<id>-<slug> в сообщениях пользователя и вызовах инструментов) и каталог диалога - репозиторий с её
  .docs/tasks/<name>. Обсуждение задачи из другого места (например, из ~/.claude) не считается.
- Этап: последний вызов z-скила (Skill или /z-...) или `flow_tools.py state ... "<N> <Этап>"`.
- Агенты: subagents/agent-*.jsonl диалога; этап и задача берутся по моменту старта агента, подпись из meta.json.
- Время: объединение интервалов между соседними событиями основного диалога и агентов; разрыв дольше --cap
  секунд считается перерывом. Параллельные агенты не удваивают время.
- Токены: usage ответов модели, дубликаты одного message.id считаются один раз.
Формат транскрипта внутренний и может измениться: нечитаемые строки пропускаются.
"""
import json
import os
import re
import subprocess
import sys
import time
from bisect import bisect_right
from datetime import datetime
from pathlib import Path

PROJECTS = Path.home() / ".claude" / "projects"
TASK_RE = re.compile(r"\bt\d{5,}-[A-Za-z0-9][A-Za-z0-9_-]*(?:\.[A-Za-z0-9_-]+)*")
STATE_RE = re.compile(r"flow_tools\.py\s+state\s+\S+\s+[\"']?(\d+(?:\.\d+)?)")
SKILL_STAGE = {"z-plan": "plan", "z-testplan": "testplan", "z-dev": "dev", "z-multireview": "review",
               "z-backend-task-review": "review", "z-testrun": "tests", "z-ship": "ship", "z-security": "security",
               "z-bughunter": "debug"}
NUM_STAGE = {"0": "tz", "1": "plan", "2": "testplan", "3": "dev", "3.3": "dev", "4": "review", "5": "tests",
             "6": "summary", "7": "external", "8": "security"}
STAGE_ORDER = ["tz", "plan", "testplan", "dev", "review", "tests", "debug", "summary", "external", "ship", "security",
               "post_mr", "post_texts", "post_docs", "post_check", "flow"]
# группы для оценки: планирование не входит в факт (требование пользователя); работы после итога (post) тоже не входят
GROUP = {"tz": "plan", "plan": "plan", "testplan": "plan", "dev": "impl",
         "post_mr": "post", "post_texts": "post", "post_docs": "post", "post_check": "post"}
# Работы после итога: этап по сообщению пользователя, первое совпадение по порядку. Сообщение без совпадения
# оставляет текущий этап (короткие ответы вроде "345 518" или "они?" продолжают начатую работу).
POST_FROM = {"summary", "ship", "post_mr", "post_texts", "post_docs", "post_check"}
POST_RULES = [
    ("summary", re.compile(r"\bитог", re.I)),
    ("post_mr", re.compile(r"закомит|закоммит|запуш|\bpush|\bкоммит|\bмр\b|\bmr\b|merge request|замечани", re.I)),
    ("post_texts", re.compile(r"текст|менеджер|заказчик|коммент|monday|мондей|письм|сообщени[ея] для", re.I)),
    ("post_docs", re.compile(r"\bдок[уа]|документац|readme|инструкци", re.I)),
    ("post_check", re.compile(r"sql|запрос|стейдж|stage|staging|\bпрод|прогон|dry.?run|выполн|команд|вывод|"
                              r"провер|скрин|результат|\bбд\b", re.I)),
]
TOK_KEYS = ("input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens", "output_tokens")


def ts_of(e: dict) -> float | None:
    t = e.get("timestamp")
    if not t:
        return None
    try:
        return datetime.fromisoformat(t.replace("Z", "+00:00")).timestamp()
    except ValueError:
        return None


def read_jsonl(path: Path):
    try:
        with path.open(encoding="utf-8", errors="ignore") as fh:
            for line in fh:
                try:
                    yield json.loads(line)
                except ValueError:
                    continue
    except OSError:
        return


def texts_of(e: dict):
    """Текст, по которому определяются задача и этап: сообщения пользователя и вводы инструментов (не результаты)."""
    msg = e.get("message") or {}
    content = msg.get("content")
    if e.get("type") == "user":
        if isinstance(content, str):
            yield content, None
        elif isinstance(content, list):
            for c in content:
                if isinstance(c, dict) and c.get("type") == "text":
                    yield c.get("text", ""), None
    elif e.get("type") == "assistant" and isinstance(content, list):
        for c in content:
            if isinstance(c, dict) and c.get("type") == "tool_use":
                yield json.dumps(c.get("input", {}), ensure_ascii=False), c


CMD_ARGS_RE = re.compile(r"<command-name>/?(z-[a-z-]+)</command-name>.*?<command-args>(.*?)</command-args>", re.S)
# разбор и отчёты по задаче - не работа над ней
NOT_WINDOW_CMDS = {"z-week", "z-retro"}


def task_keys(name: str) -> tuple[str, ...]:
    """Имя задачи и ссылка на элемент monday (первый запуск флоу часто по .../pulses/<id> или item:<id>).
    Голый id не ключ: у нескольких задач бывает один элемент monday."""
    m = re.match(r"t(\d{5,})-", name)
    return (name, f"pulses/{m.group(1)}", f"item:{m.group(1)}") if m else (name,)


def is_task_window(path: Path, name: str) -> bool:
    """Окно задачи: в основном диалоге вызвана z-команда (текстом или Skill) с именем задачи или её id monday в аргументах.
    Чаты, которые лишь работали в репозитории при переключённой ветке задачи, окнами не считаются."""
    keys = task_keys(name)
    for e in read_jsonl(path):
        if e.get("isSidechain"):
            continue
        for text, tool in texts_of(e):
            if tool is not None:
                if tool.get("name") != "Skill":
                    continue
                inp = tool.get("input") or {}
                cmd, args = str(inp.get("skill", "")).split(":")[-1], str(inp.get("args", ""))
                if cmd.startswith("z-") and cmd not in NOT_WINDOW_CMDS and any(k in args for k in keys):
                    return True
                continue
            for m in CMD_ARGS_RE.finditer(text):
                if m.group(1) not in NOT_WINDOW_CMDS and any(k in m.group(2) for k in keys):
                    return True
    return False


def post_stage(text: str) -> str | None:
    # только то, что набрал пользователь: служебные вставки (уведомления агентов, напоминания) пропускаются
    m = re.search(r"<command-args>(.*?)</command-args>", text, re.S)
    s = text.lstrip()
    if not m and (s.startswith("<") or s.startswith("Another Claude session") or "[Subagent hand-back]" in s[:300]):
        return None
    body = m.group(1) if m else text
    for st, rx in POST_RULES:
        if rx.search(body):
            return st
    return None


def stage_from(text: str, tool: dict | None) -> str | None:
    if tool and tool.get("name") == "Skill":
        skill = str((tool.get("input") or {}).get("skill", "")).split(":")[-1]
        return SKILL_STAGE.get(skill)
    m = re.search(r"<command-name>/?(z-[a-z-]+)</command-name>", text)
    if m:
        return SKILL_STAGE.get(m.group(1))
    m = STATE_RE.search(text)
    if m:
        return NUM_STAGE.get(m.group(1)) or NUM_STAGE.get(m.group(1).split(".")[0])
    return None


def empty_tok() -> dict:
    return {k: 0 for k in TOK_KEYS}


def add_usage(acc: dict, u: dict) -> None:
    for k in TOK_KEYS:
        acc[k] += int(u.get(k) or 0)


def candidate_files(name: str, days: int) -> list[Path]:
    try:
        out = subprocess.run(["grep", "-rlF", "--include=*.jsonl", name, str(PROJECTS)],
                             capture_output=True, text=True, timeout=120).stdout
    except (OSError, subprocess.TimeoutExpired):
        return []
    limit = time.time() - days * 86400
    res = []
    for p in out.splitlines():
        path = Path(p)
        # только основные диалоги: <project>/<session>.jsonl
        if path.parent.parent == PROJECTS and path.stat().st_mtime >= limit:
            res.append(path)
    def first_ts(p: Path) -> float:
        for e in read_jsonl(p):
            t = ts_of(e)
            if t is not None:
                return t
        return 0.0
    return sorted(res, key=first_ts)


_ROOT_CACHE: dict[tuple[str, str], bool] = {}


def cwd_matches(cwd: str | None, name: str) -> bool:
    """Диалог ведётся в репозитории задачи: в cwd или выше (до 4 уровней) есть .docs/tasks/<name>."""
    if not cwd:
        return False
    key = (cwd, name)
    if key not in _ROOT_CACHE:
        p = Path(cwd)
        _ROOT_CACHE[key] = any((d / ".docs" / "tasks" / name).is_dir() for d in [p, *list(p.parents)[:4]])
    return _ROOT_CACHE[key]


def scan_session(path: Path, name: str, stage: str):
    """-> (points[(ts, stage)] задачи, tok{stage: usage}, timeline[(ts, active, stage)] всего диалога, последний этап)"""
    active = None
    points, timeline = [], []
    tok: dict[str, dict] = {}
    seen: dict[str, tuple[str, dict]] = {}
    for e in read_jsonl(path):
        if e.get("isSidechain"):
            continue
        t = ts_of(e)
        for text, tool in texts_of(e):
            found = [m.rstrip(".") for m in TASK_RE.findall(text)]
            if name in text and name not in found:
                found.append(name)
            if found:
                active = name if name in found else found[-1]
            if active == name:
                st = stage_from(text, tool)
                if st:
                    stage = st
                elif tool is None and stage in POST_FROM and not e.get("isMeta"):
                    stage = post_stage(text) or stage
        if t is None:
            continue
        # ветка задачи (во флоу ветка = имя задачи, код может жить в другом репозитории) или репозиторий с её .docs
        mine = (e.get("gitBranch") == name and active in (None, name)) or (active == name and cwd_matches(e.get("cwd"), name))
        timeline.append((t, name if mine else None, stage))
        if not mine:
            continue
        points.append((t, stage))
        msg = e.get("message") or {}
        if e.get("type") == "assistant" and msg.get("usage"):
            seen[msg.get("id") or f"{t}"] = (stage, msg["usage"])
    for st, u in seen.values():
        add_usage(tok.setdefault(st, empty_tok()), u)
    return points, tok, timeline, stage


def scan_agents(session: Path, name: str, timeline: list):
    """Агенты диалога, стартовавшие, пока активна задача."""
    sub = session.with_suffix("") / "subagents"
    agents = []
    if not sub.is_dir() or not timeline:
        return agents
    keys = [x[0] for x in timeline]
    for f in sorted(sub.glob("agent-*.jsonl")):
        seen: dict[str, dict] = {}
        ts = []
        for e in read_jsonl(f):
            t = ts_of(e)
            if t is not None:
                ts.append(t)
            msg = e.get("message") or {}
            if e.get("type") == "assistant" and msg.get("usage"):
                seen[msg.get("id") or f"{t}"] = msg["usage"]
        if not ts:
            continue
        i = bisect_right(keys, min(ts)) - 1
        if i < 0 or timeline[i][1] != name:
            continue
        stage = timeline[i][2]
        meta = {}
        mf = f.with_suffix(".meta.json")
        if mf.exists():
            try:
                meta = json.loads(mf.read_text(encoding="utf-8"))
            except ValueError:
                meta = {}
        tok = empty_tok()
        for u in seen.values():
            add_usage(tok, u)
        agents.append({"stage": stage, "type": meta.get("agentType", "?"), "label": meta.get("description", ""),
                       "model": meta.get("model", ""), "tokens": tok})
    return agents


def intervals(points: list, cap: int) -> list:
    """Интервалы (start, end, stage) между соседними событиями одного потока, без перерывов."""
    pts = sorted(points)
    return [(a[0], b[0], a[1]) for a, b in zip(pts, pts[1:]) if 0 < b[0] - a[0] <= cap]


def union_hours(iv: list) -> float:
    total, cur_s, cur_e = 0.0, None, None
    for s, e, _ in sorted(iv):
        if cur_e is None or s > cur_e:
            if cur_e is not None:
                total += cur_e - cur_s
            cur_s, cur_e = s, e
        else:
            cur_e = max(cur_e, e)
    if cur_e is not None:
        total += cur_e - cur_s
    return total / 3600


def collect(name: str, cap: int = 900, days: int = 90) -> dict:
    sessions, all_iv, main_tok, agents, dates = [], [], {}, [], {}
    main_pts: list = []
    stage = "tz"
    for path in candidate_files(name, days):
        if not is_task_window(path, name):
            continue
        points, tok, timeline, last = scan_session(path, name, stage)
        if not points:
            continue
        ag = scan_agents(path, name, timeline)
        sessions.append(path.stem[:8])
        stage = last
        for st, t in tok.items():
            add_usage(main_tok.setdefault(st, empty_tok()), t)
        agents.extend(ag)
        all_iv += intervals(points, cap)
        main_pts += points
        # каждый агент отдельным потоком, объединение интервалов снимает параллельность
        for a_pts in split_agent_points(path, name, timeline):
            all_iv += intervals(a_pts, cap)
    stages: dict[str, dict] = {}
    for st in set(main_tok) | {a["stage"] for a in agents} | {x[2] for x in all_iv}:
        iv = [x for x in all_iv if x[2] == st]
        a_tok = empty_tok()
        for a in agents:
            if a["stage"] == st:
                add_usage(a_tok, a["tokens"])
        stages[st] = {"hours": round(union_hours(iv), 2), "main": main_tok.get(st, empty_tok()), "agents": a_tok,
                      "agents_n": sum(1 for a in agents if a["stage"] == st)}
    for s, e, _ in all_iv:
        d = datetime.fromtimestamp(s).date().isoformat()
        dates.setdefault(d, []).append((s, e, ""))
    groups = {"plan": [], "impl": [], "debug": [], "post": []}
    for x in all_iv:
        groups[GROUP.get(x[2], "debug")].append(x)
    return {"name": name, "sessions": sessions, "cap": cap,
            "total_hours": round(union_hours(all_iv), 2),
            "groups": {g: round(union_hours(v), 2) for g, v in groups.items()},
            "by_date": {d: round(union_hours(v), 2) for d, v in sorted(dates.items())},
            "stages": dict(sorted(stages.items(), key=lambda kv: STAGE_ORDER.index(kv[0]) if kv[0] in STAGE_ORDER else 99)),
            "agents": agents, **stage_runs(main_pts, cap)}


def stage_runs(points: list, cap: int) -> dict:
    """Заходы в этапы по порядку: сколько раз запускался этап и сколько было возвратов в разработку после ревью/тестов."""
    segs: list = []
    for t, st in sorted(points):
        if not segs or segs[-1]["stage"] != st:
            segs.append({"stage": st, "start": t, "end": t, "pts": []})
        segs[-1]["end"] = t
        segs[-1]["pts"].append((t, st))
    # заход с активным временем меньше 2 минут - упоминание этапа, а не его запуск: склеиваем с соседями
    merged: list = []
    for sg in segs:
        short = union_hours(intervals(sg["pts"], cap)) < 2 / 60
        if merged and (short or merged[-1]["stage"] == sg["stage"]):
            merged[-1]["end"] = sg["end"]
            merged[-1]["pts"] += sg["pts"]
        else:
            merged.append(sg)
    segs = merged
    runs: dict[str, int] = {}
    rework, checked = 0, False
    for sg in segs:
        runs[sg["stage"]] = runs.get(sg["stage"], 0) + 1
        if sg["stage"] in ("review", "tests"):
            checked = True
        elif sg["stage"] in ("dev", "debug") and checked:
            rework += 1
        sg["hours"] = round(union_hours(intervals(sg.pop("pts"), cap)), 2)
    return {"runs": runs, "rework": rework, "segments": segs}


def split_agent_points(session: Path, name: str, timeline: list):
    sub = session.with_suffix("") / "subagents"
    if not sub.is_dir() or not timeline:
        return
    keys = [x[0] for x in timeline]
    for f in sorted(sub.glob("agent-*.jsonl")):
        ts = sorted(t for t in (ts_of(e) for e in read_jsonl(f)) if t is not None)
        if not ts:
            continue
        i = bisect_right(keys, ts[0]) - 1
        if i >= 0 and timeline[i][1] == name:
            yield [(t, timeline[i][2]) for t in ts]


def fmt_k(n: int) -> str:
    return f"{n / 1e6:.2f}M" if n >= 1e6 else f"{n / 1e3:.0f}k"


def tok_line(t: dict) -> str:
    return (f"вход {fmt_k(t['input_tokens'] + t['cache_creation_input_tokens'])}, "
            f"кеш {fmt_k(t['cache_read_input_tokens'])}, выход {fmt_k(t['output_tokens'])}")


def print_report(r: dict) -> None:
    if not r["sessions"]:
        print(f"{r['name']}: в транскриптах не найдено")
        return
    print(f"Задача {r['name']}: диалогов {len(r['sessions'])} ({', '.join(r['sessions'])}), разрыв > {r['cap'] // 60} мин = перерыв")
    print(f"Активное время: {r['total_hours']} ч (план {r['groups']['plan']}, реализация {r['groups']['impl']}, "
          f"ревью/тесты/правки {r['groups']['debug']}, после итога {r['groups']['post']})")
    print("По дням: " + ", ".join(f"{d} {h} ч" for d, h in r["by_date"].items()))
    print("\n| этап | время, ч | основной диалог | агенты |")
    print("|---|---|---|---|")
    for st, s in r["stages"].items():
        print(f"| {st} | {s['hours']} | {tok_line(s['main'])} | {s['agents_n']} шт: {tok_line(s['agents'])} |")
    m, a = empty_tok(), empty_tok()
    for s in r["stages"].values():
        add_usage(m, s["main"])
        add_usage(a, s["agents"])
    print(f"| ВСЕГО | {r['total_hours']} | {tok_line(m)} | {len(r['agents'])} шт: {tok_line(a)} |")
    print("\n(вход = новые токены + запись в кеш; кеш = чтение из кеша, оно дешевле в ~10 раз)")
    g = r["groups"]
    print(f"TOTAL_PLAN={g['plan']} TOTAL_IMPL={g['impl']} TOTAL_DEBUG={g['debug']} "
          f"FACT={round(g['impl'] + g['debug'], 2)} TOTAL={r['total_hours']}")


def update_estimates(r: dict, root: Path) -> int:
    f = root / ".docs" / "estimates" / "log.md"
    if not f.exists():
        print(f"нет {f}: строку с оценкой создаёт /z-plan")
        return 1
    lines = f.read_text(encoding="utf-8").splitlines()
    idx = [i for i, l in enumerate(lines) if l.startswith(f"| {r['name']} |")]
    if not idx:
        print(f"в {f} нет строки задачи {r['name']}")
        return 1
    cells = [c.strip() for c in lines[idx[-1]].strip().strip("|").split("|")]
    g = r["groups"]
    fact = round(g["impl"] + g["debug"], 2)
    try:
        pert = float(cells[2])
        coef = str(round(fact / pert, 2)) if pert else "-"
    except (ValueError, IndexError):
        coef = "-"
    cells[3:8] = [str(g["plan"]), str(g["impl"]), str(g["debug"]), str(fact), coef]
    lines[idx[-1]] = "| " + " | ".join(cells) + " |"
    f.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print("estimates/log.md:", lines[idx[-1]])
    return 0


def main(argv: list[str]) -> int:
    if not argv or argv[0].startswith("-"):
        print(__doc__)
        return 1
    name = argv[0]
    cap = int(argv[argv.index("--cap") + 1]) if "--cap" in argv else 900
    days = int(argv[argv.index("--days") + 1]) if "--days" in argv else 90
    r = collect(name, cap, days)
    if "--json" in argv:
        print(json.dumps(r, ensure_ascii=False, indent=1))
    else:
        print_report(r)
    if "--estimates" in argv and r["sessions"]:
        return update_estimates(r, Path(argv[argv.index("--estimates") + 1]))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
