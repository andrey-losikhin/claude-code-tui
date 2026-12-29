#!/usr/bin/env python3
"""Детекторы классов дефектов, которые ревью чаще всего пропускало (по внешнему ревью Codex): гонки, пропущенные варианты,
эффекты после коммита, контракты помощников, пары писатель-читатель; поиск всех мест записи сущности; безопасный SQL для проверки подозрений.
Только чтение, только stdlib. Находки детекторов - КАНДИДАТЫ для агентов (F и G), а не находки: агент обязан открыть код и подтвердить.

detect_tools.py detect <diff.patch> [--rev working|<git rev>]
    JSON: race_candidates (чтение состояния, затем запись без транзакции/блокировки в одной функции), sibling_variants (константы одного семейства
    рядом с использованной в изменённых строках), effects_after_commit (внешние эффекты после commit в той же функции),
    helper_calls (вызовы lock/guard/transaction/validate/check с местом определения), config_occurrences (все чтения и записи ключей настроек и конфигурации)
detect_tools.py writers <термин> [<термин>...] [--rev working|<git rev>]
    все места создания и записи сущности или поля: new X, X::create, 'поле' =>, ->поле =, INSERT INTO таблица; по файлам с типом (код/тест)
detect_tools.py safe-sql "<sql>"
    проверка, что запрос только читающий (одно выражение SELECT/WITH/EXPLAIN/SHOW, без FOR UPDATE, INTO OUTFILE, SLEEP и DML/DDL); код возврата 0 - можно
detect_tools.py run-sql "<sql>" [--config .docs/flow-config.md]
    выполняет читающий запрос командой `db_cmd:` из конфига репозитория (шаблон с {sql}), только после safe-sql; лимит времени 60 с, вывод до 200 строк
"""
import json
import re
import shlex
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from impact_tools import CODE_EXT, GITGREP, GREP_EXCLUDE, NON_PROD, parse_symbols, path_kind, sh  # noqa: E402
from review_tools import walk_diff  # noqa: E402

DEF_FUNC = re.compile(r"\b(?:function|def|func)\s+&?(\w+)\s*\(")
READ_RE = re.compile(r"findOne|->find\(|->one\(|->all\(|->exists\(|->refresh\(|->scalar\(|->column\(|\bselect\b", re.I)
STATE_RE = re.compile(r"status|state|is_\w+|\bflag\b", re.I)
WRITE_RE = re.compile(r"->save\(|->update\(|->updateAttributes|->delete\(|->reject\(|->insert\(|updateAll\(|deleteAll\(|\bUPDATE\b\s+\w+\s+SET")
ATOMIC_RE = re.compile(r"beginTransaction|->transaction\(|FOR UPDATE|forUpdate|GET_LOCK|->lock\(|[Mm]utex|\block\(")
COMMIT_RE = re.compile(r"->commit\(")
EFFECT_RE = re.compile(r"(?i)\b(send|notify|slack|sms|mail|cancel|http|curl|post|publish|dispatch|webhook)\w*\s*\(")
HELPER_RE = re.compile(r"\b([A-Za-z_]*(?:[Mm]utex|[Ll]ock|[Gg]uard|[Tt]ransaction|[Vv]alidat\w*|[Cc]heck\w*|[Ee]nsure\w*))\s*\(")
HELPER_STOP = {"check", "validate", "lock", "transaction", "beginTransaction", "commit", "rollBack"}
SEMANTIC_PREFIXES = {"STATUS", "STATE", "TYPE", "KIND", "MODE", "HANDLER", "REASON", "PIPELINE", "PHASE", "STAGE", "CHANNEL", "PROVIDER", "METHOD", "SOURCE", "ACTION", "EVENT", "TRIGGER", "RESULT", "VARIANT", "CATEGORY", "LEVEL"}
CONST_RE = re.compile(r"(\b[A-Z][A-Za-z0-9_\\]*|self|static)::([A-Z][A-Z0-9]*(?:_[A-Z0-9]+)+)\b(?!\s*\()")
SETTING_RE = re.compile(r"\b\w*[Ss]etting\w*\(\s*['\"]([\w.\-]+)['\"]")
PARAMS_RE = re.compile(r"params\[\s*['\"]([\w.\-]+)['\"]\s*\]|\b(?:env|getenv)\(\s*['\"](\w+)")


def read_at(rev: str, path: str):
    if rev == "working":
        try:
            return Path(path).read_text(encoding="utf-8", errors="ignore").splitlines()
        except OSError:
            return None
    rc, out = sh(["git", "show", f"{rev}:{path}"])
    return out.splitlines() if rc == 0 else None


def func_bounds(lines, idx):
    start = None
    for i in range(min(idx, len(lines) - 1), -1, -1):
        if DEF_FUNC.search(lines[i]):
            start = i
            break
    if start is None:
        return None
    if lines[start].lstrip().startswith("def "):  # python: по отступу
        base = len(lines[start]) - len(lines[start].lstrip())
        end = start + 1
        while end < len(lines) and (not lines[end].strip() or len(lines[end]) - len(lines[end].lstrip()) > base):
            end += 1
        return start, end
    depth, seen, end = 0, False, start
    for i in range(start, min(len(lines), start + 400)):
        depth += lines[i].count("{") - lines[i].count("}")
        if "{" in lines[i]:
            seen = True
        end = i + 1
        if seen and depth <= 0:
            break
    return start, end


def added_by_file(diff: Path):
    added, _, _ = walk_diff(diff)
    res = {}
    for f, ln, text in added:
        if CODE_EXT.search(f) and not NON_PROD.search(f):
            res.setdefault(f, []).append((ln, text))
    return res


def cmd_detect(args):
    rev = args[args.index("--rev") + 1] if "--rev" in args else "working"
    diff = Path(args[0])
    by_file = added_by_file(diff)
    races, effects, seen = [], [], set()
    for f, items in by_file.items():
        lines = read_at(rev, f)
        if not lines:
            continue
        for ln, _ in items:
            b = func_bounds(lines, ln - 1)
            if not b or (f, b[0]) in seen:
                continue
            seen.add((f, b[0]))
            body = lines[b[0]:b[1]]
            name = (DEF_FUNC.search(lines[b[0]]) or [None, "?"])[1]
            reads = [(b[0] + i + 1, t.strip()[:110]) for i, t in enumerate(body) if READ_RE.search(t) and STATE_RE.search("\n".join(body[max(0, i - 3):i + 4]))]
            writes = [(b[0] + i + 1, t.strip()[:110]) for i, t in enumerate(body) if WRITE_RE.search(t)]
            markers = sorted({m.group(0) for t in body for m in [ATOMIC_RE.search(t)] if m})
            if reads and writes and not markers:
                races.append({"file": f, "function": name, "start_line": b[0] + 1, "reads": [{"line": l, "text": t} for l, t in reads[:3]],
                              "writes": [{"line": l, "text": t} for l, t in writes[:3]], "markers": [], "why": "чтение состояния, затем запись без транзакции и блокировки: проверь атомарность (условный UPDATE с проверкой затронутых строк, FOR UPDATE)"})
            elif reads and writes and markers and all(re.search(r"(?i)mutex|lock", m) for m in markers):
                races.append({"file": f, "function": name, "start_line": b[0] + 1, "reads": [{"line": l, "text": t} for l, t in reads[:2]],
                              "writes": [{"line": l, "text": t} for l, t in writes[:2]], "markers": markers, "why": "защита только мьютексом или блокировкой: прочитай реализацию помощника, учитывается ли результат захвата"})
            ci = next((i for i, t in enumerate(body) if COMMIT_RE.search(t)), None)
            if ci is not None:
                after = [(b[0] + i + 1, t.strip()[:110]) for i, t in enumerate(body) if i > ci and EFFECT_RE.search(t)]
                if after:
                    effects.append({"file": f, "function": name, "commit_line": b[0] + ci + 1, "effects": [{"line": l, "text": t} for l, t in after[:4]],
                                    "why": "внешний эффект после commit: исключение здесь оставит данные изменёнными без эффекта (или наоборот)"})
    # варианты одного семейства констант (только смысловые семейства: статусы, типы, обработчики, режимы и т.п.)
    fam = {}
    for f, items in by_file.items():
        for ln, text in items:
            for m in CONST_RE.finditer(text):
                cls, const = m.group(1), m.group(2)
                family = const.split("_")[0] + "_"
                if family.split("_")[0] not in SEMANTIC_PREFIXES:
                    continue
                key = (cls if cls not in ("self", "static") else f, family)
                e = fam.setdefault(key, {"cls": cls, "file": f, "used": set(), "at": f"{f}:{ln}"})
                e["used"].add(const)
    siblings = []
    for (owner, family), e in fam.items():
        if e["cls"] in ("self", "static"):
            defs = [e["file"]]
        else:
            rc, out = sh(GITGREP + [ "-l", "-E", rf"\b(class|interface|trait)\s+{re.escape(e['cls'].split(chr(92))[-1])}\b", "--", "."] + GREP_EXCLUDE)
            defs = [x for x in out.splitlines() if not NON_PROD.search(x)][:2]
        members = sorted({c for d in defs for t in (read_at(rev, d) or []) for c in re.findall(rf"\bconst\s+({re.escape(family)}[A-Z0-9_]+)\b", t)})
        if 2 <= len(members) <= 16:
            unmentioned = [c for c in members if c not in e["used"]]
            usage = {}
            for c in unmentioned[:8]:
                rc, out = sh(GITGREP + ["-n", "-I", "-w", "-e", c, "--", "."] + GREP_EXCLUDE, timeout=30)
                sites = []
                for line in out.splitlines():
                    q = line.split(":", 2)
                    if len(q) == 3 and not NON_PROD.search(q[0]) and not re.search(r"\bconst\s", q[2]):
                        sites.append({"file": q[0], "line": int(q[1]) if q[1].isdigit() else 0, "text": q[2].strip()[:100]})
                usage[c] = {"production_references": len(sites), "sites": sites[:4]}
            siblings.append({"class": e["cls"], "family": family, "used_in_changes": sorted(e["used"]), "first_use": e["at"], "all_variants": members,
                             "not_mentioned_in_changes": unmentioned, "usage_of_unmentioned": usage,
                             "why": "изменение затрагивает часть семейства значений: проверь, что остальные варианты обработаны или осознанно исключены (пример из практики: отмена обработана для одного провайдера, а второй пропущен)"})
    # помощники защиты
    helpers, hseen = [], set()
    for f, items in by_file.items():
        for ln, text in items:
            for m in HELPER_RE.finditer(text):
                name = m.group(1)
                if name in HELPER_STOP or len(name) < 5 or name in hseen:
                    continue
                hseen.add(name)
                rc, out = sh(GITGREP + [ "-n", "-E", rf"function\s+&?{re.escape(name)}\s*\("] + ["--", "."] + GREP_EXCLUDE)
                hit = out.splitlines()[0].split(":", 2) if out.strip() else None
                helpers.append({"name": name, "called_at": f"{f}:{ln}", "defined_at": f"{hit[0]}:{hit[1]}" if hit and len(hit) >= 2 else None,
                                "why": "защита опирается на помощника: прочитай его реализацию (возвращает ли результат, учитывается ли он вызывающим)"})
    # ключи настроек и конфигурации
    keys = {}
    for f, items in by_file.items():
        for ln, text in items:
            for m in SETTING_RE.finditer(text):
                keys.setdefault(m.group(1), f)
            for m in PARAMS_RE.finditer(text):
                keys.setdefault(m.group(1) or m.group(2), f)
    occ = {}
    for key, f in list(keys.items())[:10]:
        rc, out = sh(GITGREP + [ "-n", "-I", "-F", "-e", f"'{key}'", "-e", f'"{key}"', "--", "."] + GREP_EXCLUDE, timeout=30)
        hits = []
        for line in out.splitlines()[:40]:
            p = line.split(":", 2)
            if len(p) == 3:
                hits.append({"file": p[0], "line": int(p[1]) if p[1].isdigit() else 0, "kind": path_kind(p[0]), "text": p[2].strip()[:110]})
        occ[key] = {"introduced_in": f, "occurrences": hits[:15], "total": len(hits)}
    print(json.dumps({"race_candidates": races[:12], "sibling_variants": siblings[:10], "effects_after_commit": effects[:8],
                      "helper_calls": helpers[:12], "config_occurrences": occ}, ensure_ascii=False, indent=1))
    return 0


def cmd_writers(args):
    rev = args[args.index("--rev") + 1] if "--rev" in args else "working"
    terms = [a for i, a in enumerate(args) if a != "--rev" and (i == 0 or args[i - 1] != "--rev")]
    res = {}
    for t in terms:
        et = re.escape(t)
        pats = {
            "new": rf"new\s+\\?(?:\w+\\)*{et}\b",
            "factory": rf"\b{et}::(?:create|make|build|new|from)\w*\(",
            "array_key": rf"['\"]{et}['\"]\s*=>",
            "assign": rf"->{et}\s*=[^=]",
            "sql_insert": rf"(?i)INSERT\s+(?:IGNORE\s+)?INTO\s+[`\"\[]?\{{?\{{?%?{et}\b|(?:insert|batchInsert)\(\s*['\"]\{{?\{{?%?{et}\b",
            "sql_update": rf"(?i)UPDATE\s+[`\"\[]?\{{?\{{?%?{et}\b",
            "call": rf"(?:->|::){et}\s*\(",
        }
        if t[:1].isupper():
            pats["ref"] = rf"\b{et}\b"
        found = {}
        for kind, rx in pats.items():
            cmd = GITGREP + ["-n", "-I", "-P", rx]
            if rev != "working":
                cmd.append(rev)
            cmd += ["--", "."] + GREP_EXCLUDE
            rc, out = sh(cmd, timeout=40)
            for line in out.splitlines()[:300]:
                if rev != "working" and line.startswith(rev + ":"):
                    line = line[len(rev) + 1:]
                p = line.split(":", 2)
                if len(p) == 3:
                    found.setdefault(p[0], []).append({"line": int(p[1]) if p[1].isdigit() else 0, "kind": kind, "text": p[2].strip()[:110]})
        order = {"code": 0, "config": 1, "view": 2, "doc": 3, "i18n": 4, "test": 5, "migration": 6}
        files = sorted(found, key=lambda f: (order[path_kind(f)], -len(found[f])))
        res[t] = {"files_total": len(found), "sites": [{"file": f, "path_kind": path_kind(f), "hits": found[f][:4]} for f in files[:40]]}
    print(json.dumps(res, ensure_ascii=False, indent=1))
    return 0


DANGEROUS = re.compile(r"(?i)\b(INSERT|UPDATE|DELETE|DROP|ALTER|CREATE|TRUNCATE|GRANT|REVOKE|REPLACE|CALL|SET|LOCK|UNLOCK|HANDLER|LOAD|RENAME|MERGE)\b|INTO\s+(OUTFILE|DUMPFILE)|FOR\s+UPDATE|SLEEP\s*\(|BENCHMARK\s*\(|GET_LOCK|LOAD_FILE|pg_sleep")


def check_sql(sql: str):
    s = re.sub(r"--[^\n]*|/\*.*?\*/", " ", sql, flags=re.S)
    s = re.sub(r"'(?:[^'\\]|\\.)*'|\"(?:[^\"\\]|\\.)*\"", "''", s)
    s = s.strip().rstrip(";").strip()
    if ";" in s:
        return "несколько выражений"
    if not re.match(r"(?i)^(SELECT|WITH|EXPLAIN|SHOW|DESCRIBE|DESC)\b", s):
        return "разрешены только SELECT, WITH, EXPLAIN, SHOW, DESCRIBE"
    m = DANGEROUS.search(s)
    if m:
        return f"запрещённая конструкция: {m.group(0)}"
    return None


def cmd_safe_sql(args):
    bad = check_sql(args[0])
    print("OK" if not bad else f"REJECT: {bad}")
    return 0 if not bad else 2


def cmd_run_sql(args):
    sql = args[0]
    cfg = Path(args[args.index("--config") + 1]) if "--config" in args else Path(".docs/flow-config.md")
    bad = check_sql(sql)
    if bad:
        print(f"REJECT: {bad}")
        return 2
    m = re.search(r"(?m)^db_cmd:\s*(.+)$", cfg.read_text(encoding="utf-8")) if cfg.is_file() else None
    if not m:
        print("db_cmd не задан в .docs/flow-config.md: спроси пользователя команду чтения БД стенда (шаблон с {sql}) и сохрани")
        return 3
    cmd = m.group(1).replace("{sql}", shlex.quote(sql))
    try:
        r = subprocess.run(["bash", "-c", cmd], capture_output=True, text=True, timeout=60)
    except subprocess.TimeoutExpired:
        print("TIMEOUT: запрос дольше 60 с")
        return 124
    out = "\n".join((r.stdout or "").splitlines()[:200])
    print(out if r.returncode == 0 else f"ОШИБКА ({r.returncode}): " + (r.stderr or "").strip()[:400])
    return r.returncode


def main():
    cmds = {"detect": cmd_detect, "writers": cmd_writers, "safe-sql": cmd_safe_sql, "run-sql": cmd_run_sql}
    if len(sys.argv) < 3 or sys.argv[1] not in cmds:
        print(__doc__)
        return 64
    return cmds[sys.argv[1]](sys.argv[2:])


if __name__ == "__main__":
    sys.exit(main())
