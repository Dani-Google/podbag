#!/bin/sh
# JOB must be a dedicated, writable directory shared with both local engines.
set -eu
job=${1:?usage: prepare.sh JOB DOCKER_CONTEXT}
context=${2:?}
mkdir -p "$job"/bin "$job"/native "$job"/auth "$job"/logs "$job"/versions
chmod 700 "$job" "$job/auth"
lab=$(cd "$(dirname "$0")" && pwd -P)
job=$(cd "$job" && pwd -P)
cat > "$job/versions/providers.tf" <<'HCL'
terraform {
  required_version = "= 1.10.0"
  required_providers {
    aws = {
      source  = "hashicorp/aws"
      version = "= 5.0.0"
    }
  }
}
HCL
cp "$lab/infra/.terraform.lock.hcl" "$job/versions/"
(cd "$job/versions" && terraform init -backend=false -input=false -lockfile=readonly)
clang -O2 "$lab/tools/probe.c" -o "$job/bin/mac"
ZIG_GLOBAL_CACHE_DIR="$job/zig-global" ZIG_LOCAL_CACHE_DIR="$job/zig-local" \
  zig cc -target aarch64-linux-musl -static -O2 "$lab/tools/probe.c" -o "$job/bin/linux"
docker --context "$context" build --platform linux/arm64 --provenance=false \
  -t tf-fargate-bench:local "$lab/app"
