"""External review round trip: Claude chat, Codex review, a new Claude chat, with fake CLIs."""
from pathlib import Path
exec((Path(__file__).parent / 'support.py').read_text())
exec((Path(__file__).parent / 'screen.py').read_text())

FAKE = r'''#!/usr/bin/python3
import json,os,pathlib,sys,time,uuid
agent=pathlib.Path(sys.argv[0]).name
args=sys.argv[1:]
home=pathlib.Path.home()
if agent=='claude':
    sid=next(a.split('=',1)[1] for a in args if a.startswith('--session-id='))
    (home/'.claude/projects/demo'/(sid+'.jsonl')).write_text(json.dumps(dict(sessionId=sid,cwd=os.getcwd(),
        type='user',aiTitle='Chat',message=dict(content=args[-1])))+'\n')
else:
    sid=str(uuid.uuid4())
    folder=home/'.codex/sessions/2026/12/24'
    folder.mkdir(parents=True,exist_ok=True)
    path=folder/('rollout-date-'+sid+'.jsonl')
    f=path.open('a')
    def send(kind,**payload):
        f.write(json.dumps(dict(type=kind,payload=payload))+'\n')
        f.flush()
    if os.environ['DAEMON']=='1':
        # Codex 0.180: another process keeps the rollout open.
        f.close()
        def send(kind,**payload):
            with path.open('a') as f: f.write(json.dumps(dict(type=kind,payload=payload))+'\n')
        # Somebody else's chat in the same folder at the same time.
        other=str(uuid.uuid4())
        now=time.strftime('%Y-%m-%dT%H:%M:%S.000Z',time.gmtime())
        (folder/('rollout-date-'+other+'.jsonl')).write_text(''.join(json.dumps(row)+'\n' for row in (
            dict(type='session_meta',payload=dict(id=other,cwd=os.getcwd(),originator='codex-tui',timestamp=now)),
            dict(type='event_msg',payload=dict(type='user_message',message='FOREIGN CHAT')))))
        send('session_meta',id=sid,cwd=os.getcwd(),source='vscode',originator='codex-tui',timestamp=now)
    else:
        send('session_meta',id=sid,cwd=os.getcwd(),source='cli')
    send('event_msg',type='task_started')
    send('event_msg',type='item_completed',item=dict(type='UserMessage',content=[dict(type='text',text=args[-1])]))
with open(os.environ['LOG'],'a') as log:
    print(json.dumps([agent,args[-1],os.getcwd()]),file=log)
finish=home/'finish'
while True:
    if agent=='codex' and finish.exists():
        finish.unlink()
        send('event_msg',type='task_complete')
    time.sleep(.04)
'''

def round_trip(daemon):
    with tempfile.TemporaryDirectory(prefix='tui-review-') as directory:
        root = Path(directory)
        project = root/'project'
        task = project/'.docs/tasks/demo'
        task.mkdir(parents=True)
        (task/'flow-state.md').write_text('| 4 Ревью | в работе |\n')
        history = root/'home/.claude/projects/demo'
        history.mkdir(parents=True)
        sid = str(uuid.uuid4())
        (history/(sid+'.jsonl')).write_text(json.dumps(dict(sessionId=sid, cwd=str(project), type='user',
            aiTitle='Chat', message=dict(content='/z-flow demo')))+'\n')
        (root/'bin').mkdir()
        for agent in ('claude', 'codex'):
            fake = root/'bin'/agent
            fake.write_text(FAKE)
            fake.chmod(0o755)
        config = root/'config/claude-code-tui/config.json'
        config.parent.mkdir(parents=True)
        config.write_text(json.dumps(dict(projects=[str(project)])))
        log = root/'log'
        env = dict(os.environ, HOME=str(root/'home'), PATH=str(root/'bin'), XDG_CONFIG_HOME=str(root/'config'),
                   XDG_DATA_HOME=str(root/'data'), CCT_USAGE='0', DAEMON=daemon, LOG=str(log), TERM='xterm-256color')
        tui = Tui(env)

        def shown(text):
            return any(text in line for line in screen(tui))

        def launched(count):
            tui.wait(lambda: len(records(log)) == count)
            return records(log)[-1]

        try:
            tui.wait(lambda: shown('▾ [1] demo'))
            row = next(i for i, line in enumerate(screen(tui), 1) if '▾ [1] demo' in line)
            tui.send(f'\x1b[<0;6;{row}M\x1b[<0;6;{row}m'.encode())
            tui.wait(lambda: shown('▸ [1] demo'))
            tui.send(b'\x1b r')
            tui.wait(lambda: shown('Нет пакета .docs/tasks/demo/review-handoff.md'))
            (task/'review-handoff.md').write_text('review')

            # Out with a message; the Codex chat joins the task and is not handed back early.
            tui.send(b'\x1b R')
            tui.wait(lambda: shown('Сообщение к задаче: demo · Codex'))
            tui.send('миграции\r'.encode())
            agent, prompt, cwd = launched(1)
            assert agent == 'codex' and cwd == str(project), (agent, cwd)
            assert prompt.startswith('Независимое ревью задачи demo по .docs/tasks/demo/review-handoff.md.'), prompt
            assert 'external-review-1.md' in prompt and prompt.endswith('Сообщение пользователя:\nмиграции'), prompt
            tui.wait(lambda: shown('[2] demo'))
            (task/'external-review-1.md').write_text('finding')
            tui.send(b'\x1b r')
            tui.wait(lambda: shown('Codex ещё работает над ревью'))
            assert not shown('ревью готово') and len(records(log)) == 1

            # Back from the Codex chat, Russian layout.
            (root/'home/finish').touch()
            tui.wait(lambda: shown('ревью готово'))
            tui.send('\x1b к'.encode())
            assert launched(2)[:2] == ['claude', '/z-flow demo | review:.docs/tasks/demo/external-review-1.md']
            tui.wait(lambda: shown('[3] demo') and not shown('ревью готово'))

            # The third round asks first.
            (task/'external-review-2.md').write_text('finding')
            tui.send(b'\x1b r')
            tui.wait(lambda: shown('Запустить круг 3 внешнего ревью'))
            assert len(records(log)) == 2
            tui.send(b'\r')
            agent, prompt, _ = launched(3)
            assert agent == 'codex' and 'external-review-3.md' in prompt, prompt
            # A chat outside any task is asked about, and the answer makes R work.
            tui.wait(lambda: shown('[4] demo'))
            tui.send(b'\x1bn')
            tui.wait(lambda: shown('Новый чат'))
            tui.send(b'\r')
            launched(4)
            tui.wait(lambda: any('--session-id' in line or 'Chat' in line for line in screen(tui)))
            tui.send(b'\x1b2\x1b r')
            tui.wait(lambda: shown('Чат без задачи'))
            tui.send(b'\x1b')
            # The third review is still running.
            tui.send(b'\x1bq')
            tui.wait(lambda: shown('Чаты ещё работают'))
            tui.send(b'\r')
            tui.finish()
        finally:
            tui.cleanup()


for daemon in ('0', '1'):
    round_trip(daemon)
print('PASS: review goes to Codex and back to Claude, waits for the end and confirms round three')
