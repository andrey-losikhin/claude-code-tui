#!/usr/bin/env python3
"""Набор проверочных примеров для /z-multireview: ловит ли ревью известные баги и молчит ли на чистых изменениях.

Пример = репозиторий + две ревизии (base, head) + ожидание. Хранится в ~/.claude/review-evals/<имя>/case.json.
Источник примеров: баги, пропущенные внутренним ревью (внешнее ревью, тесты, прод), и заведомо чистые изменения.

review_eval.py add <имя> --repo <путь> --base <rev> --head <rev> [--spec <файл ТЗ>] [--expect "file:line:class:слово|слово"]... [--clean] [--note "..."]
    --expect можно повторять; line=0 - любая строка файла; class из DEFECT_CLASSES flow_tools.py или пусто; слова ищутся в p/scenario
    --clean: в изменении нет дефектов, любая находка CRITICAL/HIGH/MEDIUM - ложное срабатывание
review_eval.py list
review_eval.py prepare <имя> [--dir <каталог>]   отдельный клон: рабочее дерево = head, HEAD = base (ревью идёт как local:true); исходный репозиторий не меняется
review_eval.py run <имя|all> --yes [--dir <каталог>] [--model sonnet]   prepare + headless `claude -p "/z-multireview ..."` + score. Тратит токены: без --yes только печатает команды
review_eval.py score <имя> <каталог клона>       сравнить final.json последнего прогона с ожиданием, дописать строку в results.jsonl
review_eval.py report                            последний результат по каждому примеру и версии скилла
"""
import hashlib
import json
import subprocess
import sys
import tempfile
from datetime import datetime
from pathlib import Path

HOME = Path.home() / ".claude"
EVALS = HOME / "review-evals"
RESULTS = EVALS / "results.jsonl"
LINE_TOL = 15
VERSION_FILES = ["commands/z-multireview.md", "agents/z-review-logic.md", "agents/z-review-reliability.md",
                 "agents/z-regression-hunter.md", "agents/z-spec-auditor.md", "agents/z-web-auditor.md"]


def opt_all(args, name):
    return [args[i + 1] for i, a in enumerate(args) if a == name and i + 1 < len(args)]


def opt(args, name, default=None):
    v = opt_all(args, name)
    return v[0] if v else default


def git(repo, *a):
    r = subprocess.run(["git", "-C", str(repo), *a], capture_output=True, text=True)
    if r.returncode != 0:
        sys.exit(f"git {' '.join(a)}: {r.stderr.strip()}")
    return r.stdout.strip()


def skill_version():
    h = hashlib.sha1()
    for rel in VERSION_FILES + sorted(str(p.relative_to(HOME)) for p in (HOME / "skills-ref/z-multireview").glob("*.md")) + ["scripts/review_tools.py"]:
        p = HOME / rel
        if p.is_file():
            h.update(p.read_bytes())
    return h.hexdigest()[:10]


def load_case(name):
    p = EVALS / name / "case.json"
    if not p.is_file():
        sys.exit(f"нет примера {name}")
    return json.loads(p.read_text(encoding="utf-8"))


def cmd_add(args):
    name = args[0]
    repo = Path(opt(args, "--repo", ".")).expanduser().resolve()
    base, head = opt(args, "--base"), opt(args, "--head")
    if not base or not head:
        sys.exit("нужны --base и --head")
    expect = []
    for e in opt_all(args, "--expect"):
        parts = (e.split(":") + ["", "", "", ""])[:4]
        expect.append({"file": parts[0], "line": int(parts[1] or 0), "class": parts[2],
                       "keywords": [w.lower() for w in parts[3].split("|") if w]})
    clean = "--clean" in args
    if not expect and not clean:
        sys.exit("нужен хотя бы один --expect или --clean")
    d = EVALS / name
    d.mkdir(parents=True, exist_ok=True)
    case = {"name": name, "repo": str(repo), "base": git(repo, "rev-parse", base), "head": git(repo, "rev-parse", head),
            "clean": clean, "expect": expect, "note": opt(args, "--note", ""), "added": datetime.now().strftime("%Y-%m-%d")}
    spec = opt(args, "--spec")
    if spec:
        (d / "spec.md").write_text(Path(spec).read_text(encoding="utf-8"), encoding="utf-8")
        case["spec"] = "spec.md"
    (d / "case.json").write_text(json.dumps(case, ensure_ascii=False, indent=1), encoding="utf-8")
    print(f"добавлен {d}/case.json")
    return 0


def cmd_list(_):
    for p in sorted(EVALS.glob("*/case.json")):
        c = json.loads(p.read_text(encoding="utf-8"))
        kind = "чистый" if c.get("clean") else f"ожиданий {len(c['expect'])}"
        print(f"{c['name']}: {kind}, {Path(c['repo']).name} {c['base'][:8]}..{c['head'][:8]} {c.get('note', '')}")
    return 0


def prepare(name, target=None):
    c = load_case(name)
    d = Path(target) if target else Path(tempfile.mkdtemp(prefix=f"review-eval-{name}-"))
    if not (d / ".git").exists():
        subprocess.run(["git", "clone", "--quiet", "--shared", "--no-checkout", c["repo"], str(d)], check=True)
    git(d, "checkout", "-q", "--detach", c["head"])
    git(d, "reset", "-q", "--soft", c["base"])  # рабочее дерево и индекс = head, HEAD = base: git diff HEAD = изменение
    cfg = Path(c["repo"]) / ".docs/flow-config.md"
    if cfg.is_file():
        (d / ".docs").mkdir(exist_ok=True)
        (d / ".docs/flow-config.md").write_text(cfg.read_text(encoding="utf-8"), encoding="utf-8")
    prompt = "/z-multireview local:true"
    if c.get("spec"):
        prompt += f" | spec:{EVALS / name / c['spec']}"
    return c, d, prompt


def cmd_prepare(args):
    _, d, prompt = prepare(args[0], opt(args, "--dir"))
    print(json.dumps({"dir": str(d), "prompt": prompt}, ensure_ascii=False))
    return 0


def match(exp, f):
    file_ok = f.get("file", "").split(":")[0].endswith(exp["file"])
    line_ok = exp["line"] == 0 or abs(int(f.get("line") or 0) - exp["line"]) <= LINE_TOL
    sites_ok = any(s.split(":")[0].endswith(exp["file"]) for s in f.get("sites") or [])
    if not ((file_ok and line_ok) or sites_ok):
        return False
    if not exp["class"] and not exp["keywords"]:
        return True
    text = f"{f.get('p', '')} {f.get('scenario', '')}".lower()
    return (exp["class"] and f.get("class") == exp["class"]) or any(k in text for k in exp["keywords"])


def score(name, d):
    c = load_case(name)
    finals = sorted(Path(d).glob(".docs/review/*/*/final.json"), key=lambda p: p.stat().st_mtime)
    if not finals:
        sys.exit(f"в {d} нет final.json: ревью не дошло до синтеза")
    fs = json.loads(finals[-1].read_text(encoding="utf-8"))
    serious = [f for f in fs if f.get("sev") in ("CRITICAL", "HIGH", "MEDIUM") and f.get("scope") != "context"]
    row = {"date": datetime.now().strftime("%Y-%m-%d %H:%M"), "case": name, "version": skill_version(), "findings": len(fs)}
    if c.get("clean"):
        row.update({"clean": True, "false_positives": len(serious), "fp_ids": [f.get("id") for f in serious]})
    else:
        hits = [e for e in c["expect"] if any(match(e, f) for f in fs)]
        row.update({"clean": False, "expected": len(c["expect"]), "hit": len(hits),
                    "missed": [f"{e['file']}:{e['line']}:{e['class']}" for e in c["expect"] if e not in hits]})
    EVALS.mkdir(parents=True, exist_ok=True)
    with RESULTS.open("a", encoding="utf-8") as fh:
        fh.write(json.dumps(row, ensure_ascii=False) + "\n")
    print(json.dumps(row, ensure_ascii=False))
    return row


def cmd_score(args):
    score(args[0], args[1])
    return 0


def cmd_run(args):
    names = [p.parent.name for p in sorted(EVALS.glob("*/case.json"))] if args[0] == "all" else [args[0]]
    model = opt(args, "--model")
    for name in names:
        if "--yes" not in args:
            print(f"[{name}] review_eval.py prepare {name}, затем в каталоге клона: claude -p \"/z-multireview local:true ...\", затем review_eval.py score {name} <каталог>")
            continue
        c, d, prompt = prepare(name, opt(args, "--dir") if len(names) == 1 else None)
        cmd = ["claude", "-p", prompt, "--permission-mode", "acceptEdits",
               "--allowedTools", "Bash Read Grep Glob Write Edit Agent ToolSearch mcp__context7__resolve-library-id mcp__context7__query-docs"]
        if model:
            cmd += ["--model", model]
        print(f"[{name}] ревью в {d} ...", flush=True)
        subprocess.run(cmd, cwd=d)
        score(name, d)
    if "--yes" not in args:
        print("\nКоманды не запускались: прогон тратит токены, добавь --yes")
    return 0


def cmd_report(_):
    if not RESULTS.is_file():
        print("результатов нет")
        return 0
    last = {}
    for line in RESULTS.read_text(encoding="utf-8").splitlines():
        d = json.loads(line)
        last[(d["case"], d["version"])] = d
    print("| пример | версия | дата | результат |\n|---|---|---|---|")
    for (case, ver), d in sorted(last.items(), key=lambda kv: (kv[0][0], kv[1]["date"])):
        res = f"ложных {d['false_positives']}" if d.get("clean") else f"поймано {d['hit']} из {d['expected']}" + (f", пропущено {', '.join(d['missed'])}" if d["missed"] else "")
        print(f"| {case} | {ver} | {d['date']} | {res} |")
    print(f"\nТекущая версия скилла: {skill_version()}")
    return 0


def main():
    cmds = {"add": cmd_add, "list": cmd_list, "prepare": cmd_prepare, "run": cmd_run, "score": cmd_score, "report": cmd_report}
    if len(sys.argv) < 2 or sys.argv[1] not in cmds or (sys.argv[1] not in ("list", "report") and len(sys.argv) < 3):
        print(__doc__)
        return 64
    return cmds[sys.argv[1]](sys.argv[2:])


if __name__ == "__main__":
    sys.exit(main())
