#!/usr/bin/env python3
"""Суммирует активное время задачи по всем интервалам из .docs/estimates/timelog/<name>.jsonl,
накопленным за сколько угодно диалогов/сессий — /z-plan и /z-dev дописывают туда события,
здесь они просто собираются вместе.

Группировка по фазе: "plan" — планирование, "impl:<path>" — реализация файла (сводится в "impl"),
"debug" — отладка/правки. Любая другая фаза попадает в свою группу как есть.

Usage: aggregate_time.py <name> [cap_seconds]
Печатает таблицу и в конце строку вида:
  TOTAL_PLAN=1.2 TOTAL_IMPL=4.5 TOTAL_DEBUG=0.8 TOTAL=6.5
для парсинга в bash через grep/cut.
"""
import sys
import os
import json

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from active_time import parse, compute_active_hours  # noqa: E402


def bucket_for(phase):
    if phase == "plan":
        return "plan"
    if phase.startswith("impl:"):
        return "impl"
    if phase == "debug":
        return "debug"
    return phase


def main():
    if len(sys.argv) < 2:
        print("usage: aggregate_time.py <name> [cap_seconds]", file=sys.stderr)
        sys.exit(1)

    name = sys.argv[1]
    cap = float(sys.argv[2]) if len(sys.argv) > 2 else 900.0

    path = os.path.join(".docs", "estimates", "timelog", f"{name}.jsonl")
    if not os.path.exists(path):
        print(f"нет лога времени для '{name}' — {path}", file=sys.stderr)
        print("TOTAL_PLAN=0.0 TOTAL_IMPL=0.0 TOTAL_DEBUG=0.0 TOTAL=0.0")
        return

    buckets = {}
    per_phase_detail = []
    with open(path, "r", encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if not line:
                continue
            try:
                row = json.loads(line)
            except json.JSONDecodeError:
                continue

            try:
                start, end = parse(row["start"]), parse(row["end"])
            except (KeyError, ValueError):
                continue

            files = {row.get("start_session", ""), row.get("end_session", "")}
            files = [f for f in files if f]

            hours = compute_active_hours(files, start, end, cap)
            if hours is None:
                hours = 0.0
                note = " (нет данных транскрипта)"
            else:
                note = ""

            phase = row.get("phase", "?")
            bucket = bucket_for(phase)
            buckets[bucket] = round(buckets.get(bucket, 0.0) + hours, 2)
            per_phase_detail.append(f"{phase}: {hours} ч{note}")

    print("Детали по интервалам:")
    for line in per_phase_detail:
        print(f"  {line}")

    total = round(sum(buckets.values()), 2)
    print("\nПо группам:")
    for bucket, hours in buckets.items():
        print(f"  {bucket}: {hours} ч")
    print(f"  итого: {total} ч")

    plan_h = buckets.get("plan", 0.0)
    impl_h = buckets.get("impl", 0.0)
    debug_h = buckets.get("debug", 0.0)
    print(f"\nTOTAL_PLAN={plan_h} TOTAL_IMPL={impl_h} TOTAL_DEBUG={debug_h} TOTAL={total}")


if __name__ == "__main__":
    main()
