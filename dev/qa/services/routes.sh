#!/usr/bin/env bash
set -euo pipefail
kind create cluster --name podbag-qa --wait 180s
podbag kube counts -A | tee evidence/before.json | jq -e 'has("routes") | not'
curl -fsSL --retry 3 'https://raw.githubusercontent.com/openshift/api/f9b2d1ae30ebf759bc287c38474b41f246852cae/route/v1/zz_generated.crd-manifests/routes-Default.crd.yaml' -o "$RUNNER_TEMP/routes.yaml"
kubectl apply --server-side -f "$RUNNER_TEMP/routes.yaml"
kubectl wait crd/routes.route.openshift.io --for=condition=Established --timeout=60s
kubectl create namespace shop
kubectl -n shop create deployment web --image=busybox:1.37.0 -- sh -ec 'mkdir -p /www; echo podbag-route-ok >/www/orders; exec httpd -f -p 8080 -h /www'
kubectl -n shop create service clusterip web --tcp=80:8080
kubectl -n shop rollout status deploy/web --timeout=150s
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
# Run the upstream HAProxy router in the disposable cluster and read the exposed service over TLS.
router=https://raw.githubusercontent.com/openshift/router/347f03e9d6caaf6bf249bf1d2075965112eab228/deploy
curl -fsSL --retry 3 "$router/router_rbac.yaml" | kubectl apply -f -
kubectl create clusterrole qa-router-endpointslices --verb=get,list,watch --resource=endpointslices.discovery.k8s.io
kubectl create clusterrolebinding qa-router-endpointslices --clusterrole=qa-router-endpointslices --serviceaccount=openshift-ingress:ingress-router
tls="$RUNNER_TEMP/route-tls"
mkdir -m 700 "$tls"
openssl req -new -x509 -newkey rsa:2048 -nodes -days 1 -subj '/CN=shop.example.test' \
  -addext 'subjectAltName=DNS:shop.example.test' -keyout "$tls/tls.key" -out "$tls/tls.crt" 2>/dev/null
kubectl -n openshift-ingress create secret tls qa-certificate --cert="$tls/tls.crt" --key="$tls/tls.key"
curl -fsSL --retry 3 "$router/router.yaml" -o "$RUNNER_TEMP/router.yaml"
cat > "$RUNNER_TEMP/router-patch.yaml" <<'PATCH'
spec:
  template:
    spec:
      volumes:
      - name: tls
        secret: {secretName: qa-certificate}
      containers:
      - name: router
        image: quay.io/openshift/origin-haproxy-router@sha256:2f699154bd111046803c77e2a33234e5b0479f05ede1e214a14767c1d952e3a0
        env:
        - {name: DEFAULT_CERTIFICATE_DIR, value: /etc/qa-certificate}
        volumeMounts:
        - {name: tls, mountPath: /etc/qa-certificate, readOnly: true}
        readinessProbe:
          httpGet: {host: localhost, path: /healthz/ready, port: 1936}
PATCH
kubectl patch --local -f "$RUNNER_TEMP/router.yaml" --patch-file "$RUNNER_TEMP/router-patch.yaml" -o yaml | kubectl apply -f -
if ! kubectl -n openshift-ingress rollout status deploy/ingress-router --timeout=180s; then
  kubectl -n openshift-ingress describe pods
  kubectl -n openshift-ingress logs deploy/ingress-router --tail=100 || true
  exit 1
fi
kubectl -n openshift-ingress port-forward deploy/ingress-router 18443:443 >evidence/forward.log 2>&1 &
forward=$!
trap 'kill "$forward" 2>/dev/null || true' EXIT
curl --noproxy '*' --retry 20 --retry-all-errors --retry-delay 2 -fsS --connect-timeout 3 --max-time 8 \
  --cacert "$tls/tls.crt" --resolve shop.example.test:18443:127.0.0.1 -H 'Host: shop.example.test' \
  https://shop.example.test:18443/orders | tee evidence/route-response.txt
grep -Fx 'podbag-route-ok' evidence/route-response.txt
podbag kube inspect route store -n shop | tee evidence/admitted.json | jq -e 'any(.status.ingress[]?.conditions[]?; .type == "Admitted" and .status == "True")'
kubectl -n shop delete route store
podbag kube list route -n shop | jq -e '.items == []'
