from pathlib import Path
exec((Path(__file__).parent / "support.py").read_text())
exec((Path(__file__).parent / "screen.py").read_text())
with tempfile.TemporaryDirectory(prefix='claude-live-state-') as directory:
    root=Path(directory)
    for folder in ['home','config','bin','project']: (root/folder).mkdir()
    launches=root/'launches'
    config=root/'config/claude-code-tui/config.json'
    config.parent.mkdir()
    config.write_text(json.dumps({'projects':[str(root/'project')]}))
    fake=root/'bin/claude'
    fake.write_text('''#!/usr/bin/python3
import json, os, pathlib, sys, tty, subprocess, shlex
tty.setraw(0)
id=next(a.split('=',1)[1] for a in sys.argv if a.startswith(('--session-id=','--resume=')))
settings=json.loads(sys.argv[sys.argv.index('--settings')+1])
def report(command, **fields):
    result=subprocess.run(shlex.split(command), input=json.dumps(dict(session_id=id,**fields)).encode(),capture_output=True,check=True)
    assert not result.stdout
def hook(name, agent='review'):
    report(settings['hooks'][name][0]['hooks'][0]['command'],hook_event_name=name,agent_id=agent,agent_type=agent)
hook('UserPromptSubmit')
hook('SubagentStart')
report(settings['statusLine']['command'],model={'display_name':'Test Sonnet'},effort={'level':'high'},context_window={'used_percentage':43},rate_limits={'five_hour':{'used_percentage':0,'resets_at':1893456000},'seven_day':{'used_percentage':105,'resets_at':1894050000}})
with open(os.environ['LAUNCHES'],'a') as f: f.write(json.dumps({'id':id,'pid':os.getpid()})+'\\n')
while True:
    data=os.read(0,4096)
    if b'~' in data:
        report(settings['statusLine']['command'],model={'id':'test-model'})
    if b'+' in data:
        for index in range(11): hook('SubagentStart', 'worker'+str(index).zfill(2))
    if b'!' in data:
        for index in range(11): hook('SubagentStop', 'worker'+str(index).zfill(2))
        hook('SubagentStop')
        hook('Stop')
    if b'u' in data:
        path=pathlib.Path(os.environ['HOME'])/'.claude/projects/test'/f'{id}.jsonl'
        path.parent.mkdir(parents=True,exist_ok=True)
        path.write_text(json.dumps({'sessionId':id,'cwd':os.getcwd(),'aiTitle':'CLI_ALPHA'})+'\\n')
    if b't' in data or b'v' in data or b'z' in data:
        path=pathlib.Path(os.environ['HOME'])/'.claude/projects/test'/f'{id}.jsonl'
        path.parent.mkdir(parents=True,exist_ok=True)
        with path.open('a') as f:
            for _ in range(40): f.write(json.dumps({'type':'assistant','message':'x'*2048})+'\\n')
            title='TITLE_ONLY_NEW' if b'z' in data else ('CLI_NATIVE1111' if b'v' in data else 'CLI_NATIVE111')
            f.write(json.dumps({'type':'custom-title','sessionId':id,'customTitle':title})+'\\n')
    if b'\\x03' in data: break
''')
    fake.chmod(0o755)
    (config.parent/"usage-enabled").touch()
    env=dict(os.environ, TZ="MSK-3", HOME=str(root/'home'), XDG_CONFIG_HOME=str(root/'config'),
             TERM='xterm-256color', PATH=str(root/'bin'), LAUNCHES=str(launches))
    env.pop("NO_COLOR", None)
    env.pop("CCT_USAGE", None)
    tui=Tui(env)
    try:
        tui.send(b'n\r')
        tui.wait(lambda: len(records(launches))==1)
        first=records(launches)[0]['id']
        def visible():
            return ''.join(screen(tui))
        # A reported 105% is capped rather than dropped.
        tui.wait(lambda: 'контекст 43% · 5ч 0% · 7д 100% · агенты: 1 · review' in visible())
        assert 'Лимиты' in screen(tui)[0][:42] and 'Проекты' in screen(tui)[11][:42]
        assert 'Модель    Test Sonnet' in screen(tui)[1][:42]
        assert 'Глубина   high' in screen(tui)[2][:42]
        assert '43%' in screen(tui)[3][:42] and 'сброс' not in screen(tui)[3][:48]
        assert re.search(r'сброс через \d+д', screen(tui)[5][:48])
        assert re.search(r'сброс через \d+д', screen(tui)[6][:48])
        assert "▆"*10 in screen(tui)[3][:42] and "▆"*10 in screen(tui)[5][:42]
        assert "───" in screen(tui)[4][:42] and "───" in screen(tui)[7][:42]
        assert '100%' in screen(tui)[6][:42]
        assert 'Codex 5ч' in screen(tui)[8][:42] and '—' in screen(tui)[8][:42]
        assert 'Codex 7д' in screen(tui)[9][:42] and '—' in screen(tui)[9][:42]
        cursor_start = len(tui.data)
        tui.send("\x1bн".encode())
        tui.wait(lambda: b"\x1b]12;#D97757\x1b\\" in tui.data[cursor_start:])
        tui.wait(lambda: 'Акцент: оранжевый' in visible())
        assert json.loads(config.read_text())['orange_accent']
        cursor_start = len(tui.data)
        tui.send(b'\x1by')
        tui.wait(lambda: b"\x1b]112\x1b\\" in tui.data[cursor_start:])
        tui.wait(lambda: 'Акцент: палитра терминала' in visible())
        assert not json.loads(config.read_text())['orange_accent']
        assert "Claude 5ч" in screen(tui)[5][:42] and "Claude 7д" in screen(tui)[6][:42]
        tui.send('\x1bш'.encode())
        tui.wait(lambda: 'Лимиты' in visible() and 'Агенты · 1' in visible())
        assert 'Контекст' in visible() and '43%' in visible() and 'Claude 5ч' in visible()
        assert json.loads(config.read_text())['layout']['monitor_visible']
        tui.wait(lambda: 'FPS' in visible() and 'CPU' in visible() and 'RAM' in visible())
        tui.send(b'\x1bd')
        tui.wait(lambda: 'Агенты ·' not in visible())
        tui.send(b'\x1bi')
        tui.wait(lambda: 'Агенты · 1' in visible())
        fcntl.ioctl(tui.fd, termios.TIOCSWINSZ, struct.pack('HHHH',13,150,0,0))
        tui.wait(lambda: screen(tui)[11].endswith('┘'))
        tui.send(b'+')
        tui.wait(lambda: 'Агенты · 12' in visible())
        assert 'worker10' not in visible()
        tui.send(b'\x1b[<65;130;3M' * 2)
        tui.wait(lambda: 'worker10' in visible())
        fcntl.ioctl(tui.fd, termios.TIOCSWINSZ, struct.pack('HHHH',40,150,0,0))
        tui.wait(lambda: screen(tui)[38].endswith('┘'))
        tui.send(b'!')
        tui.wait(lambda: 'готово' in visible() and 'review' not in visible())
        tui.wait(lambda: 'Агенты · 0' in visible())
        tui.send(b'\x1bi')
        tui.wait(lambda: 'Агенты ·' not in visible())
        assert 'Лимиты' in screen(tui)[0][:42]
        tui.send(b"~")
        tui.wait(lambda: "Модель    test-model" in screen(tui)[1][:42])
        assert "Глубина   —" in screen(tui)[2][:42]
        # New chat exists in sidebar immediately, before CLI writes any history.
        tui.send(b'\x1b[1;3D')
        tui.send(b'r')
        tui.send(b'\x1b[200~\x1b[201~')
        for _ in range(50): tui.send(b'\x7f')
        tui.send(b'RENAMED_ALPHA\r')
        tui.wait(lambda: labels(tui,'RENAMED_ALPHA')==(True,True,True))
        assert '[project] RENAMED_ALPHA' in screen(tui)[0][48:]
        assert '[project] RENAMED_ALPHA' in screen(tui)[34][:48]
        assert json.loads(config.read_text())['renamed_sessions'][first]=='RENAMED_ALPHA'
        # The CLI's persisted title appears live but cannot replace user's override.
        tui.send(b'\x1b[1;3C')
        tui.send(b'u')
        for _ in range(55): tui.pump()
        assert labels(tui,'RENAMED_ALPHA')==(True,True,True)
        assert 'CLI_ALPHA' not in '\n'.join(screen(tui))
        # Native /rename metadata appended after the former 32-line/64KiB limit.
        tui.send(b't')
        tui.wait(lambda: labels(tui,'CLI_NATIVE111')==(True,True,True))
        assert first not in json.loads(config.read_text())['renamed_sessions']
        tui.send(b'v')
        tui.wait(lambda: labels(tui,'CLI_NATIVE1111')==(True,True,True))
        tui.send(b'\x1bn\r')
        tui.wait(lambda: len(records(launches))==2)
        second=records(launches)[1]['id']
        # Rename active second chat directly from the open-session panel.
        tui.send(b'\x1b[1;3D\x1b[1;3B')
        tui.send(b'r')
        for _ in range(50): tui.send(b'\x7f')
        tui.send(b'RENAMED_BETA\r')
        tui.wait(lambda: labels(tui,'RENAMED_BETA')==(True,True,True))
        assert json.loads(config.read_text())['renamed_sessions'][second]=='RENAMED_BETA'
        tui.send(b'\x1b[1;3C')
        tui.send(b'u')
        # Switch to first and close only it. Its saved history label remains.
        tui.send(b'\x1b[1;3D\x1b[1;3B\x1b[A\r')
        tui.wait(lambda: labels(tui,'CLI_NATIVE1111')==(True,True,True))
        tui.send(b'\x1bx')
        tui.wait(lambda: labels(tui,'CLI_NATIVE1111')==(True,False,False))
        assert alive(records(launches)[1]['pid'])
        # Reopen saved history with the same ID and name, no duplicate second child.
        tui.send(b'\x1b[F\r')
        tui.wait(lambda: len(records(launches))==3)
        assert records(launches)[2]['id']==first
        tui.wait(lambda: labels(tui,'CLI_NATIVE1111')==(True,True,True))
        tui.send(b'\x03')
        tui.wait(lambda: labels(tui,'CLI_NATIVE1111')==(True,False,False))
        assert alive(records(launches)[1]['pid'])
        # The other chat is still working, so the exit asks first.
        tui.send(b'\x1bq')
        tui.wait(lambda: 'Чатыещёработают' in tui.text())
        tui.send(b'\r'); tui.finish()
        print('PASS: new chat before history, rename in all panels/open-session rename, live history with override, switch/close/resume/native exit, other process survives')
    finally: tui.cleanup()

    # A fresh chat is sorted before older history and native /rename works even
    # before Claude writes a cwd/prompt record. Its project survives a cold start.
    tui=Tui(env)
    try:
        count=len(records(launches))
        tui.send(b'n\r')
        tui.wait(lambda: len(records(launches))==count+1)
        fresh=records(launches)[-1]['id']
        tui.wait(lambda: 'Новый чат' in screen(tui)[13][:48])
        assert json.loads(config.read_text())['session_projects'][fresh]==str(root/'project')
        tui.send(b'z')
        tui.wait(lambda: labels(tui,'TITLE_ONLY_NEW')==(True,True,True))
        assert 'TITLE_ONLY_NEW' in screen(tui)[13][:48]
        path=root/'home/.claude/projects/test'/f'{fresh}.jsonl'
        assert all('cwd' not in json.loads(line) for line in path.read_text().splitlines())
        # This chat never reported Stop: closing it needs a confirmation.
        tui.send(b'\x1bx')
        tui.wait(lambda: 'Чат ещё работает' in ''.join(screen(tui)))
        tui.send(b'\x1b')
        tui.wait(lambda: labels(tui,'TITLE_ONLY_NEW')==(True,True,True))
        assert alive(records(launches)[-1]['pid'])
        tui.send(b'\x1bx')
        tui.wait(lambda: 'Чат ещё работает' in ''.join(screen(tui)))
        tui.send(b'\r')
        tui.wait(lambda: labels(tui,'TITLE_ONLY_NEW')==(True,False,False))
        tui.send(b'\x1bq'); tui.finish()
    finally: tui.cleanup()
    tui=Tui(env)
    try:
        tui.wait(lambda: 'TITLE_ONLY_NEW' in screen(tui)[13][:48])
        assert str(root/'project') in json.loads(config.read_text())['session_projects'].values()
        tui.send(b'\x1b[B\r')
        tui.wait(lambda: labels(tui,'TITLE_ONLY_NEW')==(True,True,True))
        tui.send(b'\x1bq'); tui.finish()
        print('PASS: fresh chat sorted within project, title-only native rename in all panels, saved directory mapping, close/restart/resume')
    finally: tui.cleanup()

# Limits of both agents are shown without an open chat, persist and expire.
with tempfile.TemporaryDirectory(prefix='claude-limits-') as directory:
    root=Path(directory)
    for folder in ['home','config','bin','project']: (root/folder).mkdir()
    launches=root/'launches'
    settings_dir=root/'config/claude-code-tui'
    settings_dir.mkdir()
    (settings_dir/'config.json').write_text(json.dumps({'projects':[str(root/'project')]}))
    (settings_dir/'usage-enabled').touch()
    stored=settings_dir/'limits.json'
    fake=root/'bin/claude'
    fake.write_text('''#!/usr/bin/python3
import json, os, sys, tty, subprocess, shlex
tty.setraw(0)
id=next(a.split('=',1)[1] for a in sys.argv if a.startswith(('--session-id=','--resume=')))
settings=json.loads(sys.argv[sys.argv.index('--settings')+1])
report=dict(session_id=id,rate_limits=json.loads(os.environ['LIMITS']))
subprocess.run(shlex.split(settings['statusLine']['command']),input=json.dumps(report).encode(),check=True)
with open(os.environ['LAUNCHES'],'a') as f: f.write(json.dumps({'id':id,'pid':os.getpid()})+'\\n')
while True:
    data=os.read(0,4096)
    if not data or b'\\x03' in data: break
''')
    fake.chmod(0o755)
    later=int(time.time())+86400
    reported={'five_hour':{'used_percentage':11,'resets_at':later},'seven_day':{'used_percentage':22,'resets_at':later}}
    env=dict(os.environ, HOME=str(root/'home'), XDG_CONFIG_HOME=str(root/'config'), TERM='xterm-256color',
             PATH=str(root/'bin'), LAUNCHES=str(launches), LIMITS=json.dumps(reported))
    env.pop("NO_COLOR", None)
    env.pop("CCT_USAGE", None)

    def row(tui, label):
        return next((line[:48] for line in screen(tui)[:11] if label in line[:48]), '')

    def shows(tui, *values):
        labels=('Claude 5ч','Claude 7д','Codex 5ч','Codex 7д')
        return all(value in row(tui,label) for label,value in zip(labels,values))

    tui=Tui(env)
    try:
        tui.wait(lambda: shows(tui,'—','—','—','—'))
        assert 'Лимиты · нет данных CLI' in screen(tui)[0][:48]
        tui.send(b'n\r')
        tui.wait(lambda: shows(tui,'11%','22%','—','—'))
        tui.send(b'\x1bx')
        tui.wait(lambda: 'Чат закрыт' in ''.join(screen(tui)))
        assert shows(tui,'11%','22%','—','—')
        tui.send(b'\x1bq'); tui.finish()
    finally: tui.cleanup()
    assert stored.stat().st_mode & 0o777 == 0o600

    rollout_id=str(uuid.uuid4())
    rollout=root/'home/.codex/sessions/2026/12/24'/f'rollout-date-{rollout_id}.jsonl'
    rollout.parent.mkdir(parents=True)
    rows=[{'type':'session_meta','payload':{'id':rollout_id,'cwd':str(root/'project'),'source':'cli'}},
          {'type':'event_msg','payload':{'type':'token_count','rate_limits':{
              'primary':{'used_percent':33,'window_minutes':300,'resets_at':later},
              'secondary':{'used_percent':44,'window_minutes':10080,'resets_at':later}}}}]
    rollout.write_text(''.join(json.dumps(item)+'\n' for item in rows))
    tui=Tui(env)
    try:
        tui.wait(lambda: shows(tui,'11%','22%','33%','44%'))
        # A short left area keeps one line per agent.
        fcntl.ioctl(tui.fd, termios.TIOCSWINSZ, struct.pack('HHHH',22,150,0,0))
        tui.wait(lambda: 'Claude    5ч 11% · 7д 22%' in row(tui,'Claude')
                 and 'Codex     5ч 33% · 7д 44%' in row(tui,'Codex'))
        tui.send(b'\x1bq'); tui.finish()
    finally: tui.cleanup()

    stored.write_text(json.dumps({'used':[11,22],'resets_at':[1,1]}))
    tui=Tui(env)
    try:
        tui.wait(lambda: shows(tui,'—','—','33%','44%'))
        tui.send(b'\x1bq'); tui.finish()
    finally: tui.cleanup()

    soon=int(time.time())+5
    stored.write_text(json.dumps({'used':[11,22],'resets_at':[soon,soon]}))
    tui=Tui(env)
    try:
        tui.wait(lambda: shows(tui,'11%','22%','33%','44%'))
        # No input and no CLI events: the dash has to appear by itself.
        tui.wait(lambda: shows(tui,'—','—','33%','44%'))
        assert len(records(launches))==1
        tui.send(b'\x1bq'); tui.finish()
        print('PASS: limits of both agents without an open chat, restart, reset expiry, short panel')
    finally: tui.cleanup()
