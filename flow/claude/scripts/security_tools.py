#!/usr/bin/env python3
"""Детерминированные помощники /z-security: проверка готовности и безопасности запуска Strix, снимок кода, сборка команды.

security_tools.py preflight <target> [<target>...] [--config .docs/flow-config.md]   готов ли запуск; нелокальный URL и отсутствие Docker/Strix/ключей = NOT_READY
security_tools.py snapshot <src_dir> <dest_dir>                        копия кода без .git, зависимостей, .env и ключей (Strix монтирует каталог с правом записи)
security_tools.py cmd --target <t> [--target <t2>] --mode quick|standard|deep --budget <usd> --turns <n> --out <dir> [--instruction-file <f>] [--fail-on <sev>]
                                                                        печатает точную команду для показа пользователю (с STRIX_TELEMETRY=0); сама ничего не запускает

Значения ключей (STRIX_LLM, LLM_API_KEY, LLM_API_BASE) не читаются и не печатаются: только факт "задана/не задана".
Цель-URL допускается только локальная (та же проверка, что в stand_tools.py); всё остальное - отказ.
"""
import os
import re
import shlex
import shutil
import subprocess
import sys
from pathlib import Path
from urllib.parse import urlparse

sys.path.insert(0, str(Path(__file__).resolve().parent))
from stand_tools import is_local, read_stand  # noqa: E402

ENV_REQUIRED = ("STRIX_LLM", "LLM_API_KEY")
SNAPSHOT_IGNORE = (".git", "node_modules", "vendor", ".docs", "graphify-out", "strix_runs", ".env", ".env.*", "*.pem", "*.key",
                   "*.p12", "*.pfx", "id_rsa*", "*.sql", "*.dump", "*.sqlite*")
MODES = ("quick", "standard", "deep")
SEVERITIES = ("critical", "high", "medium", "low", "info")


def strix_bin():
    return shutil.which("strix") or (str(Path.home() / ".strix/bin/strix") if (Path.home() / ".strix/bin/strix").is_file() else None)


def docker_ok() -> bool:
    if not shutil.which("docker"):
        return False
    return subprocess.run(["docker", "info"], capture_output=True, timeout=20).returncode == 0


def check_target(target, cfg, problems):
    if re.match(r"^https?://", target):
        host = urlparse(target).hostname or ""
        local = is_local(host)
        stand = read_stand(cfg)
        print(f"TARGET: url {target} host={host} local={'yes' if local else 'NO'} stand_url_in_config={stand or 'нет'}")
        if not local:
            problems.append(f"{target}: нелокальная цель, запрещено (только локальный стенд, на который есть право)")
    elif Path(target).is_dir():
        print(f"TARGET: path {target}")
        if not re.search(r"(^|/)(snapshot|snap)(/|$)", target):
            problems.append(f"{target}: каталог нужно заменить снимком (snapshot), иначе Strix может менять рабочее дерево")
    else:
        print(f"TARGET: {target}")
        problems.append(f"{target}: цель не распознана, нужен локальный URL или каталог-снимок")


def cmd_preflight(args):
    cfg = Path(args[args.index("--config") + 1]) if "--config" in args else Path(".docs/flow-config.md")
    targets = [a for i, a in enumerate(args) if not a.startswith("--") and (i == 0 or args[i - 1] != "--config")]
    problems = []
    if not targets:
        print("нужна хотя бы одна цель")
        return 64
    for t in targets:
        check_target(t, cfg, problems)
    sb = strix_bin()
    print(f"STRIX: {sb or 'не установлен'}")
    if not sb:
        problems.append("Strix не установлен (установку выполняет пользователь)")
    ok = docker_ok()
    print(f"DOCKER: {'ok' if ok else 'недоступен'}")
    if not ok:
        problems.append("Docker недоступен")
    has_cfg = (Path.home() / ".strix/cli-config.json").is_file()
    print(f"CONFIG ~/.strix/cli-config.json: {'найден (содержимое не читается)' if has_cfg else 'нет'}")
    for name in ENV_REQUIRED:
        print(f"ENV {name}: {'задана' if os.environ.get(name) else 'не задана'}")
        if not os.environ.get(name) and not has_cfg:
            problems.append(f"переменная {name} не задана (значение пользователь задаёт сам, агент его не видит)")
    if problems:
        print("VERDICT: NOT_READY")
        for p in problems:
            print(f" - {p}")
        return 2
    print("VERDICT: READY")
    return 0


def cmd_snapshot(args):
    src, dest = Path(args[0]).resolve(), Path(args[1]).resolve()
    if not src.is_dir():
        print("источник не каталог")
        return 1
    if dest.exists() and any(dest.iterdir()):
        print("каталог назначения не пуст")
        return 1
    if src in dest.parents or dest == src:
        print("назначение не должно быть внутри источника")
        return 1
    shutil.copytree(src, dest, ignore=shutil.ignore_patterns(*SNAPSHOT_IGNORE), dirs_exist_ok=True)
    n = sum(1 for p in dest.rglob("*") if p.is_file())
    print(f"snapshot: {dest} ({n} файлов; исключено: {', '.join(SNAPSHOT_IGNORE)})")
    return 0


def opt(args, name, default=None):
    return args[args.index(name) + 1] if name in args else default


def cmd_cmd(args):
    targets = [args[i + 1] for i, a in enumerate(args) if a == "--target" and i + 1 < len(args)]
    mode, out = opt(args, "--mode"), opt(args, "--out")
    budget, turns = opt(args, "--budget"), opt(args, "--turns")
    if not (targets and mode and out and budget and turns):
        print("нужны --target --mode --budget --turns --out")
        return 64
    if mode not in MODES:
        print("mode: " + "|".join(MODES))
        return 64
    if float(budget) <= 0 or int(turns) <= 0:
        print("budget и turns должны быть больше 0")
        return 64
    fail_on = opt(args, "--fail-on", "high")
    if fail_on not in SEVERITIES:
        print("fail-on: " + "|".join(SEVERITIES))
        return 64
    parts = [strix_bin() or "strix", "-n"]
    for t in targets:
        parts += ["-t", t]
    parts += ["-m", mode, "--scope-mode", "full", "--max-budget", budget, "--max-turns", turns, "--fail-on", fail_on]
    inst = opt(args, "--instruction-file")
    if inst:
        parts += ["--instruction-file", inst]
    print(f"cd {shlex.quote(out)} && STRIX_TELEMETRY=0 " + " ".join(shlex.quote(p) for p in parts))
    print("# STRIX_TELEMETRY=0: у Strix телеметрия (PostHog, Scarf, OTEL) включена по умолчанию")
    print("# код возврата strix: 0 - чисто, 1 - ошибка запуска, 2 - найдены уязвимости; журнал запуска strix_runs/<имя>/events.jsonl")
    return 0


def main():
    cmds = {"preflight": cmd_preflight, "snapshot": cmd_snapshot, "cmd": cmd_cmd}
    if len(sys.argv) < 3 or sys.argv[1] not in cmds:
        print(__doc__)
        return 64
    return cmds[sys.argv[1]](sys.argv[2:])


if __name__ == "__main__":
    sys.exit(main())
