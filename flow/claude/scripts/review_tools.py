#!/usr/bin/env python3
"""Детерминированные помощники /z-multireview: уровень ревью, проверка находок по коду, чистка тире.

review_tools.py tier <diff.patch>
review_tools.py verify <findings.json> <diff.patch> <rev|working> [repo_dir] [--fix-lines fixlines.json] [--ledger ledger.jsonl]
    findings.json: список {id,sev,file,line,code,...}; rev = "working" (рабочее дерево) или git rev (origin/branch)
    печатает JSON {"survivors":[...],"dropped":[...],"suppressed":[...],"stats":{...}}
    --fix-lines (повторный круг): scope "fix" - находка в строках, добавленных исправлением; scope "changed" + late:true - строка была уже в прошлом круге
    --ledger: находки с тем же отпечатком (файл + цитата + class), отклонённые раньше (wrong|intentional|not_important), уходят в suppressed;
              открытые раньше получают repeat_of, исправленные раньше и вернувшиеся - reopened_of (признак пинг-понга)
              старые записи (отпечаток без class) ищутся вторым шагом, если у записи нет class или он совпадает
    deferred_candidate: late MEDIUM/LOW вне опасных классов (race, access_validation, migration_rollback, data_legacy,
              after_commit_side_effect); поздний MEDIUM опасного класса блокирует как HIGH (converge)
review_tools.py ledger-add <ledger.jsonl> <final.json> <stamp>      новые находки прогона в реестр со статусом open
review_tools.py ledger-set <ledger.jsonl> <fp|id> <status> [причина] статус: open|fixed|wrong|intentional|not_important|deferred
review_tools.py ledger-check <ledger.jsonl> <rev|working> [repo_dir]  открытые находки: цитата ещё в файле (still_open) или исчезла (gone)
review_tools.py converge <run_dir>              сходимость кругов ревью по <run_dir>/<stamp>/final.json: converging|stalled|ping_pong|first
review_tools.py filter-paths <diff.patch> <out.patch> [--config .docs/flow-config.md]   убрать пути review_skip_paths из diff агентов
review_tools.py noise <metrics.jsonl>...        шум по агентам из user_decision: fix|wrong|intentional|not_important|deferred
review_tools.py clean-dashes <report.md>      заменяет длинное/среднее тире на дефис вне блоков кода
review_tools.py leftovers <diff.patch>        остатки в добавленных строках: отладочный вывод, TODO/FIXME, маркеры конфликта, похожие на секреты строки (значения маскируются)
review_tools.py delta <prev.patch> <cur.patch> <out.patch> [fixlines.json]
    повторное ревью: в out.patch только файлы, чей блок в cur.patch отличается от prev.patch (или новые); печатает JSON {changed, unchanged, fix_lines}
    fixlines.json: {файл: [строки]} - добавленные строки cur, которых не было среди добавленных в prev (то, что внесло исправление);
    короткие служебные строки (`}`, `else`, `return;`, длина < 4) не сравниваются: находка рядом попадает в scope fix через окно +-2 в verify
review_tools.py guard <diff.patch> [--strict] [--config .docs/flow-config.md]
    снижение планки: новые подавления проверок, пропущенные/удалённые тесты, стёртые проверки в тестах, заглушки, ослабленные пороги
    линтеров и CI, изменения зависимостей; печатает JSON, с --strict код возврата 1 при находках sev=HIGH.
    Исключения репозитория: строки `guard_exception: <подстрока пути> | <вид или *> | <причина> | <YYYY-MM-DD>` в конфиге.
"""
import json
import re
import subprocess
import sys
from pathlib import Path

NON_PROD = re.compile(r"(^|/)(tests?|__tests__|spec|specs|_data|fixtures?|mocks?)(/|$)|\.lock$|package-lock\.json$|\.snap$|\.min\.(js|css)$|\.generated\.")
SQLISH = re.compile(r"(\bSELECT\b|\bUPDATE\b|\bDELETE\b|\bINSERT\b|->(and|or)?[Ww]here\(|->join|joinWith|createCommand|rawSql|migrat|=\s*:[A-Za-z_]+|\b(AND|OR|WHERE|HAVING)\b.*(=|<|>|\bIN\b|\bIS\b))")
RISKY = re.compile(r"(migrat|auth|payment|billing|\bsql\b|policy|permission|security|crypt|password|\.env|secret|token)", re.I)
SEV_ORDER = {"CRITICAL": 0, "HIGH": 1, "MEDIUM": 2, "LOW": 3}


def norm(s: str) -> str:
    return re.sub(r"\s+", " ", s).strip()


def parse_diff(path: Path):
    added, files = {}, []
    cur, new_line = None, 0
    changed = 0
    per_file = {}
    sql_files = set()
    for line in path.read_text(errors="ignore").splitlines():
        if line.startswith("+++ b/"):
            cur = line[6:]
            files.append(cur)
            added.setdefault(cur, set())
        elif line.startswith("@@"):
            m = re.search(r"\+(\d+)", line)
            new_line = int(m.group(1)) if m else 0
        elif cur and line.startswith("+") and not line.startswith("+++"):
            added[cur].add(new_line)
            new_line += 1
            changed += 1
            per_file[cur] = per_file.get(cur, 0) + 1
            if SQLISH.search(line):
                sql_files.add(cur)
        elif cur and line.startswith("-") and not line.startswith("---"):
            changed += 1
            per_file[cur] = per_file.get(cur, 0) + 1
        elif cur and not line.startswith("\\"):
            new_line += 1
    parse_diff.per_file = per_file
    parse_diff.sql_files = sql_files
    return added, files, changed


def cmd_tier(args):
    _, files, changed = parse_diff(Path(args[0]))
    per_file = parse_diff.per_file
    prod_files = [f for f in files if not NON_PROD.search(f)]
    prod_lines = sum(per_file.get(f, 0) for f in prod_files)
    test_lines = changed - prod_lines
    risky = sorted({f for f in prod_files if RISKY.search(f)})
    # уровень считается по продакшн-коду: тесты, фикстуры, lock-файлы и сгенерированное не раздувают его
    sql_prod = sorted(f for f in parse_diff.sql_files if f in prod_files)
    tier = "high" if risky or prod_lines > 600 else ("tiny" if prod_lines < 80 and not sql_prod else "normal")
    print(json.dumps({"tier": tier, "prod_lines": prod_lines, "test_and_data_lines": test_lines,
                      "changed_lines": changed, "prod_files": len(prod_files), "files": len(files),
                      "risky_files": risky, "sql_files": sql_prod}, ensure_ascii=False))
    return 0


def read_file(path: str, rev: str, repo: Path):
    if rev == "working":
        p = repo / path
        return p.read_text(errors="ignore") if p.is_file() else None
    r = subprocess.run(["git", "show", f"{rev}:{path}"], cwd=repo, capture_output=True, text=True)
    return r.stdout if r.returncode == 0 else None


def opt(args, name):
    return args[args.index(name) + 1] if name in args and args.index(name) + 1 < len(args) else None


def positional(args):
    out, skip = [], False
    for a in args:
        if skip:
            skip = False
        elif a.startswith("--"):
            skip = True
        else:
            out.append(a)
    return out


def fingerprint(f, legacy: bool = False) -> str:
    """Отпечаток file|norm(code)|class; legacy - старый file|norm(code) (записи реестра до введения class)."""
    import hashlib
    base = f"{f.get('file', '')}|{norm(f.get('code', ''))}"
    return hashlib.sha1((base if legacy else f"{base}|{f.get('class') or ''}").encode()).hexdigest()[:12]


def ledger_lookup(ledger, f):
    """(fp, запись): сначала по новому отпечатку, затем по старому, если у записи нет class или он тот же."""
    fp = fingerprint(f)
    if fp in ledger:
        return fp, ledger[fp]
    old = fingerprint(f, legacy=True)
    prev = ledger.get(old)
    if prev and (not prev.get("class") or prev.get("class") == (f.get("class") or "")):
        return old, prev
    return fp, None


DANGEROUS_CLASSES = ("race", "access_validation", "migration_rollback", "data_legacy", "after_commit_side_effect")


LEDGER_STATUSES = ("open", "fixed", "wrong", "intentional", "not_important", "deferred")
DISMISSED = ("wrong", "intentional", "not_important")


def load_ledger(path: Path):
    """Последняя запись по каждому отпечатку (файл дописывается, последняя строка главнее)."""
    led = {}
    if path and path.is_file():
        for line in path.read_text(encoding="utf-8").splitlines():
            try:
                d = json.loads(line)
            except ValueError:
                continue
            if d.get("fp"):
                led[d["fp"]] = {**led.get(d["fp"], {}), **d}
    return led


def cmd_verify(args):
    fix_path, ledger_path = opt(args, "--fix-lines"), opt(args, "--ledger")
    args = positional(args)
    findings = json.loads(Path(args[0]).read_text())
    added, _, _ = parse_diff(Path(args[1]))
    rev = args[2]
    repo = Path(args[3]) if len(args) > 3 else Path(".")
    fix_lines = {k: set(v) for k, v in json.loads(Path(fix_path).read_text()).items()} if fix_path and Path(fix_path).is_file() else None
    ledger = load_ledger(Path(ledger_path)) if ledger_path else {}
    survivors, dropped, suppressed = [], [], []
    for f in findings:
        content = read_file(f.get("file", ""), rev, repo)
        if content is None:
            dropped.append({"id": f["id"], "why": "файл не найден в ревизии"})
            continue
        lines = content.splitlines()
        code = norm(f.get("code", ""))
        if not code:
            dropped.append({"id": f["id"], "why": "нет цитаты code"})
            continue
        line = int(f.get("line") or 0)
        window = norm(" ".join(lines[max(0, line - 6): line + 5]))
        fixed = False
        if code not in window:
            snippet = f["code"].splitlines()
            first = norm(snippet[0])
            idx = next((i + 1 for i, text in enumerate(lines) if first and first in norm(text)), None)
            if idx is None or code not in norm(" ".join(lines[idx - 1: idx + len(snippet) + 3])):
                dropped.append({"id": f["id"], "why": "цитата не найдена в ревизии"})
                continue
            line, fixed = idx, True
        f["line"] = line
        f["line_fixed"] = fixed
        f["scope"] = "changed" if line in added.get(f["file"], set()) else "context"
        if fix_lines is not None and f["scope"] == "changed":
            near = fix_lines.get(f["file"], set())
            if any(abs(line - x) <= 2 for x in near):
                f["scope"] = "fix"
            else:
                f["late"] = True  # строка была в diff и на прошлом круге: первый проход её пропустил
        # другие места того же класса: оставляем только существующие файлы
        if f.get("sites"):
            f["sites"] = [s for s in f["sites"] if isinstance(s, str) and read_file(s.split(":")[0], rev, repo) is not None][:30]
        f["fp"], prev = ledger_lookup(ledger, f)
        if prev:
            st = prev.get("status")
            if st in DISMISSED:
                suppressed.append({"id": f["id"], "fp": f["fp"], "status": st, "prev_id": prev.get("id"), "reason": prev.get("reason", "")})
                continue
            if st == "fixed":
                f["reopened_of"] = prev.get("id")
            elif st in ("open", "deferred"):
                f["repeat_of"] = prev.get("id")
        survivors.append(f)
    # дедупликация: тот же файл, строки в пределах 3 -> объединить, оставить высший sev
    survivors.sort(key=lambda x: (x["file"], x["line"]))
    merged = []
    for f in survivors:
        f.setdefault("src", [f["id"][0]])
        prev = merged[-1] if merged else None
        if prev and prev["file"] == f["file"] and abs(prev["line"] - f["line"]) <= 3 and prev["scope"] == f["scope"]:
            keep, other = (prev, f) if SEV_ORDER.get(prev["sev"], 9) <= SEV_ORDER.get(f["sev"], 9) else (f, prev)
            keep["src"] = sorted(set(keep["src"] + other["src"]))
            keep["merged_ids"] = keep.get("merged_ids", []) + [other["id"]]
            merged[-1] = keep
        else:
            merged.append(f)
    for f in merged:  # после слияния дублей: sev и class уже итоговые
        if f.get("late") and f.get("sev") in ("MEDIUM", "LOW") and f.get("class") not in DANGEROUS_CLASSES:
            f["deferred_candidate"] = True
    print(json.dumps({"survivors": merged, "dropped": dropped, "suppressed": suppressed,
                      "stats": {"in": len(findings), "dropped": len(dropped), "suppressed": len(suppressed), "out": len(merged),
                                "context_scope": sum(1 for f in merged if f["scope"] == "context"),
                                "fix_scope": sum(1 for f in merged if f["scope"] == "fix"),
                                "late": sum(1 for f in merged if f.get("late")),
                                "deferred_candidate": sum(1 for f in merged if f.get("deferred_candidate")),
                                "repeat": sum(1 for f in merged if f.get("repeat_of")),
                                "reopened": sum(1 for f in merged if f.get("reopened_of"))}},
                     ensure_ascii=False, indent=1))
    return 0


def cmd_ledger_add(args):
    ledger, final, stamp = Path(args[0]), json.loads(Path(args[1]).read_text()), args[2]
    known = load_ledger(ledger)
    rows = []
    for f in final:
        fp = f.get("fp") or ledger_lookup(known, f)[0]
        if fp in known:
            continue
        rows.append({"fp": fp, "id": f.get("id"), "stamp": stamp, "file": f.get("file"), "line": f.get("line"),
                     "code": (f.get("code") or "")[:200], "sev": f.get("sev"), "class": f.get("class"),
                     "src": f.get("src"), "p": (f.get("p") or "")[:200], "status": "open"})
    with ledger.open("a", encoding="utf-8") as fh:
        for r in rows:
            fh.write(json.dumps(r, ensure_ascii=False) + "\n")
    print(json.dumps({"added": len(rows), "known": len(final) - len(rows)}, ensure_ascii=False))
    return 0


def cmd_ledger_set(args):
    ledger, key, status = Path(args[0]), args[1], args[2]
    reason = args[3] if len(args) > 3 else ""
    if status not in LEDGER_STATUSES:
        print("статус должен быть одним из: " + ", ".join(LEDGER_STATUSES))
        return 1
    led = load_ledger(ledger)
    hit = led.get(key)
    if not hit:  # по id: последняя по времени запись с этим id
        cands = sorted((d for d in led.values() if d.get("id") == key), key=lambda d: d.get("stamp", ""))
        hit = cands[-1] if cands else None
    if not hit:
        print(f"не найдено в реестре: {key}")
        return 1
    with ledger.open("a", encoding="utf-8") as fh:
        fh.write(json.dumps({"fp": hit["fp"], "id": hit.get("id"), "status": status, "reason": reason}, ensure_ascii=False) + "\n")
    print(json.dumps({"fp": hit["fp"], "id": hit.get("id"), "status": status}, ensure_ascii=False))
    return 0


def cmd_ledger_check(args):
    ledger, rev = Path(args[0]), args[1]
    repo = Path(args[2]) if len(args) > 2 else Path(".")
    still, gone = [], []
    for d in load_ledger(ledger).values():
        if d.get("status") not in ("open", "deferred"):
            continue
        content = read_file(d.get("file", ""), rev, repo)
        code = norm(d.get("code", ""))
        present = content is not None and code and code in norm(content)
        (still if present else gone).append({"id": d.get("id"), "fp": d["fp"], "file": d.get("file"), "sev": d.get("sev"), "class": d.get("class"), "status": d.get("status")})
    print(json.dumps({"still_open": still, "gone": gone}, ensure_ascii=False, indent=1))
    return 0


def cmd_converge(args):
    run_dir = Path(args[0])
    rounds = []
    for fp in sorted(run_dir.glob("*/final.json")):
        try:
            fs = json.loads(fp.read_text())
        except ValueError:
            continue
        blocking = [f for f in fs if (f.get("sev") in ("CRITICAL", "HIGH") or (f.get("sev") == "MEDIUM" and f.get("late") and f.get("class") in DANGEROUS_CLASSES))
                    and f.get("scope") != "context" and not f.get("deferred")]
        rounds.append({"stamp": fp.parent.name, "blocking": len(blocking), "total": len(fs),
                       "in_fix": sum(1 for f in fs if f.get("scope") == "fix"),
                       "late": sum(1 for f in fs if f.get("late")),
                       "repeat": sum(1 for f in fs if f.get("repeat_of")),
                       "reopened": sum(1 for f in fs if f.get("reopened_of"))})
    if len(rounds) < 2:
        verdict = "first"
    elif rounds[-1]["reopened"]:
        verdict = "ping_pong"
    elif rounds[-1]["blocking"] >= rounds[-2]["blocking"] and rounds[-1]["blocking"] > 0:
        verdict = "stalled"
    else:
        verdict = "converging"
    print(json.dumps({"verdict": verdict, "rounds": rounds}, ensure_ascii=False, indent=1))
    return 0


def cmd_filter_paths(args):
    import fnmatch
    src, out = Path(args[0]), Path(args[1])
    cfg = Path(opt(args, "--config") or ".docs/flow-config.md")
    globs = []
    if cfg.is_file():
        m = re.search(r"(?m)^review_skip_paths:\s*(.+)$", cfg.read_text(encoding="utf-8"))
        if m and m.group(1).strip().lower() not in ("нет", "none", "-"):
            globs = [g.strip() for g in re.split(r"[,\s]+", m.group(1)) if g.strip()]
    blocks = split_blocks(src)
    skipped = [f for f in blocks if any(fnmatch.fnmatch(f, g) or fnmatch.fnmatch(Path(f).name, g) for g in globs)]
    kept = [f for f in blocks if f not in skipped]
    out.write_text("\n".join("\n".join(blocks[f]) for f in kept) + ("\n" if kept else ""), encoding="utf-8")
    print(json.dumps({"globs": globs, "skipped": skipped, "kept": len(kept)}, ensure_ascii=False, indent=1))
    return 0


def cmd_noise(args):
    by = {}
    for p in args:
        for line in Path(p).read_text(encoding="utf-8").splitlines():
            try:
                d = json.loads(line)
            except ValueError:
                continue
            dec = d.get("user_decision") or "none"
            dec = {"skip": "not_important"}.get(dec, dec)  # старое значение skip
            for s in d.get("src") or ["?"]:
                e = by.setdefault(s, {})
                e[dec] = e.get(dec, 0) + 1
    rows = ["| агент | fix | wrong | intentional | not_important | deferred | без решения | шум (wrong / решённые) |", "|---|---|---|---|---|---|---|---|"]
    for s, e in sorted(by.items()):
        decided = sum(v for k, v in e.items() if k != "none")
        noise = f"{100 * e.get('wrong', 0) // decided}%" if decided else "-"
        rows.append(f"| {s} | {e.get('fix', 0)} | {e.get('wrong', 0)} | {e.get('intentional', 0)} | {e.get('not_important', 0)} | {e.get('deferred', 0)} | {e.get('none', 0)} | {noise} |")
    rows.append("")
    rows.append("wrong - ложное срабатывание агента; intentional - агенту не хватило контекста (кандидат в правило review_high_means/CLAUDE.md); not_important - завышен sev.")
    print("\n".join(rows))
    return 0


def cmd_clean(args):
    p = Path(args[0])
    out, fence = [], False
    for line in p.read_text(encoding="utf-8").split("\n"):
        if line.lstrip().startswith("```"):
            fence = not fence
        out.append(line if fence else line.replace("—", "-").replace("–", "-"))
    p.write_text("\n".join(out), encoding="utf-8")
    print("cleaned")
    return 0


DEBUG_RE = re.compile(r"(\bvar_dump\(|\bprint_r\(|(?<![\w>$:])dd\(|(?<![\w>$:])dump\(|\bdie\(|\bexit\(|\bconsole\.(log|debug)\(|\bdebugger\b|\bbreakpoint\(\)|\bpdb\.set_trace|\bfmt\.Println\()")
TODO_RE = re.compile(r"\b(TODO|FIXME|XXX|HACK)\b")
CONFLICT_RE = re.compile(r"^(<<<<<<< |>>>>>>> |=======$)")
SECRET_RE = re.compile(r"(AKIA[0-9A-Z]{16}|-----BEGIN [A-Z ]*PRIVATE KEY-----|(api[_-]?key|secret|passw(or)?d|token)\w*['\"]?\s*[:=]>?\s*['\"][^'\"\s]{8,}['\"])", re.I)
CODE_EXT = re.compile(r"\.(php|js|jsx|ts|tsx|vue|py|go|rb|java|kt|cs|phtml|twig|blade\.php)$")


def cmd_leftovers(args):
    out, cur, new_line = [], None, 0
    for line in Path(args[0]).read_text(errors="ignore").splitlines():
        if line.startswith("+++ b/"):
            cur = line[6:]
        elif line.startswith("@@"):
            m = re.search(r"\+(\d+)", line)
            new_line = int(m.group(1)) if m else 0
        elif cur and line.startswith("+") and not line.startswith("+++"):
            text = line[1:]
            prod = not NON_PROD.search(cur) and bool(CODE_EXT.search(cur))
            kind = None
            if CONFLICT_RE.match(text):
                kind = "conflict_marker"
            elif SECRET_RE.search(text):
                kind, text = "possible_secret", "<значение скрыто>"
            elif prod and DEBUG_RE.search(text):
                kind = "debug_output"
            elif prod and TODO_RE.search(text):
                kind = "todo"
            if kind:
                out.append({"file": cur, "line": new_line, "kind": kind, "text": text.strip()[:120]})
            new_line += 1
        elif cur and not line.startswith(("-", "\\")):
            new_line += 1
    print(json.dumps(out, ensure_ascii=False, indent=1))
    return 0


SUPPRESS_RE = re.compile(r"(@phpstan-ignore|@psalm-suppress|@psalm-ignore|phpcs:(ignore|disable)|@codingStandardsIgnore|@codeCoverageIgnore|@SuppressWarnings|NOSONAR|@ts-ignore|@ts-nocheck|@ts-expect-error|eslint-disable|biome-ignore|#\s*noqa|#\s*type:\s*ignore|istanbul ignore|nosemgrep|gitleaks:allow|Stryker disable)")
SKIP_RE = re.compile(r"(markTestSkipped|markTestIncomplete|->skip\(|\.skip\(|\bxit\(|\bxdescribe\(|\bit\.todo\(|@pytest\.mark\.skip|\bt\.Skip\(|@group\s+(skip|ignore)\b|@skip\b)")
STUB_RE = re.compile(r"(NotImplemented\w*|throw new [\\\w]*Exception\(['\"][^'\"]*(not implemented|todo|stub))|catch\s*\([^)]*\)\s*\{\s*\}", re.I)
TEST_FILE_RE = re.compile(r"(^|/)(tests?|spec|specs|__tests__)(/|$)|(Test|Cest)\.php$|\.(test|spec)\.[jt]sx?$|_test\.(go|py)$|(^|/)test_[^/]*\.py$")
ASSERT_RE = re.compile(r"\b(assert\w*|expect|should)\b|\$I->(see|dontSee|canSee|cantSee|assert)\w*|->expects\(")
QUALITY_CFG_RE = re.compile(r"(phpstan[^/]*\.neon(\.dist)?|psalm[^/]*\.xml|phpcs[^/]*\.xml(\.dist)?|\.eslintrc[^/]*|eslint\.config\.[cm]?js|\.gitlab-ci\.ya?ml|tsconfig[^/]*\.json)$")
DEP_FILES = {"composer.json": "composer.lock", "package.json": "package-lock.json", "Gemfile": "Gemfile.lock", "go.mod": "go.sum"}
DEP_LOCKS = {"composer.lock", "package-lock.json", "yarn.lock", "pnpm-lock.yaml", "Gemfile.lock", "go.sum"}
HIGH_KINDS = {"silenced_checker", "test_skipped", "test_deleted", "assertion_removed", "threshold_loosened", "ci_check_swallowed", "rule_removed", "expired_exception"}


def walk_diff(path: Path):
    """added: [(file, line, text)], removed: [(file, text)], deleted: {file}."""
    added, removed, deleted = [], [], set()
    old = cur = None
    new_line = 0
    in_header = False
    for line in path.read_text(errors="ignore").splitlines():
        if line.startswith("diff --git"):
            in_header, old, cur = True, None, None
            continue
        if in_header:
            if line.startswith("deleted file mode"):
                deleted.add("__pending__")  # имя файла придёт из следующей строки --- a/...
            elif line.startswith("--- "):
                old = line[4:].strip()
                old = old[2:] if old.startswith("a/") else old
            elif line.startswith("+++ "):
                new = line[4:].strip()
                cur = old if new == "/dev/null" else (new[2:] if new.startswith("b/") else new)
                if "__pending__" in deleted:
                    deleted.discard("__pending__")
                    deleted.add(old or cur)
            elif line.startswith("@@"):
                in_header = False
                m = re.search(r"\+(\d+)", line)
                new_line = int(m.group(1)) if m else 0
            continue
        if line.startswith("@@"):
            m = re.search(r"\+(\d+)", line)
            new_line = int(m.group(1)) if m else 0
        elif cur and line.startswith("+"):
            added.append((cur, new_line, line[1:]))
            new_line += 1
        elif cur and line.startswith("-"):
            removed.append((cur, line[1:]))
        elif cur and not line.startswith("\\"):
            new_line += 1
    deleted.discard("__pending__")
    return added, removed, deleted


def load_exceptions(cfg: Path):
    ex = []
    if cfg.is_file():
        for m in re.finditer(r"(?m)^guard_exception:\s*(.+)$", cfg.read_text(encoding="utf-8")):
            parts = [x.strip() for x in m.group(1).split("|")]
            if len(parts) == 4:
                ex.append(parts)
    return ex


def cmd_guard(args):
    from datetime import date
    diff = Path(args[0])
    cfg = Path(args[args.index("--config") + 1]) if "--config" in args else Path(".docs/flow-config.md")
    added, removed, deleted = walk_diff(diff)
    out = []

    def flag(kind, f, line, text, sev=None):
        out.append({"file": f, "line": line, "kind": kind, "sev": sev or ("HIGH" if kind in HIGH_KINDS else "MEDIUM"), "text": text.strip()[:120]})

    names = {Path(f).name for f, _, _ in added} | {Path(f).name for f, _ in removed}
    for f, ln, text in added:
        if SUPPRESS_RE.search(text):
            flag("silenced_checker", f, ln, text)
        if SKIP_RE.search(text):
            flag("test_skipped", f, ln, text)
        if STUB_RE.search(text):
            flag("stub", f, ln, text, "MEDIUM")
        base = Path(f).name
        if re.search(r"(\|\|\s*true\b|allow_failure:\s*true|--no-verify)", text) and (QUALITY_CFG_RE.search(f) or f.endswith((".yml", ".yaml", ".sh", ".json"))):
            flag("ci_check_swallowed", f, ln, text)
        if base in DEP_FILES and re.match(r'\s*"[\w.-]+/[\w.-]+"\s*:\s*"', text):
            flag("dependency_added", f, ln, re.sub(r'"\s*:\s*".*', '"', text), "MEDIUM")
    for f in deleted:
        if TEST_FILE_RE.search(f):
            flag("test_deleted", f, 0, "файл теста удалён")
    # стёртые проверки: в тестовом файле удалено проверок больше, чем добавлено
    per = {}
    for f, text in removed:
        if TEST_FILE_RE.search(f) and f not in deleted and ASSERT_RE.search(text):
            per.setdefault(f, [0, 0])[0] += 1
    for f, ln, text in added:
        if f in per and ASSERT_RE.search(text):
            per[f][1] += 1
    for f, (r, a) in per.items():
        if r > a:
            flag("assertion_removed", f, 0, f"проверок удалено {r}, добавлено {a}")
    # ослабленные пороги линтеров и CI
    def nums(pattern, f, lines):
        return [int(m.group(1)) for _, text in lines for m in [re.search(pattern, text)] if m]
    for f in {x for x, _ in removed} | {x for x, _, _ in added}:
        if not QUALITY_CFG_RE.search(f):
            continue
        rem = [(f, t) for ff, t in removed if ff == f]
        add = [(f, t) for ff, _, t in added if ff == f]
        if "phpstan" in f:
            o, n = nums(r"\blevel:\s*(\d+)", f, rem), nums(r"\blevel:\s*(\d+)", f, add)
            if o and n and n[0] < o[0]:
                flag("threshold_loosened", f, 0, f"phpstan level {o[0]} -> {n[0]}")
        if "psalm" in f:
            o, n = nums(r'errorLevel="(\d+)"', f, rem), nums(r'errorLevel="(\d+)"', f, add)
            if o and n and n[0] > o[0]:
                flag("threshold_loosened", f, 0, f"psalm errorLevel {o[0]} -> {n[0]}")
        if "phpcs" in f and any(re.search(r"<rule\s+ref=", t) for _, t in rem) and len([1 for _, t in add if re.search(r"<rule\s+ref=", t)]) < len([1 for _, t in rem if re.search(r"<rule\s+ref=", t)]):
            flag("rule_removed", f, 0, "правила phpcs удалены")
        if "eslint" in f and any(re.search(r"[\"']off[\"']", t) for _, t in add):
            flag("threshold_loosened", f, 0, "правило eslint выключено")
        if not any(o["file"] == f for o in out):
            flag("quality_config_changed", f, 0, "конфиг проверок изменён: проверь, что планка не снижена", "LOW")
    # зависимости
    changed_files = {f for f, _, _ in added} | {f for f, _ in removed} | deleted
    for f in sorted(changed_files):
        base = Path(f).name
        if base in DEP_FILES or base in DEP_LOCKS:
            flag("dependency_change", f, 0, "файл зависимостей изменён", "LOW")
    for manifest, lock in DEP_FILES.items():
        lock_changed = any(Path(f).name == lock for f in changed_files)
        man_changed = any(Path(f).name == manifest for f in changed_files)
        if lock_changed and not man_changed:
            flag("lock_without_manifest", lock, 0, f"{lock} изменён без {manifest}: ручная правка или обновление без решения", "MEDIUM")
    # исключения репозитория
    today = date.today().isoformat()
    kept = []
    for o in out:
        skip = False
        for sub, kind, reason, until in load_exceptions(cfg):
            if (sub == "*" or sub in o["file"]) and (kind in ("*", o["kind"])):
                if until >= today:
                    skip = True
                else:
                    kept.append({"file": o["file"], "line": 0, "kind": "expired_exception", "sev": "HIGH", "text": f"исключение просрочено ({until}): {reason}"[:120]})
                break
        if not skip:
            kept.append(o)
    print(json.dumps(kept, ensure_ascii=False, indent=1))
    if "--strict" in args and any(o["sev"] == "HIGH" for o in kept):
        return 1
    return 0


def split_blocks(path: Path):
    blocks, cur, name = {}, [], None
    for line in path.read_text(errors="ignore").splitlines():
        if line.startswith("diff --git"):
            if name:
                blocks[name] = cur
            m = re.match(r"diff --git a/(\S+) b/(\S+)", line)
            name, cur = (m.group(2) if m else line), [line]
        elif name:
            if not line.startswith("index "):
                cur.append(line)
    if name:
        blocks[name] = cur
    return blocks


def added_by_file(path: Path):
    """{файл: [(номер строки, нормализованный текст)]} добавленных строк."""
    out, cur, new_line = {}, None, 0
    for line in path.read_text(errors="ignore").splitlines():
        if line.startswith("+++ b/"):
            cur = line[6:]
        elif line.startswith("@@"):
            m = re.search(r"\+(\d+)", line)
            new_line = int(m.group(1)) if m else 0
        elif cur and line.startswith("+") and not line.startswith("+++"):
            out.setdefault(cur, []).append((new_line, norm(line[1:])))
            new_line += 1
        elif cur and not line.startswith(("-", "\\")):
            new_line += 1
    return out


TRIVIAL_WORDS = {"return", "else", "break", "continue", "end", "fi", "done", "try", "finally", "do", "then", "endif", "endfor", "endforeach", "endwhile", "endswitch", "esac"}


def is_trivial(t: str) -> bool:
    """Служебная строка: короче 4 символов, только скобки и знаки, либо ключевое слово без операндов (return;, else, } else {)."""
    t = norm(t)
    core = t.strip(" \t{}()[];:,").lower()
    return len(t) < 4 or not re.search(r"\w", t) or core in TRIVIAL_WORDS


def cmd_delta(args):
    from collections import Counter
    prev, cur = split_blocks(Path(args[0])), split_blocks(Path(args[1]))
    changed = [f for f, b in cur.items() if prev.get(f) != b]
    unchanged = [f for f in cur if f not in changed]
    Path(args[2]).write_text("\n".join("\n".join(cur[f]) for f in changed) + ("\n" if changed else ""), encoding="utf-8")
    # строки, внесённые исправлением: добавленные в cur, которых (с учётом кратности) не было среди добавленных в prev
    prev_add, cur_add = added_by_file(Path(args[0])), added_by_file(Path(args[1]))
    fix_lines = {}
    for f in changed:
        pool = Counter(t for _, t in prev_add.get(f, []) if not is_trivial(t))
        for n, t in cur_add.get(f, []):
            if not t or is_trivial(t):
                continue
            if pool[t] > 0:
                pool[t] -= 1
            else:
                fix_lines.setdefault(f, []).append(n)
    if len(args) > 3:
        Path(args[3]).write_text(json.dumps(fix_lines, ensure_ascii=False), encoding="utf-8")
    print(json.dumps({"changed": changed, "unchanged": unchanged,
                      "fix_lines": {f: len(v) for f, v in fix_lines.items()}}, ensure_ascii=False, indent=1))
    return 0


def main():
    cmds = {"tier": cmd_tier, "verify": cmd_verify, "clean-dashes": cmd_clean, "leftovers": cmd_leftovers, "guard": cmd_guard, "delta": cmd_delta,
            "ledger-add": cmd_ledger_add, "ledger-set": cmd_ledger_set, "ledger-check": cmd_ledger_check, "converge": cmd_converge,
            "filter-paths": cmd_filter_paths, "noise": cmd_noise}
    if len(sys.argv) < 3 or sys.argv[1] not in cmds:
        print(__doc__)
        return 64
    return cmds[sys.argv[1]](sys.argv[2:])


if __name__ == "__main__":
    sys.exit(main())
