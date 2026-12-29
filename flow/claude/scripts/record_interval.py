#!/usr/bin/env python3
"""Дописывает один интервал работы в лог задачи — переживает переход в другой диалог/сессию.

Каждый интервал несёт снимок файла сессии на старте и на конце (current_session_file()).
Если они совпали — фаза прошла в одной сессии, можно точно посчитать только по ней.
Если отличаются — сессия успела ротироваться (компакция/новый /resume) — агрегатор в этом
случае просуммирует по обоим файлам.

Usage: record_interval.py <name> <phase> <start_iso> <end_iso> <start_session> <end_session>
Пишет в .docs/estimates/timelog/<name>.jsonl (относительно текущего cwd).
"""
import sys
import os
import json


def main():
    if len(sys.argv) != 7:
        print(
            "usage: record_interval.py <name> <phase> <start_iso> <end_iso> <start_session> <end_session>",
            file=sys.stderr,
        )
        sys.exit(1)

    name, phase, start, end, start_session, end_session = sys.argv[1:7]

    out_dir = os.path.join(".docs", "estimates", "timelog")
    os.makedirs(out_dir, exist_ok=True)
    out_path = os.path.join(out_dir, f"{name}.jsonl")

    row = {
        "phase": phase,
        "start": start,
        "end": end,
        "start_session": start_session,
        "end_session": end_session,
    }
    with open(out_path, "a", encoding="utf-8") as f:
        f.write(json.dumps(row, ensure_ascii=False) + "\n")


if __name__ == "__main__":
    main()
