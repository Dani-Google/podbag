"""Compare first pulls and later attempts without changing the guest's DNS settings."""
import json
import os
from pathlib import Path
import subprocess
import time

cli=Path.cwd()/'podbag-x86_64-macos'
start=time.monotonic()
def observe(name,args,timeout=65):
    before=time.monotonic()
    try:
        r=subprocess.run(list(map(str,args)),capture_output=True,text=True,timeout=timeout)
        code,stdout,stderr=r.returncode,r.stdout,r.stderr
    except subprocess.TimeoutExpired:
        code,stdout,stderr=124,'','Timed out'
    row=dict(name=name,at=round(before-start,2),seconds=round(time.monotonic()-before,2),argv=list(map(str,args)),code=code,stdout=stdout[-7000:],stderr=stderr[-7000:])
    with open('evidence/observations.jsonl','a') as stream:print(json.dumps(row),file=stream)
    print(row['name'],row['at'],row['seconds'],row['code'],(row['stdout'] or row['stderr'])[-320:],flush=True)
    return code
host='mirror.gcr.io'
image=host+'/library/alpine:3.22'
observe('version',[cli,'--version'])
observe('mac-host-dns',['dscacheutil','-q','host','-a','name',host])
assert observe('vm-start',[cli,'vm','start'],160)==0
try:
    results=[observe('first-pull',[cli,'pull',image])]
    observe('podbag-check',[cli,'check'])
    assert observe('offline-import',[cli,'image','import',Path(os.environ['RUNNER_TEMP'])/'alpine.tar','qa/netdiag:041'])==0
    for attempt in range(1,4):
        observe('guest-dns-'+str(attempt),[cli,'run','--rm','--network','host','qa/netdiag:041','sh','-c',
                'cat /etc/resolv.conf; cat /proc/net/pnp; ip -4 route; command -v getent && timeout 4 getent hosts mirror.gcr.io; timeout 5 nslookup mirror.gcr.io; timeout 5 nslookup registry-1.docker.io'])
        results.append(observe('repeat-pull-'+str(attempt),[cli,'pull',image]))
        if results[-1]==0:break
        time.sleep(3)
    observe('second-registry',[cli,'pull','docker.io/library/busybox:1.37.0'])
    print('initial and repeat exit codes',results,flush=True)
    if results[-1]!=0:raise SystemExit(1)
finally:
    observe('vm-stop',[cli,'vm','stop'],130)
