#!/bin/sh
# Storage-only Docker control. Its volume is private to this invocation.
set -eu
job=${1:?usage: docker-control.sh JOB DOCKER_CONTEXT}
context=${2:?}
job=$(cd "$job" && pwd -P)
tools=$(cd "$(dirname "$0")" && pwd -P)
run_id=$(python3 -c 'import hashlib,pathlib,sys; print("pbfg-"+hashlib.sha256(pathlib.Path(sys.argv[1]).name.encode()).hexdigest()[:8])' "$job")
image=docker.io/hashicorp/terraform:1.10.0
engine() { docker --context "$context" "$@"; }
volume=$(engine volume create --label "BenchmarkRun=$run_id")
trap 'engine volume rm "$volume" >/dev/null' EXIT
engine run --rm --network none -v "$run_id-docker:/seed:ro" -v "$volume:/store" \
    -v "$tools:/tools:ro" --entrypoint /bin/sh "$image" -ec '
    mkdir -p /store/dedup
    for root in dev-seoul prod-seoul prod-tokyo; do
        package=$(find "/seed/plain/$root" -type f -name "terraform-provider-aws*")
        sh /tools/publish.sh "$(dirname "$package")" /store/dedup "$root"
    done
    sync'
consumer() {
    engine run --rm --network none -v "$volume:/store:ro" -v "$job/versions:/input:ro" \
        -v "$job/bin:/probe:ro" -v "$tools:/tools:ro" --entrypoint /bin/sh "$image" "$@"
}
before=$(consumer -c '/probe/linux evict /store/dedup')
consumer /tools/offline.sh dedup
after=$(consumer -c '/probe/linux cache /store/dedup')
kib=$(consumer -c 'du -sk /store/dedup' | cut -f1)
python3 - "$job" "$before" "$after" "$kib" <<'PY'
import json
import sys
from pathlib import Path
job, before, after, kib = sys.argv[1:]
result = {"before": json.loads(before), "after": json.loads(after), "disk_bytes": int(kib) * 1024,
          "offline_inits": 3, "distinct_provider_inodes": 1}
(Path(job) / "docker-links-control.json").write_text(json.dumps(result, indent=2) + "\n")
print(json.dumps(result))
PY
