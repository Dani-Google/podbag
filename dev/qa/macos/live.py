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
WEB_IMAGE = 'mirror.gcr.io/library/busybox:1.37.0'
TARGET = os.environ['QA_RELEASE_SHA']
VERSION = 'podbag ' + os.environ['QA_TAG'].removeprefix('v')
RESULTS = []


class Blocked(RuntimeError):
    pass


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
    except Blocked as error:
        row.update(status='BLOCKED', observed=str(error))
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


class Desktop:
    def __init__(self, pid):
        self.pid = pid
        self.current = EVIDENCE / 'desktop-current.png'

    def probe(self, *args):
        return json.loads(run(WINDOW, self.pid, *args).stdout)

    def snapshot(self, name):
        info = self.probe()
        path = EVIDENCE / f'{name}.png'
        run('screencapture', '-x', '-o', '-l', info['id'], path)
        assert path.read_bytes().startswith(b'\x89PNG\r\n\x1a\n')
        return path

    def blocks(self, *target):
        path = self.snapshot(self.current.stem)
        return json.loads(run(WINDOW, 'ocr', path, *target).stdout)

    def words(self):
        return '\n'.join(block['text'] for block in self.blocks())

    def wait(self, text, timeout=22):
        return until(lambda: (view if text.casefold() in (view := self.words()).casefold() else None), timeout)

    def click(self, text, *, left=False, exact=True):
        def target():
            candidates = []
            for block in self.blocks(text):
                seen = block['text'].strip().casefold()
                word = text.casefold()
                match = bool(re.search(r'(?<![\w-])' + re.escape(word) + r'(?![\w-])',seen)) if exact else word in seen
                if match and (not left or block['x'] < 0.21):
                    candidates.append(block)
            if candidates:
                return min(candidates,key=lambda block:block['x'])
        block = until(target, 18)
        info = self.probe()
        self.probe('click', (block['x'] + block['width']/2) * info['width'],
                   (block['y'] + block['height']/2) * info['height'])
        time.sleep(.35)

    def key(self, code, flag=0):
        self.probe('key', code, flag)
        time.sleep(.35)

    def paste(self, text):
        self.probe('paste', text)
        time.sleep(.35)

    def evidence(self, name, phrase):
        try:
            text = self.wait(phrase)
        except AssertionError:
            self.snapshot(name + '-failed')
            raise AssertionError(f'{phrase!r} missing from {name}: {self.words()}') from None
        return dict(text=text, png=self.snapshot(name).name)


def app_check(interactive=False):
    log = 'native-gui-live.log' if interactive else 'native-gui.log'
    with (EVIDENCE / log).open('w') as output:
        app = subprocess.Popen([APP], stdin=subprocess.DEVNULL, stdout=output, stderr=output)
    try:
        desktop = Desktop(app.pid)
        probe = until(desktop.probe, 35)
        name = desktop.snapshot('desktop-window-live' if interactive else 'desktop-window').name
        if interactive:
            gui_cases(desktop)
        return dict(window=probe, screenshot=name)
    finally:
        if app.poll() is None:
            app.terminate()
            app.wait(timeout=10)


def gui_cases(desktop):
    if not desktop.probe()['canPostInput']:
        def inaccessible():
            raise Blocked('macOS CoreGraphics returned false for CGPreflightPostEventAccess')
        record('gui-native-input', 'native CoreGraphics mouse and key input', 'Accessibility permission to post input', inaccessible)
        return

    def dismiss(title, button):
        desktop.click(button)
        view = until(lambda: output if title not in (output := desktop.words()) else None)
        return dict(text=view, screenshot=desktop.snapshot('dismissed-' + title.split()[0].lower()).name)

    for _ in range(3):
        visible = desktop.words()
        prompt = next(((title, button) for title, button in
                       [('Star podbag on GitHub?', 'Skip'), ('Save disk space', 'Not now'), ('Use podbag in the terminal?', 'Not now')]
                       if title in visible), None)
        if not prompt:
            break
        title, button = prompt
        if not record('gui-dismiss-' + title.split()[0].lower(), 'click ' + button,
                      title + ' closes', lambda: dismiss(title, button)):
            return

    def settings():
        desktop.click('Migrate', left=True)
        desktop.wait('All local engines')
        desktop.key(43, 1 << 20)  # Command+comma
        return desktop.evidence('desktop-settings', 'Language')

    record('gui-settings', 'focus Migrate, then Command+comma', 'native Settings window with Language', settings)

    def training():
        desktop.click('Training', left=True)
        return desktop.evidence('desktop-training', 'Install module')

    record('gui-training-open', 'click Training in the sidebar', 'Training list and Install module control', training)

    def container_logs():
        for attempt in range(2):
            desktop.click('Containers', left=True)
            try:
                desktop.wait('qa-live', timeout=5)
                break
            except AssertionError:
                if attempt == 1:
                    raise
        desktop.click('qa-live')
        desktop.click('Logs')
        return desktop.evidence('desktop-container-logs', 'MAC-GUI-LOG')

    if VM:
        record('gui-container-logs', 'click Containers, qa-live, Logs', 'actual guest log MAC-GUI-LOG', container_logs)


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
        rendered = until(lambda: text if word in (text := pane()) else None, 35)
        (EVIDENCE / f'tui-{label}.txt').write_text(rendered)
        screens[label] = word
        return rendered

    def keys(*entries):
        for entry in entries:
            tmux('send-keys', '-t', 'native', entry)
            time.sleep(.13)

    try:
        capture('containers', 'qa-live')
        keys('/')
        tmux('send-keys','-t','native','-l','qa-live')
        keys('Enter')
        capture('search','Search: qa-live')
        keys('i')
        capture('inspect','Inspect: qa-live')
        keys('Escape','l')
        capture('logs','MAC-GUI-LOG')
        keys('Escape', 'p')
        capture('pause','(Paused)')
        until(lambda: docker_container('qa-live')['State']['Paused'])
        keys('p')
        until(lambda: not docker_container('qa-live')['State']['Paused'])
        capture('resume','qa-live')
        keys('Escape')
        for key, label, word in [('2','images','alpine'),('3','volumes','qa-data'),('4','networks','qa-net')]:
            keys(key)
            capture(label,word)
        keys('?')
        capture('help','Restart')
        return screens
    finally:
        tmux('kill-server',code=None)
        if docker_container('qa-live')['State']['Paused']:
            cli('unpause','qa-live')


def image_env():
    return cli('run','--rm','-e','QA_VALUE=mac-value','--workdir','/tmp',IMAGE,'sh','-c','printf "%s|%s" "$QA_VALUE" "$PWD"',timeout=160)


def docker_container(name):
    return json.loads(run('curl','--fail','--silent','--show-error','--unix-socket',
                          Path(os.environ['PODBAG_MAC_HOME'])/'run/docker.sock',
                          f'http://localhost/containers/{name}/json').stdout)


def cli_host_shares():
    share = ROOT / 'packaged/host-share'
    share.mkdir(exist_ok=True)
    source = share / 'source.txt'
    source.write_text('from-mac\n')

    def bind():
        result = cli('run','--rm','-v',f'{share}:/qa',IMAGE,'sh','-ec','cat /qa/source.txt; echo from-guest >/qa/guest.txt')
        return dict(stdout=eq(result,'from-mac'), host=eq((share/'guest.txt').read_text(),'from-guest\n'))

    record('cli-macos-virtiofs', 'mount real /Users directory, read host file and write guest file', 'exact bytes in both directions', bind)

    def sync():
        added = json.loads(cli('vm','sync','add','qa-sync',share))
        eq(added['volume'], 'podbag-sync-qa-sync')
        eq(added['lastError'], None)
        result = cli('run','--rm','-v','podbag-sync-qa-sync:/qa',IMAGE,'sh','-ec','cat /qa/source.txt; echo sync-guest >/qa/synced.txt')
        eq(result,'from-mac')
        synced = json.loads(cli('vm','sync','now','qa-sync'))
        eq(synced['lastError'],None)
        eq(synced['conflicts'],[])
        data = eq((share/'synced.txt').read_text(),'sync-guest\n')
        cli('vm','sync','remove','qa-sync')
        return dict(sync=synced, data=data)

    record('cli-macos-sync-share', 'vm sync add, write named volume, vm sync now and remove', 'exact synced bytes on Mac', sync)


def extended_cli():
    def file_copy():
        source = ROOT / 'packaged/copy-in.txt'
        target = ROOT / 'packaged/copy-out.txt'
        source.write_bytes(b'copy-from-mac\n')
        endpoint='unix://'+str(Path(os.environ['PODBAG_MAC_HOME'])/'run/docker.sock')
        run('docker','--host',endpoint,'cp',source,'qa-live:/tmp/copied.txt')
        eq(cli('exec','qa-live','cat','/tmp/copied.txt'),'copy-from-mac')
        run('docker','--host',endpoint,'cp','qa-live:/tmp/copied.txt',target)
        return eq(target.read_bytes().decode(),source.read_text())

    record('cli-copy-round-trip', 'copy Mac file into container and copy it out', 'source and destination bytes equal', file_copy)

    def limits():
        cli('update','--memory','64m','--pids-limit','75','qa-live')
        config = docker_container('qa-live')['HostConfig']
        return dict(memory=eq(config['Memory'],64*1024*1024), pids=eq(config['PidsLimit'],75))

    record('cli-limits', 'update --memory 64m --pids-limit 75', 'Docker API reports the requested limits', limits)

    def image_archive():
        archive = ROOT / 'packaged/image.tar'
        tag = 'qa/archive:041'
        cli('tag',IMAGE,tag)
        cli('save','-o',archive,tag)
        assert archive.stat().st_size > 0
        cli('rmi',tag)
        cli('load','-i',archive)
        out = eq(cli('run','--rm',tag,'echo','ARCHIVE-OK'),'ARCHIVE-OK')
        return dict(archive_bytes=archive.stat().st_size, stdout=out)

    record('cli-image-archive', 'tag; save; remove tag; load; run image', 'archive restores tag and runs', image_archive)

    def image_build():
        build = ROOT / 'packaged/build'
        build.mkdir(exist_ok=True)
        (build/'Dockerfile').write_text(f'FROM {IMAGE}\nCOPY proof.txt /proof.txt\n')
        (build/'proof.txt').write_text('built-from-mac\n')
        cli('build','-t','qa/build:041',build,timeout=160)
        return eq(cli('run','--rm','qa/build:041','cat','/proof.txt'),'built-from-mac')

    record('cli-build', 'build Dockerfile from a Mac folder; run resulting image', 'built-from-mac output', image_build)

    def rootless_guest_input():
        return eq(cli('run','--rm','--network','none','--read-only','--tmpfs','/scratch',IMAGE,'sh','-ec',
                      'touch /scratch/writeable && ! touch /qa-readonly && echo READONLY-OK'),'READONLY-OK')

    record('cli-container-read-only', 'network none and read-only root with writable tmpfs', 'READONLY-OK', rootless_guest_input)

    record('cli-registry-proxy', 'read registry-proxy, save direct, restore initial settings', 'engine reflects direct mode and then restores', registry_proxy)
    cli_host_shares()


def registry_proxy():
    original = json.loads(cli('system','registry-proxy'))
    try:
        setting = json.dumps(dict(mode='direct', url='', bypass=''))
        changed = json.loads(cli('system','registry-proxy','--set',stdin=setting))
        eq(changed['mode'],'direct')
    finally:
        restored = json.loads(cli('system','registry-proxy','--set',stdin=json.dumps(original)))
        eq(restored, original)
    return dict(changed=changed, restored=restored)


def cli_vm():
    record('cli-vm-status-before','vm status --json','stopped, no VM wake',lambda: json.loads(cli('vm','status','--json')))
    def start_vm():
        cli('vm','start',timeout=200)
        return eq(json.loads(cli('vm','status','--json'))['state'],'running')

    if not record('cli-vm-start','vm start; vm status --json','running',start_vm):
        return
    def seed(image):
        digest = run('crane','digest','--platform','linux/amd64' if ARCH=='x86_64' else 'linux/arm64',image,timeout=100).stdout.strip()
        assert digest.startswith('sha256:'),digest
        rootfs = ROOT / 'packaged' / (image.split('/')[-1].split(':')[0] + '-rootfs.tar')
        run('crane','export',image.rsplit(':',1)[0]+'@'+digest,rootfs,timeout=160)
        output = cli('image','import',rootfs,image,timeout=130)
        return dict(source=image,digest=digest,cli=output)

    for image in [IMAGE,WEB_IMAGE]:
        if not record('cli-registry-pull-'+image.split('/')[-1].split(':')[0],
                      'podbag pull '+image,'VM downloads the image from the registry',
                      lambda image=image: cli('pull',image,timeout=160)):
            record('cli-import-fixture-'+image.split('/')[-1].split(':')[0],
                   'download the verified image from the macOS host and import its rootfs',
                   'independent container checks can use the imported filesystem',
                   lambda image=image: seed(image))
    run(BIN,'run','--rm','--network','host',IMAGE,'sh','-c',
        'cat /etc/resolv.conf; ip -4 route; timeout 5 nslookup mirror.gcr.io',code=None,timeout=30)
    if not record('cli-vm-architecture','run --rm image uname -m',ARCH,
                  lambda: eq(cli('run','--rm',IMAGE,'uname','-m',timeout=120),ARCH)):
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
        cli('run','-d','--name','qa-live','--network','qa-net','-p',f'127.0.0.1:{port}:8080','-v','qa-data:/data',
            WEB_IMAGE,'sh','-ec','echo MAC-GUI-LOG; echo MAC-HTTP-OK >/data/index.html; exec httpd -f -p 8080 -h /data',timeout=160)
        def response():
            state = docker_container('qa-live')['State']
            assert state['Running'], (state, cli('logs','qa-live'))
            with urllib.request.urlopen(f'http://127.0.0.1:{port}/',timeout=2) as res:
                return res.read().decode()
        return eq(until(response), 'MAC-HTTP-OK\n')
    record('cli-published-port','run web server inside VM; HTTP GET from macOS','MAC-HTTP-OK response',web)
    record('cli-exec','exec qa-live cat /data/index.html','MAC-HTTP-OK',lambda: eq(cli('exec','qa-live','cat','/data/index.html'),'MAC-HTTP-OK'))
    record('tui-live-resources','native tmux keys against Podbag VM','search, inspect, log, pause/resume and resource views match live engine',tui_check)
    record('gui-live-engine','launch Desktop while VM and qa-live are running','live macOS window and actions recorded',lambda: app_check(True))
    extended_cli()
    record('cli-volume-after-delete','rm -f qa-live; run new container with read-only mount','volume data persists',lambda: (cli('rm','-f','qa-live'),eq(cli('run','--rm','-v','qa-data:/data:ro',IMAGE,'cat','/data/index.html'),'MAC-HTTP-OK')))

    def restart_storage():
        cli('vm','restart','--yes',timeout=180)
        eq(json.loads(cli('vm','status','--json'))['state'],'running')
        return eq(cli('run','--rm','-v','qa-data:/data:ro',IMAGE,'cat','/data/index.html'),'MAC-HTTP-OK')

    record('cli-vm-restart-storage','vm restart; re-open existing volume','VM running and volume bytes persist',restart_storage)
    record('cli-vm-stop','vm stop; vm status --json','stopped after clean shutdown',lambda: (cli('vm','stop',timeout=180),eq(json.loads(cli('vm','status','--json'))['state'],'stopped')))
    record('cli-vm-storage','vm storage after stopping private VM','editable storage with active disk path',lambda: contains(cli('vm','storage'),'disk.img'))


if __name__ == '__main__':
    EVIDENCE.mkdir(exist_ok=True)
    record('cli-version','packaged podbag --version',VERSION,lambda: eq(cli('--version'),VERSION))
    record('cli-vm-status','vm status --json','native macOS host returns parseable VM status',lambda: json.loads(cli('vm','status','--json')))
    record('gui-packaged-window','launch signed Desktop and capture its window','real visible macOS window and PNG',lambda: app_check(not VM))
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
    if any(row['status'] != 'PASS' for row in RESULTS):
        raise SystemExit(1)
