#!/bin/sh
# Run inside the official Terraform image with /lab and /store mounted read-only.
set -eu
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cp -R /lab/modules /lab/environments "$work/"
first=
for root in dev/seoul prod/seoul prod/tokyo; do
  cd "$work/environments/$root"
  project=$(echo "$root" | tr / -)
  export TF_CLI_CONFIG_FILE="$work/$project.tfrc"
  printf 'provider_installation {\n filesystem_mirror {\n path = "/store/mirrors/%s"\n }\n}\n' "$project" > "$TF_CLI_CONFIG_FILE"
  terraform init -backend=false -input=false -lockfile=readonly -no-color >/dev/null
  terraform validate -no-color >/dev/null
  set -- .terraform/providers/registry.terraform.io/hashicorp/aws/*/*/terraform-provider-aws*
  test "$#" = 1 && test -x "$1"
  inode=$(stat -Lc '%d:%i' "$1")
  if test -z "$first"; then first=$inode; fi
  test "$inode" = "$first"
  printf 'PASS %-12s offline init, validate, provider inode %s\n' "$root" "$inode"
done
echo 'PASS 3 independent mirrors, 1 provider inode'
