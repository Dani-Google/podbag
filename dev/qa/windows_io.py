"""Verify byte-for-byte container I/O through the native Windows executable."""

import subprocess
from pathlib import Path

cli = Path('packaged/downloads/podbag-x86_64-windows.exe').resolve()
image = 'mirror.gcr.io/library/busybox:1.37.0'
subprocess.run([cli, 'pull', image], check=True, timeout=180)
distros = subprocess.check_output(['wsl.exe', '--list', '--verbose'], timeout=20)
encoding = 'utf-16-le' if b'\0' in distros else 'utf-8'
rows = distros.decode(encoding).replace('\ufeff', '').splitlines()
print('\n'.join(rows), flush=True)
distros = [row.strip().lstrip('*').split() for row in rows]
if not any(len(fields) == 3 and fields[0] == 'podbag' and fields[2] == '2' for fields in distros):
    raise RuntimeError('The podbag distribution was not listed as WSL 2')

data = b'Podbag on Windows\nsecond line: 42\n'
result = subprocess.run(
    [cli, 'run', '--rm', '-i', '--network', 'none', image, 'cat'],
    input=data, stdout=subprocess.PIPE, check=True, timeout=60,
)
if result.stdout != data:
    raise RuntimeError(f'Expected {data!r}, received {result.stdout!r}')
print(f'WSL2 container returned {result.stdout!r}')
