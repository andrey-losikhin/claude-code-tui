"""Startup with a long synthetic history and closing of a CLI that ignores SIGTERM."""
from pathlib import Path
exec((Path(__file__).parent / 'support.py').read_text())
exec((Path(__file__).parent / 'screen.py').read_text())


def shown(tui, text):
    return any(text in line for line in screen(tui))


with tempfile.TemporaryDirectory(prefix='claude-startup-') as directory:
    root = Path(directory)
    history = root / 'home/.claude/projects/synthetic'
    history.mkdir(parents=True)
    (root / 'config').mkdir()
    (root / 'bin').mkdir()
    (root / 'saved-project').mkdir()
    launches = root / 'launches'
    fake = root / 'bin/claude'
    # Records whether the previous process with the same chat is still alive.
    fake.write_text('''#!/usr/bin/python3
import json, os, signal, sys, tty
signal.signal(signal.SIGTERM, signal.SIG_IGN)
path = os.environ['LAUNCHES']
old = [json.loads(line)['pid'] for line in open(path)] if os.path.exists(path) else []
def alive(pid):
    try: os.kill(pid, 0); return True
    except ProcessLookupError: return False
with open(path, 'a') as f:
    f.write(json.dumps({'pid': os.getpid(), 'args': sys.argv[1:], 'alive': [p for p in old if alive(p)]}) + '\\n')
tty.setraw(0)
os.write(1, b'CHAT_READY')
while os.read(0, 4096): pass
''')
    fake.chmod(0o755)
    filler = (json.dumps({'type': 'assistant', 'message': 'x' * 2000}) + '\n') * 1000
    for index in range(60):
        (history / f'chat-{index}.jsonl').write_text(json.dumps(
            {'sessionId': f'chat-{index}', 'cwd': str(root / 'saved-project'),
             'customTitle': f'SAVED-{index}'}) + '\n' + filler)
    env = dict(os.environ, HOME=str(root / 'home'), XDG_CONFIG_HOME=str(root / 'config'),
               PATH=str(root / 'bin'), TERM='xterm-256color', LAUNCHES=str(launches))

    tui = Tui(env, wait_history=False)
    try:
        # Never drawn if the first frame waits for the history.
        tui.wait(lambda: shown(tui, 'История загружается'))
        assert not shown(tui, 'SAVED-')
        tui.send(b'n')
        tui.wait(lambda: shown(tui, 'saved-project'))
        tui.wait(lambda: shown(tui, '60 чатов'))
        tui.send(b'\x1b')
        tui.wait(lambda: shown(tui, 'SAVED-'))
        print('PASS: first frame before the history, open new-chat dialog receives saved projects')

        tui.send(b'n\r')
        tui.wait(lambda: len(records(launches)) == 1 and shown(tui, 'CHAT_READY'))
        pid = records(launches)[0]['pid']
        tui.send(b'\x1bx')
        tui.wait(lambda: shown(tui, 'Чат закрыт'))
        assert alive(pid), 'Closing waited for the process to exit'
        tui.wait(lambda: not alive(pid))
        print('PASS: closing a chat does not wait for a stubborn CLI')

        # Reopen a chat at once: the old process must be gone before the new one starts.
        tui.send(b'\x1bf')
        tui.wait(lambda: shown(tui, 'Поиск чатов'))
        tui.send(b'SAVED-7')
        tui.wait(lambda: shown(tui, '1 чатов'))
        tui.send(b'\r')
        tui.wait(lambda: len(records(launches)) == 2)
        tui.wait(lambda: shown(tui, 'CHAT_READY'))
        tui.send(b'\x1bx\x1bf')
        tui.wait(lambda: shown(tui, 'Поиск чатов'))
        tui.send(b'SAVED-7')
        tui.wait(lambda: shown(tui, '1 чатов'))
        tui.send(b'\r')
        tui.wait(lambda: len(records(launches)) == 3)
        started = records(launches)
        assert started[1]['args'][-1:] == started[2]['args'][-1:] == ['--resume=chat-7'], started
        assert not started[2]['alive'], started
        last = started[2]['pid']
        tui.send(b'\x1bq')
        tui.finish()
        assert not alive(last)
        print('PASS: a reopened chat waits for its old process, exit leaves no processes')
    finally:
        tui.cleanup()
