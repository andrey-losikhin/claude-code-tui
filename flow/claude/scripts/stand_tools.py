#!/usr/bin/env python3
"""Адрес локального стенда для UI-тестов: проверка доступности, поиск нового адреса, сохранение в конфиг репозитория.

stand_tools.py probe [--config .docs/flow-config.md]   печатает кандидатов и HTTP-код каждого (первым - stand_url из конфига)
stand_tools.py save <url> [--config .docs/flow-config.md]   записывает `stand_url: <url>` в конфиг (вызывать после подтверждения пользователя)

Кандидаты: stand_url из конфига; локальные адреса из CLAUDE.md, README, docker-compose*.yml, nginx-конфигов
(localhost, 127.*, *.test, *.local, *.localhost, host.docker.internal, имена без точки); server_name из nginx-конфигов.
Нелокальные адреса никогда не проверяются и не предлагаются.
"""
import re
import subprocess
import sys
from pathlib import Path

LOCAL = re.compile(r"^(localhost|127\.\d+\.\d+\.\d+|host\.docker\.internal|[^.]+|.*\.(test|local|localhost))$")
URL_RE = re.compile(r"https?://([A-Za-z0-9._-]+)(:\d+)?(/[^\s\"')>]*)?")
SOURCES = ["CLAUDE.md", "AGENTS.md", "README.md", "docker-compose*.yml", "docker-compose*.yaml", "*.nginx", "nginx/**/*.conf", "docker/**/*.conf"]


def is_local(host: str) -> bool:
    return bool(LOCAL.match(host))


def read_stand(cfg: Path):
    if cfg.is_file():
        m = re.search(r"(?m)^stand_url:\s*(\S+)", cfg.read_text(encoding="utf-8"))
        return m.group(1) if m else None
    return None


def candidates(cfg: Path):
    found, seen = [], set()
    cur = read_stand(cfg)
    if cur:
        found.append((cur, "конфиг"))
        seen.add(cur)
    for pattern in SOURCES:
        for f in Path(".").glob(pattern):
            if not f.is_file() or f.stat().st_size > 400_000 or re.search(r"prod|stage|staging", f.name, re.I):
                continue  # боевые и stage-конфигурации не используются как источник адреса
            text = f.read_text(encoding="utf-8", errors="ignore")
            for m in URL_RE.finditer(text):
                host, port = m.group(1), m.group(2) or ""
                if is_local(host):
                    scheme = "https" if text[m.start():m.start() + 5] == "https" else "http"
                    url = f"{scheme}://{host}{port}"
                    if url not in seen:
                        seen.add(url)
                        found.append((url, str(f)))
            for m in re.finditer(r"server_name\s+([^;]+);", text):
                for host in m.group(1).split():
                    if is_local(host) and host != "_":
                        for scheme in ("https", "http"):
                            url = f"{scheme}://{host}"
                            if url not in seen:
                                seen.add(url)
                                found.append((url, f"{f} (server_name)"))
    return found


def http_code(url: str) -> str:
    r = subprocess.run(["curl", "-k", "-s", "-o", "/dev/null", "-m", "6", "-w", "%{http_code}", url],
                       capture_output=True, text=True)
    return r.stdout.strip() or "000"


def main():
    if len(sys.argv) < 2 or sys.argv[1] not in ("probe", "save"):
        print(__doc__)
        return 64
    args = sys.argv[2:]
    cfg = Path(".docs/flow-config.md")
    if "--config" in args:
        cfg = Path(args[args.index("--config") + 1])
    if sys.argv[1] == "save":
        url = args[0]
        if not is_local(URL_RE.match(url).group(1) if URL_RE.match(url) else ""):
            print("отказ: адрес нелокальный")
            return 2
        text = cfg.read_text(encoding="utf-8") if cfg.is_file() else ""
        if re.search(r"(?m)^stand_url:", text):
            text = re.sub(r"(?m)^stand_url:.*$", f"stand_url: {url}", text)
        else:
            text = text.rstrip("\n") + f"\nstand_url: {url}\n"
        cfg.parent.mkdir(parents=True, exist_ok=True)
        cfg.write_text(text, encoding="utf-8")
        print(f"saved stand_url: {url}")
        return 0
    cands = candidates(cfg)
    if not cands:
        print("кандидатов нет: спроси пользователя адрес стенда")
        return 1
    ok = None
    for url, src in cands[:12]:
        code = http_code(url)
        print(f"{code}\t{url}\t({src})")
        if ok is None and code not in ("000", "502", "503", "504"):
            ok = url
    print(f"РАБОЧИЙ: {ok}" if ok else "РАБОЧЕГО НЕТ: стенд не поднят или адрес изменился")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
