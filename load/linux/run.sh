#!/bin/sh
# Starts two una servers in this container against the compose database and
# runs the load tool against them. TRANSPORT=valkey relays over Valkey;
# READ_DB names a replica to read from, such as the compose profile's
# (postgres://una:una@postgres-replica:5432/una_seed). Arguments go to
# una-fanout.
set -e
DB=${DB:-postgres://una:una@postgres:5432/una_seed}
export UNA_ENVIRONMENT=development UNA_DATABASE__URL=$DB UNA_DATABASE__MAX_CONNECTIONS=40 \
    UNA_TELEMETRY__LOG_FILTER=warn UNA_MAIL__TRANSPORT=capture \
    UNA_HTTP__MAX_IN_FLIGHT_PER_CLIENT=0
if [ -n "${READ_DB:-}" ]; then export UNA_DATABASE__READ_URL=$READ_DB; fi
if [ "$TRANSPORT" = valkey ]; then export UNA_REALTIME__VALKEY_URL=redis://valkey:6379; fi
UNA_NODE_ID=21 UNA_HTTP__BIND=127.0.0.1:8181 UNA_HTTP__ADMIN_BIND=127.0.0.1:9481 una serve --with-worker --migrate &
P1=$!
sleep 3
UNA_NODE_ID=22 UNA_HTTP__BIND=127.0.0.1:8182 UNA_HTTP__ADMIN_BIND=127.0.0.1:9482 una serve &
P2=$!
until curl -sf http://127.0.0.1:8181/healthz >/dev/null && curl -sf http://127.0.0.1:8182/healthz >/dev/null; do sleep 1; done
ulimit -n 65536 || true
una-fanout --database-url "$DB" --pid "$P1" --pid "$P2" "$@"
