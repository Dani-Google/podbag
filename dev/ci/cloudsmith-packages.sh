#!/usr/bin/env bash
# Publish the checksum-verified DEB and RPM files from an existing GitHub release.
# Usage: cloudsmith-packages.sh RELEASE_DIR VERSION WORKSPACE/REPOSITORY
set -euo pipefail
export LC_ALL=C

cd "${1:?missing release directory}"
version=${2:?missing version}
repository=${3:?missing Cloudsmith repository}
packages=()
hashes=()

# Check the entire batch before starting any uploads.
for pattern in "podbag-desktop_${version}-*_amd64.deb" "podbag-desktop_${version}-*_arm64.deb" \
    "podbag-desktop-${version}-*.x86_64.rpm" "podbag-desktop-${version}-*.aarch64.rpm"; do
    mapfile -t matches < <(compgen -G "$pattern" || true)
    if (( ${#matches[@]} != 1 )); then
        echo "Expected one package matching $pattern, found ${#matches[@]}" >&2
        exit 1
    fi
    package=${matches[0]}
    hash=$(awk -v package="$package" '$2 == package { print $1 }' SHA256SUMS)
    if [[ ! $hash =~ ^[a-f0-9]{64}$ ]]; then
        echo "Expected one SHA256SUMS entry for $package" >&2
        exit 1
    fi
    printf '%s  %s\n' "$hash" "$package" | sha256sum --check --strict -
    packages+=("$package")
    hashes+=("$hash")
done

for index in "${!packages[@]}"; do
    package=${packages[index]}
    hash=${hashes[index]}
    listed=$(cloudsmith list packages "$repository" -F json -q "filename:$package")
    status=$(jq -er --arg filename "$package" --arg checksum "$hash" '
        .data | map(select(.filename == $filename))
        | if length == 0 then "missing"
          elif all(.[]; .is_downloadable == true and
              (.checksum_sha256 == $checksum or ((.tags.user // []) | index($checksum) != null)))
          then "published"
          else "conflict" end
    ' <<< "$listed")
    case "$status" in
        missing)
            cloudsmith push "${package##*.}" "$repository/any-distro/any-version" "$package" --tags "$hash"
            ;;
        published)
            echo "Already published with matching checksum: $package"
            ;;
        conflict)
            echo "Cloudsmith has an unavailable or different package named $package" >&2
            exit 1
            ;;
    esac
done
