#!/usr/bin/env python3
"""Структура БД из файлов (без обращения к БД): базовый дамп + миграции репозитория по порядку.

  schema_tools.py table <имя>      колонки с источником (дамп или миграция file:line), комментарий таблицы
  schema_tools.py find <слово>     таблицы и колонки, в имени которых есть слово
  schema_tools.py check "<sql>"    есть ли в SQL таблицы и колонки, которых нет в структуре (exit 1)

Источники: модели Gii (`@property` в docblock, `model class for table`), строки `schema: <путь к .sql>` в .docs/flow-config.md (можно несколько), иначе
<repo>/db/data/*.sql, если каталог есть; имя БД берётся из `schema-db: <файл без .sql>=<имя>`; миграции: <repo>/migrations/*/m*.php.
Это приближение (разбор регулярными выражениями): колонка `origin` показывает, откуда она взялась;
чего нет в выводе - "не найдено", а не "не существует": проверь `SHOW CREATE TABLE` на стенде.
"""
import glob
import json
import os
import re
import sys

REPO = os.getcwd()


def dump_files():
    out = []
    cfg = os.path.join(REPO, ".docs/flow-config.md")
    if os.path.exists(cfg):
        for line in open(cfg, errors="ignore"):
            m = re.match(r"\s*schema:\s*(\S.*)$", line)
            if m:
                out += [os.path.expanduser(x.strip()) for x in m.group(1).split(",") if x.strip()]
    if not out:
        out = sorted(glob.glob(os.path.join(REPO, "db/data/*.sql")))
    return [f for f in out if os.path.getsize(f) > 2000 and os.path.exists(f)]


def dump_names():
    """Имена соединений БД для дампов: строки `schema-db: <файл без .sql>=<имя>` в .docs/flow-config.md."""
    cfg = os.path.join(REPO, ".docs/flow-config.md")
    if not os.path.exists(cfg):
        return {}
    return dict(re.findall(r"^\s*schema-db:\s*([^\s=]+)\s*=\s*(\S+)", open(cfg, errors="ignore").read(), re.M))


class Schema:
    def __init__(self):
        self.t = {}      # (db, table) -> {col: origin}
        self.comment = {}
        self.history = {}  # (db, table) -> [str]
        names = dump_names()
        for f in dump_files():
            db = names.get(os.path.basename(f).split(".")[0], "db")
            self.load_dump(f, db)
        self.load_migrations()
        self.load_models()

    def load_models(self):
        import subprocess
        r = subprocess.run(["git", "grep", "-l", "This is the model class for table", "--", "*.php"],
                           capture_output=True, text=True, cwd=REPO)
        for f in r.stdout.split():
            txt = open(os.path.join(REPO, f), errors="ignore").read()
            m = re.search(r'model class for table "([^"]+)"', txt)
            if not m:
                continue
            t = re.sub(r"[{}%]", "", m.group(1))
            c = self.cols("model", t)
            for pm in re.finditer(r"@property\s+(\S+)\s+\$(\w+)([^\n]*)", txt):
                typ, col, desc = pm.groups()
                if typ[0].isupper() or "\\" in typ or "[]" in typ:
                    continue
                c[col] = f"модель:{f}" + (f" ({desc.strip()})" if desc.strip() else "")

    def cols(self, db, table):
        return self.t.setdefault((db, table), {})

    def load_dump(self, path, db):
        txt = open(path, errors="ignore").read()
        for m in re.finditer(r"CREATE TABLE `(\w+)` \((.*?)\n\) ", txt, re.S):
            table, body = m.group(1), m.group(2)
            c = self.cols(db, table)
            for line in body.split("\n"):
                cm = re.match(r"\s*`(\w+)` (.+?),?$", line)
                if cm:
                    cc = re.search(r"COMMENT '([^']*)'", cm.group(2))
                    c[cm.group(1)] = f"дамп:{os.path.basename(path)}" + (f" ({cc.group(1)})" if cc else "")
            cm = re.search(r"COMMENT='([^']*)'", txt[m.end() - 2:m.end() + 400].split(";")[0])
            if cm:
                self.comment[(db, table)] = cm.group(1)

    def load_migrations(self):
        for d in sorted(glob.glob(os.path.join(REPO, "migrations/*/"))):
            db = os.path.basename(d.rstrip("/")).replace("db", "db", 1)
            for f in sorted(glob.glob(d + "m*.php")):
                self.apply(f, db)

    def note(self, db, table, f, ln, what):
        self.history.setdefault((db, table), []).append(f"{os.path.relpath(f, REPO)}:{ln} {what}")

    def apply(self, f, db):
        lines = open(f, errors="ignore").read().split("\n")
        up = False
        txt = "\n".join(lines)
        i0 = txt.find("function up")
        i1 = txt.find("function down")
        if i0 < 0:
            i0, i1 = 0, len(txt)
        if i1 < i0:
            i1 = len(txt)
        base = txt[:i0].count("\n") + 1
        body = txt[i0:i1]

        def ln(pos):
            return base + body[:pos].count("\n")

        def tn(s):
            return re.sub(r"[{}%`]", "", s)

        for m in re.finditer(r"createTable\(\s*['\"]([^'\"]+)['\"]\s*,\s*\[(.*?)\]\s*(?:,|\))", body, re.S):
            t = tn(m.group(1))
            c = self.cols(db, t)
            for cm in re.finditer(r"['\"](\w+)['\"]\s*=>", m.group(2)):
                c.setdefault(cm.group(1), f"{os.path.relpath(f, REPO)}:{ln(m.start())}")
            self.note(db, t, f, ln(m.start()), "createTable")
        for m in re.finditer(r"addColumn\(\s*['\"]([^'\"]+)['\"]\s*,\s*['\"](\w+)['\"]", body):
            t = tn(m.group(1))
            self.cols(db, t).setdefault(m.group(2), f"{os.path.relpath(f, REPO)}:{ln(m.start())}")
            self.note(db, t, f, ln(m.start()), f"addColumn {m.group(2)}")
        for m in re.finditer(r"dropColumn\(\s*['\"]([^'\"]+)['\"]\s*,\s*['\"](\w+)['\"]", body):
            t = tn(m.group(1))
            self.cols(db, t).pop(m.group(2), None)
            self.note(db, t, f, ln(m.start()), f"dropColumn {m.group(2)}")
        for m in re.finditer(r"renameColumn\(\s*['\"]([^'\"]+)['\"]\s*,\s*['\"](\w+)['\"]\s*,\s*['\"](\w+)['\"]", body):
            t = tn(m.group(1))
            c = self.cols(db, t)
            c.pop(m.group(2), None)
            c[m.group(3)] = f"{os.path.relpath(f, REPO)}:{ln(m.start())}"
            self.note(db, t, f, ln(m.start()), f"renameColumn {m.group(2)}->{m.group(3)}")
        for m in re.finditer(r"alterColumn\(\s*['\"]([^'\"]+)['\"]\s*,\s*['\"](\w+)['\"]", body):
            t = tn(m.group(1))
            self.cols(db, t)[m.group(2)] = f"{os.path.relpath(f, REPO)}:{ln(m.start())}"
            self.note(db, t, f, ln(m.start()), f"alterColumn {m.group(2)}")
        for m in re.finditer(r"dropTable\(\s*['\"]([^'\"]+)['\"]", body):
            t = tn(m.group(1))
            self.t.pop((db, t), None)
            self.note(db, t, f, ln(m.start()), "dropTable")
        for m in re.finditer(r"renameTable\(\s*['\"]([^'\"]+)['\"]\s*,\s*['\"]([^'\"]+)['\"]", body):
            a, b = tn(m.group(1)), tn(m.group(2))
            if (db, a) in self.t:
                self.t[(db, b)] = self.t.pop((db, a))
            self.note(db, b, f, ln(m.start()), f"renameTable {a}->{b}")
        for m in re.finditer(r"ALTER\s+TABLE\s+`?([\w{}%]+)`?\s+(.*?)(?:;|['\"]\s*\)|$)", body, re.S | re.I):
            t = tn(m.group(1))
            c = self.cols(db, t)
            rest = m.group(2)
            for am in re.finditer(r"\bADD\s+(?:COLUMN\s+)?`?(\w+)`?\s+(?!INDEX|KEY|UNIQUE|CONSTRAINT|PRIMARY|FOREIGN)", rest, re.I):
                c[am.group(1)] = f"{os.path.relpath(f, REPO)}:{ln(m.start())}"
            for am in re.finditer(r"\bDROP\s+COLUMN\s+`?(\w+)`?", rest, re.I):
                c.pop(am.group(1), None)
            for am in re.finditer(r"\b(?:CHANGE|MODIFY)\s+(?:COLUMN\s+)?`?(\w+)`?(?:\s+`?(\w+)`?)?", rest, re.I):
                if am.group(0).upper().startswith("CHANGE") and am.group(2):
                    c.pop(am.group(1), None)
                    c[am.group(2)] = f"{os.path.relpath(f, REPO)}:{ln(m.start())}"
            cm = re.search(r"COMMENT\s*=\s*'([^']*)'", rest)
            if cm:
                self.comment[(db, t)] = cm.group(1)
            self.note(db, t, f, ln(m.start()), "ALTER TABLE")

    def tables(self, name):
        return [(k, v) for k, v in self.t.items() if k[1] == name]


def cmd_table(name):
    s = Schema()
    found = s.tables(name)
    if not found:
        print(f"не найдено: таблицы `{name}` нет в дампе и миграциях; проверь SHOW CREATE TABLE на стенде")
        return 1
    for (db, t), cols in found:
        print(f"== {t} [{db}]" + (f"  # {s.comment[(db, t)]}" if (db, t) in s.comment else ""))
        for c, o in cols.items():
            print(f"  {c}  <- {o}")
        for h in s.history.get((db, t), [])[-8:]:
            print(f"  история: {h}")
    return 0


def cmd_find(word):
    s = Schema()
    w = word.lower()
    for (db, t), cols in sorted(s.t.items()):
        if w in t.lower():
            print(f"таблица {t} [{db}]")
        for c in cols:
            if w in c.lower():
                print(f"колонка {t}.{c} [{db}]")
    return 0


def cmd_check(sql):
    s = Schema()
    alias = {}
    for m in re.finditer(r"\b(?:from|join)\s+`?(\w+)`?(?:\s+(?:as\s+)?`?(?!(?:on|where|left|right|inner|join|group|order|limit|using|set|and|or)\b)(\w+)`?)?", sql, re.I):
        t, a = m.group(1), m.group(2) or m.group(1)
        alias[a] = t
    unknown = []
    for a, t in alias.items():
        if not s.tables(t):
            unknown.append(f"таблица {t}")
    for m in re.finditer(r"`?\b(\w+)`?\.`?(\w+)`?", sql):
        a, c = m.group(1), m.group(2)
        if a in alias and s.tables(alias[a]) and not any(c in cols for _, cols in s.tables(alias[a])) and c != "*":
            unknown.append(f"колонка {alias[a]}.{c}")
    if len(alias) == 1:
        t = next(iter(alias.values()))
        known = {c for _, cols in s.tables(t) for c in cols}
        sqlk = {"select", "from", "where", "and", "or", "not", "null", "is", "in", "like", "order", "by", "group", "limit",
                "desc", "asc", "as", "count", "max", "min", "sum", "distinct", "now", "interval", "day", "between", "on", "join"}
        for m in re.finditer(r"`(\w+)`", sql):
            c = m.group(1)
            if known and c not in known and c != t:
                unknown.append(f"колонка {t}.{c}")
    unknown = sorted(set(unknown))
    print(json.dumps({"ok": not unknown, "unknown": unknown, "tables": sorted(set(alias.values())),
                      "note": "не найдено в дампе и миграциях; перед использованием проверь SHOW CREATE TABLE"}, ensure_ascii=False))
    return 1 if unknown else 0


def main(argv):
    if len(argv) < 2:
        print(__doc__)
        return 2
    return {"table": cmd_table, "find": cmd_find, "check": cmd_check}[argv[0]](argv[1])


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
