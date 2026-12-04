#!/usr/bin/env bash
# Tests upgrading real seeded databases from every release snapshot in
# fixtures/upgrade/v*.sql.gz to HEAD:
#   1. Restores the release snapshot into a fresh Postgres database.
#   2. Checks `una migrate --status` and `--dry-run`, runs `una migrate`,
#      verifies 0 pending migrations and idempotent re-run.
#   3. Starts `una serve --with-worker` against the upgraded DB and verifies
#      pre-upgrade reads, pre-upgrade user sign-in, and post-upgrade writes.
#
# Environment:
#   UNA_BIN       path to the HEAD una binary (default target/debug/una)
#   PG_ADMIN_URL  Postgres admin URL (default postgres://una:una@localhost:5432/postgres)
#   PG_DOCKER     if set, run psql inside that Docker container (e.g. una-rs-postgres-1)
#   PORT          ephemeral HTTP port for smoke checks (default 8170)
set -euo pipefail
cd "$(dirname "$0")/.."

UNA_BIN="${UNA_BIN:-target/debug/una}"
PG_ADMIN_URL="${PG_ADMIN_URL:-postgres://una:una@localhost:5432/postgres}"
PG_DOCKER="${PG_DOCKER:-}"
PORT="${PORT:-8170}"

[ -x "$UNA_BIN" ] || { echo "No executable una binary at $UNA_BIN (run cargo build -p una)" >&2; exit 2; }

shopt -s nullglob
SNAPSHOTS=(fixtures/upgrade/v*.sql.gz)
shopt -u nullglob
if [ "${#SNAPSHOTS[@]}" -eq 0 ]; then
    echo "No release snapshots found in fixtures/upgrade/v*.sql.gz" >&2
    exit 1
fi

run_psql() {
    local db="$1"
    shift
    if [ -n "$PG_DOCKER" ]; then
        docker exec -i "$PG_DOCKER" psql -U una -d "$db" -v ON_ERROR_STOP=1 "$@"
    else
        psql "${PG_ADMIN_URL%/*}/$db" -v ON_ERROR_STOP=1 "$@"
    fi
}

SERVER_PID=""
CURRENT_DB=""
MEDIA=""
LOG=""

cleanup_one() {
    if [ -n "$SERVER_PID" ]; then
        kill -TERM "$SERVER_PID" 2>/dev/null || true
        wait "$SERVER_PID" 2>/dev/null || true
        SERVER_PID=""
    fi
    if [ -n "$CURRENT_DB" ]; then
        run_psql postgres -c "DROP DATABASE IF EXISTS $CURRENT_DB WITH (FORCE)" >/dev/null 2>&1 || true
        CURRENT_DB=""
    fi
    if [ -n "$MEDIA" ]; then
        rm -rf "$MEDIA"
        MEDIA=""
    fi
    if [ -n "$LOG" ]; then
        rm -f "$LOG"
        LOG=""
    fi
}
trap cleanup_one EXIT

for snapshot in "${SNAPSHOTS[@]}"; do
    base="$(basename "$snapshot" .sql.gz)"
    slug="$(printf '%s' "$base" | tr -c 'a-zA-Z0-9' '_')"
    CURRENT_DB="una_upgrade_${slug}_$$"
    DB_URL="${PG_ADMIN_URL%/*}/$CURRENT_DB"
    MEDIA="$(mktemp -d "${TMPDIR:-/tmp}/una-upgrade-media.XXXXXX")"
    LOG="$(mktemp "${TMPDIR:-/tmp}/una-upgrade-serve.XXXXXX")"

    echo "=== Upgrade test: $base -> HEAD ($CURRENT_DB) ==="
    run_psql postgres -c "DROP DATABASE IF EXISTS $CURRENT_DB WITH (FORCE)" -c "CREATE DATABASE $CURRENT_DB" >/dev/null
    gzip -dc "$snapshot" | run_psql "$CURRENT_DB" >/dev/null

    export UNA_DATABASE__URL="$DB_URL"
    export UNA_HTTP__BIND="127.0.0.1:$PORT"
    export UNA_HTTP__ADMIN_BIND="127.0.0.1:$((PORT + 1))"
    export UNA_HTTP__PUBLIC_URL="http://127.0.0.1:$PORT"
    export UNA_MEDIA__LOCAL_PATH="$MEDIA"
    export UNA_TELEMETRY__LOG_FILTER="warn"

    echo "  -> migrate --status (pre-upgrade: expect 0 failed/mismatch/missing)"
    pre_status="$("$UNA_BIN" migrate --status 2>&1 || true)"
    printf '%s\n' "$pre_status" | tail -n 5
    printf '%s\n' "$pre_status" | grep -q "0 failed, 0 with a checksum mismatch, 0 not in this binary" \
        || { echo "Pre-upgrade schema drift/checksum mismatch detected!" >&2; exit 1; }

    echo "  -> migrate --dry-run"
    "$UNA_BIN" migrate --dry-run >/dev/null

    echo "  -> migrate"
    "$UNA_BIN" migrate

    echo "  -> verify 0 pending and idempotent re-run"
    post_status="$("$UNA_BIN" migrate --status)"
    printf '%s\n' "$post_status" | tail -n 3
    printf '%s\n' "$post_status" | grep -q "0 pending, 0 failed, 0 with a checksum mismatch, 0 not in this binary" \
        || { echo "Unexpected post-upgrade migrate --status output!" >&2; exit 1; }
    "$UNA_BIN" migrate >/dev/null

    echo "  -> start upgraded server and run smoke checks"
    "$UNA_BIN" serve --with-worker >"$LOG" 2>&1 &
    SERVER_PID=$!

    ready=0
    for _ in $(seq 1 100); do
        if curl -fsS "http://127.0.0.1:$PORT/readyz" >/dev/null 2>&1; then
            ready=1
            break
        fi
        if ! kill -0 "$SERVER_PID" 2>/dev/null; then
            echo "Server exited during upgrade smoke check:" >&2
            cat "$LOG" >&2
            exit 1
        fi
        sleep 0.2
    done
    if [ "$ready" -ne 1 ]; then
        echo "Server did not become ready within 20s:" >&2
        cat "$LOG" >&2
        exit 1
    fi

    BASE="http://127.0.0.1:$PORT" python3 - <<'PY'
import json, os, urllib.request

ROOT = os.environ["BASE"]
API = ROOT + "/api/v1"

def req(method, url, body=None, token=None):
    headers = {"accept": "application/json"}
    data = None
    if body is not None:
        headers["content-type"] = "application/json"
        data = json.dumps(body).encode()
    if token:
        headers["authorization"] = f"Bearer {token}"
    r = urllib.request.Request(url, data=data, headers=headers, method=method)
    with urllib.request.urlopen(r, timeout=15) as resp:
        assert 200 <= resp.status < 300, f"{method} {url} -> {resp.status}"
        raw = resp.read().decode()
        return json.loads(raw) if raw else None

# 1. System endpoints.
info = req("GET", API + "/system/info")
assert "version" in info, info
disc = req("GET", API + "/system/discovery")
assert "modules" in disc, disc

# 2. Pre-upgrade seeded reads still hydrate cleanly.
pub = req("GET", API + "/feeds/public?limit=10")
assert len(pub["items"]) > 0, "expected pre-upgrade public feed items"
posts = req("GET", API + "/posts?limit=10")
assert len(posts["items"]) > 0, "expected pre-upgrade posts"
discs = req("GET", API + "/discussions?limit=10")
assert len(discs["items"]) > 0, "expected pre-upgrade discussions"
groups = req("GET", API + "/groups?limit=10")
assert len(groups["items"]) > 0, "expected pre-upgrade groups"
people = req("GET", API + "/people?limit=10")
assert len(people["items"]) > 0, "expected pre-upgrade people"
layout = req("GET", API + "/layout/resolve?path=/updates")
assert "cells" in layout or "blocks" in layout, layout

# 3. Pre-upgrade seeded account signs in and reads home feed.
login = req("POST", API + "/auth/login", {
    "email": "seed1@example.test",
    "password": "password",
    "client": "native",
})
seed_tok = login["session"]["token"]
me = req("GET", API + "/me", token=seed_tok)
assert me["account"]["email"] == "seed1@example.test", me
home = req("GET", API + "/feeds/home?limit=10", token=seed_tok)
assert "items" in home, home

# 4. Pre-upgrade API-registered account also signs in.
login2 = req("POST", API + "/auth/login", {
    "email": "upgrade-seed@example.test",
    "password": "UpgradeSeedPassword123!",
    "client": "native",
})
assert login2["session"]["token"], login2

# 5. Post-upgrade registration works, and confirmed pre-upgrade member can write
#    new posts, comments and reactions after the schema migration.
reg = req("POST", API + "/auth/register", {
    "email": "after-upgrade@example.test",
    "password": "AfterUpgradePassword123!",
    "display_name": "After Upgrade",
    "handle": "afterupgrade",
    "client": "native",
})
assert reg["session"]["token"], reg
new_post = req("POST", API + "/posts", {
    "title": "Post-upgrade article",
    "body_html": "<p>Created after upgrading the database.</p>",
    "audience": "public",
}, seed_tok)
fetched = req("GET", f"{API}/posts/{new_post['id']}", token=seed_tok)
assert fetched["title"] == "Post-upgrade article", fetched
req("POST", f"{API}/content/{new_post['id']}/comments", {"body": "Post-upgrade comment"}, seed_tok)
req("PUT", f"{API}/content/{new_post['id']}/reaction", {"kind": "like"}, seed_tok)
print("  -> all upgrade read/login/write smoke checks passed")
PY

    cleanup_one
    echo "=== PASS: $base -> HEAD ==="
done
