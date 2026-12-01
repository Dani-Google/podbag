"""Download files from an official Podbag release and verify their published hashes."""
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys

repo = os.environ["GITHUB_REPOSITORY"]
tag = os.environ["QA_TAG"]
if not re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+", tag):
    raise SystemExit("Expected a stable release tag")
assets = sys.argv[1:]
folder = Path("packaged/downloads")
folder.mkdir(parents=True, exist_ok=True)
release = json.loads(subprocess.check_output(["gh", "api", f"repos/{repo}/releases/tags/{tag}"]))
digests = {asset["name"]: asset["digest"] for asset in release["assets"]}
cmd = ["gh", "release", "download", tag, "--repo", repo, "--dir", str(folder)]
for name in ["SHA256SUMS", *assets]:
    cmd.extend(["--pattern", name])
subprocess.run(cmd, check=True)


def sha256(name):
    with (folder / name).open("rb") as stream:
        digest = hashlib.sha256()
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(block)
        return digest.hexdigest()


if digests["SHA256SUMS"] != "sha256:" + sha256("SHA256SUMS"):
    raise SystemExit("Release checksum manifest digest mismatch")
checks = {}
for line in (folder / "SHA256SUMS").read_text().splitlines():
    checksum, name = line.split(maxsplit=1)
    name = name.removeprefix("*")
    if name in checks:
        raise SystemExit(f"Duplicate entry for {name}")
    checks[name] = checksum
for name in assets:
    digest = sha256(name)
    if checks.get(name) != digest or digests.get(name) != "sha256:" + digest:
        raise SystemExit(f"Digest mismatch for {name}")
    print(f"{digest}  {name}", flush=True)
target = subprocess.check_output(["gh", "api", f"repos/{repo}/commits/{tag}", "--jq", ".sha"], text=True).strip()
if not re.fullmatch(r"[0-9a-f]{40}", target):
    raise SystemExit("Could not resolve the release commit")
with open(os.environ["GITHUB_ENV"], "a", encoding="utf-8") as env:
    print(f"QA_RELEASE_SHA={target}", file=env)
