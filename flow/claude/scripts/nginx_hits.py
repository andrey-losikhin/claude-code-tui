#!/usr/bin/env python3
"""Обращения к эндпоинтам по access-логам nginx (combined, в том числе .gz). Только чтение.

nginx_hits.py (--from-md <файл со списком "N. имя ..."> | --names a,b,c) [--min-days 35] <файлы или каталоги логов...>

Выводит по каждому кандидату: число обращений, коды ответов, первое и последнее обращение, уникальные IP и User-Agent
(первые 3), и общий период логов. Если период короче --min-days (по умолчанию 35, чтобы покрыть месячный цикл),
вывод помечает: "отсутствие обращений ничего не доказывает". Совпадение по последнему сегменту пути без query: `имя` или `имя.php`.
"""
import gzip
import os
import re
import sys
from datetime import datetime
from pathlib import Path

LINE = re.compile(r'^(\S+) \S+ \S+ \[([^\]]+)\] "(\S+) (\S+)[^"]*" (\d{3}) \S+(?: "([^"]*)" "([^"]*)")?')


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


def log_files(paths):
    out = []
    for p in paths:
        pp = Path(p)
        if pp.is_dir():
            out += sorted(x for x in pp.rglob("*") if x.is_file() and ("access" in x.name or x.suffix in (".log", ".gz")))
        elif pp.is_file():
            out.append(pp)
    return out


def opener(path: Path):
    return gzip.open(path, "rt", encoding="utf-8", errors="ignore") if path.suffix == ".gz" else open(path, encoding="utf-8", errors="ignore")


def main():
    args = sys.argv[1:]
    if not args:
        print(__doc__)
        return 64
    names = parse_names(args)
    min_days = int(args[args.index("--min-days") + 1]) if "--min-days" in args else 35
    skip = set()
    paths = []
    for i, a in enumerate(args):
        if a in ("--from-md", "--names", "--min-days"):
            skip.add(i + 1)
        elif i not in skip and not a.startswith("--"):
            paths.append(a)
    stats = {n: {"hits": 0, "codes": {}, "first": None, "last": None, "ips": set(), "uas": set()} for n in names}
    tmin = tmax = None
    total = 0
    for f in log_files(paths):
        with opener(f) as fh:
            for line in fh:
                m = LINE.match(line)
                if not m:
                    continue
                total += 1
                try:
                    ts = datetime.strptime(m.group(2).split()[0], "%d/%b/%Y:%H:%M:%S")
                except ValueError:
                    continue
                tmin = ts if tmin is None or ts < tmin else tmin
                tmax = ts if tmax is None or ts > tmax else tmax
                last = os.path.basename(m.group(4).split("?")[0]).removesuffix(".php")
                s = stats.get(last)
                if s is not None:
                    s["hits"] += 1
                    s["codes"][m.group(5)] = s["codes"].get(m.group(5), 0) + 1
                    s["first"] = ts if s["first"] is None or ts < s["first"] else s["first"]
                    s["last"] = ts if s["last"] is None or ts > s["last"] else s["last"]
                    s["ips"].add(m.group(1))
                    if m.group(7):
                        s["uas"].add(m.group(7)[:40])
    days = (tmax - tmin).days + 1 if tmin and tmax else 0
    print(f"Период логов: {tmin} .. {tmax} ({days} дн.), строк разобрано: {total}")
    if days < min_days:
        print(f"ВНИМАНИЕ: период {days} дн. < {min_days} дн.: отсутствие обращений ничего не доказывает (редкий потребитель: раз в месяц и реже)")
    print("| кандидат | обращений | коды | первое | последнее | IP | UA |")
    print("|---|---|---|---|---|---|---|")
    for n in names:
        s = stats[n]
        print(f"| {n} | {s['hits']} | {s['codes'] or '-'} | {s['first'] or '-'} | {s['last'] or '-'} | "
              f"{', '.join(sorted(s['ips'])[:3]) or '-'} | {'; '.join(sorted(s['uas'])[:3]) or '-'} |")
    return 0


if __name__ == "__main__":
    sys.exit(main())
