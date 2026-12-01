"""Exercise course commands and real TUI input on the packaged Mac client."""

import json
import os
import shlex
import urllib.request
from pathlib import Path

from live import BIN, EVIDENCE, ROOT, cli, eq, record, tmux, until

POINTER = Path(os.environ['PODBAG_UI_DIR']) / 'tutorials/active-course-session'
MODULES = ROOT / 'dev/qa/macos/training'


def pane(history=False):
    start = ['-S', '-1500'] if history else []
    return tmux('capture-pane','-p','-J','-t','course:0.0',*start)


def wait_screen(word):
    return until(lambda: output if word in (output := pane()) else None, 25)


def keys(*events):
    for event in events:
        tmux('send-keys', '-t', 'course', event)


def input_line(text):
    tmux('send-keys', '-t', 'course', '-l', text)
    keys('Enter')


def choose(step, port):
    check = step['check']
    ui = step.get('ui') or {}
    name = ui.get('name') or check.get('name','')
    action = ui.get('action') or {
        'desktop-ports': 'inspect', 'desktop-browser': 'open-web',
        'desktop-stop': 'stop', 'desktop-inspect-exited': 'inspect',
        'desktop-inspect-volume': 'inspect-volume', 'desktop-delete-volume': 'remove-volume',
    }[check['kind']]
    if action == 'pull':
        keys('2','p')
        wait_screen('Pull image')
        input_line(name)
        return
    if action == 'create-volume':
        keys('3','v')
        wait_screen('Create volume')
        input_line(name)
        return
    if action == 'open-web':
        with urllib.request.urlopen(f'http://127.0.0.1:{port}/', timeout=8) as response:
            assert check['page'] in response.read().decode()
    volume = action in ('inspect-volume','remove-volume') or (action == 'inspect' and 'volume inspect' in (step.get('command') or ''))
    keys('3' if volume else '1','Escape','/')
    input_line(name)
    wait_screen(f'Search: {name}')
    key = {'inspect':'i','inspect-volume':'i','remove':'d','remove-volume':'d','logs':'l','stop':'x','open-web':'o'}[action]
    keys(key)
    if action.startswith('remove'):
        keys('y')
    if action in ('inspect','inspect-volume','logs'):
        wait_screen('Logs:' if action == 'logs' else 'Inspect:')
        keys('Escape')
    keys('Escape')


def course(package, track):
    module = package.stem
    expected = json.loads(package.read_text())['steps']
    cli('lab','install',package)
    args = [str(BIN), 'lab', 'start', module, '--lang', 'en']
    if track == 'tui':
        args += ['--tui']
    env = []
    for key in ['PODBAG_MAC_HOME','PODBAG_UI_DIR','DOCKER_CONFIG','PODBAG_VM_CPUS','PODBAG_VM_IDLE','PODBAG_NO_UPDATE_CHECK']:
        env += ['-e', f'{key}={os.environ[key]}']
    tmux('new-session','-d','-x','140','-y','42','-s','course',*env,shlex.join(args))
    try:
        def state_file():
            if POINTER.exists():
                candidate = Path('/tmp')/POINTER.read_text().strip()/'run/course.json'
                return candidate if candidate.is_file() else None
        state = until(state_file,120)
        def status():
            return json.loads(state.read_text())
        for index, step in enumerate(expected):
            sid = f'training-{track}-{module}-{index+1:02}-{step["key"]}'
            snapshot = status()
            command = (step.get('command') or '').replace('{port}', str(snapshot['port']))
            use_ui = (track == 'tui' and step.get('ui')) or not command
            def perform():
                eq(status()['index'],index)
                if step['check']['kind'] == 'finish':
                    if track == 'tui':
                        keys('q')
                    else:
                        input_line('exit')
                    until(lambda: not POINTER.exists(),45)
                    return 'practice session ended'
                if use_ui:
                    if track == 'cli':
                        input_line('podbag tui --no-mouse')
                        wait_screen('a actions')
                    choose(step, snapshot['port'])
                elif track == 'tui':
                    keys(':')
                    wait_screen('training $')
                    input_line(command)
                else:
                    input_line(command)
                until(lambda: status()['index'] == index+1,115)
                output = EVIDENCE/f'{sid}.txt'
                output.write_text(pane(history=True))
                if use_ui and track == 'cli':
                    keys('q')
                    wait_screen('training $')
                elif not use_ui and track == 'tui':
                    input_line('exit')
                    wait_screen('a actions')
                return dict(index=status()['index'],terminal=output.name)
            passed = record(sid, step.get('ui') if use_ui else command, f'course advances from {index} to {index+1}', perform)
            if not passed:
                (EVIDENCE/f'{sid}-failure.txt').write_text(pane(history=True))
                return False
        return True
    finally:
        tmux('kill-server',code=None)


if __name__ == '__main__':
    result = []
    for module in sorted(MODULES.glob('*.podbag')):
        for track in ['cli','tui']:
            try:
                result.append(course(module,track))
            except Exception as error:
                record(f'training-{track}-{module.stem}-start','lab start on macOS','practice VM and course state appear',lambda: (_ for _ in ()).throw(error))
                result.append(False)
    raise SystemExit(0 if all(result) else 1)
