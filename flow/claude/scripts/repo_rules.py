#!/usr/bin/env python3
"""Детерминированная проверка правил кода репозитория (из .docs/flow-config.md) для /z-dev и /z-multireview.

repo_rules.py check [--config .docs/flow-config.md] [--base origin/develop]

Ключи конфига (строки вида `ключ: значение`, остальные строки игнорируются):
  max_new_file_lines: 200          новые файлы не длиннее N строк (по возможности, нарушение - предупреждение)
  doc_required: class,method       обязательные комментарии-описания: class, method (function)
  code_rules_note: ...             свободный текст, не проверяется скриптом (читают агенты)

Проверяются только новые файлы целиком и добавленные строки изменённых файлов; предупреждение, если существующий файл вырос больше чем вдвое и перешёл 300 строк. Тесты проверяются так же.
Языки комментариев: php, js/ts (JSDoc-блок или // перед объявлением), python (docstring).
"""
import re
import subprocess
import sys
from pathlib import Path

CODE_EXT = {".php": "php", ".js": "js", ".ts": "js", ".tsx": "js", ".jsx": "js", ".py": "py"}
DECL = {
    "php": re.compile(r"^\s*(?:(?:abstract|final)\s+)?(?:(class|interface|trait|enum)\s+\w+|(?:(?:public|protected|private|static|abstract|final)\s+)*function\s+&?\w+)"),
    "js": re.compile(r"^\s*(?:export\s+)?(?:default\s+)?(?:(class)\s+\w+|(?:async\s+)?function\s*\*?\s*\w+)"),
    "py": re.compile(r"^\s*(?:(class)\s+\w+|(?:async\s+)?def\s+\w+)"),
}


def git(*args):
    r = subprocess.run(["git", *args], capture_output=True, text=True)
    return r.stdout


def parse_config(path: Path):
    cfg = {}
    if path.is_file():
        for line in path.read_text(encoding="utf-8").splitlines():
            m = re.match(r"^\s*-?\s*([a-z_]+):\s*(.+?)\s*$", line)
            if m:
                cfg[m.group(1)] = m.group(2)
    return cfg


def added_lines(base: str, path: str):
    out = git("diff", "-U0", base, "--", path)
    lines = set()
    for m in re.finditer(r"^@@ -\d+(?:,\d+)? \+(\d+)(?:,(\d+))? @@", out, re.M):
        start, cnt = int(m.group(1)), int(m.group(2) or 1)
        lines.update(range(start, start + cnt))
    return lines


def has_doc_before(lines, idx, lang):
    """Есть ли описание перед объявлением (строки idx-1 вверх, пропуская атрибуты/пустые) или docstring после (python)."""
    if lang == "py":
        for j in range(idx + 1, min(idx + 4, len(lines))):
            t = lines[j].strip()
            if t.startswith(('"""', "'''", 'r"""')):
                return True
            if t and not t.endswith(":") and not t.startswith("#"):
                break
        return idx > 0 and lines[idx - 1].strip().startswith("#")
    j = idx - 1
    while j >= 0 and (not lines[j].strip() or lines[j].strip().startswith(("#[", "@"))):
        j -= 1
    if j < 0:
        return False
    t = lines[j].strip()
    return t.endswith("*/") or t.startswith("//") or t.startswith("*")


def main():
    if len(sys.argv) < 2 or sys.argv[1] != "check":
        print(__doc__)
        return 64
    args = sys.argv[2:]
    cfg_path = Path(".docs/flow-config.md")
    base = "origin/develop"
    for i, a in enumerate(args):
        if a == "--config" and i + 1 < len(args):
            cfg_path = Path(args[i + 1])
        if a == "--base" and i + 1 < len(args):
            base = args[i + 1]
    cfg = parse_config(cfg_path)
    max_lines = int(re.match(r"\d+", cfg.get("max_new_file_lines", "0")).group(0)) if re.match(r"\d+", cfg.get("max_new_file_lines", "")) else 0
    doc_req = {x.strip() for x in cfg.get("doc_required", "").split(",") if x.strip()}
    if not max_lines and not doc_req:
        print("правил для проверки нет (нужны max_new_file_lines и/или doc_required в конфиге)")
        return 0
    new_files = set(git("diff", "--name-only", "--diff-filter=A", base).split()) | set(git("ls-files", "-o", "--exclude-standard").split())
    changed = set(git("diff", "--name-only", "--diff-filter=AM", base).split()) | new_files
    problems, warnings = [], []
    for f in sorted(changed):
        p = Path(f)
        lang = CODE_EXT.get(p.suffix)
        if not lang or not p.is_file() or "_data/" in f or "vendor/" in f:
            continue
        lines = p.read_text(encoding="utf-8", errors="ignore").split("\n")
        if f not in new_files:
            base_text = git("show", f"{base}:{f}")
            base_len = len(base_text.split("\n")) if base_text else 0
            if base_len and len(lines) > 300 and len(lines) > 2 * base_len:
                warnings.append(f"{f}: существующий файл вырос {base_len} -> {len(lines)} строк (больше чем вдвое); новые тесты и классы лучше вынести в новый файл")
        if f in new_files and max_lines and len(lines) > max_lines:
            problems.append(f"{f}: новый файл {len(lines)} строк > {max_lines} (по возможности разбить)")
        if doc_req:
            only = None if f in new_files else added_lines(base, f)
            for i, text in enumerate(lines):
                if only is not None and (i + 1) not in only:
                    continue
                m = DECL[lang].match(text)
                if not m:
                    continue
                kind = "class" if m.group(1) else "method"
                if kind in doc_req and not has_doc_before(lines, i, lang):
                    problems.append(f"{f}:{i + 1}: нет описания у {kind}: {text.strip()[:70]}")
    if warnings:
        print("ПРЕДУПРЕЖДЕНИЯ (не блокируют):\n- " + "\n- ".join(warnings))
    if problems:
        print("НАРУШЕНИЯ ПРАВИЛ РЕПОЗИТОРИЯ:\n- " + "\n- ".join(problems))
        return 1
    print("OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
