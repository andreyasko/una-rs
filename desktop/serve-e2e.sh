#!/usr/bin/env bash
# A una serve for the desktop app's automated run (desktop/drive.mjs, docs/desktop.md): a fresh database, migrated and
# seeded with `una seed` (every account's password is `password`, emails `seed<n>@example.test`), serving web/dist
# on 127.0.0.1:$PORT as http://localhost:$PORT. Stays in the foreground (as the server: it execs it) until stopped.
#
#   PSQL="docker exec -i una-rs-postgres-1 psql" PORT=8480 ADMIN_PORT=8481 E2E_DB=una_e2e_s55 desktop/serve-e2e.sh
#
# WEB_DIR serves another build of the web app. With FRESH=0 the database is kept as it is (a server started again on
# the same data, as the run does to come back online). Environment as web/scripts/e2e-server.sh's.
set -euo pipefail
cd "$(dirname "$0")/../web"

PORT="${PORT:-8480}"
UNA_BIN="${UNA_BIN:-../target/debug/una}"
PG_ADMIN_URL="${PG_ADMIN_URL:-postgres://una:una@localhost:55432/postgres}"
PSQL="${PSQL:-psql}"
E2E_DB="${E2E_DB:-una_e2e_desktop}"
DB_URL="${PG_ADMIN_URL%/*}/$E2E_DB"

[ -f dist/index.html ] || { echo "No build: run npm run build and scripts/build-sync-core.sh first." >&2; exit 2; }
[ -x "$UNA_BIN" ] || { echo "No una binary at $UNA_BIN: cargo build -p una." >&2; exit 2; }

export UNA_DATABASE__URL="$DB_URL"
export UNA_HTTP__BIND="127.0.0.1:$PORT"
export UNA_HTTP__ADMIN_BIND="127.0.0.1:${ADMIN_PORT:-$((PORT + 1))}"
export UNA_HTTP__PUBLIC_URL="http://localhost:$PORT"
export UNA_WEB__DIR="${WEB_DIR:-$PWD/dist}"
export UNA_TELEMETRY__LOG_FILTER="${UNA_TELEMETRY__LOG_FILTER:-warn}"
export UNA_HTTP__MAX_IN_FLIGHT_PER_CLIENT=0
export UNA_MEDIA__LOCAL_PATH="${UNA_MEDIA__LOCAL_PATH:-${TMPDIR:-/tmp}/una-desktop-e2e-media}"

if [ "${FRESH:-1}" = 1 ]; then
    if [[ "$PSQL" == docker* ]]; then
        $PSQL -U una -d postgres -v ON_ERROR_STOP=1 -c "DROP DATABASE IF EXISTS $E2E_DB" -c "CREATE DATABASE $E2E_DB" >/dev/null
    else
        $PSQL "$PG_ADMIN_URL" -v ON_ERROR_STOP=1 -c "DROP DATABASE IF EXISTS $E2E_DB" -c "CREATE DATABASE $E2E_DB" >/dev/null
    fi
    "$UNA_BIN" migrate >/dev/null
    "$UNA_BIN" seed --people 12 --follows 3 --posts 1 --groups 1 >/dev/null
fi

exec "$UNA_BIN" serve --with-worker
