#!/usr/bin/env bash
# Exercise the local cluster's lifecycle on a rootful Podbag engine on Linux (the native
# provider), with the pod runtime in PODBAG_TEST_KIND_RUNTIME (containerd or podbag).
# usage: dev/ci/linux-local-kubernetes.sh PATH_TO_STATIC_PODBAG
# Runs as a user with passwordless sudo. Uses its own engine socket, data and run folders.
set -euo pipefail

if [[ $# != 1 || ! -x "$1" ]]; then
  echo "Usage: $0 PATH_TO_STATIC_PODBAG" >&2
  exit 2
fi

case "$(uname -m)" in
  x86_64) arch=amd64 kubectl_sha=8b8f088da2dab964f853b38464033b1be15ede2839eca751482357c45abdd05a ;;
  aarch64) arch=arm64 kubectl_sha=0ecf44450ee6063bf19dd166a103ee6df4a9034455c2abce626e6eea657d73fb ;;
  *) echo "No kubectl checksum for $(uname -m)" >&2; exit 2 ;;
esac

export LC_ALL=C
PODBAG_BIN="$(cd "$(dirname "$1")" && pwd -P)/$(basename "$1")"
export PODBAG_BIN
scratch=$(mktemp -d /tmp/podbag-kube.XXXXXX)
engine_dir=/var/tmp/podbag-kube-engine
socket=/run/podbag-kube/docker.sock
export PODBAG_UI_DIR="$scratch/desktop" KUBECONFIG="$scratch/external-kubeconfig"
export DOCKER_CONFIG="$scratch/docker-config" DOCKER_HOST="unix://$socket"
export PODBAG_KUBERNETES_NATIVE=1
unset DOCKER_CONTEXT DOCKER_TLS DOCKER_TLS_VERIFY DOCKER_CERT_PATH DOCKER_API_VERSION
unset KIND_EXPERIMENTAL_DOCKER_NETWORK
mkdir -p "$scratch/bin" "$scratch/app" "$PODBAG_UI_DIR" "$DOCKER_CONFIG"
: > "$KUBECONFIG"

# The kubelet runs with protectKernelDefaults: the host must have its values.
sysctls="vm.overcommit_memory=1 kernel.panic=10 kernel.panic_on_oops=1"
saved=$(for s in $sysctls; do k=${s%%=*}; printf '%s=%s ' "$k" "$(sysctl -n "$k")"; done)
# The rules this script adds to Docker's firewall, to delete at the end.
firewall=()

cleanup() {
  local status=$?
  # Try every step: one that fails must not skip the others.
  set +e
  if [[ "$status" != 0 ]]; then
    echo "== engine log"
    sudo tail -n 150 "$scratch/engine.log" || true
  fi
  sudo env DOCKER_HOST="unix://$socket" KIND_EXPERIMENTAL_PROVIDER=docker \
    "$scratch/app/podbag-kind" get clusters 2>/dev/null | while read -r name; do
      sudo env DOCKER_HOST="unix://$socket" KIND_EXPERIMENTAL_PROVIDER=docker \
        "$scratch/app/podbag-kind" delete cluster --name "$name" || true
    done
  # Kind leaves its network, and the network's bridge outlives the engine.
  sudo docker -H "unix://$socket" network rm kind > /dev/null 2>&1
  if [[ -n "${engine:-}" ]]; then
    sudo kill "$engine" 2>/dev/null || true
    wait "$engine" 2>/dev/null || true
  fi
  # The engine keeps its images mounted in its run folder.
  findmnt -rn -o TARGET | grep "^${socket%/*}/" | sort -r | while read -r mount; do
    sudo umount "$mount" || sudo umount -l "$mount" || true
  done
  sudo rm -rf "${socket%/*}"
  for rule in "${firewall[@]}"; do
    # shellcheck disable=SC2086
    sudo $rule
  done
  # shellcheck disable=SC2086
  sudo sysctl -q -w $saved || true
  sudo rm -rf "$scratch" "$engine_dir"
  exit "$status"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

kubectl_version=v1.36.4
sh desktop/kind/fetch.sh linux "$arch" "$scratch/app/podbag-kind"
curl --fail --silent --show-error --location --retry 3 --proto '=https' \
  --output "$scratch/bin/kubectl" "https://dl.k8s.io/release/$kubectl_version/bin/linux/$arch/kubectl"
printf '%s  %s\n' "$kubectl_sha" "$scratch/bin/kubectl" | sha256sum --check
chmod +x "$scratch/bin/kubectl"
export PATH="$scratch/bin:$PATH"
command -v docker >/dev/null || { echo "The Docker CLI is required" >&2; exit 2; }

# shellcheck disable=SC2086
sudo sysctl -q -w $sysctls
# Docker runs on the runner. Its firewall drops what other bridges forward (`podbag check`
# warns of it), so the nodes could not reach a registry.
for table in iptables ip6tables; do
  sudo "$table" -n -L DOCKER-USER > /dev/null 2>&1 || continue
  for rule in "-i podbag0" "-o podbag0" "-i pbg-+" "-o pbg-+"; do
    # shellcheck disable=SC2086
    sudo "$table" -I DOCKER-USER $rule -j ACCEPT
    firewall+=("$table -D DOCKER-USER $rule -j ACCEPT")
  done
  echo "Docker's $table firewall: Podbag's bridges may forward"
done
sudo env PODBAG_DATA_DIR="$engine_dir/data" PODBAG_RUNTIME_DIR=/run/podbag-kube \
  "$PODBAG_BIN" system service --socket "$socket" --timeout 0 > "$scratch/engine.log" 2>&1 &
engine=$!
for _ in $(seq 100); do sudo docker -H "unix://$socket" version > /dev/null 2>&1 && break; sleep 0.2; done
sudo docker -H "unix://$socket" info --format '{{.ID}} {{.CgroupVersion}} {{.SecurityOptions}}'

test_name=dashboard::local_kubernetes::tests::linux_desktop_manages_a_real_native_kind_cluster
# Put the backend's test executable next to Kind, like the installed app.
cargo test --locked --lib --no-run --message-format=json > "$scratch/cargo.json"
test_bin=$(jq -er 'select(.reason == "compiler-artifact" and .target.name == "podbag" and .profile.test and .executable != null) | .executable' "$scratch/cargo.json")
cp "$test_bin" "$scratch/app/podbag-test"
# The engine's socket is root's: the test runs as root, with this environment.
sudo --preserve-env=PODBAG_BIN,PODBAG_UI_DIR,KUBECONFIG,DOCKER_CONFIG,DOCKER_HOST,PODBAG_KUBERNETES_NATIVE,PODBAG_TEST_KIND_RUNTIME,PODBAG_TEST_KIND_VERSION,PODBAG_TEST_KIND_NODES,PATH \
  "$scratch/app/podbag-test" "$test_name" --ignored --exact --nocapture | tee "$scratch/test.log"
grep -qFx "test $test_name ... ok" "$scratch/test.log"
