# Only the trusted seed container can write to the mirror volume.
set -eu
version=$1
project=$(printf '%s' "$2" | sha256sum | cut -d' ' -f1)
case $(uname -m) in aarch64) platform=linux_arm64 ;; x86_64) platform=linux_amd64 ;; *) exit 1 ;; esac
package=registry.terraform.io/hashicorp/aws/$version/$platform
view=/store/projects/$project/$package
report() {
    logical=$(find /store/projects -type f -exec stat -c %s {} + | awk '{ sum += $1 } END { printf "%.2f", sum / 1048576 }')
    physical=$(du -sk /store | awk '{printf "%.2f", $1 / 1024}')
    printf 'AWS mirror · %s · %s\nProject file sizes: %s MiB · Mirror disk allocation: %s MiB\n' "$version" "$platform" "$logical" "$physical"
}
if test -d "$view"; then
    report
    exit 0
fi
mkdir -p /store/objects "/store/packages/$(dirname "$package")" "$(dirname "$view")"
stage=$(mktemp -d /store/.publish.XXXXXX)
trap 'rm -rf "$stage"' EXIT
cd "$stage"
if ! test -d "/store/packages/$package"; then
    printf 'terraform {\n required_providers {\n aws = { source = "hashicorp/aws", version = "= %s" }\n }\n}\n' "$version" > main.tf
    terraform init -no-color -input=false -backend=false
    mkdir verified
    for file in ".terraform/providers/$package"/*; do
        test -f "$file" && test ! -L "$file"
        digest=$(sha256sum "$file" | cut -d' ' -f1)
        mode=444
        if test -x "$file"; then mode=555; fi
        object=/store/objects/$digest.$mode
        chmod "$mode" "$file"
        ln "$file" "$object" || test -f "$object"
        ln "$object" "verified/$(basename "$file")"
    done
    mv -T verified "/store/packages/$package" || diff -qr verified "/store/packages/$package"
fi
cp -al "/store/packages/$package" view
mv -T view "$view" || diff -qr view "$view"
cd /
rm -rf "$stage"
report
