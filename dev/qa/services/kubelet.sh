#!/usr/bin/env bash
set -euo pipefail
curl -fsSL --retry 3 'https://github.com/k3s-io/k3s/releases/download/v1.35.1%2Bk3s1/k3s' -o "$RUNNER_TEMP/k3s"
echo "e406ca6e47673d747ab4665c90a9285615fe082e2593343725ed043ae163abbf  $RUNNER_TEMP/k3s" | sha256sum --check
chmod +x "$RUNNER_TEMP/k3s"
sudo modprobe overlay
sudo modprobe br_netfilter
sudo sysctl -w net.ipv4.ip_forward=1
sudo env PODBAG_K3S_ARGS='--node-name podbag-qa' qa-release-source/dev/cri/k3s.sh start /usr/local/bin/podbag "$RUNNER_TEMP/k3s"
runtime=$(sudo "$RUNNER_TEMP/k3s" kubectl get node podbag-qa -o jsonpath='{.status.nodeInfo.containerRuntimeVersion}')
echo "Node runtime: $runtime"
[[ "$runtime" == podbag://* ]]
sudo qa-release-source/dev/cri/k3s-e2e.sh "$RUNNER_TEMP/k3s"
