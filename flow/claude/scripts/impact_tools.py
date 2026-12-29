#!/usr/bin/env python3
"""Детерминированные помощники /z-multireview: влияние изменения на далёкие места и сверка с ТЗ. Только чтение, только stdlib.

impact_tools.py impact <diff.patch> [--rev working|<git rev>] [--graph graphify-out/graph.json] [--siblings <каталог с репозиториями>] [--max-callers 15]
    изменённые символы (сигнатура изменена, удалён/переименован, тело изменено), их потребители ВНЕ диффа (git grep),
    изменённые таблицы SQL, ключи конфигурации и маршруты, потребители контрактов в соседних репозиториях, связи из графа (если есть),
    оценка радиуса поражения blast: low|mid|high с причинами. Печатает JSON.
impact_tools.py reqs <spec.md>                 требования из ТЗ (нумерованные пункты, маркеры, предложения с "должен/нужно/не должен"): JSON [{id,text,negative}]
impact_tools.py scope <diff.patch> <plan.md>   файлы из таблицы "Что менять" плана против файлов диффа: JSON {planned_not_changed, changed_not_planned, tests_changed}
impact_tools.py verify-req <findings.json> <spec.md>
    находки о соответствии ТЗ без цитаты кода (req_missing, no_test, req_partial): `spec_quote` обязан быть в ТЗ, `searched` не пуст; иначе drop
impact_tools.py find <термин> [<термин>...] [--graph graphify-out/graph.json] [--rev working|<git rev>]
    карта терминов: в каких файлах встречается слово (git grep без учёта регистра, с типом пути: код/тест/миграция/шаблон/перевод/конфиг/документ),
    первые строки совпадений и узлы графа, в метке которых есть термин. Нужна для ответов "из кода" (формулы, источники данных, прецеденты)
impact_tools.py verify-answers <answers.json> [--root .]
    проверка доказательств ответов из кода: каждая цитата `quote` должна быть в файле `file` вблизи строки `line` (+-8); итог `final_status`
    from_code (подтверждено, можно не спрашивать пользователя) или ask (нужен вопрос)
impact_tools.py reuse <diff.patch> [--rev working|<git rev>]
    возможные дубли: у добавленных функций и классов есть определения с тем же именем в других файлах вне диффа

Граф (graphify) вызывается только если файл графа есть и команда `graphify` найдена; нет - поле `graph` пустое.
"""
import json
import re
import shutil
import subprocess
import sys
from pathlib import Path

DEF_RES = [
    re.compile(r"\bfunction\s+&?(\w+)\s*\("),                                    # PHP/JS/TS
    re.compile(r"\b(?:class|interface|trait|enum)\s+(\w+)"),                      # PHP/JS/TS/Py
    re.compile(r"\bconst\s+([A-Z][A-Z0-9_]+)\s*="),                               # PHP/JS константы
    re.compile(r"\bdef\s+(\w+)\s*\("),                                            # Python
    re.compile(r"\bfunc\s+(?:\([^)]*\)\s*)?(\w+)\s*\("),                          # Go
    re.compile(r"\b(?:export\s+)?(?:const|let)\s+(\w+)\s*=\s*(?:async\s*)?(?:\(|function\b)"),  # JS стрелочные
]
NON_PROD = re.compile(r"(^|/)(tests?|__tests__|spec|specs|_data|fixtures?|mocks?)(/|$)|(Test|Cest)\.php$|\.(test|spec)\.[jt]sx?$|_test\.(go|py)$|(^|/)test_[^/]*\.py$|\.lock$|\.md$")
CODE_EXT = re.compile(r"\.(php|phtml|js|jsx|ts|tsx|vue|py|go|rb|java|kt|cs|twig)$")
SQL_RES = [
    re.compile(r"\b(?:FROM|JOIN|UPDATE|INTO|TRUNCATE\s+TABLE|ALTER\s+TABLE|DELETE\s+FROM)\s+[`\"\[]?\{?\{?%?([A-Za-z_][A-Za-z0-9_]{3,})", re.I),
    re.compile(r"->(?:from|join|innerJoin|leftJoin|rightJoin|joinWith|table)\(\s*['\"]\{?\{?%?([A-Za-z_][A-Za-z0-9_]{3,})"),
]
SQL_STOP = {"select", "where", "values", "dual", "information_schema", "set", "table", "this", "self", "null", "true", "false", "array", "list", "each", "that"}
CFG_RES = [
    re.compile(r"params\[\s*['\"]([\w.\-]+)['\"]\s*\]"),
    re.compile(r"\b(?:env|getenv)\(\s*['\"](\w+)"),
    re.compile(r"process\.env\.(\w+)"),
    re.compile(r"os\.environ(?:\.get)?[\[(]\s*['\"](\w+)"),
    re.compile(r"\b\w*[Ss]etting\w*\(\s*['\"]([\w.\-]+)['\"]"),
]
ROUTE_RE = re.compile(r"['\"](/[A-Za-z0-9_\-]+(?:/[A-Za-z0-9_\-{}:<>]+)+)['\"]")
STOP_NAMES = {"__construct", "construct", "init", "main", "index", "handle", "run", "get", "set", "test", "setUp", "tearDown", "render", "load", "save", "find", "list", "data", "name", "type", "value", "items", "create", "update", "delete", "process", "execute", "apply", "build"}
GREP_EXCLUDE = [":!vendor", ":!node_modules", ":!.docs", ":!graphify-out", ":!strix_runs", ":!*.lock", ":!*.min.js", ":!*.map"]


GITGREP = ["git", "grep"] + (["--no-index"] if __import__("os").environ.get("Z_NO_GIT") else [])  # Z_NO_GIT=1: каталог вне git-репозитория (например копия для оценки)


def sh(args, cwd=None, timeout=30):
    try:
        r = subprocess.run(args, cwd=cwd, capture_output=True, text=True, timeout=timeout)
        return r.returncode, r.stdout
    except (subprocess.TimeoutExpired, OSError):
        return 124, ""


def first_def(text: str):
    for rx in DEF_RES:
        m = rx.search(text)
        if m:
            return m.group(1)
    return None


def parse_symbols(diff: Path):
    """symbols: {(file, name): {kind, old, new}}; sql/cfg/routes: {value: set(files)}; files: все файлы диффа."""
    symbols, sql, cfg, routes, files = {}, {}, {}, {}, []
    cur, ctx = None, None
    removed_defs, added_defs, hunk_changed, hunk_ctx = {}, {}, False, None

    def flush():
        nonlocal removed_defs, added_defs, hunk_changed, hunk_ctx
        if cur and CODE_EXT.search(cur) and not NON_PROD.search(cur):
            for name in set(removed_defs) | set(added_defs):
                if name in removed_defs and name in added_defs:
                    if removed_defs[name] != added_defs[name]:
                        symbols[(cur, name)] = {"kind": "signature_changed", "old": removed_defs[name][:140], "new": added_defs[name][:140]}
                elif name in removed_defs:
                    symbols[(cur, name)] = {"kind": "removed_or_renamed", "old": removed_defs[name][:140], "new": ""}
                else:
                    symbols[(cur, name)] = {"kind": "added", "old": "", "new": added_defs[name][:140]}
            if hunk_changed and hunk_ctx and (cur, hunk_ctx) not in symbols:
                symbols[(cur, hunk_ctx)] = {"kind": "body_changed", "old": "", "new": ""}
        removed_defs, added_defs, hunk_changed = {}, {}, False

    for line in diff.read_text(errors="ignore").splitlines():
        if line.startswith("+++ b/"):
            flush()
            cur = line[6:]
            files.append(cur)
            hunk_ctx = None
        elif line.startswith("@@"):
            flush()
            m = re.match(r"@@[^@]*@@\s*(.*)", line)
            hunk_ctx = first_def(m.group(1)) if m else None
        elif cur and (line.startswith("+") or line.startswith("-")) and not line.startswith(("+++", "---")):
            body = line[1:]
            name = first_def(body)
            if name:
                (added_defs if line[0] == "+" else removed_defs)[name] = body.strip()
            elif body.strip():
                hunk_changed = True
            if CODE_EXT.search(cur) and not NON_PROD.search(cur):
                for rx in SQL_RES:
                    for m in rx.finditer(body):
                        t = m.group(1)
                        if t.lower() not in SQL_STOP:
                            sql.setdefault(t, set()).add(cur)
                for rx in CFG_RES:
                    for m in rx.finditer(body):
                        cfg.setdefault(m.group(1), set()).add(cur)
                for m in ROUTE_RE.finditer(body):
                    routes.setdefault(m.group(1), set()).add(cur)
    flush()
    return symbols, sql, cfg, routes, files


def grep_callers(name: str, rev: str, diff_files: set, limit: int):
    cmd = GITGREP + [ "-n", "-I", "-w", "-e", name]
    if rev != "working":
        cmd.append(rev)
    cmd += ["--", "."] + GREP_EXCLUDE
    rc, out = sh(cmd)
    hits = []
    for line in out.splitlines():
        if rev != "working" and line.startswith(rev + ":"):
            line = line[len(rev) + 1:]
        parts = line.split(":", 2)
        if len(parts) == 3:
            hits.append((parts[0], parts[1], parts[2].strip()[:140]))
    outside = [h for h in hits if h[0] not in diff_files]
    return hits, outside


_GRAPH_INDEX = {}


def graph_node_id(name: str, file: str, graph: str):
    """Точный id узла графа по (метка, файл): короткие имена классов в большом репозитории повторяются (models/, models/base/, modules/...)."""
    if graph not in _GRAPH_INDEX:
        try:
            data = json.loads(Path(graph).read_text(encoding="utf-8"))
            idx = {}
            for n in data.get("nodes", []):
                idx.setdefault(n.get("label"), []).append((n.get("id"), n.get("source_file") or ""))
            _GRAPH_INDEX[graph] = idx
        except (OSError, ValueError):
            _GRAPH_INDEX[graph] = {}
    cands = _GRAPH_INDEX[graph].get(name) or _GRAPH_INDEX[graph].get("." + name + "()") or []
    for nid, src in cands:
        if src and (src == file or file.endswith(src) or src.endswith(file)):
            return nid
    return None


def graph_affected(name: str, graph: str, file: str = ""):
    if not shutil.which("graphify") or not Path(graph).is_file():
        return None
    target = graph_node_id(name, file, graph) or name
    rc, out = sh(["graphify", "affected", target, "--graph", graph], timeout=60)
    if rc in (3, 4) or "No unique node match" in out or "No matching node" in out:
        return {"status": "ambiguous" if rc == 3 or "No unique" in out else "no_match", "nodes": []}
    return {"status": "ok", "node": target, "nodes": [l[2:].strip() for l in out.splitlines() if l.startswith("- ")][:12]}


def sibling_hits(values, siblings_dir: str):
    here = sh(["git", "rev-parse", "--show-toplevel"])[1].strip()
    res = {}
    base = Path(siblings_dir).expanduser()
    repos = [p for p in sorted(base.iterdir()) if (p / ".git").exists() and str(p.resolve()) != here] if base.is_dir() else []
    for v in list(values)[:12]:
        for repo in repos:
            rc, out = sh(["git", "-C", str(repo), "grep", "-l", "-I", "-F", "-e", v, "--", "."] + GREP_EXCLUDE, timeout=12)
            files = [f for f in out.splitlines() if f][:6]
            if files:
                res.setdefault(v, []).append({"repo": repo.name, "files": files})
    return res


def cmd_impact(args):
    diff = Path(args[0])
    opt = lambda n, d=None: args[args.index(n) + 1] if n in args else d
    rev, graph, sib, maxc = opt("--rev", "working"), opt("--graph", "graphify-out/graph.json"), opt("--siblings"), int(opt("--max-callers", "15"))
    symbols, sql, cfg, routes, files = parse_symbols(diff)
    diff_files = set(files)
    items, reasons = [], []
    contract = body_callers = total_outside = 0
    for (f, name), info in sorted(symbols.items()):
        if info["kind"] == "added":
            continue
        entry = {"name": name, "file": f, **info, "callers_outside": [], "callers_total": 0, "noisy": False, "graph": None}
        if len(name) >= 4 and name not in STOP_NAMES:
            hits, outside = grep_callers(name, rev, diff_files, maxc)
            files_out = {h[0] for h in outside}
            entry["callers_total"] = len(hits)
            entry["callers_outside_files"] = len(files_out)
            entry["noisy"] = len(files_out) > 40
            entry["callers_outside"] = [{"file": h[0], "line": int(h[1]) if h[1].isdigit() else 0, "text": h[2]} for h in outside[:maxc]]
            entry["tests_outside"] = [c["file"] for c in entry["callers_outside"] if NON_PROD.search(c["file"])][:5]
            total_outside += len(outside)
            if info["kind"] in ("signature_changed", "removed_or_renamed") and outside:
                contract += 1
                reasons.append(f"{info['kind']} {name}: потребителей вне диффа {len(outside)} (файлов {len(files_out)})")
            elif info["kind"] == "body_changed" and outside:
                body_callers += 1
            if info["kind"] != "body_changed" or outside:
                entry["graph"] = graph_affected(name, graph, f)
        else:
            entry["skipped"] = "имя слишком короткое или общее: смотри потребителей по контексту"
        items.append(entry)
    far = {}
    if sib:
        far = sibling_hits(list(sql) + list(routes) + list(cfg), sib)
    blast = "low"
    if sql or cfg or routes or body_callers or contract:
        blast = "mid"
    big_outside = sum(len(e.get("callers_outside", [])) for e in items if e["kind"] in ("signature_changed", "removed_or_renamed"))
    if (contract and big_outside >= 10) or far or (sql and body_callers >= 1 and total_outside >= 15):
        blast = "high"
        if far:
            reasons.append("потребители изменённых таблиц/маршрутов/ключей найдены в соседних репозиториях")
    if sql:
        reasons.append("изменены таблицы SQL: " + ", ".join(sorted(sql)))
    if cfg:
        reasons.append("изменены ключи конфигурации: " + ", ".join(sorted(cfg)))
    if routes:
        reasons.append("изменены маршруты: " + ", ".join(sorted(routes)))
    tests = {}
    for e in items:
        for c in e.get("callers_outside", []):
            if NON_PROD.search(c["file"]) and re.search(r"(Test|Cest)\.php$|\.(test|spec)\.[jt]sx?$|_test\.(go|py)$|(^|/)test_", c["file"]):
                tests[c["file"]] = tests.get(c["file"], 0) + 1
    affected_tests = [f for f, _ in sorted(tests.items(), key=lambda kv: -kv[1])][:40]
    print(json.dumps({"blast": blast, "contract_change": contract > 0, "reasons": reasons, "affected_tests": affected_tests,
                      "symbols": items, "sql_tables": {k: sorted(v) for k, v in sql.items()},
                      "config_keys": {k: sorted(v) for k, v in cfg.items()}, "routes": {k: sorted(v) for k, v in routes.items()},
                      "far_consumers": far}, ensure_ascii=False, indent=1))
    return 0


MODAL = re.compile(r"\b(должен|должна|должно|должны|нужно|необходимо|надо|нельзя|запрещ\w+|требуется|не должен|не должна|не должно|не должны|добавить|убрать|изменить|показывать|отправлять|сохранять|выводить|учитывать|считать|обрабатывать)\b", re.I)
NEG = re.compile(r"\b(не должен|не должна|не должно|не должны|нельзя|запрещ\w+|не нужно|не надо|без )", re.I)


def extract_reqs(path):
    text = Path(path).read_text(encoding="utf-8", errors="ignore")
    text = re.sub(r"(?ms)^##\s+(Колонки|Вложения и ссылки|Связанная задача|Понимание задачи)[^\n]*\n.*?(?=^##\s|\Z)", "", text)
    out, n = [], 0
    for line in text.splitlines():
        s = line.strip()
        if not s or s.startswith(("#", ">", "|", "```")) or re.match(r"^(Источник|URL):", s):
            continue
        if (s.endswith(":") and len(s) <= 60) or re.match(r"^(\d+[.)]\s+)?.+,\s*\d{4}-\d{2}-\d{2}T[\d:]+Z?:?$", s):
            continue  # заголовки блоков и строки "автор, дата:" не требования
        m = re.match(r"^(?:\d+[.)]|[-*•])\s+(.+)", s)
        parts = [m.group(1)] if m else [p.strip() for p in re.split(r"(?<=[.!?])\s+", s) if MODAL.search(p)]
        for p in parts:
            if len(p) < 8:
                continue
            n += 1
            out.append({"id": f"R{n}", "text": p[:300], "negative": bool(NEG.search(p))})
    return out[:80]


def cmd_reqs(args):
    print(json.dumps(extract_reqs(args[0]), ensure_ascii=False, indent=1))
    return 0


def cmd_scope(args):
    diff, plan = Path(args[0]), Path(args[1])
    _, _, _, _, files = parse_symbols(diff)
    ptxt = plan.read_text(encoding="utf-8", errors="ignore")
    m = re.search(r"(?ms)^#{2,3}\s+Что менять[^\n]*\n(.*?)(?=^#{2,3}\s|\Z)", ptxt)
    planned = set()
    if m:
        for row in m.group(1).splitlines():
            if row.startswith("|") and not re.match(r"^\|\s*[-:]", row):
                cell = row.split("|")[1].strip().strip("`")
                if re.search(r"[./]", cell) and not cell.lower().startswith("файл"):
                    planned.add(cell)
    changed = set(files)
    def match(p, c):
        return c == p or c.endswith("/" + p) or p.endswith("/" + c)
    not_changed = sorted(p for p in planned if not any(match(p, c) for c in changed))
    not_planned = sorted(c for c in changed if not NON_PROD.search(c) and not any(match(p, c) for p in planned))
    tests = sorted(c for c in changed if NON_PROD.search(c) and not c.endswith((".lock", ".md")))
    print(json.dumps({"planned_not_changed": not_changed, "changed_not_planned": not_planned, "tests_changed": tests,
                      "plan_table_found": bool(m and planned)}, ensure_ascii=False, indent=1))
    return 0


def norm(s: str) -> str:
    return re.sub(r"\s+", " ", s).strip().lower()


def cmd_verify_req(args):
    findings = json.loads(Path(args[0]).read_text(encoding="utf-8"))
    spec = norm(Path(args[1]).read_text(encoding="utf-8", errors="ignore"))
    keep, dropped = [], []
    for f in findings:
        q = norm(f.get("spec_quote", ""))
        if len(q) < 8 or q not in spec:
            dropped.append({"id": f.get("id"), "why": "цитата ТЗ не найдена в файле ТЗ"})
        elif f.get("kind") in ("req_missing", "req_partial") and not f.get("searched"):
            dropped.append({"id": f.get("id"), "why": "не указано, где искали реализацию (searched пуст)"})
        else:
            keep.append(f)
    print(json.dumps({"survivors": keep, "dropped": dropped}, ensure_ascii=False, indent=1))
    return 0


PATH_KIND = [
    ("migration", re.compile(r"(^|/)migrations?/")),
    ("test", re.compile(r"(^|/)(tests?|__tests__|spec|specs|_data|fixtures?)(/|$)|(Test|Cest)\.php$|\.(test|spec)\.[jt]sx?$")),
    ("i18n", re.compile(r"(^|/)(messages|locales?|lang|translations?)(/|$)")),
    ("view", re.compile(r"(^|/)views?(/|$)|\.(phtml|twig|html|blade\.php)$")),
    ("config", re.compile(r"(^|/)(config|configs)(/|$)|\.(ya?ml|json|env\.example|neon|xml)$")),
    ("doc", re.compile(r"\.(md|rst|txt)$|(^|/)(docs?|agent_docs)(/|$)")),
]


def path_kind(f: str) -> str:
    for kind, rx in PATH_KIND:
        if rx.search(f):
            return kind
    return "code"


def cmd_find(args):
    opt = lambda n, d=None: args[args.index(n) + 1] if n in args else d
    graph, rev = opt("--graph", "graphify-out/graph.json"), opt("--rev", "working")
    skip = {i for i, a in enumerate(args) if a in ("--graph", "--rev")} | {i + 1 for i, a in enumerate(args) if a in ("--graph", "--rev")}
    terms = [a for i, a in enumerate(args) if i not in skip]
    nodes = []
    if Path(graph).is_file():
        try:
            nodes = json.loads(Path(graph).read_text(encoding="utf-8")).get("nodes", [])
        except (OSError, ValueError):
            nodes = []
    res = {}
    for term in terms:
        cmd = GITGREP + [ "-n", "-i", "-I", "-F", "-e", term]
        if rev != "working":
            cmd.append(rev)
        cmd += ["--", "."] + GREP_EXCLUDE
        rc, out = sh(cmd, timeout=40)
        per = {}
        for line in out.splitlines()[:3000]:
            if rev != "working" and line.startswith(rev + ":"):
                line = line[len(rev) + 1:]
            parts = line.split(":", 2)
            if len(parts) == 3:
                per.setdefault(parts[0], []).append((parts[1], parts[2].strip()[:140]))
        order = {"code": 0, "config": 1, "view": 2, "doc": 3, "i18n": 4, "test": 5, "migration": 6}
        files = sorted(per, key=lambda f: (order[path_kind(f)], -len(per[f])))
        t = term.lower()
        gn = [{"label": n.get("label"), "id": n.get("id"), "file": n.get("source_file")} for n in nodes if t in (n.get("label") or "").lower()][:12]
        res[term] = {"files_total": len(per), "by_kind": {k: sum(1 for f in per if path_kind(f) == k) for k in order if any(path_kind(f) == k for f in per)},
                     "top": [{"file": f, "kind": path_kind(f), "hits": len(per[f]), "lines": [{"line": int(l[0]) if l[0].isdigit() else 0, "text": l[1]} for l in per[f][:2]]} for f in files[:10]],
                     "graph_nodes": gn}
    print(json.dumps(res, ensure_ascii=False, indent=1))
    return 0


def cmd_verify_answers(args):
    root = Path(args[args.index("--root") + 1]) if "--root" in args else Path(".")
    data = json.loads(Path(args[0]).read_text(encoding="utf-8"))
    answers = data["answers"] if isinstance(data, dict) else data
    out = []
    for a in answers:
        ev, ok_all = [], bool(a.get("evidence"))
        for e in a.get("evidence") or []:
            f = root / e.get("file", "")
            ok = False
            if f.is_file() and e.get("quote"):
                lines = f.read_text(encoding="utf-8", errors="ignore").splitlines()
                ln = int(e.get("line") or 0)
                lo, hi = max(0, ln - 9), min(len(lines), ln + 8)
                window = norm("\n".join(lines[lo:hi])) if ln else norm("\n".join(lines))
                ok = norm(e["quote"]) in window
            ev.append({**e, "verified": ok})
            ok_all = ok_all and ok
        status, conf = a.get("status"), a.get("confidence")
        final = "from_code" if (status == "answered" and conf in ("high", "mid") and ok_all) else "ask"
        out.append({**a, "evidence": ev, "evidence_verified": ok_all, "final_status": final})
    print(json.dumps({"answers": out, "from_code": sum(1 for a in out if a["final_status"] == "from_code"), "ask": sum(1 for a in out if a["final_status"] == "ask")}, ensure_ascii=False, indent=1))
    return 0


def cmd_reuse(args):
    rev = args[args.index("--rev") + 1] if "--rev" in args else "working"
    symbols, _, _, _, files = parse_symbols(Path(args[0]))
    diff_files = set(files)
    dups = []
    for (f, name), info in sorted(symbols.items()):
        if info["kind"] != "added" or len(name) < 5 or name in STOP_NAMES or name.isupper():
            continue
        cmd = GITGREP + [ "-n", "-I", "-E", rf"\b(function|class|interface|trait|enum|def)\s+&?{re.escape(name)}\b"]
        if rev != "working":
            cmd.append(rev)
        cmd += ["--", "."] + GREP_EXCLUDE
        rc, out = sh(cmd)
        hits = []
        for line in out.splitlines():
            if rev != "working" and line.startswith(rev + ":"):
                line = line[len(rev) + 1:]
            parts = line.split(":", 2)
            if len(parts) == 3 and parts[0] not in diff_files and not NON_PROD.search(parts[0]):
                hits.append({"file": parts[0], "line": int(parts[1]) if parts[1].isdigit() else 0, "text": parts[2].strip()[:120]})
        if hits:
            dups.append({"name": name, "added_in": f, "same_name_elsewhere": hits[:6]})
    print(json.dumps({"possible_duplicates": dups}, ensure_ascii=False, indent=1))
    return 0


def main():
    cmds = {"impact": cmd_impact, "reqs": cmd_reqs, "scope": cmd_scope, "verify-req": cmd_verify_req, "find": cmd_find, "verify-answers": cmd_verify_answers, "reuse": cmd_reuse}
    if len(sys.argv) < 3 or sys.argv[1] not in cmds:
        print(__doc__)
        return 64
    return cmds[sys.argv[1]](sys.argv[2:])


if __name__ == "__main__":
    sys.exit(main())
