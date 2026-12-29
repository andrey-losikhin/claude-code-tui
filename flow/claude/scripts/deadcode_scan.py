#!/usr/bin/env python3
"""Доказательства для удаления неиспользуемого кода (режим removal в /z-flow). Только чтение.

deadcode_scan.py scan   (--from-md <файл со списком "N. имя ..."> | --names a,b,c) [--home <основной репозиторий>] [--skip <подстрока пути>]... <корни...>
    для каждого кандидата ищет ссылки по ТОЧНОМУ имени (`имя.php` и `имя` с границами слов, чтобы `user-status`
    не совпал с `get-user-status`), раскладывает по категориям и выдаёт вердикт:
      LIVE_REF         ссылка в коде, скриптах, конфигах, пакете или в другом репозитории: НЕ удалять без разбора потребителя
      SPEC_TESTS_ONLY  ссылки только в спеке, тестах, документации: кандидат на отключение (410) и наблюдение
      NO_REFS          ссылок нет: кандидат, но статика не доказывает отсутствие внешних вызывающих
    плюс "подозрение на динамическое построение имени" (конкатенация префикса).
deadcode_scan.py verify (--from-md ... | --names ...) [--php-dir <каталог API>] <корни...>
    после удаления: ссылок в категориях code/scripts/config/packaging быть не должно; `php -l` по каталогу;
    все include/require с литералом указывают на существующие файлы.
Копии (baseline, stand/old, stand/new, tests/security/diff/out), .git, vendor, node_modules, .docs не сканируются.
"""
import os
import re
import subprocess
import sys
from pathlib import Path

SKIP_DIRS = {".git", "vendor", "node_modules", ".docs", "__pycache__"}
SKIP_SUB = ["/tests/security/diff/out/", "/stand/old/", "/stand/new/", "/baseline/"]
CATS = ("code", "scripts", "config", "packaging", "spec", "tests", "docs")
BLOCKING = ("code", "scripts", "config", "packaging")


def category(path: str) -> str:
    p = path.lower()
    name = os.path.basename(p)
    if "/debian/" in p or name in ("conffiles", "postinst", "prerm", "postrm", "control", "rules") or name.endswith(".install"):
        return "packaging"
    if name.endswith((".yaml", ".yml")) and ("openapi" in p or "swagger" in p or "api" in name):
        return "spec"
    if "/test" in p or name.startswith("test") or name.endswith(("cases.json", "_test.php", "test.php")):
        return "tests"
    if name.endswith(".md") or "/docs/" in p:
        return "docs"
    if name.endswith((".sh", ".bash", ".mk")) or name in ("dockerfile", "makefile") or "docker-compose" in name or name.startswith("dockerfile"):
        return "scripts"
    if name.endswith((".conf", ".ini", ".cfg", ".service", ".timer", ".cron", ".json", ".toml")) or "/etc/" in p or "nginx" in p or "cron" in p:
        return "config"
    return "code"


def parse_names(args):
    names = []
    if "--names" in args:
        names += [n.strip().removesuffix(".php") for n in args[args.index("--names") + 1].split(",") if n.strip()]
    if "--from-md" in args:
        for line in Path(args[args.index("--from-md") + 1]).read_text(encoding="utf-8").splitlines():
            m = re.match(r"^\s*\d+\.\s+([A-Za-z0-9_.-]+)", line)
            if m:
                names.append(m.group(1).removesuffix(".php"))
    return names


def positional(args):
    out, skip_next = [], False
    for i, a in enumerate(args):
        if skip_next:
            skip_next = False
            continue
        if a in ("--from-md", "--names", "--home", "--skip", "--php-dir"):
            skip_next = True
            continue
        out.append(a)
    return out


def scan(names, roots, home, extra_skip):
    pats = {n: re.compile(r"(?<![A-Za-z0-9_-])" + re.escape(n) + r"(?:\.php)?(?![A-Za-z0-9_-])") for n in names}
    prefixes = {n: re.split(r"[-_]", n)[0] for n in names}
    dyn_pats = {n: re.compile(r"['\"]" + re.escape(prefixes[n]) + r"[-_]['\"]\s*\.") for n in names}
    res = {n: {c: [] for c in CATS} for n in names}
    dyn = {n: [] for n in names}
    skips = SKIP_SUB + extra_skip
    for root in roots:
        for d, dirs, files in os.walk(root):
            dirs[:] = [x for x in dirs if x not in SKIP_DIRS]
            if any(s in d + "/" for s in skips):
                continue
            for f in files:
                p = os.path.join(d, f)
                try:
                    if os.path.getsize(p) > 2_000_000:
                        continue
                    text = open(p, encoding="utf-8", errors="ignore").read()
                except OSError:
                    continue
                for n, pt in pats.items():
                    if os.path.basename(p) == n + ".php":
                        continue
                    for m in pt.finditer(text):
                        ln = text.count("\n", 0, m.start()) + 1
                        line = text.splitlines()[ln - 1].strip()[:90]
                        cat = category(p)
                        if re.match(r"^(--|#|//|\*|/\*|;)", line):
                            cat = "docs"  # упоминание в комментарии не является вызовом
                        ext = bool(home) and not os.path.abspath(p).startswith(os.path.abspath(home))
                        res[n][cat].append((p, ln, line, ext))
                    if dyn_pats[n].search(text) and f.endswith((".php", ".py", ".js", ".sh", ".lua")):
                        dyn[n].append(p)
    return res, dyn


def verdict(entry):
    for c in BLOCKING:
        if entry[c]:
            return "LIVE_REF"
    if any(e[3] for c in CATS for e in entry[c]):
        return "LIVE_REF"
    if any(entry[c] for c in ("spec", "tests", "docs")):
        return "SPEC_TESTS_ONLY"
    return "NO_REFS"


def cmd_scan(args):
    names, roots = parse_names(args), positional(args)
    home = args[args.index("--home") + 1] if "--home" in args else (roots[0] if roots else "")
    extra = [args[i + 1] for i, a in enumerate(args) if a == "--skip"]
    res, dyn = scan(names, roots, home, extra)
    print("| # | кандидат | вердикт | code | scripts | config | packaging | spec | tests | docs | подозрение на динамику | примеры ссылок |")
    print("|---|---|---|---|---|---|---|---|---|---|---|---|")
    for i, n in enumerate(names, 1):
        e = res[n]
        v = verdict(e)
        sample = []
        for c in BLOCKING + ("spec", "tests", "docs"):
            for p, ln, line, ext in e[c][:2]:
                sample.append(f"{c}{'(внешний репозиторий)' if ext else ''} {os.path.relpath(p)}:{ln} `{line}`")
            if len(sample) >= 3:
                break
        print(f"| {i} | {n} | **{v}** | " + " | ".join(str(len(e[c])) for c in CATS) +
              f" | {len(dyn[n]) if dyn[n] else 0} | " + ("; ".join(sample[:3]) or "-") + " |")
    return 0


def php_checks(php_dir: str):
    problems = []
    files = [str(p) for p in Path(php_dir).rglob("*.php")]
    if subprocess.run(["which", "php"], capture_output=True).returncode == 0:
        bad = 0
        for f in files:
            r = subprocess.run(["php", "-l", f], capture_output=True, text=True)
            if r.returncode != 0:
                bad += 1
                problems.append(f"php -l: {f}: {r.stdout.strip() or r.stderr.strip()}"[:200])
        print(f"php -l: файлов {len(files)}, с ошибками {bad}")
    else:
        print("php -l: php не найден, пропущено (проверь в контейнере)")
    inc = re.compile(r"\b(?:include|require)(?:_once)?\s*\(?\s*['\"]([^'\"$]+\.php)['\"]")
    for f in files:
        base = os.path.dirname(f)
        for m in inc.finditer(Path(f).read_text(encoding="utf-8", errors="ignore")):
            target = m.group(1)
            if target.startswith("/"):
                continue  # абсолютные пути (на сервере) проверяет дымовой прогон
            if not os.path.exists(os.path.normpath(os.path.join(base, target))):
                problems.append(f"include указывает на отсутствующий файл: {f} -> {target}")
    return problems


def cmd_verify(args):
    names, roots = parse_names(args), positional(args)
    home = roots[0] if roots else ""
    res, _ = scan(names, roots, home, [args[i + 1] for i, a in enumerate(args) if a == "--skip"])
    problems = []
    for n in names:
        for c in BLOCKING:
            for p, ln, line, ext in res[n][c]:
                problems.append(f"осталась ссылка на удалённое `{n}` ({c}): {p}:{ln} `{line}`")
    if "--php-dir" in args:
        problems += php_checks(args[args.index("--php-dir") + 1])
    if problems:
        print("ПРОБЛЕМЫ:\n- " + "\n- ".join(problems[:40]))
        return 1
    print("OK: ссылок на удалённое нет (code/scripts/config/packaging), include целы")
    return 0


def main():
    if len(sys.argv) < 2 or sys.argv[1] not in ("scan", "verify"):
        print(__doc__)
        return 64
    return {"scan": cmd_scan, "verify": cmd_verify}[sys.argv[1]](sys.argv[2:])


if __name__ == "__main__":
    sys.exit(main())
