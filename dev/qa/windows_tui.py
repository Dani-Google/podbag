"""Send real keys to the published Windows TUI and save the resulting terminal screens."""

import os
import subprocess
import time
import uuid
from pathlib import Path

import pyte
from winpty import PtyProcess

cli = str(Path('packaged/downloads/podbag-x86_64-windows.exe').resolve())
volume = 'tui-qa-' + uuid.uuid4().hex[:10]
screen = pyte.Screen(140, 44)
stream = pyte.Stream(screen)


def expect(terminal, label, output):
    deadline = time.monotonic() + 40
    while time.monotonic() < deadline:
        frame = '\n'.join(line.rstrip() for line in screen.display)
        if label in frame:
            output.write_text(frame, encoding='utf-8')
            return
        try:
            stream.feed(terminal.read(65536))
        except TimeoutError:
            continue
    output.write_text(frame, encoding='utf-8')
    raise RuntimeError(f'The TUI did not display {label!r}. See {output}')


evidence = Path('evidence')
subprocess.run([cli, 'volume', 'create', volume], check=True, timeout=90)
try:
    terminal = PtyProcess.spawn([cli, 'tui', '--no-mouse'], dimensions=(44, 140),
                                env=dict(os.environ, PODBAG_NO_UPDATE_CHECK='1'))
    try:
        terminal.fileobj.settimeout(1)
        expect(terminal, 'actions', evidence / 'tui-home.txt')
        terminal.write('3')
        expect(terminal, volume, evidence / 'tui-volumes.txt')
        terminal.write('?')
        expect(terminal, 'Restart', evidence / 'tui-help.txt')
        terminal.write('\x1b')
        expect(terminal, volume, evidence / 'tui-back.txt')
        terminal.write('q')
        deadline = time.monotonic() + 15
        while terminal.isalive() and time.monotonic() < deadline:
            time.sleep(.1)
        if terminal.isalive() or terminal.exitstatus != 0:
            raise RuntimeError(f'The TUI did not exit cleanly, status {terminal.exitstatus}')
        print('Windows TUI displayed the created volume, opened Help and exited with 0')
    finally:
        terminal.close(force=True)
finally:
    subprocess.run([cli, 'volume', 'rm', volume], check=True, timeout=40)
