#!/bin/sh
# Publish an unpacked, already verified AWS provider package from a trusted init.
set -eu
package=$(realpath "$1")
store=$(realpath "$2")
platform=$(basename "$package")
version=$(basename "$(dirname "$package")")
mirror="$store/mirror"
if test "$#" -eq 3; then
    case "$3" in ""|.|..|*[!a-zA-Z0-9_-]*) exit 2 ;; esac
    mirror="$store/mirrors/$3"
fi
parent="$mirror/registry.terraform.io/hashicorp/aws/$version"
test -f "$package/terraform-provider-aws_v${version}_x5" || {
    # Some releases use another protocol suffix or omit it.
    set -- "$package"/terraform-provider-aws_v"$version"*
    test "$#" -eq 1 && test -x "$1" || exit 1
}
mkdir -p "$store/objects" "$parent"
stage=$(mktemp -d "$store/.publish.XXXXXX")
trap 'rm -rf "$stage"' EXIT
mkdir "$stage/package"
# AWS packages have a flat directory. Reject unexpected entries.
for file in "$package"/*; do
    test -f "$file" && test ! -L "$file" || exit 1
    hash=$(sha256sum "$file")
    mode=444
    if test -x "$file"; then mode=555; fi
    object="$store/objects/${hash%% *}.$mode"
    if ! test -f "$object"; then
        cp "$file" "$stage/blob"
        chmod "$mode" "$stage/blob"
        ln "$stage/blob" "$object" || test -f "$object"
        rm "$stage/blob"
    fi
    ln "$object" "$stage/package/$(basename "$file")"
done
chmod 755 "$stage/package"
# Expose a complete directory. Concurrent publishers must agree on its contents.
if ! mv -T "$stage/package" "$parent/$platform" 2>/dev/null; then
    diff -qr "$stage/package" "$parent/$platform"
fi
