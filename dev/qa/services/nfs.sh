#!/usr/bin/env bash
set -euo pipefail
sudo apt-get -qq update
sudo apt-get -qq install -y nfs-common
sudo modprobe nfs
mkdir "$RUNNER_TEMP/nfs-export"
docker build -q -t podbag-qa-nfs dev/qa/services/nfs
docker run -d --name qa-nfs --cap-add DAC_READ_SEARCH -v "$RUNNER_TEMP/nfs-export:/exports" podbag-qa-nfs
address=$(docker inspect -f '{{range.NetworkSettings.Networks}}{{.IPAddress}}{{end}}' qa-nfs)
for i in {1..60}; do if nc -zw1 "$address" 2049; then break; fi; sleep 1; done
nc -zw1 "$address" 2049
docker pull busybox:1.37.0
source=$(docker create busybox:1.37.0)
docker export --output="$RUNNER_TEMP/rootfs.tar" "$source"
sudo podbag image import "$RUNNER_TEMP/rootfs.tar" qa/nfs:041
sudo podbag volume create --opt type=nfs4 --opt "device=$address:/qa" --opt "o=addr=$address,vers=4.1,proto=tcp" qa-data
sudo podbag volume inspect qa-data | tee evidence/volume.json | jq -e --arg device "$address:/qa" '.nfs.device == $device'
sudo podbag run --rm --network none -v qa-data:/mnt qa/nfs:041 sh -ec 'printf "%s" podbag-nfs-roundtrip >/mnt/value; chmod 640 /mnt/value'
test "$(sudo cat "$RUNNER_TEMP/nfs-export/value")" = podbag-nfs-roundtrip
output=$(sudo podbag run --rm --network none -v qa-data:/mnt:ro qa/nfs:041 sh -ec 'cat /mnt/value; echo; stat -c %a /mnt/value; if touch /mnt/write-test; then exit 7; else echo readonly; fi')
printf '%s\n' "$output"
test "$output" = $'podbag-nfs-roundtrip\n640\nreadonly'
