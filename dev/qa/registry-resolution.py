"""Compare first pulls and later attempts without changing the guest's DNS settings."""
import json
import os
from pathlib import Path
import socket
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
    # Compare host and guest connections to the same public registry addresses.
    # Test port 443 directly so a DNS failure cannot mask an IPv4 transport failure.
    observe('mac-host-ip',['ipconfig','getifaddr','en0'])
    observe('mac-bridge-ip',['ipconfig','getifaddr','bridge100'])
    observe('mac-route-to-guest-gateway',['route','-n','get','192.168.64.1'])
    for registry in [host, 'registry-1.docker.io']:
        try:
            address=socket.getaddrinfo(registry,443,socket.AF_INET,socket.SOCK_STREAM)[0][4][0]
        except socket.gaierror:
            observe('mac-host-dns-'+registry,['dscacheutil','-q','host','-a','name',registry])
            continue
        observe('mac-registry-route-'+registry,['route','-n','get',address])
        observe('mac-ipv4-connect-'+registry,['nc','-4','-zw5',address,'443'])
        observe('guest-ipv4-connect-'+registry,[cli,'run','--rm','--network','host','qa/netdiag:041',
                'sh','-c','ip -4 route get "$1"; timeout 8 nc -w 6 "$1" 443 </dev/null', 'sh',address])
        observe('mac-https-'+registry,['curl','--noproxy','*','-4sS','--max-time','8',
                '-o','/dev/null','-w','%{http_code}\\n','https://'+registry+'/v2/'])
        observe('guest-https-'+registry,[cli,'run','--rm','--network','host','qa/netdiag:041',
                'sh','-c','timeout -s KILL 8 wget -S -O /dev/null "https://$1/v2/"','sh',registry],timeout=15)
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
