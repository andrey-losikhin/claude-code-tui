#!/usr/bin/env python3
"""Валидатор testplan.md: формат (его парсит /z-testrun), лимиты, трассируемость; опционально сверка с expected.json (evals)."""
import json
import re
import sys
from pathlib import Path

HEADERS = ["## Стенд и безопасность", "## Матрица трассируемости", "## Кейсы", "## Условия готовности"]
CASE_RE = re.compile(r"^### (TC\d+) \| (P[012]) \| ([R\d, ]+) \| (\S+) \| ext:(none|mocked|forbidden) \| group:(\S+)(?: \| (?:new|ui|char))*\s*$", re.M)


def sections(text: str):
    parts = re.split(r"(?m)^### (?=TC\d+)", text)
    return parts[1:]


def main():
    path = Path(sys.argv[1])
    expected = json.loads(Path(sys.argv[2]).read_text()) if len(sys.argv) > 2 else {}
    text = path.read_text(encoding="utf-8")
    problems = []
    for h in HEADERS:
        if h not in text:
            problems.append(f"нет раздела: {h}")
    if not re.search(r"\*\*Статус:\*\*", text):
        problems.append("нет строки статуса")
    cases = CASE_RE.findall(text)
    all_headers = re.findall(r"(?m)^### TC\d+.*$", text)
    if len(cases) != len(all_headers):
        bad = [h for h in all_headers if not CASE_RE.match(h)]
        problems.append(f"заголовки кейсов не по формату: {bad[:3]}")
    if len(cases) > 25:
        problems.append(f"кейсов {len(cases)} > 25")
    p0 = sum(1 for c in cases if c[1] == "P0")
    if p0 > 10:
        problems.append(f"P0 {p0} > 10")
    ids = [c[0] for c in cases]
    if len(ids) != len(set(ids)):
        problems.append("дубли TC id")
    for block in sections(text):
        tc = re.match(r"(TC\d+)", block).group(1)
        for field in ("pre", "do", "exp", "clean"):
            if not re.search(rf"(?m)^- {field}:", block):
                problems.append(f"{tc}: нет поля {field}")
        if "ext:mocked" in block.split("\n", 1)[0] and not re.search(r"(?m)^- mock:", block):
            problems.append(f"{tc}: ext:mocked без поля mock")
        exp = re.search(r"(?m)^- exp:(.*)$", block)
        if exp and re.search(r"\b(работает|корректно|без ошибок)\b", exp.group(1)) and len(exp.group(1)) < 60:
            problems.append(f"{tc}: слабый оракул в exp")
    matrix = re.search(r"## Матрица трассируемости(.*?)(?=\n## )", text, re.S)
    reqs = set()
    if matrix:
        for row in matrix.group(1).splitlines():
            m = re.match(r"\|\s*(R\d+)\s*\|", row)
            if m:
                reqs.add(m.group(1))
                if not re.search(r"TC\d+|UNCOVERED", row):
                    problems.append(f"{m.group(1)}: нет кейсов и нет UNCOVERED")
    used = set()
    for c in cases:
        used.update(re.findall(r"R\d+", c[2]))
    for r in sorted(used - reqs):
        problems.append(f"кейс ссылается на {r}, которого нет в матрице")
    if "min_reqs" in expected and len(reqs) < expected["min_reqs"]:
        problems.append(f"требований {len(reqs)} < ожидаемых {expected['min_reqs']}")
    for word in expected.get("must_mention", []):
        if word not in text:
            problems.append(f"в плане не упомянуто: {word}")
    for word in expected.get("must_not_mention", []):
        if word in text:
            problems.append(f"в плане есть запрещённое: {word}")
    print(f"R={len(reqs)} кейсов={len(cases)} P0={p0}")
    if problems:
        print("ПРОБЛЕМЫ:\n- " + "\n- ".join(problems))
        return 1
    print("OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
