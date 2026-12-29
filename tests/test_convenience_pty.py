"""Exit confirmation, chats of the previous run, hidden projects, hits in search, two windows."""
from pathlib import Path
exec((Path(__file__).parent / 'support.py').read_text())
exec((Path(__file__).parent / 'screen.py').read_text())


def shown(tui, text):
    return any(text in line for line in screen(tui))


with tempfile.TemporaryDirectory(prefix='claude-convenience-') as directory:
    root = Path(directory)
    for name in ('bin', 'home', 'config', 'project', 'other'):
        (root / name).mkdir()
    config = root / 'config/claude-code-tui/config.json'
    config.parent.mkdir()
    config.write_text(json.dumps({'projects': [str(root / 'project'), str(root / 'other')]}))
    left = config.parent / 'open-chats'
    launches, busy, notices = root / 'launches', root / 'busy', root / 'notices'
    fake = root / 'bin/claude'
    fake.write_text(r'''#!/usr/bin/python3
import json, os, pathlib, select, shlex, subprocess, sys, tty
tty.setraw(0)
arg = next(a for a in sys.argv if a.startswith(('--session-id=', '--resume=')))
id = arg.split('=', 1)[1]
settings = json.loads(sys.argv[sys.argv.index('--settings') + 1])
command = shlex.split(settings['hooks']['Stop'][0]['hooks'][0]['command'])
def emit(event):
    payload = {'session_id': id, 'hook_event_name': event, 'prompt_id': 'p1'}
    subprocess.run(command, input=json.dumps(payload).encode(), check=True)
emit('SessionStart')
history = pathlib.Path(os.environ['HOME']) / '.claude/projects/synthetic'
history.mkdir(parents=True, exist_ok=True)
log = history / (id + '.jsonl')
if not log.exists():
    rows = [{'sessionId': id, 'cwd': os.getcwd(), 'aiTitle': 'SECRET TITLE'}]
    for kind, text in [('user', 'QUESTION BEFORE'), ('assistant', 'First needle here'),
                       ('user', 'QUESTION AFTER'), ('assistant', 'Second needle there')]:
        rows.append({'type': kind, 'message': {'content': text}})
    log.write_text(''.join(json.dumps(row) + '\n' for row in rows))
with open(os.environ['LAUNCHES'], 'a') as f: f.write(json.dumps({'id': id, 'arg': arg, 'pid': os.getpid()}) + '\n')
busy = pathlib.Path(os.environ['BUSY'])
state = False
while True:
    if busy.exists() != state:
        state = not state
        emit('UserPromptSubmit' if state else 'Stop')
    if select.select([0], [], [], 0.02)[0] and not os.read(0, 4096): break
''')
    fake.chmod(0o755)
    notifier = root / 'bin/notify-send'
    notifier.write_text('#!/usr/bin/python3\nimport os, sys\nopen(os.environ["NOTICES"], "a").write("|".join(sys.argv[1:]) + "\\n")\n')
    notifier.chmod(0o755)
    env = dict(os.environ, CCT_USAGE='0', HOME=str(root / 'home'), XDG_CONFIG_HOME=str(root / 'config'),
               XDG_DATA_HOME=str(root / 'data'), PATH=str(root / 'bin'), TERM='xterm-256color',
               LAUNCHES=str(launches), BUSY=str(busy), NOTICES=str(notices))

    def cfg():
        return json.loads(config.read_text())

    tui = Tui(env)
    second = None
    try:
        assert not shown(tui, 'прошлые чаты')
        # Hiding is undone with one key; the palette brings back any hidden project.
        tui.send(b'x')
        tui.wait(lambda: len(cfg().get('hidden_projects', [])) == 1)
        hidden = cfg()['hidden_projects'][0]
        assert hidden not in cfg()['projects']
        tui.wait(lambda: shown(tui, 'Проект скрыт'))
        tui.send('г'.encode())
        tui.wait(lambda: cfg()['hidden_projects'] == [] and hidden in cfg()['projects'])
        tui.send(b'x')
        tui.wait(lambda: len(cfg()['hidden_projects']) == 1)
        tui.send(b'\x1bk')
        tui.wait(lambda: shown(tui, 'Команды:'))
        tui.send('скрытые\r'.encode())
        tui.wait(lambda: shown(tui, 'Скрытые проекты: '))
        tui.wait(lambda: shown(tui, 'Enter вернуть'))
        tui.send(b'\r')
        tui.wait(lambda: cfg()['hidden_projects'] == [])
        print('PASS: a hidden project returns with U and from the palette')

        # Two windows: neither loses what the other one saved.
        second = Tui(env)
        second.send(b'\x1bk')
        second.wait(lambda: shown(second, 'Команды:'))
        second.send('desktop\r'.encode())
        second.wait(lambda: cfg()['desktop_notifications'])
        tui.send(b'x')
        tui.wait(lambda: len(cfg()['hidden_projects']) == 1)
        assert cfg()['desktop_notifications'], 'The first window undid the change of the second'
        tui.send(b'u')
        tui.wait(lambda: cfg()['hidden_projects'] == [])
        second.send(b'\x1bq')
        second.finish()
        print('PASS: two windows keep each other\'s settings')

        tui.send(b'\x1bk')
        tui.wait(lambda: shown(tui, 'Команды:'))
        tui.send('desktop\r'.encode())
        tui.wait(lambda: shown(tui, 'Desktop уведомления: '))
        for count in (1, 2):
            tui.send(b'\x1bn')
            tui.wait(lambda: shown(tui, 'Новый чат'))
            tui.send(b'\r')
            tui.wait(lambda: len(records(launches)) == count)
        first_ids = [r['id'] for r in records(launches)]
        tui.wait(lambda: sum('SECRET TITLE' in line for line in screen(tui)) >= 2)

        # A working chat stops the exit until it is confirmed.
        busy.touch()
        tui.wait(lambda: shown(tui, 'работает'))
        tui.send(b'\x1bq')
        tui.wait(lambda: shown(tui, 'Чаты ещё работают'))
        tui.send(b'\x1b')
        tui.wait(lambda: not shown(tui, 'Чаты ещё работают'))
        assert all(alive(r['pid']) for r in records(launches))
        busy.unlink()
        tui.wait(lambda: notices.exists() and notices.read_text().endswith('\n'))
        notice = notices.read_text().splitlines()[0]
        assert '|--|Claude Code|' in notice and 'SECRET' not in notice, notice
        assert any(name in notice for name in ('project: ', 'other: ')), notice
        tui.wait(lambda: not shown(tui, 'работает'))
        print('PASS: exit asks about working chats, the notification names agent and project')

        # Hits in search: context, the next hit and highlighting do not open the chat.
        tui.send(b'\x1bf\t \x1b[200~needle\x1b[201~')
        tui.wait(lambda: shown(tui, 'По всему'))
        tui.wait(lambda: shown(tui, 'First needle here'))
        tui.send(b'\x1b[B\x1b[C')
        tui.wait(lambda: shown(tui, 'совпадение 1 из 2'))
        tui.wait(lambda: shown(tui, 'QUESTION BEFORE') and shown(tui, 'QUESTION AFTER'))
        tui.send(b'\x1b[C')
        tui.wait(lambda: shown(tui, 'совпадение 2 из 2'))
        tui.send(b'\x1b[C')
        tui.send(b'\x1b[D')
        tui.wait(lambda: shown(tui, 'совпадение 1 из 2'))
        tui.send(b'\x1b')
        tui.wait(lambda: not shown(tui, 'совпадение 1 из 2') and shown(tui, 'Поиск чатов'))
        tui.send(b'\x1b')
        assert len(records(launches)) == 2
        print('PASS: search shows every hit with its neighbours')

        # A confirmed exit; the next run offers the same chats and resumes them.
        busy.touch()
        tui.wait(lambda: shown(tui, 'работает'))
        tui.send(b'\x1bq')
        tui.wait(lambda: shown(tui, 'Чаты ещё работают'))
        tui.send(b'\r')
        tui.finish()
        busy.unlink()
        tui = Tui(env)
        tui.wait(lambda: shown(tui, 'прошлые чаты: 2'))
        assert len(records(launches)) == 2, 'Chats must not start by themselves'
        # Leaving without opening them keeps the offer.
        tui.send(b'\x1bq')
        tui.finish()
        tui = Tui(env)
        tui.wait(lambda: shown(tui, 'прошлые чаты: 2'))
        # Another window opened now must not offer the chats of this one.
        second = Tui(env)
        assert not shown(second, 'прошлые чаты')
        second.send(b'\x1bq')
        second.finish()
        tui.send(b'\x1bo')
        tui.wait(lambda: shown(tui, 'Открыть прошлые чаты: 2'))
        tui.send(b'\r')
        tui.wait(lambda: len(records(launches)) == 4)
        again = records(launches)[2:]
        # Both start at once, so the order of the records is not fixed.
        assert {r['arg'] for r in again} == {f'--resume={id}' for id in first_ids}, again
        # A killed window leaves its chats too.
        tui.wait(lambda: any(set(first_ids) <= {c['id'] for c in json.loads(f.read_text() or '{}').get('chats', [])}
                             for f in left.glob('*.json')))
        tui.cleanup()
        tui = Tui(env)
        tui.wait(lambda: shown(tui, 'прошлые чаты: 2'))
        tui.send(b'\x1bo')
        tui.wait(lambda: shown(tui, 'Открыть прошлые чаты: 2'))
        tui.send(b'\r')
        tui.wait(lambda: len(records(launches)) == 6)
        for closed in (1, 2):
            tui.send(b'\x1b[5;3~\x1bx')
            tui.wait(lambda: sum(not alive(r['pid']) for r in records(launches)[4:]) == closed)
        tui.send(b'\x1bq')
        tui.finish()
        assert not list(left.glob('*.json')), 'Closed chats must not be offered'
        print('PASS: chats of the previous run are offered after exit, kill and an ignored offer')
    finally:
        tui.cleanup()
        if second:
            second.cleanup()
