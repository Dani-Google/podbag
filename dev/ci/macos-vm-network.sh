#!/bin/bash
# A Mac that has the subnet macOS shares with its VMs (192.168.64.0/24) itself, like the
# hosted macOS 26 Intel runner, which is a VM on that subnet: podbag must move its VM to a
# free subnet, and must name the conflict when it is told to keep the shared network.
# On a Mac with another network, only the pull is checked.
# Usage: dev/ci/macos-vm-network.sh path/to/podbag
set -euo pipefail
podbag=$1
home=${PODBAG_MAC_HOME:-$HOME/.podbag}
shared=192.168.64.0/24

show() {
  echo "\$ $*"
  "$@"
}

network() {
  "$podbag" vm status --json | python3 -c 'import json, sys; print(json.load(sys.stdin)["network"])'
}

# The command must fail, and say all of the texts that follow it.
refused() {
  local said=$1
  shift
  if show "$@" > "$said" 2>&1; then
    cat "$said"
    echo "it must fail: $*" >&2
    exit 1
  fi
  cat "$said"
}

says() {
  grep -qF -- "$2" "$1" || { echo "missing in the output: $2" >&2; exit 1; }
}

show sw_vers -productVersion
mac=$(ipconfig getifaddr en0 || true)
echo "en0: ${mac:-no address}"
case $mac in
  192.168.64.*) taken=1 ;;
  *) taken=0 ;;
esac

# By itself, podbag starts the VM where it reaches a registry.
show "$podbag" vm start
echo "VM network: $(network)"
show "$podbag" check
cpu=$("$podbag" run --rm mirror.gcr.io/library/alpine:3.22 uname -m)
echo "a pulled image runs on $cpu"
show "$podbag" vm stop
if [ "$taken" = 0 ]; then
  echo "this Mac does not have $shared: nothing to move"
  exit 0
fi
grep -F "$shared is also a network of the Mac" "$home/run/host.log"

# On the shared network, it says why nothing is reached.
out=$(mktemp)
export PODBAG_VM_SUBNET=shared
show "$podbag" vm start 2>&1 | tee "$out"
says "$out" "podbag: the VM cannot reach the internet"
says "$out" "cause: its network $shared is also a network of the Mac (en0, $mac/"
says "$out" "fix:   unset PODBAG_VM_SUBNET, then podbag vm restart"
show "$podbag" check | tee "$out"
says "$out" "warn  VM network"
refused "$out" "$podbag" pull mirror.gcr.io/library/busybox:1.37.0
says "$out" "podbag: cannot reach registry mirror.gcr.io"
says "$out" "podbag: the VM cannot reach the internet"
show "$podbag" vm stop
rm -f "$out"
