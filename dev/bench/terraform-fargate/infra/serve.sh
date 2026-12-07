#!/bin/sh
# Emit one observation per task after the HTTP server answers on loopback.
(
    for attempt in 1 2 3 4 5 6 7 8 9 10; do
        body=$(wget -q -T 2 -O - http://127.0.0.1:8080/healthz)
        if test "$body" = podbag-fargate-ready-v1; then
            metrics=$(wget -q -T 2 -O - http://127.0.0.1:8080/cgi-bin/usage) || exit 1
            printf 'PBFG_READY %s\n' "$metrics"
            exit 0
        fi
        sleep 1
    done
) &
exec httpd -f -p 8080 -h /www
