#!/usr/bin/env python3
"""Автопрохождение гейтов /z-flow (режим auto:safe). Решение принимает код по проверяемым условиям, не агент "по ощущению".

autogate.py enable <task_dir> "<дословная реплика пользователя с ключом auto:safe>"
    записывает разрешение пользователя (`<task_dir>/auto.md`); без ключа `auto:safe` в реплике отказ.
autogate.py check  <task_dir> <plan|review|external> [ключи]
    AUTO_OK (код 0) или MANUAL: причины (код 1). Результат дописывается в `<task_dir>/autogate.md`.
    plan (гейты 1 и 2 вместе): --files N --risk-high N --open-questions N --reviewer-blocking N --skeptic-open N
        --breaker-open N --plan <plan.md> --testplan <testplan.md> [--type bug|feature|refactor|test]
    review (гейт 4): --confirmed N --disputed N --out-of-scope N [--iterations N]
    external (гейт 7): --contradicts-tz N
    общие: --scope-ratio X (фактический объём к плановому; больше 1.5 = ручной режим)
    Все числа обязательны: не переданное число = MANUAL (агент не может "не заметить" условие).
autogate.py report <task_dir>   журнал автопрохождений (для итога)

Конфиг репозитория (`.docs/flow-config.md`): `auto_max_files` (по умолчанию 5), `auto_never` (через запятую, подстроки без
учёта регистра, добавляются к стандартным: миграции, аутентификация, платежи, секреты, прод).
Всегда вручную: типы removal, extraction, program; запись в monday, git, серверы, go/no-go (этого скрипт не разрешает никогда).
"""
import re
import subprocess
import sys
from datetime import datetime
from pathlib import Path

NEVER_DEFAULT = [r"миграц", r"\bmigrations?\b", r"alter table", r"drop table", r"\bauth", r"аутентиф", r"авториз", r"\bpayments?\b",
                 r"платеж", r"платёж", r"billing", r"\.env\b", r"\bsecrets?\b", r"парол", r"\bpassword", r"\bprod(?:uction)?\b", r"прод(?:акш)"]
CONFIG_WORDS = r"настройк|\bпорог|\bфлаг|feature.?flag|threshold|конфигурируем"
MANUAL_TYPES = {"removal", "extraction", "program"}
NUMS = {"plan": ["files", "risk-high", "open-questions", "reviewer-blocking", "skeptic-open", "breaker-open"],
        "review": ["confirmed", "disputed", "out-of-scope"], "external": ["contradicts-tz"]}


def opt(args, name, default=None):
    return args[args.index(f"--{name}") + 1] if f"--{name}" in args else default


def config():
    p = Path(".docs/flow-config.md")
    out = {}
    if p.exists():
        for m in re.finditer(r"(?m)^(auto_max_files|auto_never):\s*(.+)$", p.read_text(encoding="utf-8")):
            out[m.group(1)] = m.group(2).strip()
    return out


def log(task_dir: Path, gate: str, result: str, detail: str):
    f = task_dir / "autogate.md"
    if not f.exists():
        f.write_text("# Автопрохождение гейтов (auto:safe)\n| время | гейт | результат | условия |\n|---|---|---|---|\n", encoding="utf-8")
    with f.open("a", encoding="utf-8") as fh:
        fh.write(f"| {datetime.now():%Y-%m-%d %H:%M} | {gate} | {result} | {detail} |\n")


def cmd_enable(a):
    task_dir, quote = Path(a[0]), a[1] if len(a) > 1 else ""
    if not re.search(r"auto:\s*safe", quote, re.I):
        print("MANUAL: в реплике пользователя нет ключа auto:safe; разрешение не записано")
        return 1
    (task_dir / "auto.md").write_text(f"# Разрешение пользователя на auto:safe\nдата: {datetime.now():%Y-%m-%d %H:%M}\nреплика (дословно): {quote}\n", encoding="utf-8")
    print("auto:safe разрешён пользователем, записано в auto.md")
    return 0


def check_plan(a, cfg, reasons):
    limit = int(cfg.get("auto_max_files", 5))
    files = int(opt(a, "files"))
    if files > limit:
        reasons.append(f"затронуто файлов {files} > {limit}")
    for k, label in (("risk-high", "требования с risk=high"), ("open-questions", "открытые вопросы"), ("reviewer-blocking", "блокирующие возражения ревьюера плана"),
                     ("skeptic-open", "незакрытые возражения скептика"), ("breaker-open", "незакрытые возражения опровергателя тест-плана")):
        if int(opt(a, k)) != 0:
            reasons.append(f"{label}: {opt(a, k)}")
    plan, tp = opt(a, "plan"), opt(a, "testplan")
    if not plan or not tp or not Path(plan).exists() or not Path(tp).exists():
        reasons.append("не переданы или не найдены --plan/--testplan")
        return
    r = subprocess.run([sys.executable, str(Path(__file__).with_name("testplan_check.py")), tp], capture_output=True, text=True)
    if r.returncode != 0:
        reasons.append("testplan_check.py: " + (r.stdout.strip().splitlines() or ["ошибка"])[0][:120])
    text = Path(plan).read_text(encoding="utf-8") + "\n" + Path(tp).read_text(encoding="utf-8")
    never = NEVER_DEFAULT + [re.escape(x.strip().lower()) for x in cfg.get("auto_never", "").split(",") if x.strip()]
    hits = sorted({m.group(0).lower() for p in never for m in re.finditer(p, text, re.I)})
    if hits:
        reasons.append("зона повышенного риска (auto_never): " + ", ".join(hits[:6]))
    if re.search(CONFIG_WORDS, text, re.I):
        reasons.append("в плане упомянуты настройка, порог или флаг: проверь, вводит ли план новое значение (это блокирующий вопрос гейта 1)")


def main():
    a = sys.argv[1:]
    if len(a) < 2 or a[0] not in ("enable", "check", "report"):
        print(__doc__)
        return 64
    task_dir = Path(a[1])
    if a[0] == "enable":
        return cmd_enable(a[1:])
    if a[0] == "report":
        f = task_dir / "autogate.md"
        print(f.read_text(encoding="utf-8") if f.exists() else "автопрохождений не было")
        return 0
    gate = a[2] if len(a) > 2 else ""
    if gate not in NUMS:
        print("гейт: plan|review|external")
        return 64
    reasons = []
    if not (task_dir / "auto.md").exists():
        reasons.append("нет разрешения пользователя (auto.md)")
    if opt(a, "type") in MANUAL_TYPES:
        reasons.append(f"тип {opt(a, 'type')} всегда проходит гейты вручную")
    missing = [k for k in NUMS[gate] if opt(a, k) is None or not re.fullmatch(r"\d+", opt(a, k))]
    if missing:
        reasons.append("не переданы числа: " + ", ".join("--" + m for m in missing))
    ratio = opt(a, "scope-ratio")
    if ratio is None:
        reasons.append("не передан --scope-ratio")
    elif float(ratio) > 1.5:
        reasons.append(f"объём вырос в {ratio} раза")
    if opt(a, "iterations") and int(opt(a, "iterations")) >= 2:
        reasons.append("две неудачные итерации")
    if not missing:
        cfg = config()
        if gate == "plan":
            check_plan(a, cfg, reasons)
        elif gate == "review":
            if int(opt(a, "disputed")) or int(opt(a, "out-of-scope")):
                reasons.append(f"спорные находки {opt(a, 'disputed')}, правки вне задачи {opt(a, 'out-of-scope')}")
        elif int(opt(a, "contradicts-tz")):
            reasons.append(f"находки, противоречащие ТЗ: {opt(a, 'contradicts-tz')}")
    detail = " ".join(f"{k}={opt(a, k)}" for k in NUMS[gate] + ["scope-ratio"] if opt(a, k) is not None)
    if reasons:
        log(task_dir, gate, "MANUAL", "; ".join(reasons))
        print("MANUAL: " + "; ".join(reasons))
        return 1
    log(task_dir, gate, "AUTO_OK", detail)
    print("AUTO_OK: " + detail)
    return 0


if __name__ == "__main__":
    sys.exit(main())
