"""Run packaged Podbag on a hosted Mac with its own engine data and evidence."""

import json
import os
import platform
import re
import shlex
import socket
import subprocess
import time
import traceback
import urllib.request
from pathlib import Path

ROOT = Path.cwd()
EVIDENCE = Path(os.environ['QA_ARTIFACTS'])
ARCH = os.environ['QA_ARCH']
VM = os.environ['QA_VM'] == '1'
BIN = ROOT / 'packaged/cli' / f'podbag-{ARCH}-macos'
APP = ROOT / 'packaged/app/podbag.app/Contents/MacOS/podbag-desktop'
WINDOW = ROOT / 'packaged/window'
SOCK = ROOT / 'packaged/tmux.sock'
IMAGE = 'mirror.gcr.io/library/alpine:3.22'
TARGET = '32318803bbd24ea0f23fdc3a24250116336bbd4d'
RESULTS = []


def run(*args, code=0, stdin=None, timeout=90):
    args = list(map(str, args))
    result = subprocess.run(args, text=True, capture_output=True, input=stdin, timeout=timeout)
    with (EVIDENCE / 'commands.jsonl').open('a') as output:
        output.write(json.dumps(dict(argv=args, code=result.returncode, stdout=result.stdout[-16000:], stderr=result.stderr[-8000:])) + '\n')
    if code is not None:
        assert result.returncode == code, (args, result.returncode, result.stdout, result.stderr)
    return result


def cli(*args, **kwargs):
    return run(BIN, *args, **kwargs).stdout.strip()


def until(fn, timeout=30):
    limit = time.monotonic() + timeout
    last = None
    while time.monotonic() < limit:
        try:
            last = fn()
            if last:
                return last
        except (AssertionError, OSError, ValueError) as error:
            last = repr(error)
        time.sleep(.25)
    raise AssertionError(last)


def record(name, input_value, expected, fn):
    row = dict(id=name, input=input_value, expected=expected, source=TARGET, arch=ARCH)
    try:
        row.update(status='PASS', observed=fn())
    except Exception as error:
        row.update(status='FAIL', observed=repr(error), traceback=traceback.format_exc())
    RESULTS.append(row)
    with (EVIDENCE / 'cases.jsonl').open('a') as output:
        output.write(json.dumps(row) + '\n')
    print(row['status'], name, str(row['observed'])[:420], flush=True)
    return row['status'] == 'PASS'


def eq(observed, expected):
    assert observed == expected, (observed, expected)
    return observed


def contains(observed, expected):
    assert expected in observed, (observed, expected)
    return observed[:4000]


def app_check():
    with (EVIDENCE / 'native-gui.log').open('w') as output:
        app = subprocess.Popen([APP], stdin=subprocess.DEVNULL, stdout=output, stderr=output)
    try:
        probe = until(lambda: json.loads(run(WINDOW, app.pid).stdout), 35)
        name = 'desktop-window.png'
        run('screencapture', '-x', '-l', probe['id'], EVIDENCE / name)
        assert (EVIDENCE / name).read_bytes().startswith(b'\x89PNG\r\n\x1a\n')
        return dict(window=probe, screenshot=name)
    finally:
        if app.poll() is None:
            app.terminate()
            app.wait(timeout=10)


def tmux(*args, **kwargs):
    return run('tmux', '-S', SOCK, *args, **kwargs).stdout


def pane():
    return tmux('capture-pane', '-p', '-J', '-t', 'native:0.0')


def tui_check():
    cmd = shlex.join([str(BIN), 'tui'])
    env = ['-e', f'TERM=xterm-256color']
    for key in ['PODBAG_MAC_HOME','PODBAG_UI_DIR','DOCKER_CONFIG','PODBAG_VM_CPUS','PODBAG_VM_IDLE','PODBAG_NO_UPDATE_CHECK']:
        env += ['-e', f'{key}={os.environ[key]}']
    tmux('new-session', '-d', '-x', '125', '-y', '32', '-s', 'native', *env, cmd)
    screens = {}
    def capture(label, word):
        rendered = until(lambda: (text := pane()) if word in (text := pane()) else None, 45)
        (EVIDENCE / f'tui-{label}.txt').write_text(rendered)
        screens[label] = word
    try:
        capture('containers', 'qa-live')
        tmux('send-keys','-t','native','/','qa-live','Enter')
        capture('search','qa-live')
        for key, label, word in [('2','images','alpine'),('3','volumes','qa-data'),('4','networks','qa-net')]:
            tmux('send-keys','-t','native',key)
            capture(label,word)
        return screens
    finally:
        tmux('kill-server',code=None)


def image_env():
    return cli('run','--rm','-e','QA_VALUE=mac-value','--workdir','/tmp',IMAGE,'sh','-c','printf "%s|%s" "$QA_VALUE" "$PWD"',timeout=160)


def cli_vm():
    record('cli-vm-status-before','vm status --json','stopped, no VM wake',lambda: json.loads(cli('vm','status','--json')))
    if not record('cli-vm-start','vm start; run --rm image uname -m','x86_64 from a real container',lambda: (cli('vm','start',timeout=200),eq(cli('run','--rm',IMAGE,'uname','-m',timeout=180),'x86_64'))):
        return
    record('cli-input-output','run --rm -i image cat','exact stdin bytes echoed',lambda: eq(cli('run','--rm','-i',IMAGE,'cat',stdin='podbag-mac-stdin\n'),'podbag-mac-stdin'))
    record('cli-environment','run with environment and working directory','mac-value|/tmp',lambda: eq(image_env(),'mac-value|/tmp'))
    record('cli-exit-code','run image sh -c exit 37','exit code 37',lambda: run(BIN,'run','--rm',IMAGE,'sh','-c','exit 37',code=37).returncode)
    record('cli-volume-create','volume create qa-data','named volume',lambda: eq(cli('volume','create','qa-data'),'qa-data'))
    record('cli-network-create','network create qa-net','network appears in engine',lambda: (cli('network','create','qa-net'),contains(cli('network','inspect','qa-net'),'qa-net')))

    def web():
        with socket.socket() as port_socket:
            port_socket.bind(('127.0.0.1',0))
            port = port_socket.getsockname()[1]
        cli('run','-d','--name','qa-live','--network','qa-net','-p',f'{port}:8080','-v','qa-data:/data',IMAGE,'sh','-c','echo MAC-HTTP-OK >/data/index.html; exec busybox httpd -f -p 8080 -h /data')
        def response():
            with urllib.request.urlopen(f'http://127.0.0.1:{port}/',timeout=2) as res:
                return res.read().decode()
        return eq(until(response), 'MAC-HTTP-OK\n')
    record('cli-published-port','run web server inside VM; HTTP GET from macOS','MAC-HTTP-OK response',web)
    record('cli-exec','exec qa-live cat /data/index.html','MAC-HTTP-OK',lambda: eq(cli('exec','qa-live','cat','/data/index.html'),'MAC-HTTP-OK'))
    record('tui-live-resources','native tmux keys search, 2, 3, 4 against Podbag VM','live container, image, volume and network shown',tui_check)
    record('cli-volume-after-delete','rm -f qa-live; run new container with read-only mount','volume data persists',lambda: (cli('rm','-f','qa-live'),eq(cli('run','--rm','-v','qa-data:/data:ro',IMAGE,'cat','/data/index.html'),'MAC-HTTP-OK')))
    record('cli-vm-stop','vm stop; vm status --json','stopped after clean shutdown',lambda: (cli('vm','stop',timeout=180),eq(json.loads(cli('vm','status','--json'))['state'],'stopped')))


if __name__ == '__main__':
    EVIDENCE.mkdir(exist_ok=True)
    record('cli-version','packaged podbag --version','podbag 0.4.1',lambda: eq(cli('--version'),'podbag 0.4.1'))
    record('cli-vm-status','vm status --json','native macOS host returns parseable VM status',lambda: json.loads(cli('vm','status','--json')))
    record('gui-packaged-window','launch signed Desktop and capture its window','real visible macOS window and PNG',app_check)
    try:
        if VM:
            cli_vm()
    finally:
        if VM:
            cli('vm','stop',code=None,timeout=180)
        for source in [Path(os.environ['PODBAG_MAC_HOME']) / 'console.log',Path(os.environ['PODBAG_MAC_HOME'])/'run/host.log']:
            if source.is_file():
                (EVIDENCE/source.name).write_bytes(source.read_bytes()[-400000:])
        (EVIDENCE/'manifest.json').write_text(json.dumps(dict(source=TARGET, arch=ARCH, os=platform.platform(), vm_requested=VM, cases=RESULTS),indent=2))
    if any(row['status'] == 'FAIL' for row in RESULTS):
        raise SystemExit(1)
