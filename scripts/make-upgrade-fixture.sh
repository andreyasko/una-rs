#!/usr/bin/env bash
# Generates a reproducible seeded PostgreSQL snapshot for a tagged release so
# CI (U1: scripts/ci-upgrade-check.sh) tests upgrading real populated databases
# from every supported release to HEAD.
#
# Usage:
#   PG_DOCKER=una-rs-postgres-1 scripts/make-upgrade-fixture.sh v0.6.0
#   scripts/make-upgrade-fixture.sh v0.6.0   # uses local psql/pg_dump on PG_ADMIN_URL
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT="$PWD"

TAG="${1:?usage: $0 <git-tag>}"
OUT_DIR="$ROOT/fixtures/upgrade"
OUT_FILE="$OUT_DIR/$TAG.sql.gz"
PG_ADMIN_URL="${PG_ADMIN_URL:-postgres://una:una@localhost:55432/postgres}"
PG_DOCKER="${PG_DOCKER:-}"
PORT="${PORT:-8175}"

git rev-parse --verify "refs/tags/$TAG^{commit}" >/dev/null 2>&1 \
    || { echo "unknown tag '$TAG'" >&2; exit 2; }

DB_NAME="una_upgrade_gen_$$"
DB_URL="${PG_ADMIN_URL%/*}/$DB_NAME"
WT="$(mktemp -d "${TMPDIR:-/tmp}/una-upgrade-wt.XXXXXX")"
MEDIA="$(mktemp -d "${TMPDIR:-/tmp}/una-upgrade-media.XXXXXX")"
LOG="$(mktemp "${TMPDIR:-/tmp}/una-upgrade-gen.XXXXXX")"
SERVER_PID=""

run_psql_admin() {
    if [ -n "$PG_DOCKER" ]; then
        docker exec -i "$PG_DOCKER" psql -U una -d postgres -v ON_ERROR_STOP=1 "$@"
    else
        psql "$PG_ADMIN_URL" -v ON_ERROR_STOP=1 "$@"
    fi
}

cleanup() {
    if [ -n "$SERVER_PID" ]; then
        kill "$SERVER_PID" 2>/dev/null || true
        wait "$SERVER_PID" 2>/dev/null || true
    fi
    run_psql_admin -c "DROP DATABASE IF EXISTS $DB_NAME WITH (FORCE)" >/dev/null 2>&1 || true
    git -C "$ROOT" worktree remove --force "$WT" >/dev/null 2>&1 || rm -rf "$WT"
    rm -rf "$MEDIA" "$LOG"
}
trap cleanup EXIT

echo "Checking out $TAG into temporary worktree..."
git -C "$ROOT" worktree add --detach "$WT" "$TAG" >/dev/null

OLD_TARGET="$ROOT/target/upgrade-build-$TAG"
OLD_BIN="$OLD_TARGET/debug/una"
if [ ! -x "$OLD_BIN" ]; then
    echo "Building una at $TAG..."
    (
        cd "$WT"
        SQLX_OFFLINE=true CARGO_TARGET_DIR="$OLD_TARGET" cargo build --locked -p una
    )
fi

echo "Creating and seeding $TAG database ($DB_NAME)..."
run_psql_admin -c "DROP DATABASE IF EXISTS $DB_NAME WITH (FORCE)" -c "CREATE DATABASE $DB_NAME" >/dev/null

export UNA_DATABASE__URL="$DB_URL"
export UNA_HTTP__BIND="127.0.0.1:$PORT"
export UNA_HTTP__ADMIN_BIND="127.0.0.1:$((PORT + 1))"
export UNA_HTTP__PUBLIC_URL="http://127.0.0.1:$PORT"
export UNA_MEDIA__LOCAL_PATH="$MEDIA"
export UNA_TELEMETRY__LOG_FILTER="warn"

"$OLD_BIN" migrate >/dev/null
"$OLD_BIN" seed --people 20 --follows 3 --posts 2 --groups 3 >/dev/null

echo "Populating representative user-authored rows via $TAG API..."
"$OLD_BIN" serve --with-worker >"$LOG" 2>&1 &
SERVER_PID=$!

for _ in $(seq 1 100); do
    curl -fsS "http://127.0.0.1:$PORT/readyz" >/dev/null 2>&1 && break
    kill -0 "$SERVER_PID" 2>/dev/null || { cat "$LOG" >&2; exit 1; }
    sleep 0.2
done

BASE="http://127.0.0.1:$PORT/api/v1" python3 - <<'PY'
import json, os, urllib.error, urllib.request

BASE = os.environ["BASE"]

def req(method, path, body=None, token=None):
    headers = {"accept": "application/json"}
    data = None
    if body is not None:
        headers["content-type"] = "application/json"
        data = json.dumps(body).encode()
    if token:
        headers["authorization"] = f"Bearer {token}"
    r = urllib.request.Request(BASE + path, data=data, headers=headers, method=method)
    with urllib.request.urlopen(r, timeout=15) as resp:
        raw = resp.read().decode()
        return json.loads(raw) if raw else None

# Register a pre-upgrade account too (verifying unconfirmed accounts survive upgrade).
req("POST", "/auth/register", {
    "email": "upgrade-seed@example.test",
    "password": "UpgradeSeedPassword123!",
    "display_name": "Upgrade Seed",
    "handle": "upgradeseed",
    "client": "native",
})

# Sign in as a confirmed seeded member to create content across modules.
login = req("POST", "/auth/login", {
    "email": "seed1@example.test",
    "password": "password",
    "client": "native",
})
tok = login["session"]["token"]

post = req("POST", "/posts", {
    "title": "Pre-upgrade article",
    "body_html": "<p>Written on the prior release before upgrading.</p>",
    "audience": "public",
}, tok)
req("POST", f"/content/{post['id']}/comments", {"body": "Pre-upgrade comment"}, tok)
req("PUT", f"/content/{post['id']}/reaction", {"kind": "like"}, tok)

req("POST", "/discussions", {
    "title": "Pre-upgrade discussion",
    "body_html": "<p>Discussion created before upgrading.</p>",
}, tok)

grp = req("POST", "/groups", {
    "display_name": "Pre-upgrade Group",
    "visibility": "public",
}, tok)
req("POST", "/feed-posts", {
    "body_html": "<p>Pre-upgrade group post.</p>",
    "context_id": grp["id"],
}, tok)

# Threads came in 0.7.0; a release before it has no such route.
try:
    channel = req("POST", "/threads/channels", {
        "context_id": grp["id"],
        "slug": "general",
        "name": "Pre-upgrade channel",
    }, tok)
except urllib.error.HTTPError as e:
    if e.code != 404:
        raise
else:
    thread = req("POST", f"/threads/channels/{channel['id']}/messages",
                 {"body_html": "<p>Pre-upgrade thread.</p>"}, tok)
    req("POST", f"/threads/messages/{thread['id']}/replies",
        {"body_html": "<p>Pre-upgrade reply.</p>"}, tok)
PY

# Let background jobs (fan-out, notifications, search) settle before stopping.
sleep 2
kill -TERM "$SERVER_PID"
wait "$SERVER_PID" || true
SERVER_PID=""

mkdir -p "$OUT_DIR"
echo "Dumping $TAG snapshot to $OUT_FILE..."
if [ -n "$PG_DOCKER" ]; then
    docker exec "$PG_DOCKER" pg_dump -U una --no-owner --no-privileges --no-comments "$DB_NAME" \
        | gzip -9 -n > "$OUT_FILE"
else
    pg_dump --no-owner --no-privileges --no-comments "$DB_URL" \
        | gzip -9 -n > "$OUT_FILE"
fi

ls -lh "$OUT_FILE"
echo "Done: $OUT_FILE"
