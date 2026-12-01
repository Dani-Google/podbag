#!/usr/bin/env bash
set -euo pipefail
authdir=$(mktemp -d)
password=$(openssl rand -hex 24)
printf '::add-mask::%s\n' "$password"
printf '%s\n' "$password" | htpasswd -niB podbagqa > "$authdir/htpasswd"
docker run -d --name qa-registry -p 127.0.0.1:5501:5000 -v "$authdir:/auth:ro" -e REGISTRY_AUTH=htpasswd -e REGISTRY_AUTH_HTPASSWD_REALM=QA -e REGISTRY_AUTH_HTPASSWD_PATH=/auth/htpasswd registry:2.8.3
registry=127.0.0.1:5501
for i in {1..45}; do if response=$(curl -s -o /dev/null -w '%{http_code}' "http://$registry/v2/") && [[ "$response" == 401 ]]; then break; fi; sleep 1; done
echo "Unauthenticated registry HTTP status: $response"
test "$response" = 401
printf '%s\n' "$password" | sudo podbag login "$registry" --username podbagqa --password-stdin
docker pull busybox:1.37.0
source=$(docker create busybox:1.37.0)
docker export --output="$RUNNER_TEMP/rootfs.tar" "$source"
ref="$registry/qa/roundtrip:041"
sudo podbag image import "$RUNNER_TEMP/rootfs.tar" "$ref"
sudo podbag push "$ref"
curl -fsS -u "podbagqa:$password" "http://$registry/v2/qa/roundtrip/tags/list" | tee evidence/tags.json | jq -e '.tags == ["041"]'
sudo podbag rmi "$ref"
sudo podbag pull "$ref"
value=$(sudo podbag run --rm --network none "$ref" echo OCI-roundtrip)
echo "$value"
test "$value" = OCI-roundtrip
sudo podbag logout "$registry"
