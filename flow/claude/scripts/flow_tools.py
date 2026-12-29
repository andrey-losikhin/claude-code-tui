#!/usr/bin/env python3
"""Детерминированные помощники для /z-flow, /z-testplan, /z-testrun. Только stdlib, значений секретов не печатает."""
import hashlib
import json
import re
import subprocess
import sys
from datetime import date
from pathlib import Path

BRANCH_RE = re.compile(r"^t\d+-[A-Za-z0-9][A-Za-z0-9._-]*$")
LOCAL_HOSTS = {"localhost", "127.0.0.1", "::1", "0.0.0.0", "host.docker.internal"}
ENV_FLAG_KEYS = ("APP_ENV", "YII_ENV", "NODE_ENV", "ENV", "RAILS_ENV", "FLASK_ENV")
EXT_NAME_RE = re.compile(
    r"(STRIPE|PAYPAL|SMTP|MAIL|SENDGRID|TWILIO|SMS|AWS|S3|SENTRY|WEBHOOK|API_KEY|SECRET|TOKEN|DSN)")
HOST_KEY_RE = re.compile(r"(DB|DATABASE|REDIS|HOST|URL|AMQP|RABBIT|KAFKA)")
SECRET_NAME_RE = re.compile(r"(PASS|PWD|SECRET|KEY|TOKEN)")


def sha(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def cmd_branch_check(args):
    ok = bool(args) and bool(BRANCH_RE.match(args[0]))
    print("OK" if ok else "BAD: ожидается t<id задачи monday>-<что делаем>")
    return 0 if ok else 1


def approvals_paths(task_dir: Path):
    """Единое место утверждений: .docs/approvals/<имя>.json (имя = имя папки задачи), копии версий в .docs/approvals/<имя>/<метка>/.
    Старые файлы <task_dir>/approvals.json читаются как запасной вариант (если метки нет в едином файле)."""
    name = task_dir.name
    root = task_dir.parent.parent  # .docs
    return root / "approvals" / f"{name}.json", root / "approvals" / name, task_dir / "approvals.json"


def load_json(path: Path):
    return json.loads(path.read_text()) if path.exists() else {}


def cmd_approve(args):
    auto = "--auto" in args  # approve <dir> <метка> <файлы...> [--auto]: гейт пройден автоматически по разрешению пользователя (autogate.py)
    args = [x for x in args if x != "--auto"]
    task_dir, label, files = Path(args[0]), args[1], [Path(f) for f in args[2:]]
    store, snap_root, _legacy = approvals_paths(task_dir)
    store.parent.mkdir(parents=True, exist_ok=True)
    data = load_json(store)
    data[label] = {"date": date.today().isoformat(), "files": {str(f): sha(f) for f in files}}
    if auto:
        if not (task_dir / "auto.md").exists():
            print("отказ: --auto без разрешения пользователя (auto.md, autogate.py enable)")
            return 1
        data[label]["by"] = "auto:safe"
    store.write_text(json.dumps(data, ensure_ascii=False, indent=1))
    snap = snap_root / label  # копии утверждённых версий: нужны, чтобы показать дифф при последующих правках
    snap.mkdir(parents=True, exist_ok=True)
    for f in files:
        (snap / f.name).write_text(f.read_text(encoding="utf-8"), encoding="utf-8")
    print(f"approved {label}: {len(files)} file(s) -> {store}")
    return 0


def cmd_verify(args):
    task_dir, label = Path(args[0]), args[1]
    store, snap_root, legacy = approvals_paths(task_dir)
    rec = load_json(store).get(label) or load_json(legacy).get(label)
    if rec is None:
        print(f"NOT_APPROVED:{label}")
        return 1
    bad = []
    for f, h in rec["files"].items():
        p = Path(f)
        if not p.exists() or sha(p) != h:
            bad.append(f)
    if bad:
        print("CHANGED_AFTER_APPROVAL:" + ",".join(bad))
        import difflib
        for f in bad:
            old = snap_root / label / Path(f).name
            if old.exists() and Path(f).exists():
                diff = list(difflib.unified_diff(old.read_text(encoding="utf-8").splitlines(),
                                                 Path(f).read_text(encoding="utf-8").splitlines(),
                                                 "утверждено", "сейчас", lineterm="", n=1))
                print(f"--- дифф {f} (первые 80 строк из {len(diff)}) ---")
                print("\n".join(diff[:80]))
            else:
                print(f"(нет копии утверждённой версии для {f}: дифф недоступен, он появится после следующего approve)")
        return 1
    print("OK")
    return 0


def parse_env(path: Path):
    out = {}
    for line in path.read_text(errors="ignore").splitlines():
        m = re.match(r"^([A-Z][A-Z0-9_]*)=(.*)$", line.strip())
        if m:
            out[m.group(1)] = m.group(2).strip().strip("'\"")
    return out


def host_of(value: str):
    m = re.search(r"@([^:/@?#]+)", value) or re.match(r"^[a-zA-Z][a-zA-Z0-9+.-]*://([^:/@?#]+)", value)
    host = m.group(1) if m else re.split(r"[:/#?]", value)[0]
    return host


def is_local(host: str) -> bool:
    return host in LOCAL_HOSTS or host.startswith("127.") or "." not in host or host.endswith((".local", ".test", ".localhost"))


def cmd_env_check(args):
    files = [Path(p) for p in (args or sorted(str(p) for p in Path(".").glob(".env*")))]
    problems, ext_names = [], set()
    for f in files:
        if not f.is_file():
            continue
        for k, v in parse_env(f).items():
            if k in ENV_FLAG_KEYS:
                print(f"{f.name} {k}={v}")
                if v.lower() in {"prod", "production", "stage", "staging"}:
                    problems.append(f"{k}={v}")
            if HOST_KEY_RE.search(k) and not SECRET_NAME_RE.search(k) and v:
                h = host_of(v)
                verdict = "local" if is_local(h) else "NON-LOCAL"
                print(f"{f.name} {k} host={h} {verdict}")
                if verdict != "local":
                    problems.append(f"{k} host={h}")
            if EXT_NAME_RE.search(k):
                ext_names.add(k)
    print("external-service names (проверь моки): " + (", ".join(sorted(ext_names)) or "нет"))
    if problems:
        print("STOP: " + "; ".join(problems))
        return 2
    print("OK")
    return 0


def cmd_state(args):
    """state <task_dir> <этап> <статус> [артефакт] [гейт]   - обновляет строку таблицы этапов в flow-state.md
    state <task_dir> next "<следующее действие>"        - обновляет поле "Следующее действие"
    state <task_dir> open "<открытые вопросы>"           - обновляет поле "Открытые вопросы"
    state <task_dir> rule "<что не спрашивать>"          - добавляет правило в раздел "Не спрашивать"
    state <task_dir> show                                - печатает файл"""
    task_dir = Path(args[0])
    path = task_dir / "flow-state.md"
    if not path.exists():
        print("нет flow-state.md")
        return 1
    text = path.read_text(encoding="utf-8")
    key = args[1]
    if key == "show":
        print(text)
        return 0
    if key == "rule":
        bullet = f"- {args[2]}"
        sec = "## Не спрашивать"
        if sec in text:
            new = re.sub(rf"(?m)^({re.escape(sec)}[^\n]*\n(?:- .*\n)*)", lambda m: m.group(1) + bullet + "\n", text, count=1)
        elif "## Ключевые факты" in text:
            new = text.replace("## Ключевые факты", f"{sec}\n{bullet}\n\n## Ключевые факты", 1)
        else:
            new = text.rstrip("\n") + f"\n\n{sec}\n{bullet}\n"
    elif key in ("next", "open"):
        label = "**Следующее действие:**" if key == "next" else "**Открытые вопросы:**"
        new, n = re.subn(rf"(?m)^{re.escape(label)}.*$", f"{label} {args[2]}", text)
        if n != 1:
            print(f"строка {label} не найдена")
            return 1
    else:
        stage, status = args[1], args[2]
        artifact = args[3] if len(args) > 3 else None
        gate = args[4] if len(args) > 4 else None
        lines, hit = text.split("\n"), False
        for i, line in enumerate(lines):
            if line.startswith("|") and line.split("|")[1].strip().startswith(stage):
                cells = [c.strip() for c in line.strip().strip("|").split("|")]
                while len(cells) < 4:
                    cells.append("")
                cells[1] = status
                if artifact is not None:
                    cells[2] = artifact
                if gate is not None:
                    cells[3] = gate
                lines[i] = "| " + " | ".join(cells) + " |"
                hit = True
                break
        if not hit:
            print(f"этап '{stage}' не найден в таблице")
            return 1
        new = "\n".join(lines)
    new = re.sub(r"(\*\*Обновлено:\*\*) [0-9-]+", rf"\1 {date.today().isoformat()}", new)
    path.write_text(new, encoding="utf-8")
    print("state updated")
    return 0


def md_section(text: str, title: str) -> str:
    m = re.search(rf"(?ms)^## {re.escape(title)}[^\n]*\n(.*?)(?=^## |\Z)", text)
    return m.group(1).strip() if m else ""


HANDOFF_INSTRUCTIONS = """Ты независимый ревьюер. Ты НЕ участвовал в разработке и не видел её обсуждений. Все заявления автора ниже (что сделано, как проверено) - это гипотезы: проверяй их по коду и командами, а не принимай на веру.

Как ревьюить:
1. Определи изменения сам: `git diff $(git merge-base {base} HEAD)` (закоммиченные и незакоммиченные изменения отслеживаемых файлов относительно базы) плюс неотслеживаемые файлы (`git ls-files -o --exclude-standard`); читай изменённый код и связанный (вызывающие места, интерфейсы, тесты).
2. Сверь реализацию с ТЗ построчно: каждое требование ТЗ - реализовано ли, где (`file:line`), чем подтверждено. Требования без реализации и реализация без требования - находки.
3. Проверь заявленную тестовую проверку: достаточно ли тестов для требований ТЗ, не пропущены ли границы и негативные сценарии; при возможности запусти перечисленные тесты и сравни с заявленным результатом.
4. Применяй правила репозитория (ниже) и `AGENTS.md` репозитория; их нарушения - находки.
5. Правило истины: только факты из кода и вывода команд; ничего не выдумывай и не додумывай; нет доказательства - "не установлено". Каждая находка: `file:line`, цитата кода, сценарий (вход -> неверный результат), severity (CRITICAL/HIGH/MEDIUM/LOW), как исправить.
6. Не правь код. Ничего не коммить. Внешние сервисы не вызывай.

Формат ответа: краткий вердикт (можно ли мёржить), затем находки от критичного к менее важному, затем раздел "Сверка с ТЗ" (таблица: требование, где реализовано, подтверждено ли), затем "Что не удалось проверить"."""


def cmd_handoff(args):
    """handoff <name> [--base develop] [--with-known]  - собирает .docs/tasks/<name>/review-handoff.md для независимого ревью (например, в Codex)"""
    name = args[0]
    base = None
    if "--base" in args:
        base = args[args.index("--base") + 1]
    if base is None:  # база по умолчанию: из .docs/flow-config.md репозитория, затем origin/HEAD, затем develop
        cfg0 = Path(".docs/flow-config.md")
        if cfg0.exists():
            m0 = re.search(r"(?m)^base:\s*(\S+)", cfg0.read_text(encoding="utf-8"))
            base = m0.group(1) if m0 else None
        if base is None:
            r = subprocess.run(["git", "symbolic-ref", "--short", "refs/remotes/origin/HEAD"], capture_output=True, text=True)
            base = r.stdout.strip().replace("origin/", "") or "develop"
    with_known = "--with-known" in args
    root = Path(".docs")
    tdir = root / "tasks" / name
    parts = [f"# Независимое ревью: {name}\n"]
    parts.append("## Инструкция ревьюеру\n" + HANDOFF_INSTRUCTIONS.format(base=base) + "\n")
    tz = (tdir / "tz.md").read_text(encoding="utf-8") if (tdir / "tz.md").exists() else "(tz.md не найден)"
    parts.append("## ТЗ (дословно из задачи)\n" + tz.strip() + "\n")
    flow = (tdir / "flow.md").read_text(encoding="utf-8") if (tdir / "flow.md").exists() else ""
    done = md_section(flow, "Что сделано")
    parts.append("## Заявление автора: что и как сделано (проверь, не принимай на веру)\n" + (done or "(раздел отсутствует)") + "\n")
    tests = md_section(flow, "Тесты")
    runs = sorted((root / "testplan" / name).glob("run-*.md")) if (root / "testplan" / name).exists() else []
    run_head = ""
    if runs:
        run_head = "\n".join(runs[-1].read_text(encoding="utf-8").splitlines()[:3])
    parts.append("## Заявление автора: как тестировали\n" + (tests or "(раздел отсутствует)") + ("\n\nПоследний прогон (шапка отчёта):\n" + run_head if run_head else "") + "\n")
    tp = root / "testplan" / name / "testplan.md"
    if tp.exists():
        parts.append("## План тестирования\nФайл `" + str(tp) + "` (читай разделы \"Матрица трассируемости\" и \"Кейсы\"; проверь полноту покрытия ТЗ сам).\n")
    bl = root / "testplan" / name / "baseline.md"
    if bl.exists():
        parts.append("## Известные падения до изменений (baseline)\nФайл `" + str(bl) + "`.\n")
    cfg = root / "flow-config.md"
    rules = "\n".join(l for l in cfg.read_text(encoding="utf-8").splitlines() if re.match(r"^\s*(max_new_file_lines|doc_required|code_rules_note|review_prompts|review_high_means|review_low_cap|review_skip_paths):", l)) if cfg.exists() else ""
    if rules:
        parts.append("## Правила репозитория\n" + rules + "\nЕсли указаны `review_prompts` - прочитай эти файлы в корне репозитория и применяй как чек-лист.\n")
    if with_known:
        known = md_section(flow, "Открытые вопросы и остаточные риски")
        parts.append("## Известные автору открытые вопросы (необязательно к проверке, но подтверди или опровергни)\n" + (known or "-") + "\n")
    out = tdir / "review-handoff.md"
    out.write_text("\n".join(parts), encoding="utf-8")
    print(f"written {out} ({out.stat().st_size} bytes)")
    print(f'Codex (CLI, неинтерактивно): codex review - < {out}')
    print(f'Codex (интерактивно): codex, затем: /review Прочитай {out} и выполни независимое ревью по инструкции из файла')
    return 0


STAGES = ["plan", "testplan", "dev", "review", "tests"]
EXTRA_STAGES = ["external", "ship", "security"]
METRIC_HEADER = ("| name | дата | mode | вопросов | гейтов | гейтов с изменениями | итер.ревью | итер.тестов | возвратов | "
                 "токенов (диалог+агенты) | ток. план | ток. тест-план | ток. dev | ток. ревью | ток. тесты | вердикт |")
OLD_METRIC_HEADER = METRIC_HEADER.replace("токенов (диалог+агенты)", "токенов агентов (всего)")
# этапы task_usage.py -> колонки metrics.md
USAGE_TO_STAGE = {"tz": "plan", "plan": "plan", "testplan": "testplan", "dev": "dev", "review": "review",
                  "external": "review", "ship": "review", "security": "review", "summary": "review", "flow": "review",
                  "tests": "tests", "debug": "tests"}


def usage_sums(task_dir: Path):
    """Токены по транскриптам (task_usage.py): вход + запись в кеш + выход, основной диалог и агенты; None если не найдено."""
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    try:
        import task_usage
        r = task_usage.collect(task_dir.name)
    except Exception as exc:  # формат транскрипта внутренний: при сбое откат на журнал tokens.jsonl
        print(f"task_usage недоступен ({exc}), токены из tokens.jsonl")
        return None, None
    if not r["sessions"]:
        return None, r
    sums = {k: 0 for k in STAGES}
    for st, s in r["stages"].items():
        for part in (s["main"], s["agents"]):
            sums[USAGE_TO_STAGE.get(st, "review")] += (part["input_tokens"] + part["cache_creation_input_tokens"]
                                                      + part["output_tokens"])
    return sums, r


def ledger_sums(task_dir: Path):
    sums = {k: 0 for k in STAGES}
    f = task_dir / "tokens.jsonl"
    if f.exists():
        for line in f.read_text(encoding="utf-8").splitlines():
            try:
                d = json.loads(line)
            except ValueError:
                continue
            st = "review" if d.get("stage") in EXTRA_STAGES else d.get("stage")  # внешнее ревью, ship и security входят в ревью
            if st in sums and d.get("tokens") is not None:
                sums[st] += int(d.get("tokens", 0))
    return sums


def ledger_unknown(task_dir: Path):
    f = task_dir / "tokens.jsonl"
    n = 0
    if f.exists():
        for line in f.read_text(encoding="utf-8").splitlines():
            try:
                d = json.loads(line)
            except ValueError:
                continue
            if d.get("tokens") is None:
                n += 1
    return n


def cmd_tokens(args):
    """tokens <task_dir> <этап: plan|testplan|dev|review|external|ship|security|tests> <число токенов агента | unknown> [метка]  - журнал токенов агентов
    Одна запись = один агент (метка: роль и что делал). Токены берутся ТОЛЬКО из уведомления агента: нет данных - `unknown` (не оценка, не 0; в zsh `?` надо брать в кавычки).
    Отрицательные числа, "корректировки" и суммы нескольких агентов в одной записи не принимаются."""
    task_dir, stage = Path(args[0]), args[1]
    raw = args[2]
    label = args[3] if len(args) > 3 else ""
    if stage not in STAGES + EXTRA_STAGES:
        print("этап должен быть: " + ", ".join(STAGES + EXTRA_STAGES))
        return 1
    if raw in ("?", "unknown", "-"):
        n = None
    else:
        try:
            n = int(raw)
        except ValueError:
            print("токены: целое число или unknown (нет данных)")
            return 1
        if n < 0:
            print("отрицательные токены не принимаются: пиши факт агента, исправления делай новой записью только если прошлая была ошибочной (удали строку из tokens.jsonl)")
            return 1
    if not label.strip():
        print("метка обязательна: роль агента и что делал (одна запись на агента)")
        return 1
    if re.search(r"(?i)оценк|корректировк|estimate", label):
        print("оценки и корректировки запрещены: используй `unknown`, если уведомление не дало число")
        return 1
    with (task_dir / "tokens.jsonl").open("a", encoding="utf-8") as fh:
        fh.write(json.dumps({"date": date.today().isoformat(), "stage": stage, "tokens": n, "label": label}, ensure_ascii=False) + "\n")
    print(f"tokens {'?' if n is None else '+' + str(n)} ({stage}) -> {ledger_sums(task_dir)} без данных: {ledger_unknown(task_dir)}")
    return 0


def cmd_tokens_report(args):
    """tokens-report <task_dir>  - по ролям и этапам, число записей без данных, подозрительные записи"""
    task_dir = Path(args[0])
    f = task_dir / "tokens.jsonl"
    if not f.exists():
        print("нет tokens.jsonl")
        return 1
    rows = [json.loads(l) for l in f.read_text(encoding="utf-8").splitlines() if l.strip()]
    by_stage, odd = {}, []
    for d in rows:
        by_stage.setdefault(d["stage"], []).append(d)
        if d.get("tokens") is None:
            odd.append(f"нет данных: {d['stage']} / {d['label']}")
        elif d["tokens"] <= 0 or re.search(r"(?i)оценк|корректировк", d["label"]) or len(re.findall(r"\d{4,}", d["label"])) >= 2:
            odd.append(f"подозрительная запись: {d['stage']} / {d['label']} / {d['tokens']}")
    for st, items in by_stage.items():
        tot = sum(d["tokens"] for d in items if d.get("tokens"))
        print(f"{st}: {tot}")
        for d in sorted(items, key=lambda x: -(x.get('tokens') or 0)):
            print(f"   {d.get('tokens') if d.get('tokens') is not None else '?':>8}  {d['label']}")
    print(f"ВСЕГО: {sum(ledger_sums(task_dir).values())} (записей без данных: {ledger_unknown(task_dir)})")
    for o in odd:
        print("!", o)
    return 0


def cmd_metrics_add(args):
    """metrics-add <task_dir> <mode> <вопросов> <гейтов> <гейтов_с_изм> <итер.ревью> <итер.тестов> <возвратов> <вердикт> [--replace]
    --replace заменяет прошлую строку этой задачи (вызывай в самом конце, чтобы поздние круги ревью попали в итог)
    Строка фиксированного формата в .docs/tasks/metrics.md; токены из транскриптов (task_usage.py), при сбое из tokens.jsonl."""
    replace = "--replace" in args
    args = [a for a in args if a != "--replace"]
    task_dir = Path(args[0])
    mode, q, g, gc, ir, it, ret, verdict = args[1:9]
    sums, _ = usage_sums(task_dir)
    from_ledger = sums is None
    if from_ledger:
        sums = ledger_sums(task_dir)
    total = sum(sums.values())
    f = task_dir.parent / "metrics.md"
    if f.exists():
        lines0 = f.read_text(encoding="utf-8").splitlines()
        if lines0 and lines0[0].strip() == OLD_METRIC_HEADER:
            lines0[0] = METRIC_HEADER
            f.write_text("\n".join(lines0) + "\n", encoding="utf-8")
        first = f.read_text(encoding="utf-8").splitlines()[0].strip()
        if first != METRIC_HEADER:
            print("заголовок metrics.md не совпадает с форматом: приведи файл к текущему заголовку (16 колонок) и повтори")
            return 1
    else:
        f.write_text(METRIC_HEADER + "\n|" + "---|" * 16 + "\n", encoding="utf-8")
    note = "" if total else "не измерено"
    unk = ledger_unknown(task_dir) if from_ledger else 0
    total_cell = (str(total) + (f" (+{unk} без данных)" if unk else "")) if total else note
    cells = [task_dir.name, date.today().isoformat(), mode, q, g, gc, ir, it, ret, total_cell] + \
            [str(sums[k]) if total else "-" for k in STAGES] + [verdict]
    row = "| " + " | ".join(cells) + " |"
    lines = f.read_text(encoding="utf-8").splitlines()
    idx = [i for i, l in enumerate(lines) if l.startswith(f"| {task_dir.name} |")]
    if replace and idx:
        lines[idx[-1]] = row
        f.write_text("\n".join(lines) + "\n", encoding="utf-8")
    else:
        with f.open("a", encoding="utf-8") as fh:
            fh.write(row + "\n")
    print("metrics row added:", " | ".join(cells)[:160])
    return 0


def cmd_decision(args):
    """decision <task_dir> "<решение>" "<причина>" "<влияние на план и тесты>"  - журнал решений по ходу задачи (decisions.md)"""
    task_dir = Path(args[0])
    f = task_dir / "decisions.md"
    if not f.exists():
        f.write_text("# Журнал решений\n| дата | решение | причина | влияние на план и тесты |\n|---|---|---|---|\n", encoding="utf-8")
    with f.open("a", encoding="utf-8") as fh:
        fh.write(f"| {date.today().isoformat()} | {args[1]} | {args[2]} | {args[3] if len(args) > 3 else ''} |\n")
    print("decision recorded")
    return 0


def run_git(*a):
    r = subprocess.run(["git", *a], capture_output=True, text=True)
    return r.stdout.strip()


def cmd_report(args):
    """report <task_dir> [--base develop] [--dry]  - пересобирает разделы "Артефакты" и "Учёт" в flow.md из файлов и git (не вручную)"""
    task_dir = Path(args[0])
    name = task_dir.name
    root = task_dir.parent.parent
    base = args[args.index("--base") + 1] if "--base" in args else (
        (re.search(r"(?m)^base:\s*(\S+)", (root / "flow-config.md").read_text(encoding="utf-8")).group(1)
         if (root / "flow-config.md").exists() and re.search(r"(?m)^base:\s*(\S+)", (root / "flow-config.md").read_text(encoding="utf-8")) else "develop"))
    runs = sorted((root / "testplan" / name).glob("run-*.md")) if (root / "testplan" / name).exists() else []
    verdicts = []
    for r in runs:
        head = "\n".join(r.read_text(encoding="utf-8").splitlines()[:3])
        m = re.search(r"Вердикт:\*\*\s*(NOT DONE|DONE)", head)
        verdicts.append((r.name, (m.group(1).strip() if m else "?")))
    ext = sorted(task_dir.glob("external-review-*.md"))
    shots = list((root / "testplan" / name / "screens").glob("*")) if (root / "testplan" / name / "screens").exists() else []
    dec = (task_dir / "decisions.md")
    n_dec = max(0, len(dec.read_text(encoding="utf-8").splitlines()) - 3) if dec.exists() else 0
    art = ["## Артефакты", "(раздел собран скриптом `flow_tools.py report` из файлов)"]
    for label, rel in (("ТЗ", task_dir / "tz.md"), ("План", root / "plan" / name / "plan.md"), ("Тест-план", root / "testplan" / name / "testplan.md"),
                       ("Журнал решений", dec), ("Вопросы менеджеру", task_dir / "questions-for-manager.md"),
                       ("Синхронизация тест-плана", task_dir / "testplan-sync.md"), ("Пакет внешнего ревью", task_dir / "review-handoff.md")):
        if rel.exists():
            art.append(f"- {label}: `{rel}`")
    if runs:
        art.append("- Прогоны тестов: " + "; ".join(f"`{n}` ({v})" for n, v in verdicts))
    if ext:
        art.append("- Внешнее ревью (круги): " + ", ".join(f"`{e.name}`" for e in ext))
    if shots:
        art.append("- Скриншоты UI: " + ", ".join(f"`{x.name}`" for x in shots[:6]))
    sums = ledger_sums(task_dir)
    total = sum(sums.values())
    _, usage = usage_sums(task_dir)
    branch = run_git("branch", "--show-current")
    ahead = run_git("rev-list", "--count", f"{base}..HEAD")
    dirty = len([l for l in run_git("status", "--short").splitlines() if not l.startswith("??")])
    acc = ["## Учёт", "(раздел собран скриптом `flow_tools.py report`)",
           f"- Ветка `{branch}`: коммитов сверх `{base}`: {ahead}; изменённых незакоммиченных файлов: {dirty}",
           f"- Прогонов тестов: {len(runs)} (" + ", ".join(sorted({v for _, v in verdicts})) + ")" if runs else "- Прогонов тестов: 0",
           f"- Кругов внешнего ревью: {len(ext)}; решений в журнале: {n_dec}",
           ("- Токены агентов (журнал `tokens.jsonl`): всего " + str(total) + "; " + ", ".join(f"{k} {v}" for k, v in sums.items())
            if total else "- Токены агентов по журналу: нет записей")]
    if usage and usage["sessions"]:
        gr = usage["groups"]
        acc.append(f"- Активное время по транскриптам (`task_usage.py`): {usage['total_hours']} ч, диалогов {len(usage['sessions'])}; "
                   f"план {gr['plan']} ч, реализация {gr['impl']} ч, ревью/тесты/правки {gr['debug']} ч, после итога {gr.get('post', 0)} ч")
        for st, s in usage["stages"].items():
            m, a = s["main"], s["agents"]
            acc.append(f"  - {st}: {s['hours']} ч; диалог: вход {m['input_tokens'] + m['cache_creation_input_tokens']}, "
                       f"кеш {m['cache_read_input_tokens']}, выход {m['output_tokens']}; агентов {s['agents_n']}: "
                       f"вход {a['input_tokens'] + a['cache_creation_input_tokens']}, кеш {a['cache_read_input_tokens']}, выход {a['output_tokens']}")
    flow = task_dir / "flow.md"
    text = flow.read_text(encoding="utf-8") if flow.exists() else f"# Итог: {name}\n"
    for title, block in (("Артефакты", art), ("Учёт", acc)):
        pat = re.compile(rf"(?ms)^## {title}\n.*?(?=^## |\Z)")
        body = "\n".join(block) + "\n\n"
        text = pat.sub(lambda _m: body, text, count=1) if pat.search(text) else text.rstrip("\n") + "\n\n" + body
    if "--dry" in args:
        print("\n".join(art) + "\n\n" + "\n".join(acc))
        return 0
    flow.write_text(text, encoding="utf-8")
    print(f"flow.md обновлён: прогонов {len(runs)}, внешних ревью {len(ext)}, токены {total or 'не измерены'}")
    return 0


def cmd_plan_check(args):
    """plan-check <plan.md> <tz.md>  - детерминированная проверка плана: обязательные секции, кандидаты на непокрытые требования ТЗ, шаги без файлов
    Печатает JSON; needs_reviewer=true, если есть что проверять семантически (независимый ревьюер плана нужен только тогда)."""
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    from impact_tools import extract_reqs
    plan = Path(args[0]).read_text(encoding="utf-8", errors="ignore")
    low = plan.lower()
    need = {"Задача/контекст": r"^##\s+Задача", "Решение или суть": r"^##\s+(Решение|Суть)", "Что менять": r"^#{2,3}\s+Что менять", "Шаги": r"^#{2,3}\s+Шаги",
            "Что тестировать": r"^##\s+(Что тестировать|Тесты)", "Проверка": r"^##\s+Проверка"}
    missing = [k for k, rx in need.items() if not re.search(rx, plan, re.M | re.I)]
    uncovered = []
    if len(args) > 1 and Path(args[1]).is_file():
        for r in extract_reqs(args[1]):
            words = {w[:5] for w in re.findall(r"[A-Za-zА-Яа-яЁё]{5,}", r["text"].lower())}
            if words and sum(1 for w in words if w in low) / len(words) < 0.5:
                uncovered.append({"r": r["id"], "text": r["text"][:140]})
    m = re.search(r"(?ms)^#{2,3}\s+Шаги[^\n]*\n(.*?)(?=^#{2,3}\s|^---|\Z)", plan)
    vague = []
    if m:
        for line in m.group(1).splitlines():
            if re.match(r"^\s*\d+[.)]\s+", line) and not re.search(r"[\w/.-]+\.(php|js|ts|vue|py|go|sql|ya?ml|md|json|html|neon|xml)\b|`[^`]+`|[A-Za-z_]+::[A-Za-z_]+|->\w+\(", line):
                vague.append(line.strip()[:140])
    questions = len(re.findall(r"^\s*[-*\d.)]+\s+.+\?\s*$", (re.search(r"(?ms)^##\s+Вопросы[^\n]*\n(.*?)(?=^##\s|\Z)", plan) or [None, ""])[1], re.M)) if re.search(r"^##\s+Вопросы", plan, re.M) else 0
    print(json.dumps({"missing_sections": missing, "uncovered_candidates": uncovered[:15], "vague_steps": vague[:10], "open_questions": questions,
                      "needs_reviewer": bool(missing or uncovered or vague)}, ensure_ascii=False, indent=1))
    return 0


DEFECT_CLASSES = ["race", "regression_old_behavior", "incomplete_path", "sibling_variant", "depth_hierarchy", "scope_mismatch",
                  "after_commit_side_effect", "weak_test_oracle", "migration_rollback", "access_validation", "helper_contract",
                  "repo_rule", "spec_mismatch", "data_legacy", "performance", "other"]


def cmd_external_log(args):
    """external-log <task_dir> <круг> <id> <sev> <verdict> <класс> <пропущено_внутренним: yes|no|unknown> <решение: fix|skip|refuted|info> [тема]
    Одна строка в external-metrics.jsonl: по ней считается находимость внутреннего ревью по классам дефектов (`misses-report`).
    Классы: см. DEFECT_CLASSES (race, regression_old_behavior, incomplete_path, sibling_variant, depth_hierarchy, scope_mismatch,
    after_commit_side_effect, weak_test_oracle, migration_rollback, access_validation, helper_contract, repo_rule, spec_mismatch, data_legacy, performance, other)"""
    task_dir = Path(args[0])
    rnd, fid, sev, verdict, cls, missed, decision = args[1:8]
    topic = args[8] if len(args) > 8 else ""
    if cls not in DEFECT_CLASSES:
        print("класс должен быть одним из: " + ", ".join(DEFECT_CLASSES))
        return 1
    if missed not in ("yes", "no", "unknown"):
        print("пропущено_внутренним: yes|no|unknown")
        return 1
    row = {"round": int(rnd), "id": fid, "sev": sev, "verdict": verdict, "class": cls, "missed_by_internal": missed, "user_decision": decision, "topic": topic}
    with (task_dir / "external-metrics.jsonl").open("a", encoding="utf-8") as fh:
        fh.write(json.dumps(row, ensure_ascii=False) + "\n")
    print("logged:", row)
    return 0


def cmd_misses_report(args):
    """misses-report [repo_root] [--write]  - находимость внутреннего ревью по классам дефектов (по external-metrics.jsonl всех задач)"""
    root = Path(next((a for a in args if not a.startswith("--")), "."))
    rows = []
    for fp in sorted(root.glob(".docs/tasks/*/external-metrics.jsonl")):
        for line in fp.read_text(encoding="utf-8").splitlines():
            try:
                d = json.loads(line)
            except ValueError:
                continue
            d["_task"] = fp.parent.name
            rows.append(d)
    real = [d for d in rows if str(d.get("verdict", "")).startswith(("confirmed", "partially_confirmed"))]
    by = {}
    for d in real:
        c = d.get("class") or "unclassified"
        e = by.setdefault(c, {"n": 0, "high": 0, "missed": 0, "unknown": 0, "tasks": set()})
        e["n"] += 1
        e["high"] += 1 if str(d.get("sev", "")).upper() in ("HIGH", "CRITICAL") else 0
        m = d.get("missed_by_internal", "unknown")
        e["missed"] += 1 if m == "yes" else 0
        e["unknown"] += 1 if m == "unknown" else 0
        e["tasks"].add(d["_task"][:24])
    lines = [f"Внешние находки: всего строк {len(rows)}, подтверждённых {len(real)}", "",
             "| класс | подтверждено | из них HIGH | пропущено внутренним ревью | неизвестно | задачи |", "|---|---|---|---|---|---|"]
    for c, e in sorted(by.items(), key=lambda kv: (-kv[1]["high"], -kv[1]["n"])):
        lines.append(f"| {c} | {e['n']} | {e['high']} | {e['missed']} | {e['unknown']} | {', '.join(sorted(e['tasks']))} |")
    lines += ["", "Класс с 2 и более подтверждёнными находками, пропущенными внутренним ревью, - кандидат в детектор (`detect_tools.py`) и в чек-лист агента F или G."]
    text = "\n".join(lines)
    print(text)
    if "--write" in args:
        (root / ".docs/tasks/misses.md").write_text(text + "\n", encoding="utf-8")
        print("written: .docs/tasks/misses.md")
    return 0


def cmd_external_needed(args):
    """external-needed <task_dir> [--base develop]  - нужен ли внешний круг ревью другой моделью (Codex): печатает причины.
    Рекомендует, если: уровень ревью high или радиус blast high, затронуты рисковые пути (миграции, права, деньги, очереди, крон), изменён SQL
    выборки или записи, либо в добавленных строках много денежных терминов."""
    import subprocess
    import tempfile
    task_dir = Path(args[0])
    base = args[args.index("--base") + 1] if "--base" in args else "develop"
    r = subprocess.run(["git", "diff", f"origin/{base}...HEAD"], capture_output=True, text=True)
    diff = r.stdout if r.returncode == 0 and r.stdout.strip() else subprocess.run(["git", "diff", "HEAD"], capture_output=True, text=True).stdout
    reasons = []
    with tempfile.NamedTemporaryFile("w", suffix=".patch", delete=False, encoding="utf-8") as tf:
        tf.write(diff)
        name = tf.name
    t = subprocess.run([sys.executable, str(Path(__file__).resolve().parent / "review_tools.py"), "tier", name], capture_output=True, text=True)
    try:
        info = json.loads(t.stdout)
    except ValueError:
        info = {}
    if info.get("tier") == "high":
        reasons.append("уровень ревью high (рисковые пути или большой объём)")
    if info.get("sql_files"):
        reasons.append("изменён SQL выборки или записи: " + ", ".join(info["sql_files"][:4]))
    risky = re.compile(r"(migrat|auth|payment|billing|money|balance|refund|secret|permission|policy|cron|queue|rabbit|kafka)", re.I)
    files = re.findall(r"^\+\+\+ b/(.+)$", diff, re.M)
    hits = sorted({x for x in files if risky.search(x)})
    if hits:
        reasons.append("рисковые пути: " + ", ".join(hits[:5]))
    money = len(re.findall(r"(?im)^\+.*\b(price|amount|payment|balance|refund|invoice|prepay|commission|sum)\w*", diff))
    if money >= 5:
        reasons.append(f"в добавленных строках много денежных терминов ({money})")
    reports = sorted(Path(".docs/review").glob(f"*{task_dir.name.split('-')[0]}*/review-*.md"), key=lambda p: p.stat().st_mtime)
    if reports:
        head = reports[-1].read_text(encoding="utf-8", errors="ignore")[:1200]
        if re.search(r"blast\)?:?\*?\*?\s*high", head, re.I):
            reasons.append("радиус поражения blast high по последнему отчёту ревью")
    print(json.dumps({"recommended": bool(reasons), "reasons": reasons,
                      "handoff": f"python3 ~/.claude/scripts/flow_tools.py handoff {task_dir.name} --base {base}",
                      "note": "внешний круг запускает пользователь сам (код уходит во внешний сервис только по его решению)"}, ensure_ascii=False, indent=1))
    return 0

STATE_LIMIT_TOK = 2500
READ_FILES = ("flow-state.md", "flow.md", "decisions.md")


def est_tokens(text: str) -> int:
    return len(text) // 3


def cmd_budget(args):
    """budget <task_dir> - оценка токенов документов, которые читаются при продолжении."""
    task_dir = Path(args[0])
    verdict = "OK"
    for name in READ_FILES:
        f = task_dir / name
        if not f.exists():
            continue
        tok = est_tokens(f.read_text(encoding="utf-8"))
        mode = "читать целиком" if name == "flow-state.md" else "только нужный раздел (grep)"
        print(f"{name}: ~{tok} tok ({mode})")
        if name == "flow-state.md" and tok > STATE_LIMIT_TOK:
            verdict = "COMPACT"
    print(f"verdict: {verdict}" + (f" (flow-state.md > {STATE_LIMIT_TOK} tok: сожми по state-template.md)" if verdict != "OK" else ""))
    return 0


def cmd_resume(args):
    """resume <task_dir> - всё для продолжения флоу одним вызовом: budget, flow-state.md, хеши утверждений,
    незавершённое ревью, первый незавершённый этап и его файл, ветка и git status."""
    import subprocess
    task_dir = Path(args[0])
    name = task_dir.name
    state = task_dir / "flow-state.md"
    if not state.exists():
        print("нет flow-state.md")
        return 1
    text = state.read_text(encoding="utf-8")
    tok = est_tokens(text)
    print(f"== budget: flow-state.md ~{tok} tok" + (" COMPACT (сожми по state-template.md)" if tok > STATE_LIMIT_TOK else " OK"))
    print("== flow-state.md\n" + text.rstrip())
    print("== утверждения")
    for label in ("plan", "testplan"):
        store, _, legacy = approvals_paths(task_dir)
        if (load_json(store).get(label) or load_json(legacy).get(label)) is None:
            print(f"{label}: нет хеша")
            continue
        cmd_verify([str(task_dir), label])
    docs = task_dir.parent.parent
    rv = docs / "review" / name
    if rv.is_dir():
        for h in sorted(rv.glob("**/handoff.md")):
            if not list(h.parent.glob("review-*.md")):
                print(f"== незавершённое ревью: {h}")
    nxt = None
    for line in text.split("\n"):
        if line.startswith("|") and not line.startswith("|---"):
            cells = [c.strip() for c in line.strip().strip("|").split("|")]
            m = re.match(r"(\d+)(?:\.\d+)?\s", cells[0] + " ")
            if not m or "по запросу" in cells[0]:
                continue
            st = cells[1].lower() if len(cells) > 1 else ""
            if not st or re.search(r"в работе|ожида|ждёт|ждет|not done|не начат", st):
                nxt = (cells[0], m.group(1))
                break
    if nxt:
        print(f"== следующий этап: {nxt[0]} -> прочитай ~/.claude/skills-ref/z-flow/stage-{nxt[1]}.md")
    else:
        print("== все обязательные этапы пройдены")
    for cmd in (["git", "branch", "--show-current"], ["git", "status", "--short"]):
        r = subprocess.run(cmd, capture_output=True, text=True)
        out = r.stdout.strip().split("\n")
        print(f"== {' '.join(cmd[1:])}: " + ("; ".join(out[:15]) or "чисто") + (f" (+{len(out) - 15})" if len(out) > 15 else ""))
    return 0


def cmd_tp(args):
    """tp <testplan.md> index                  - шапка, разделы с номерами строк и заголовки кейсов (без тела)
    tp <testplan.md> section "<заголовок>"     - один раздел ## целиком
    tp <testplan.md> cases <фильтр>            - кейсы ### TC по фильтру: TC1,TC4 | P0 | group:g1 | new | ui (через запятую = ИЛИ)"""
    path, mode = Path(args[0]), args[1]
    lines = path.read_text(encoding="utf-8").split("\n")
    if mode == "index":
        print("\n".join(lines[:3]))
        heads = [(i, l) for i, l in enumerate(lines) if l.startswith("## ")]
        for k, (i, l) in enumerate(heads):
            end = heads[k + 1][0] if k + 1 < len(heads) else len(lines)
            print(f"{i + 1}-{end}: {l}")
        for i, l in enumerate(lines):
            if l.startswith("### TC"):
                print(f"{i + 1}: {l}")
        return 0
    if mode == "section":
        out = md_section("\n".join(lines), args[2])
        print(out or f"раздел '{args[2]}' не найден")
        return 0 if out else 1
    if mode == "cases":
        want = [w.strip() for w in args[2].split(",") if w.strip()]
        start = None
        blocks = []
        for i, l in enumerate(lines + ["## end"]):
            if l.startswith("### ") or l.startswith("## "):
                if start is not None:
                    blocks.append(lines[start:i])
                start = i if l.startswith("### TC") else None
        hit = 0
        for b in blocks:
            tokens = [t.strip() for t in b[0][4:].split("|")]
            if any(w == tokens[0] or w in tokens for w in want):
                print("\n".join(b).rstrip())
                hit += 1
        print(f"== кейсов: {hit}")
        return 0 if hit else 1
    print("tp: index | section | cases")
    return 64


def cmd_archive_state(args):
    """archive-state <task_dir> - дописывает текущий flow-state.md в history.md перед сжатием."""
    from datetime import datetime
    task_dir = Path(args[0])
    src, hist = task_dir / "flow-state.md", task_dir / "history.md"
    if not src.exists():
        print("нет flow-state.md")
        return 1
    head = "" if hist.exists() else "# История задачи (полный журнал; при продолжении не читать целиком, только grep)\n"
    stamp = datetime.now().strftime("%Y-%m-%d %H:%M")
    with hist.open("a", encoding="utf-8") as out:
        out.write(f"{head}\n## Архив flow-state.md {stamp}\n\n{src.read_text(encoding='utf-8').rstrip()}\n")
    print(f"archived: {hist} (~{est_tokens(src.read_text(encoding='utf-8'))} tok). Теперь перепиши flow-state.md по state-template.md и проверь budget")
    return 0


def main():
    if len(sys.argv) < 2 or sys.argv[1] not in ("branch-check", "approve", "verify", "env-check", "state", "handoff", "tokens", "tokens-report", "metrics-add", "decision", "report", "plan-check", "external-log", "misses-report", "external-needed", "budget", "archive-state", "resume", "tp"):
        print("usage: flow_tools.py branch-check <name> | approve <task_dir> <label> <files...> | verify <task_dir> <label> | env-check [env files] | state <task_dir> <этап|next|open|show> ... | handoff <name> [--base develop] [--with-known] | tokens <task_dir> <этап> <n> | metrics-add <task_dir> ... | decision <task_dir> ... | report <task_dir> [--dry] | budget <task_dir> | archive-state <task_dir> | resume <task_dir> | tp <testplan.md> index|section|cases")
        return 64
    return {"branch-check": cmd_branch_check, "approve": cmd_approve, "verify": cmd_verify,
            "env-check": cmd_env_check, "state": cmd_state, "handoff": cmd_handoff, "tokens": cmd_tokens, "tokens-report": cmd_tokens_report, "plan-check": cmd_plan_check, "external-log": cmd_external_log, "misses-report": cmd_misses_report, "external-needed": cmd_external_needed, "metrics-add": cmd_metrics_add, "decision": cmd_decision, "report": cmd_report, "budget": cmd_budget, "archive-state": cmd_archive_state, "resume": cmd_resume, "tp": cmd_tp}[sys.argv[1]](sys.argv[2:])


if __name__ == "__main__":
    sys.exit(main())
