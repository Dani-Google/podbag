#!/bin/sh
# Populate three project mirrors on a trusted, named PODBAG volume.
set -eu
volume=${1:?usage: prepare.sh VOLUME}
case "$volume" in .*|-*|*[!A-Za-z0-9_.-]*) echo "Expected a named volume" >&2; exit 2 ;; esac
lab=$(cd "$(dirname "$0")" && pwd -P)
exec podbag run --rm -i -v "$lab:/lab:ro" -v "$volume:/store" \
  -e CHECKPOINT_DISABLE=1 --entrypoint /bin/sh docker.io/hashicorp/terraform:1.10.0 -es <<'SEED'
cd "$(mktemp -d)"
cp /lab/provider/versions.tf /lab/provider/.terraform.lock.hcl .
terraform init -input=false -backend=false -lockfile=readonly -no-color
set -- .terraform/providers/registry.terraform.io/hashicorp/aws/*/*
test "$#" = 1 && test -d "$1"
for project in dev-seoul prod-seoul prod-tokyo; do
  sh /lab/publish.sh "$1" /store "$project"
done
SEED
