#!/usr/bin/env python3
"""Renders README screenshots from synthetic data: docs/images/<scene>.<language>.png.

Needs a debug build, tmux, nvim, Pillow and a Nerd Font Mono (FONT overrides the path).
Everything runs in a temporary HOME with a fake `claude`; no real chat is ever read.
"""
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time
import unicodedata
import uuid

from PIL import Image, ImageDraw, ImageFont

REPO = Path(__file__).resolve().parents[1]
BINARY = REPO/"target/debug/vertuhai"
FONT = os.environ.get("FONT", "/usr/share/fonts/TTF/MesloLGSNerdFontMono-Regular.ttf")
WIDTH, HEIGHT, SIZE = 150, 40, 22
BACKGROUND, FOREGROUND = (21, 21, 30), (205, 208, 220)
BASIC = ["15151e", "f7768e", "73e2b8", "e0af68", "7aa2f7", "b4a1ff", "7dcfff", "a9b1d6",
         "565f89", "ff8ca0", "8ff0cb", "ffc777", "9abdff", "cbbdff", "a4e0ff", "e6e8f0"]

FAKE = r'''#!/usr/bin/python3
import json, os, shlex, subprocess, sys, time, tty
tty.setraw(0)
args = sys.argv[1:]
sid = next(a.split('=', 1)[1] for a in args if a.startswith(('--session-id=', '--resume=')))
settings = json.loads(args[args.index('--settings') + 1])
chat = json.load(open(os.environ['DEMO']))[sid]
def report(command, **fields):
    subprocess.run(shlex.split(command), input=json.dumps(dict(session_id=sid, **fields)).encode(), check=True)
def hook(name, agent=None):
    fields = dict(agent_id=agent, agent_type=agent) if agent else {}
    report(settings['hooks'][name][0]['hooks'][0]['command'], hook_event_name=name, **fields)
hook('SessionStart')
hook('UserPromptSubmit')
for agent in chat['agents']:
    hook('SubagentStart', agent)
now = int(time.time())
report(settings['statusLine']['command'], model={'display_name': 'Demo model'}, effort={'level': 'high'},
       context_window={'used_percentage': chat['context']},
       rate_limits={'five_hour': {'used_percentage': 38, 'resets_at': now + 8000},
                    'seven_day': {'used_percentage': 61, 'resets_at': now + 260000}})
if chat['done']:
    hook('Stop')
os.write(1, b'\x1b[2J\x1b[H' + chat['text'].replace('\n', '\r\n').encode())
while os.read(0, 4096):
    pass
'''

TEXT = {
    "en": {
        "stages": ("Development", "Testing"),
        "titles": ("Add retry to payment webhooks", "Webhook retry tests", "Speed up order search",
                   "Dark theme for settings", "Release checklist", "Fix login redirect"),
        "ask": "Webhooks are lost when the shop is down. Add a retry.",
        "answer": ("I will retry with a growing delay and store every attempt.",
                   "Plan", "1. Table for attempts, one row per delivery",
                   "2. Worker with delays of 1, 5 and 30 minutes", "3. Alert after the last failure",
                   "Two review agents are checking the plan."),
        "note": "# Payment webhooks\n\n- limit: 3 attempts\n- ask the shop team about idempotency keys\n- rollout after Thursday\n",
        "history": "The retry worker takes pending webhooks and repeats the delivery",
        "query": "webhook",
    },
    "ru": {
        "stages": ("Разработка", "Тесты"),
        "titles": ("Повтор платёжных вебхуков", "Тесты повтора вебхуков", "Ускорить поиск заказов",
                   "Тёмная тема настроек", "Чек-лист релиза", "Починить редирект входа"),
        "ask": "Вебхуки теряются, когда магазин недоступен. Добавь повтор.",
        "answer": ("Сделаю повтор с растущей паузой и сохраню каждую попытку.",
                   "План", "1. Таблица попыток, одна строка на доставку",
                   "2. Обработчик с паузами 1, 5 и 30 минут", "3. Уведомление после последней неудачи",
                   "Два агента ревью проверяют план."),
        "note": "# Платёжные вебхуки\n\n- лимит: 3 попытки\n- спросить команду магазина про ключи идемпотентности\n- выкладка после четверга\n",
        "history": "Обработчик повтора берёт вебхуки в очереди и повторяет доставку",
        "query": "вебхук",
    },
}


def colour(code, default):
    if code is None:
        return default
    if isinstance(code, tuple):
        return code
    if code < 16:
        return tuple(bytes.fromhex(BASIC[code]))
    if code < 232:
        code -= 16
        return tuple(0 if v == 0 else 55 + 40 * v for v in (code // 36, code // 6 % 6, code % 6))
    return (8 + 10 * (code - 232),) * 3


def draw(ansi, path):
    font = ImageFont.truetype(FONT, SIZE)
    missing = bytes(font.getmask("\U0010fffe"))
    fonts = {}

    def font_for(char):
        """Another installed font for a character the main one lacks."""
        if char not in fonts:
            fonts[char] = font
            if bytes(font.getmask(char)) == missing:
                found = subprocess.run(["fc-match", "-f", "%{file}", f"monospace:charset={ord(char):x}"],
                                       stdout=subprocess.PIPE, text=True, check=True).stdout
                fonts[char] = ImageFont.truetype(found, SIZE)
        return fonts[char]

    cell = round(font.getlength("M"))
    ascent, descent = font.getmetrics()
    line_height, margin = ascent + descent, 24
    image = Image.new("RGB", (cell * WIDTH + 2 * margin, line_height * HEIGHT + 2 * margin), BACKGROUND)
    canvas = ImageDraw.Draw(image)
    fg = bg = None
    bold = reverse = dim = False
    for row, line in enumerate(ansi.split("\n")[:HEIGHT]):
        column = 0
        for part in re.split(r"(\x1b\[[0-9;:]*m|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\))", line):
            if part.startswith("\x1b]"):
                continue
            if part.startswith("\x1b["):
                codes = [int(n or 0) for n in re.split("[;:]", part[2:-1])]
                while codes:
                    code = codes.pop(0)
                    if code == 0:
                        fg = bg = None
                        bold = reverse = dim = False
                    elif code in (1, 2, 22):
                        bold, dim = code == 1, code == 2
                    elif code in (7, 27):
                        reverse = code == 7
                    elif code in (38, 48):
                        kind = codes.pop(0)
                        value = codes.pop(0) if kind == 5 else tuple(codes.pop(0) for _ in range(3))
                        fg, bg = (value, bg) if code == 38 else (fg, value)
                    elif 30 <= code <= 37 or 90 <= code <= 97:
                        fg = code - 30 if code < 90 else code - 82
                    elif 40 <= code <= 47 or 100 <= code <= 107:
                        bg = code - 40 if code < 100 else code - 92
                    elif code == 39:
                        fg = None
                    elif code == 49:
                        bg = None
                continue
            for char in part:
                if unicodedata.combining(char):
                    continue
                wide = 2 if unicodedata.east_asian_width(char) in "WF" else 1
                ink, paper = colour(fg, FOREGROUND), colour(bg, BACKGROUND)
                if reverse:
                    ink, paper = paper, ink
                if dim:
                    ink = tuple((a + b) // 2 for a, b in zip(ink, paper))
                x, y = margin + column * cell, margin + row * line_height
                if paper != BACKGROUND:
                    canvas.rectangle((x, y, x + cell * wide - 1, y + line_height - 1), fill=paper)
                if char != " ":
                    canvas.text((x, y + ascent), char, font=font_for(char), fill=ink, anchor="ls",
                                stroke_width=0.4 if bold else 0, stroke_fill=ink)
                column += wide
    path.parent.mkdir(parents=True, exist_ok=True)
    image.quantize(128).save(path, optimize=True)


def shoot(language, output):
    text = TEXT[language]
    with tempfile.TemporaryDirectory(prefix="vertuhai-demo-") as directory:
        root = Path(directory)
        home = root/"home/demo"
        work = home/"work"
        history = home/".claude/projects/demo"
        notes = home/"knowledge-base/claude-code-tui/notes"
        config = root/"config/claude-code-tui"
        for folder in (history, notes, config, root/"bin", root/"run"):
            folder.mkdir(parents=True)
        for project in ("shop-api", "web-admin", "docs-site"):
            (work/project).mkdir(parents=True)
        for slug, stage in zip(("webhook-retry", "order-search"), text["stages"]):
            task = work/"shop-api/.docs/tasks"/slug
            task.mkdir(parents=True)
            (task/"flow-state.md").write_text(f"| 3 {stage} | в работе |\n")
        ids = [str(uuid.uuid5(uuid.NAMESPACE_URL, f"demo-{n}")) for n in range(6)]
        projects = ("shop-api", "shop-api", "shop-api", "web-admin", "docs-site", "web-admin")
        flows = {ids[0]: "webhook-retry", ids[1]: "webhook-retry", ids[2]: "order-search"}
        for n, (sid, project, title) in enumerate(zip(ids, projects, text["titles"])):
            common = {"sessionId": sid, "cwd": str(work/project)}
            answer = text["history"] if n < 2 else title
            rows = [{"type": "user", "aiTitle": title, "message": {"content": title}},
                    {"type": "assistant", "message": {"usage": {"input_tokens": 48000 + 17000 * n},
                                                      "content": [{"type": "text", "text": answer}]}}]
            path = history/f"{sid}.jsonl"
            path.write_text("".join(json.dumps({**common, **row}) + "\n" for row in rows))
            stamp = time.time() - 600 * (n + 1)
            os.utime(path, (stamp, stamp))
        (notes/f"{ids[0]}.md").write_text(text["note"])
        answer = text["answer"]
        dialogue = (f"\n \x1b[48;5;236m > {text['ask']} \x1b[0m\n\n \x1b[38;2;217;119;87m●\x1b[0m {answer[0]}\n\n"
                    f"   \x1b[1m{answer[1]}\x1b[0m\n" + "".join(f"   {line}\n" for line in answer[2:5])
                    + f"\n \x1b[38;2;115;226;184m●\x1b[0m {answer[5]}\n\n \x1b[2m>\x1b[0m ")
        demo = {sid: {"text": dialogue if n == 0 else f"\n ● {title}\n\n > ", "context": 43 if n == 0 else 20 + n,
                      "agents": ["z-review-logic", "z-sql-auditor"] if n == 0 else [], "done": n != 0}
                for n, (sid, title) in enumerate(zip(ids, text["titles"]))}
        (root/"demo.json").write_text(json.dumps(demo))
        (config/"config.json").write_text(json.dumps({
            "projects": [str(work/p) for p in ("shop-api", "web-admin", "docs-site")], "session_flows": flows,
            "orange_accent": True, "layout": {"sidebar_percent": 34, "chat_percent": 66, "projects_percent": 0,
            "monitor_visible": True, "project_visible": False, "right_width": 28}}))
        (config/"usage-enabled").touch()
        fake = root/"bin/claude"
        fake.write_text(FAKE)
        fake.chmod(0o755)
        env = {"HOME": str(home), "XDG_CONFIG_HOME": str(root/"config"), "XDG_RUNTIME_DIR": str(root/"run"),
               "PATH": f"{root}/bin:/usr/bin:/bin", "TERM": "xterm-256color", "COLORTERM": "truecolor",
               "LC_ALL": "C.UTF-8", "CCT_LANG": language, "DEMO": str(root/"demo.json"), "TMUX_TMPDIR": str(root/"run")}

        def tmux(*arguments):
            return subprocess.run(["tmux", "-f", "/dev/null", "-L", "demo", *arguments], env=env, check=True,
                                  stdout=subprocess.PIPE, text=True, timeout=20).stdout

        def wait(expected):
            end = time.monotonic() + 15
            while time.monotonic() < end:
                if expected in tmux("capture-pane", "-p", "-t", "demo"):
                    time.sleep(0.5)
                    return
                time.sleep(0.1)
            raise SystemExit(f"{language}: no {expected!r}\n" + tmux("capture-pane", "-p", "-t", "demo"))

        def save(scene):
            screen = tmux("capture-pane", "-e", "-p", "-t", "demo")
            assert str(root) not in screen, "a temporary path is visible"
            draw(screen, output/f"{scene}.{language}.png")

        def key(*keys):
            tmux("send-keys", "-t", "demo", *keys)
            time.sleep(0.4)

        tmux("new-session", "-d", "-s", "demo", "-x", str(WIDTH), "-y", str(HEIGHT), str(BINARY))
        try:
            tmux("set", "-g", "status", "off")
            tmux("set", "-s", "escape-time", "0")
            tmux("resize-window", "-t", "demo", "-x", str(WIDTH), "-y", str(HEIGHT))
            wait(text["titles"][0][:12])
            for n in (3, 2, 1, 0):
                key("M-s")
                tmux("send-keys", "-t", "demo", "-l", text["titles"][n])
                time.sleep(0.5)
                key("Enter")
                wait(f"● {text['titles'][n]}" if n else answer[5])
            key("M-m")
            wait(text["note"].split("\n")[0])
            key("M-2")
            save("workspace")
            key("M-Space")
            time.sleep(0.4)
            save("task-menu")
            key("Escape")
            key("M-f")
            tmux("send-keys", "-t", "demo", "-l", text["query"])
            key("Tab")
            key("Space")
            wait({"en": "Full content · 0", "ru": "По всему · 0"}[language])
            key("Tab")
            key("Right")
            wait("1 " + {"en": "of", "ru": "из"}[language])
            save("search")
        finally:
            subprocess.run(["tmux", "-L", "demo", "kill-server"], env=env, check=False)


if __name__ == "__main__":
    for name in sys.argv[1:] or TEXT:
        shoot(name, REPO/"docs/images")
        print(f"docs/images/*.{name}.png")
