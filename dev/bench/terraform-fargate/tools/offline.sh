#!/bin/sh
# Run inside the official Terraform image with networking disabled.
set -eu
layout=${1:?plain or dedup}
case "$layout" in
    plain) mirrors=/store/plain ;;
    dedup) mirrors=/store/dedup/mirrors ;;
    *) exit 2 ;;
esac
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
for project in dev-seoul prod-seoul prod-tokyo; do
    dir="$work/$project"
    mkdir "$dir"
    cp /input/providers.tf /input/.terraform.lock.hcl "$dir/"
    printf 'provider_installation {\n filesystem_mirror {\n path = "%s"\n }\n}\n' \
        "$mirrors/$project" > "$dir/terraform.rc"
    TF_CLI_CONFIG_FILE="$dir/terraform.rc" CHECKPOINT_DISABLE=1 \
        terraform -chdir="$dir" init -backend=false -input=false -lockfile=readonly >/dev/null
    bin=$(find "$mirrors/$project" -type f -name 'terraform-provider-aws*')
    test -x "$bin"
    stat -c '%d:%i' "$bin" >> "$work/inodes"
done
count=$(sort -u "$work/inodes" | wc -l)
case "$layout" in
    plain) test "$count" -eq 3 ;;
    dedup) test "$count" -eq 1 ;;
esac
printf 'Verified %s: three offline inits, distinct provider inodes = %d\n' "$layout" "$count"
