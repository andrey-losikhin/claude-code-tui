#!/usr/bin/env python3
"""Короткая обёртка учёта времени для /z-dev: заменяет по два python-однострочника на каждый шаг.

stamp.py start                                    -> печатает "<start_iso> <start_session>"
stamp.py end <name> <phase> <start_iso> <start_session>
                                                  -> пишет интервал (record_interval.py) и печатает часы шага (active_time.py)
"""
import subprocess
import sys
from datetime import datetime, timezone
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from active_time import current_session_file  # noqa: E402


def now_iso() -> str:
    return datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%S.000Z")


def main() -> int:
    if len(sys.argv) >= 2 and sys.argv[1] == "start":
        print(f"{now_iso()} {current_session_file() or '-'}")
        return 0
    if len(sys.argv) == 6 and sys.argv[1] == "end":
        name, phase, start, start_session = sys.argv[2:6]
        start_session = "" if start_session == "-" else start_session
        end, end_session = now_iso(), str(current_session_file() or "")
        subprocess.run([sys.executable, str(HERE / "record_interval.py"), name, phase, start, end,
                        start_session, end_session], check=True)
        out = subprocess.run([sys.executable, str(HERE / "active_time.py"), start, end, "900", start_session],
                             capture_output=True, text=True, check=True)
        print(out.stdout.strip())
        return 0
    print("usage: stamp.py start | stamp.py end <name> <phase> <start_iso> <start_session>", file=sys.stderr)
    return 64


if __name__ == "__main__":
    sys.exit(main())
