#!/usr/bin/env python3
"""Активное время работы между двумя ISO-таймстампами по транскрипту(ам) Claude Code.

Разрывы между соседними событиями транскрипта дольше cap_seconds (по умолчанию 900с = 15 мин)
считаются перерывом и не идут в сумму — так "час сегодня + час завтра" не превращается в сутки.

Формат транскрипта внутренний и может измениться в новой версии Claude Code — при ошибке парсинга
строки просто пропускаются, при отсутствии данных выводится 0.0.

CLI usage: active_time.py <start_iso> <end_iso> [cap_seconds] [session_file]
  Без session_file — сканирует ВСЕ *.jsonl в каталоге проекта (может подмешать параллельную
  несвязанную сессию в этом же проекте). С session_file — считает только по нему (точнее,
  используется record_interval.py/aggregate_time.py для многосессионного учёта).

Как библиотека: compute_active_hours(files, start, end, cap) -> float
"""
import sys
import os
import json
import glob
from datetime import datetime, timezone


def parse(ts):
    ts = ts.rstrip("Z")
    if "." in ts:
        return datetime.strptime(ts, "%Y-%m-%dT%H:%M:%S.%f").replace(tzinfo=timezone.utc)
    return datetime.strptime(ts, "%Y-%m-%dT%H:%M:%S").replace(tzinfo=timezone.utc)


def project_dir_for_cwd():
    cwd = os.getcwd()
    escaped = "".join(c if c.isalnum() else "-" for c in cwd)
    return os.path.join(os.path.expanduser("~/.claude/projects"), escaped)


def current_session_file():
    """Самый свежий транскрипт в каталоге текущего проекта — снимок 'в какой сессии мы сейчас'."""
    files = glob.glob(os.path.join(project_dir_for_cwd(), "*.jsonl"))
    if not files:
        return ""
    return max(files, key=os.path.getmtime)


def compute_active_hours(files, start, end, cap):
    timestamps = []
    for path in files:
        if not path:
            continue
        try:
            with open(path, "r", errors="ignore") as f:
                for line in f:
                    try:
                        d = json.loads(line)
                    except (json.JSONDecodeError, ValueError):
                        continue
                    t = d.get("timestamp")
                    if not t:
                        continue
                    try:
                        dt = parse(t)
                    except ValueError:
                        continue
                    if start <= dt <= end:
                        timestamps.append(dt)
        except OSError:
            continue

    if len(timestamps) < 2:
        return None

    timestamps.sort()
    active = sum(min((b - a).total_seconds(), cap) for a, b in zip(timestamps, timestamps[1:]))
    return round(active / 3600, 2)


def main():
    if len(sys.argv) < 3:
        print("usage: active_time.py <start_iso> <end_iso> [cap_seconds] [session_file]", file=sys.stderr)
        sys.exit(1)

    start, end = parse(sys.argv[1]), parse(sys.argv[2])
    cap = float(sys.argv[3]) if len(sys.argv) > 3 else 900.0
    session_file = sys.argv[4] if len(sys.argv) > 4 else None

    files = [session_file] if session_file else glob.glob(os.path.join(project_dir_for_cwd(), "*.jsonl"))

    hours = compute_active_hours(files, start, end, cap)
    if hours is None:
        print("0.0")
        print("нет данных транскрипта в интервале — впиши время вручную", file=sys.stderr)
        return
    print(hours)


if __name__ == "__main__":
    main()
