#!/bin/sh
# Runs k6 scenarios against two una servers on this machine, the first
# with the worker, reading from READ_DB when it is set (load/README.md,
# "Reading from a replica"). k6 runs in the compose `k6` service.
#
#   PEOPLE=20000 READ_DB=postgres://una:una@localhost:55433/una_load \
#     load/run.sh feeds.js writes.js posting.js
#
# K6_ARGS go to k6 as they are, such as `-e RATE=20 -e DURATION=30s` for
# posting.js. Each scenario gets servers of its own, so the metrics kept with it are
# its own. Everything goes to OUT: k6's summary, both servers' /metrics
# and logs, the busiest statements on the primary and the replica (from
# pg_stat_statements, reset before the scenario), and the replica's lag
# sampled every second.
set -eu
cd "$(dirname "$0")/.."

DB=${DB:-postgres://una:una@localhost:55432/una_load}
READ_DB=${READ_DB:-}
UNA=${UNA:-target/release/una}
PEOPLE=${PEOPLE:?set PEOPLE to how many people the database was seeded with}
OUT=${OUT:-load/runs/$(date -u +%Y%m%dT%H%M%SZ)}
# Where k6, in a container, reaches servers on this machine. Docker
# Desktop forwards that name to the host's loopback; on Linux it is the
# bridge's gateway, so there set LISTEN=0.0.0.0 (or the bridge address).
HOST=${HOST:-host.docker.internal}
LISTEN=${LISTEN:-127.0.0.1}
NAME=${DB##*/}
mkdir -p "$OUT"

export UNA_ENVIRONMENT=development UNA_DATABASE__URL="$DB" UNA_DATABASE__MAX_CONNECTIONS=40 \
    UNA_TELEMETRY__LOG_FILTER=warn UNA_MAIL__TRANSPORT=capture \
    UNA_HTTP__MAX_IN_FLIGHT_PER_CLIENT=0
# k6 is one address; it says each person signs in from their own
# (common.js), or sign-ins stop at the per-address limit.
export UNA_HTTP__TRUSTED_PROXY_HOPS=1
if [ -n "$READ_DB" ]; then export UNA_DATABASE__READ_URL="$READ_DB"; fi
if [ -n "${VALKEY:-}" ]; then export UNA_REALTIME__VALKEY_URL="$VALKEY"; fi

sql() { # service, statement
    docker compose exec -T "$1" psql -U una -d "$NAME" -X -q -At -F ' | ' -c "$2"
}

# Upper bounds of a Prometheus histogram's p50, p90 and p99, by label set,
# summed over the files given.
quantiles() { # metric, files...
    metric=$1
    shift
    awk -v m="$metric" '
        index($0, m "_bucket{") == 1 {
            labels = $0; sub(/^[^{]*\{/, "", labels); sub(/\}.*$/, "", labels)
            le = labels; sub(/.*le="/, "", le); sub(/".*/, "", le)
            key = labels; gsub(/,?le="[^"]*"/, "", key)
            n[key, le] += $NF; les[le] = 1; keys[key] = 1
        }
        END {
            for (k in keys) {
                total = n[k, "+Inf"]
                if (total == 0) continue
                line = sprintf("%s{%s} count %d", m, k, total)
                split("0.5 0.9 0.99", qs, " ")
                for (i = 1; i <= 3; i++) {
                    best = "+Inf"
                    for (le in les) if (le != "+Inf" && n[k, le] >= qs[i] * total && (best == "+Inf" || le + 0 < best + 0)) best = le
                    line = line sprintf(", p%g <= %ss", qs[i] * 100, best)
                }
                print line
            }
        }' "$@"
}

for scenario in "$@"; do
    name=${scenario%.js}
    # A scenario given twice (a cold pass, then a warm one) keeps both.
    n=1
    while [ -e "$OUT/$name.k6.txt" ]; do n=$((n + 1)); name=${scenario%.js}-$n; done
    echo "== $name"
    UNA_HTTP__BIND=$LISTEN:8181 UNA_HTTP__ADMIN_BIND=127.0.0.1:9481 \
        "$UNA" serve --with-worker >"$OUT/$name.server-1.log" 2>&1 &
    p1=$!
    UNA_HTTP__BIND=$LISTEN:8182 UNA_HTTP__ADMIN_BIND=127.0.0.1:9482 \
        "$UNA" serve >"$OUT/$name.server-2.log" 2>&1 &
    p2=$!
    until curl -sf http://127.0.0.1:8181/healthz >/dev/null && curl -sf http://127.0.0.1:8182/healthz >/dev/null; do
        if ! kill -0 "$p1" 2>/dev/null || ! kill -0 "$p2" 2>/dev/null; then
            echo "a server stopped; see $OUT/$name.server-*.log" >&2
            exit 1
        fi
        sleep 1
    done

    sql postgres "SELECT pg_stat_statements_reset()" >/dev/null
    if [ -n "$READ_DB" ]; then sql postgres-replica "SELECT pg_stat_statements_reset()" >/dev/null; fi
    (
        echo "time | state | bytes behind | replay lag"
        while :; do
            sql postgres "SELECT to_char(now(), 'HH24:MI:SS'), state, pg_wal_lsn_diff(pg_current_wal_lsn(), replay_lsn), replay_lag FROM pg_stat_replication" || true
            sleep 1
        done
    ) >"$OUT/$name.replication.txt" &
    sampler=$!

    status=0
    docker compose run --rm k6 run --quiet \
        -e BASE="http://$HOST:8181,http://$HOST:8182" -e PEOPLE="$PEOPLE" ${K6_ARGS:-} \
        --summary-export "/load/${OUT#load/}/$name.json" "$scenario" \
        >"$OUT/$name.k6.txt" 2>&1 || status=$?

    kill "$sampler"
    wait "$sampler" 2>/dev/null || true
    curl -s http://127.0.0.1:9481/metrics >"$OUT/$name.metrics-1.txt"
    curl -s http://127.0.0.1:9482/metrics >"$OUT/$name.metrics-2.txt"
    kill "$p1" "$p2"
    wait "$p1" "$p2" || true

    # Every statement's calls and milliseconds together, then the busiest.
    here="dbid = (SELECT oid FROM pg_database WHERE datname = current_database())"
    top="(SELECT sum(calls)::bigint, round(sum(total_exec_time)::numeric, 1), 'all statements'
          FROM pg_stat_statements WHERE $here)
         UNION ALL
         (SELECT calls, round(total_exec_time::numeric, 1), left(regexp_replace(query, '\s+', ' ', 'g'), 120)
          FROM pg_stat_statements WHERE $here ORDER BY calls DESC LIMIT 15)"
    sql postgres "$top" >"$OUT/$name.statements-primary.txt"
    if [ -n "$READ_DB" ]; then sql postgres-replica "$top" >"$OUT/$name.statements-replica.txt"; fi

    tail -n 60 "$OUT/$name.k6.txt"
    for metric in una_timeline_fan_out_lag_seconds una_job_wait_seconds; do
        quantiles "$metric" "$OUT/$name.metrics-1.txt" "$OUT/$name.metrics-2.txt"
    done
    echo "k6 exited $status (thresholds missed when 99); details in $OUT"
done
