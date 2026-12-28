#!/usr/bin/env bash
# Runs scripts/e2e.mjs against a una serve of its own: a fresh database,
# migrated and seeded with `una seed`, serving web/dist through [web] dir on
# 127.0.0.1:$PORT. Stops the server when done, whatever happened.
#
#   npm run build && scripts/e2e-server.sh [e2e.mjs arguments]
#
# Environment:
#   UNA_BIN        the una binary (default ../target/debug/una; cargo build -p una)
#   PORT           the server's port (default 8160)
#   ADMIN_PORT     its admin port (default PORT+1), for runs side by side whose PORTs are one apart
#   IDP_PORT       the stand-in sign-in provider's port (default PORT+2), which must be free
#   STRIPE_PORT    the stand-in payment provider's port (default PORT+3), which must be free
#   PG_ADMIN_URL   a Postgres the script may create databases on
#                  (default postgres://una:una@localhost:55432/postgres)
#   PSQL           how to run psql (default psql; locally, for the compose
#                  Postgres: PSQL="docker exec -i una-rs-postgres-1 psql")
#   E2E_DB         the database to create, dropped first (default una_web_e2e)
#   CHROME         Chrome's binary, for e2e.mjs (it looks in the usual places)
set -euo pipefail
cd "$(dirname "$0")/.."

PORT="${PORT:-8160}"
UNA_BIN="${UNA_BIN:-../target/debug/una}"
PG_ADMIN_URL="${PG_ADMIN_URL:-postgres://una:una@localhost:55432/postgres}"
PSQL="${PSQL:-psql}"
E2E_DB="${E2E_DB:-una_web_e2e}"
DB_URL="${PG_ADMIN_URL%/*}/$E2E_DB"

[ -f dist/index.html ] || { echo "No build: run npm run build first." >&2; exit 2; }
[ -x "$UNA_BIN" ] || { echo "No una binary at $UNA_BIN: cargo build -p una." >&2; exit 2; }

if [[ "$PSQL" == docker* ]]; then
    # psql inside the container: it reaches Postgres on its own port.
    $PSQL -U una -d postgres -v ON_ERROR_STOP=1 -c "DROP DATABASE IF EXISTS $E2E_DB" -c "CREATE DATABASE $E2E_DB" >/dev/null
else
    $PSQL "$PG_ADMIN_URL" -v ON_ERROR_STOP=1 -c "DROP DATABASE IF EXISTS $E2E_DB" -c "CREATE DATABASE $E2E_DB" >/dev/null
fi

export UNA_DATABASE__URL="$DB_URL"
export UNA_HTTP__BIND="127.0.0.1:$PORT"
export UNA_HTTP__ADMIN_BIND="127.0.0.1:${ADMIN_PORT:-$((PORT + 1))}"
export UNA_HTTP__PUBLIC_URL="http://localhost:$PORT"
export UNA_WEB__DIR="$PWD/dist"
# Mail is written to the log (the log transport) at info: settings' checks read a confirmation's code and link
# there (E2E_SERVER_LOG), as the run has no mailbox.
export UNA_TELEMETRY__LOG_FILTER="${UNA_TELEMETRY__LOG_FILTER:-warn,una_mail=info}"
# Sign-in from one address many times over: the test's own runs.
export UNA_HTTP__MAX_IN_FLIGHT_PER_CLIENT=0
# One proxy hop: a request without X-Forwarded-For is its peer, as before, and the sign-up checks
# (scripts/e2e-sign-up.mjs) send each sign-up from a private address of its own, since the run's accounts
# spend the ten sign-ups an hour una-rs takes from one address.
export UNA_HTTP__TRUSTED_PROXY_HOPS=1

# A sign-in provider for the check: e2e.mjs stands one in on IDP_PORT (an OpenID Connect issuer with its own
# keys), which the server reaches because private networks are allowed here. Nothing listens there until
# e2e.mjs runs; the server asks for the provider's document only when a sign-in first needs it.
export IDP_PORT="${IDP_PORT:-$((PORT + 2))}"
export UNA_SIGN_IN__ALLOW_PRIVATE_NETWORKS=true
export UNA_SIGN_IN__PROVIDERS__E2E__KIND=oidc
export UNA_SIGN_IN__PROVIDERS__E2E__NAME=Stand-in
export UNA_SIGN_IN__PROVIDERS__E2E__ISSUER="http://127.0.0.1:$IDP_PORT"
export UNA_SIGN_IN__PROVIDERS__E2E__CLIENT_ID=web-e2e
export UNA_SIGN_IN__PROVIDERS__E2E__CLIENT_SECRET=stand-in-secret

# A payment provider for the check: scripts/e2e-stripe.mjs stands Stripe in on STRIPE_PORT. The key and the secret are
# made up; una-rs takes another address than Stripe's only on this machine and with a test key (docs/payments.md).
export STRIPE_PORT="${STRIPE_PORT:-$((PORT + 3))}"
export UNA_PAYMENTS__PROVIDER=stripe
export UNA_PAYMENTS__STRIPE_SECRET_KEY=sk_test_stand_in
export UNA_PAYMENTS__STRIPE_WEBHOOK_SECRET=whsec_stand_in
export UNA_PAYMENTS__STRIPE_API_URL="http://127.0.0.1:$STRIPE_PORT"

# Files the server stores go to a directory of the run's own, not under web/.
MEDIA="$(mktemp -d "${TMPDIR:-/tmp}/una-e2e-media.XXXXXX")"
export UNA_MEDIA__LOCAL_PATH="$MEDIA"

"$UNA_BIN" migrate >/dev/null
"$UNA_BIN" seed --people 40 --follows 3 --posts 1 --groups 3 >/dev/null
# Members get the feed at `/` here, which the member scenarios were written for; a site's default is their
# dashboard, which the landing scenario (e2e.mjs) checks and sets back.
HOME_SQL="INSERT INTO settings (key, value) VALUES ('navigation', '{\"member_home\": \"/feed\"}') ON CONFLICT (key) DO UPDATE SET value = settings.value || EXCLUDED.value"
# Two discussion categories, for the categories menu's checks (scripts/e2e-hover.mjs, e2e-transitions.mjs).
HOME_SQL="$HOME_SQL; INSERT INTO discussion_categories (id, slug, name, icon, position) VALUES (9101, 'general', 'General', 'megaphone', 1), (9102, 'help', 'Help', 'sparkles', 2) ON CONFLICT DO NOTHING"
if [[ "$PSQL" == docker* ]]; then
    $PSQL -U una -d "$E2E_DB" -v ON_ERROR_STOP=1 -c "$HOME_SQL" >/dev/null
else
    $PSQL "$DB_URL" -v ON_ERROR_STOP=1 -c "$HOME_SQL" >/dev/null
fi

LOG="$(mktemp "${TMPDIR:-/tmp}/una-e2e-server.XXXXXX")"
"$UNA_BIN" serve --with-worker >"$LOG" 2>&1 &
SERVER=$!
# The server's PID, which the offline scenario's deploy of another build replaces (scripts/e2e-offline.mjs stops this
# one by it and starts one serving another directory, on the same port): whichever is in the file is stopped at the end.
PID_FILE="$(mktemp "${TMPDIR:-/tmp}/una-e2e-pid.XXXXXX")"
echo "$SERVER" >"$PID_FILE"
trap 'kill "$(cat "$PID_FILE" 2>/dev/null)" 2>/dev/null || true; kill $SERVER 2>/dev/null || true; wait $SERVER 2>/dev/null || true; rm -rf "$MEDIA" "$PID_FILE"' EXIT

for _ in $(seq 1 100); do
    curl -fsS "http://127.0.0.1:$PORT/healthz" >/dev/null 2>&1 && break
    kill -0 $SERVER 2>/dev/null || { cat "$LOG" >&2; exit 1; }
    sleep 0.2
done

# How a check changes the run's database where no route does (an account's standing): SQL on its input.
if [[ "$PSQL" == docker* ]]; then E2E_SQL="$PSQL -U una -d $E2E_DB"; else E2E_SQL="$PSQL $DB_URL"; fi
export E2E_SQL="$E2E_SQL -q -v ON_ERROR_STOP=1"

BASE="http://localhost:$PORT" UNA_BIN="$UNA_BIN" E2E_SERVER_LOG="$LOG" E2E_SERVER_PID_FILE="$PID_FILE" node scripts/e2e.mjs "$@"
