#!/bin/sh
# Input is an unpacked AWS package verified by the trusted publisher.
set -eu
test "$#" -eq 3
package=$(realpath "$1")
store=$(realpath "$2")
case "$3" in ""|*[!A-Za-z0-9_-]*) exit 2 ;; esac
version=$(basename "$(dirname "$package")")
platform=$(basename "$package")
parent="$store/mirrors/$3/registry.terraform.io/hashicorp/aws/$version"
mkdir -p "$store/objects" "$parent"
stage=$(mktemp -d "$store/.publish.XXXXXX")
trap 'rm -rf "$stage"' EXIT
mkdir "$stage/package"
set -- "$package"/terraform-provider-aws_v"$version"*
test "$#" -eq 1 && test -x "$1"
# AWS release packages used here contain only regular files at the top level.
for file in "$package"/* "$package"/.[!.]* "$package"/..?*; do
  if ! test -e "$file" && ! test -L "$file"; then continue; fi
  test -f "$file" && test ! -L "$file"
  hash=$(sha256sum "$file")
  mode=444
  if test -x "$file"; then mode=555; fi
  object="$store/objects/${hash%% *}.$mode"
  if ! test -f "$object"; then
    cp "$file" "$stage/blob"
    chmod "$mode" "$stage/blob"
    ln "$stage/blob" "$object" 2>/dev/null || test -f "$object"
    rm "$stage/blob"
  fi
  ln "$object" "$stage/package/$(basename "$file")"
done
# Rename the complete package on the same filesystem. A retry must match exactly.
if ! mv -T "$stage/package" "$parent/$platform" 2>/dev/null; then
  test -d "$parent/$platform"
  diff -qr "$stage/package" "$parent/$platform"
  for file in "$stage/package"/*; do
    test "$file" -ef "$parent/$platform/$(basename "$file")"
  done
fi
