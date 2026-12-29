#!/usr/bin/env python3
"""Сбор серверных доказательств в диалоге: агент на сервер НЕ ходит. Скрипт выдаёт человеку безопасные команды и принимает его вывод.
Универсальный: любые сервисы и стеки (nginx/apache, любые пути и каталоги), любые кандидаты: эндпоинты (по access-логам) или строки
(функции, ключи, имена таблиц и т.п. по произвольным логам). Параметры берутся из флагов или из `.docs/flow-config.md` репозитория.

server_evidence.py plan
server_evidence.py cmd <S0..S6> (--from-md F | --names a,b) [--host H] [--kind endpoint|string] [--name <кандидат для S3>]
        [--logdir D] [--logglob G] [--apidir D] [--scan-dirs d1,d2] [--marker str] [--config .docs/flow-config.md]
server_evidence.py ingest <task_dir> <host> <check> <файл с выводом>
server_evidence.py status <task_dir> --hosts h1,h2
server_evidence.py summary <task_dir> [--names a,b | --from-md F] [--repo-dir <каталог репозитория для сравнения md5>]
server_evidence.py save-config key=value ...   сохранить найденное (server_logdir, server_logglob, server_apidir, server_scan_dirs, server_marker, server_hosts)

Ключи конфига (необязательны): server_logdir (по умолчанию /var/log/nginx), server_logglob (по умолчанию *access*), server_apidir,
server_scan_dirs (через запятую; нужны для S6), server_marker (дополнительная строка-метка кода, например имя каталога API).
Принципы команд: только чтение; nice -n 19 и ionice -c 3 (если есть), timeout; без find по всей ФС, tail -f, записи и sudo
(если не нужно для чтения логов); из логов выводятся агрегаты (счётчики, IP, коды, дни), строки с query (там бывают токены) не выводятся.
"""
import hashlib
import re
import sys
from pathlib import Path

CHECKS = {
    "S0": ("Инвентарь: веб-сервер, куда пишутся access-логи, формат лога, список файлов и ротация",
           "очень лёгкая: содержимое логов не читается"),
    "S1": ("Покрытие логов: первая и последняя запись каждого файла (период)",
           "умеренная: каждый файл читается один раз под nice/ionice; в часы низкой нагрузки"),
    "S2": ("Счётчики обращений к КАЖДОМУ кандидату по каждому файлу лога (только числа; нет строки COUNT = 0 обращений)",
           "умеренная: один проход по каждому файлу под nice/ionice, timeout; вывод только числа"),
    "S3": ("Кто обращался (для кандидата с ненулевым счётчиком): день, IP, код, путь без query",
           "умеренная: один проход по логам, фильтр по одному кандидату; вывод агрегирован"),
    "S4": ("Файлы кода на сервере: список, даты, контрольные суммы кандидатов (что есть только на сервере, чем отличается от репозитория)",
           "лёгкая: список одного каталога и md5 нескольких файлов"),
    "S5": ("Cron, systemd-таймеры и юниты: упоминания кандидатов",
           "лёгкая: небольшие каталоги конфигурации"),
    "S6": ("Скрипты и конфиги, ссылающиеся на кандидатов (вызовы не по HTTP: CLI, include, внутренние скрипты)",
           "умеренная: grep по заданным каталогам с ограничением времени, выводятся только имена файлов"),
}
ORDER = list(CHECKS)
NICE = 'IO=""; command -v ionice >/dev/null 2>&1 && IO="ionice -c 3"'
SAFE = re.compile(r"[A-Za-z0-9_./*?,-]+")


def opt(args, key, default=None):
    return args[args.index(key) + 1] if key in args else default


def read_config(args):
    cfg = {}
    p = Path(opt(args, "--config", ".docs/flow-config.md"))
    if p.is_file():
        for line in p.read_text(encoding="utf-8").splitlines():
            m = re.match(r"^\s*(server_[a-z_]+):\s*(.+?)\s*$", line)
            if m:
                cfg[m.group(1)] = m.group(2)
    return cfg


def parse_names(args):
    names = []
    if "--names" in args:
        names += [n.strip().removesuffix(".php") for n in args[args.index("--names") + 1].split(",") if n.strip()]
    if "--from-md" in args:
        for line in Path(args[args.index("--from-md") + 1]).read_text(encoding="utf-8").splitlines():
            m = re.match(r"^\s*\d+\.\s+([A-Za-z0-9_.-]+)", line)
            if m:
                names.append(m.group(1).removesuffix(".php"))
    return [n for n in dict.fromkeys(names) if re.fullmatch(r"[A-Za-z0-9_.-]+", n)]


def build(check, names, c, one, kind):
    logdir, logglob, apidir = c["logdir"], c["logglob"], c.get("apidir")
    alt = "|".join(n.replace(".", "\\.") for n in names + ([c["marker"]] if c.get("marker") else []))
    who_logs = "пользователь, читающий логи (root или группа adm)"
    if check == "S0":
        return (f"echo '== веб-сервер'; command -v nginx apache2 httpd 2>/dev/null\n"
                "echo '== куда пишутся access-логи'; grep -rhn 'access_log\\|CustomLog' /etc/nginx /etc/apache2 /etc/httpd 2>/dev/null | grep -v '^[0-9]*:[[:space:]]*#' | head -20\n"
                "echo '== формат лога'; grep -rh -A3 'log_format\\|LogFormat' /etc/nginx /etc/apache2 /etc/httpd 2>/dev/null | head -20\n"
                f"echo '== файлы логов'; ls -l --time-style=long-iso {logdir}/ | head -60\n"
                "echo '== ротация'; grep -hE 'daily|weekly|monthly|rotate|maxage' /etc/logrotate.d/nginx /etc/logrotate.d/apache2 /etc/logrotate.d/httpd 2>/dev/null | head -10"), \
            "любой пользователь с чтением /etc и каталога логов"
    if check == "S1":
        return (f"{NICE}\ncd {logdir} || exit 1\n"
                f'for f in {logglob}; do [ -f "$f" ] || continue\n'
                '  a=$(nice -n 19 $IO timeout 60 sh -c \'zcat -f -- "$1" 2>/dev/null | head -n 1\' _ "$f" | cut -c1-120)\n'
                '  b=$(nice -n 19 $IO timeout 300 sh -c \'zcat -f -- "$1" 2>/dev/null | tail -n 1\' _ "$f" | cut -c1-120)\n'
                '  echo "RANGE $f | $a | $b"\n'
                "done\n"
                f'echo "DONE S1 $(ls {logglob} 2>/dev/null | wc -l)"'), who_logs
    if check == "S2":
        lst = ",".join(names)
        if kind == "string":
            return (f"{NICE}\ncd {logdir} || exit 1\nLIST='{lst}'\n"
                    f'for f in {logglob}; do [ -f "$f" ] || continue\n'
                    '  for n in $(echo "$LIST" | tr "," " "); do\n'
                    "    c=$(nice -n 19 $IO timeout 300 sh -c 'zcat -f -- \"$1\" 2>/dev/null | grep -c -F -- \"$2\"' _ \"$f\" \"$n\")\n"
                    '    [ "$c" != "0" ] && echo "COUNT $f $n $c" && echo "COUNTOK $f $n $c"\n'
                    "  done\n"
                    "done\n"
                    f'echo "DONE S2 $(ls {logglob} 2>/dev/null | wc -l)"'), who_logs
        awk = ('BEGIN{n=split(list,a,","); for(i=1;i<=n;i++) w[a[i]]=1} '
               '{split($7,p,"?"); m=split(p[1],q,"/"); b=q[m]; sub(/\\.php$/,"",b); '
               'if (b in w) {c[b]++; if ($9 ~ /^[23]/) ok[b]++}} '
               'END{for(k in c) {print "COUNT", F, k, c[k]; print "COUNTOK", F, k, ok[k]+0}}')
        return (f"{NICE}\ncd {logdir} || exit 1\nLIST='{lst}'\nAWK='{awk}'\n"
                f'for f in {logglob}; do [ -f "$f" ] || continue\n'
                "  nice -n 19 $IO timeout 300 sh -c 'zcat -f -- \"$1\" 2>/dev/null | awk -v list=\"$2\" -v F=\"$1\" \"$3\"' _ \"$f\" \"$LIST\" \"$AWK\"\n"
                "done\n"
                f'echo "DONE S2 $(ls {logglob} 2>/dev/null | wc -l)"'), who_logs
    if check == "S3":
        n = one or "NAME"
        pre = "# подставьте имя кандидата с ненулевым счётчиком из S2 вместо NAME\n" if not one else ""
        if kind == "string":
            return (f"{NICE}\ncd {logdir} || exit 1\n{pre}NAME='{n}'\n"
                    f"nice -n 19 $IO timeout 600 sh -c 'zcat -f -- {logglob} 2>/dev/null | grep -F -- \"$1\" | cut -c1-160 | head -10' _ \"$NAME\"\n"
                    "# выводятся до 10 строк: замените токены, пароли и ключи на ***"), who_logs
        awk = "{split($7,p,\"?\"); split($4,d,\":\"); print substr(d[1],2), $1, $9, p[1]}"
        return (f"{NICE}\ncd {logdir} || exit 1\n{pre}NAME='{n}'\n"
                "nice -n 19 $IO timeout 600 sh -c 'zcat -f -- " + logglob + " 2>/dev/null | grep -E \"/${1}(\\.php)?[ ?]\" | awk \"$2\" | sort | uniq -c | sort -rn | head -40' _ \"$NAME\" '" + awk + "'\n"
                "# выводится: число обращений, день, IP, код ответа, путь БЕЗ query"), who_logs
    if check == "S4":
        if not apidir:
            return None, "не задан каталог кода: укажите --apidir или server_apidir в конфиге (спросите у пользователя, где лежит код сервиса на сервере)"
        files = " ".join(f"{apidir}/{n}.php" for n in names)
        return (f"ls -l --time-style=long-iso {apidir}/ | head -200\n"
                f"md5sum {files} 2>/dev/null | head -40"), "пользователь с чтением каталога кода"
    if check == "S5":
        return (f"for u in root www-data; do echo \"== crontab $u\"; crontab -u \"$u\" -l 2>/dev/null | grep -v '^[[:space:]]*#' | head -30; done\n"
                f"grep -rIlE '({alt})' /etc/cron* /var/spool/cron 2>/dev/null | head -20\n"
                "systemctl list-timers --all --no-pager 2>/dev/null | head -30\n"
                f"grep -rIlE '({alt})' /etc/systemd/system /lib/systemd/system 2>/dev/null | head -20"), "root (для crontab -u других пользователей)"
    if check == "S6":
        dirs = c.get("scan_dirs")
        if not dirs:
            return None, "не заданы каталоги для поиска: укажите --scan-dirs или server_scan_dirs (где на сервере лежат скрипты и конфиги сервиса)"
        return (f"{NICE}\nnice -n 19 $IO timeout 120 grep -rIlE '({alt})' {dirs.replace(',', ' ')} "
                "--include='*.php' --include='*.conf' --include='*.sh' --include='*.lua' --include='*.py' --include='*.js' 2>/dev/null | head -40"), \
            "пользователь с чтением указанных каталогов"
    raise SystemExit("неизвестная проверка: " + check)


def cmd_plan(_):
    for k in ORDER:
        print(f"{k}: {CHECKS[k][0]}\n     нагрузка: {CHECKS[k][1]}")
    print("\nОбщие вопросы без команд (спросить словами): какие серверы и хосты; какой веб-сервер и где логи; как деплоится код; "
          "есть ли потребители вне известных репозиториев (партнёры, мониторинг, внутренние скрипты); работает ли сервис в контейнере.")
    print("Универсальность: кандидаты - эндпоинты (--kind endpoint, по access-логам) или любые строки (--kind string: функции, ключи, таблицы по произвольным логам).")
    return 0


def cmd_cmd(args):
    check = args[0]
    names = parse_names(args)
    if not names:
        print("нет имён кандидатов (--from-md или --names)")
        return 1
    cfg = read_config(args)
    c = {"logdir": opt(args, "--logdir", cfg.get("server_logdir", "/var/log/nginx")),
         "logglob": opt(args, "--logglob", cfg.get("server_logglob", "*access*")),
         "apidir": opt(args, "--apidir", cfg.get("server_apidir")),
         "scan_dirs": opt(args, "--scan-dirs", cfg.get("server_scan_dirs")),
         "marker": opt(args, "--marker", cfg.get("server_marker"))}
    for k, v in c.items():
        if v and not SAFE.fullmatch(v):
            print(f"недопустимые символы в параметре {k} (разрешены буквы, цифры, _ . / * ? , -)")
            return 1
    kind = opt(args, "--kind", "endpoint")
    host = opt(args, "--host", "<сервер>")
    body, who = build(check, names, c, opt(args, "--name"), kind)
    if body is None:
        print(who)
        return 3
    title, load = CHECKS[check]
    print(f"Проверка {check}: {title}")
    print(f"Где: {host}. Под кем: {who}")
    print(f"Нагрузка: {load}. Команда только читает, ничего не меняет.")
    print("```sh\n" + body + "\n```")
    print("Пришлите вывод целиком (до ~60 строк). Если встретятся токены, пароли или ключи, замените значения на ***.")
    return 0


SECRET = re.compile(r"(?i)\b(token|auth_token|password|passwd|pass|secret|api[_-]?key|key)=([^&\s\"']+)")
HEX = re.compile(r"\b[0-9a-fA-F]{32,}\b")
MD5LINE = re.compile(r"^[0-9a-f]{32}\s{2}\S+")


def cmd_ingest(args):
    task_dir, host, check, src = Path(args[0]), args[1], args[2], Path(args[3])
    if check not in CHECKS:
        print("неизвестная проверка")
        return 1
    red, out_lines = 0, []
    for line in src.read_text(encoding="utf-8", errors="ignore").splitlines():
        line, n1 = SECRET.subn(lambda m: f"{m.group(1)}=***", line)
        n2 = 0
        if not MD5LINE.match(line):  # строки md5sum (S4) не трогаем: контрольные суммы нужны для сравнения
            line, n2 = HEX.subn("***", line)
        red += n1 + n2
        out_lines.append(line)
    text = "\n".join(out_lines) + "\n"
    out = task_dir / "server-evidence"
    out.mkdir(parents=True, exist_ok=True)
    (out / f"{host}__{check}.txt").write_text(text, encoding="utf-8")
    counts = len(re.findall(r"(?m)^COUNT ", text))
    ranges = len(re.findall(r"(?m)^RANGE ", text))
    print(f"сохранено {out}/{host}__{check}.txt ({len(text)} байт); скрыто секретов: {red}; COUNT: {counts}; RANGE: {ranges}")
    if check in ("S1", "S2") and not re.search(rf"(?m)^DONE {check} \d+", text):
        print(f"ВНИМАНИЕ: нет завершающей строки DONE {check}: вывод неполный или не по команде, попросите повторить команду как есть")
        return 2
    return 0


def cmd_status(args):
    d = Path(args[0]) / "server-evidence"
    for h in [x for x in opt(args, "--hosts", "").split(",") if x]:
        got = [c for c in ORDER if (d / f"{h}__{c}.txt").exists()]
        print(f"{h}: получено {','.join(got) or '-'}; осталось {','.join(c for c in ORDER if c not in got) or '-'}")
    return 0


def md5_of(path: Path):
    return hashlib.md5(path.read_bytes()).hexdigest()


def cmd_summary(args):
    d = Path(args[0]) / "server-evidence"
    names = parse_names(args[1:])
    tot, ok = {}, {}
    files = sorted(d.glob("*__S2.txt")) if d.exists() else []
    for f in files:
        host = f.name.split("__")[0]
        for m in re.finditer(r"(?m)^(COUNT|COUNTOK)\s+(\S+)\s+(\S+)\s+(\d+)\s*$", f.read_text(encoding="utf-8")):
            tgt = tot if m.group(1) == "COUNT" else ok
            tgt.setdefault(m.group(3), {}).setdefault(host, 0)
            tgt[m.group(3)][host] += int(m.group(4))
    hosts = sorted({f.name.split("__")[0] for f in files})
    for f in sorted(d.glob("*__S1.txt")) if d.exists() else []:
        print(f"{f.name}: " + " ; ".join(l[6:] for l in f.read_text(encoding="utf-8").splitlines() if l.startswith("RANGE "))[:400])
    print("| кандидат | " + " | ".join(f"{h}: всего / успешных (2xx,3xx)" for h in hosts) + " | вердикт по серверным логам |\n|---|" + "---|" * (len(hosts) + 1))
    for n in (names or sorted(tot)):
        row = [(tot.get(n, {}).get(h, 0), ok.get(n, {}).get(h, 0)) for h in hosts]
        if any(o for _, o in row):
            v = "ЕСТЬ УСПЕШНЫЕ ОБРАЩЕНИЯ: не удалять, разобрать вызывающего (S3)"
        elif any(t for t, _ in row):
            v = "только неуспешные ответы (404/403/...): вероятно сканеры или уже отсутствующий файл; проверить S3"
        else:
            v = "обращений нет в полученных логах"
        print(f"| {n} | " + " | ".join(f"{t} / {o}" for t, o in row) + f" | {v} |")
    print("Нулевой счётчик значим только если периоды логов (S1) покрывают самый редкий цикл (месяц и больше) на ВСЕХ хостах.")
    repo = opt(args, "--repo-dir")
    if repo:
        for f in sorted(d.glob("*__S4.txt")):
            host = f.name.split("__")[0]
            print(f"\nСравнение md5 ({host}) с репозиторием `{repo}`:")
            for line in f.read_text(encoding="utf-8").splitlines():
                m = re.match(r"^([0-9a-f]{32})\s{2}(\S+)", line)
                if m:
                    local = next(iter(Path(repo).rglob(Path(m.group(2)).name)), None)
                    state = "нет в репозитории (файл только на сервере)" if local is None else ("совпадает" if md5_of(local) == m.group(1) else "ОТЛИЧАЕТСЯ от репозитория")
                    print(f"- {Path(m.group(2)).name}: {state}")
    return 0


def cmd_save_config(args):
    cfg = Path(".docs/flow-config.md")
    text = cfg.read_text(encoding="utf-8") if cfg.is_file() else ""
    for kv in args:
        k, _, v = kv.partition("=")
        if not re.fullmatch(r"server_[a-z_]+", k) or not SAFE.fullmatch(v):
            print(f"отклонено: {kv}")
            return 1
        if re.search(rf"(?m)^{k}:", text):
            text = re.sub(rf"(?m)^{k}:.*$", f"{k}: {v}", text)
        else:
            text = text.rstrip("\n") + f"\n{k}: {v}\n"
    cfg.parent.mkdir(parents=True, exist_ok=True)
    cfg.write_text(text, encoding="utf-8")
    print("сохранено в .docs/flow-config.md:", ", ".join(args))
    return 0


def main():
    cmds = {"plan": cmd_plan, "cmd": cmd_cmd, "ingest": cmd_ingest, "status": cmd_status, "summary": cmd_summary, "save-config": cmd_save_config}
    if len(sys.argv) < 2 or sys.argv[1] not in cmds:
        print(__doc__)
        return 64
    return cmds[sys.argv[1]](sys.argv[2:])


if __name__ == "__main__":
    sys.exit(main())
