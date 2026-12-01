#!/usr/bin/env bash
set -euo pipefail
kind create cluster --name podbag-qa --wait 180s
podbag kube counts -A | tee evidence/before.json | jq -e 'has("routes") | not'
curl -fsSL --retry 3 'https://raw.githubusercontent.com/openshift/api/f9b2d1ae30ebf759bc287c38474b41f246852cae/route/v1/zz_generated.crd-manifests/routes-Default.crd.yaml' -o "$RUNNER_TEMP/routes.yaml"
kubectl apply --server-side -f "$RUNNER_TEMP/routes.yaml"
kubectl wait crd/routes.route.openshift.io --for=condition=Established --timeout=60s
kubectl create namespace shop
kubectl -n shop create service clusterip web --tcp=80:80
kubectl -n shop apply -f - <<'YAML'
apiVersion: route.openshift.io/v1
kind: Route
metadata:
  name: store
spec:
  host: shop.example.test
  path: /orders
  to: {kind: Service, name: web}
  tls: {termination: edge}
YAML
podbag kube contexts | tee evidence/contexts.json | jq -e 'index("kind-podbag-qa") != null'
podbag kube counts -A | tee evidence/counts.json | jq -e '.routes == 1'
podbag kube list route -n shop | tee evidence/list.json | jq -e '.namespace == "shop" and [.items[].metadata.name] == ["store"]'
podbag kube inspect route store -n shop | tee evidence/inspect.json | jq -e '.spec.host == "shop.example.test" and .spec.path == "/orders" and .spec.to.name == "web" and .spec.tls.termination == "edge"'
kubectl -n shop delete route store
podbag kube list route -n shop | jq -e '.items == []'
