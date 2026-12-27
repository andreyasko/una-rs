#!/usr/bin/env bash
# Rehearses moving a UNA site to una-rs, end to end, as docs/cutover.md
# describes it: check, first import, what changed since, final import, backup,
# restore into another database, a comparison that fails on any difference, and
# the restored site served and signed in to. Prints what each step took.
#
#   PG_DOCKER=una-rs-postgres-1 scripts/rehearse-cutover.sh
#       The importer's made-up site, loaded into a MariaDB database of its own.
#       Changes are made to it between the imports, and must arrive.
#   ... scripts/rehearse-cutover.sh --source mysql://user:password@host/una --files DIR
#       A real site's database, and its storage/. They are only read: nothing is
#       created or changed there, so what changed since is what really did.
#
#   --prefix NAME  the start of its databases' names (una_rehearsal_<pid>)
#   --keep         leave its databases and files, to look at the site
#
#   UNA_BIN                 the una binary (target/debug/una)
#   PG_ADMIN_URL            a Postgres that may create databases
#                           (postgres://una:una@localhost:55432/postgres)
#   PG_DOCKER               a container whose Postgres clients to use
#   MARIADB_ROOT_URL        for the made-up site: a MariaDB's root
#   MARIADB_DOCKER          (mysql://root:root@localhost:53306, una-rs-mariadb-1)
#   REHEARSAL_EMAIL         with --source: an account to sign in to at the end,
#   REHEARSAL_PASSWORD      with its password in UNA. Without them nobody signs in.
#   PORT                    for the restored site (8185, and the one after it)
#
# It makes its databases and drops them when it ends, also when it fails. The
# site's copies hold real members' data: --keep leaves them for you to drop.
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT="$PWD"
. scripts/pg-client.sh
umask 077

usage() {
    sed -n '2,32s/^# \{0,1\}//p' "$ROOT/scripts/rehearse-cutover.sh" >&2
    exit 2
}

SOURCE="" FILES="" PREFIX="una_rehearsal_$$" KEEP=0
while [ $# -gt 0 ]; do
    case "$1" in
        --keep) KEEP=1; shift; continue ;;
        --source|--files|--prefix) [ $# -ge 2 ] || usage ;;
        *) usage ;;
    esac
    case "$1" in
        --source) SOURCE="$2" ;;
        --files) FILES="$2" ;;
        --prefix) PREFIX="$2" ;;
    esac
    shift 2
done
[[ "$PREFIX" =~ ^[a-z][a-z0-9_]{0,40}$ ]] || { echo "--prefix takes a-z, 0-9 and _" >&2; exit 2; }
if [ -n "$FILES" ]; then FILES="$(cd "$FILES" && pwd)"; fi
MADE_UP=1
if [ -n "$SOURCE" ]; then
    MADE_UP=0
    [ -n "$FILES" ] || echo "No --files: the site's pictures and files will be left out." >&2
elif [ -n "$FILES" ]; then
    usage
fi

UNA_BIN="${UNA_BIN:-target/debug/una}"
[ -x "$UNA_BIN" ] || { echo "No una binary at $UNA_BIN (cargo build -p una)" >&2; exit 2; }
UNA_BIN="$(cd "$(dirname "$UNA_BIN")" && pwd)/$(basename "$UNA_BIN")"
PG_ADMIN_URL="${PG_ADMIN_URL:-postgres://una:una@localhost:55432/postgres}"
MARIADB_ROOT_URL="${MARIADB_ROOT_URL:-mysql://root:root@localhost:53306}"
MARIADB_DOCKER="${MARIADB_DOCKER:-una-rs-mariadb-1}"
PORT="${PORT:-8185}"
export PG_DOCKER="${PG_DOCKER:-}"

SITE="${PREFIX}_site" RESTORED="${PREFIX}_restored" PHP="${PREFIX}_source"
SITE_URL="${PG_ADMIN_URL%/*}/$SITE" RESTORED_URL="${PG_ADMIN_URL%/*}/$RESTORED"
WORK="$(mktemp -d "${TMPDIR:-/tmp}/una-rehearsal.XXXXXX")"
MADE_PG=() MADE_PHP=0 SERVER_PID=""

mariadb_root() {
    local password="${MARIADB_ROOT_URL#*://*:}"
    MYSQL_PWD="${password%@*}" docker exec -i -e MYSQL_PWD "$MARIADB_DOCKER" mariadb -uroot -N -B "$@"
}

stop_server() {
    [ -n "$SERVER_PID" ] || return 0
    kill -TERM "$SERVER_PID" 2>/dev/null || true
    wait "$SERVER_PID" 2>/dev/null || true
    SERVER_PID=""
}

cleanup() {
    stop_server
    if [ "$KEEP" = 1 ]; then
        echo "Left: databases ${MADE_PG[*]:-none}, files $WORK"
        return
    fi
    # Only what this run made: a name that was taken stopped it at CREATE.
    local db
    for db in ${MADE_PG[@]+"${MADE_PG[@]}"}; do
        pg_rows "$PG_ADMIN_URL" -c "DROP DATABASE IF EXISTS $db WITH (FORCE)" >/dev/null || true
    done
    if [ "$MADE_PHP" = 1 ]; then mariadb_root -e "DROP DATABASE IF EXISTS $PHP" || true; fi
    rm -rf "$WORK"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

fail() {
    echo "FAIL: $*" >&2
    exit 1
}

TIMES=""
step() {
    local name="$1" from to
    shift
    echo
    echo "== $name"
    from="$(python3 -c 'import time; print(time.time())')"
    "$@"
    to="$(python3 -c 'import time; print(time.time())')"
    TIMES="$TIMES$(printf '%8.1f s  %s' "$(python3 -c "print($to - $from)")" "$name")"$'\n'
}

create_database() {
    pg_rows "$PG_ADMIN_URL" -c "CREATE DATABASE $1"
    MADE_PG+=("$1")
}

# --- una, with nothing of the shell's or this directory's configuration ------
for name in $(compgen -e | grep '^UNA_' | grep -v '^UNA_BIN$'); do unset "$name"; done
# Made up for this run, and looked for in the backup afterwards.
SECRET="rehearsal-$(python3 -c 'import secrets; print(secrets.token_hex(24))')"
export UNA_SECRET_KEY="$SECRET"
export UNA_HTTP__BIND="127.0.0.1:$PORT" UNA_HTTP__ADMIN_BIND="127.0.0.1:$((PORT + 1))"
export UNA_HTTP__PUBLIC_URL="http://127.0.0.1:$PORT"
export UNA_TELEMETRY__LOG_FILTER=warn
# The site has real addresses in it: nothing is mailed, pushed or fetched.
export UNA_MAIL__TRANSPORT=capture UNA_PUSH__TRANSPORT=capture
export UNA_SPAM__NETWORK_CHECKS=false UNA_LINK_PREVIEWS__FETCH=false

# Becomes una, on the `site` or the `restored` database and media.
una_exec() {
    local which="$1"
    shift
    cd "$WORK"
    export UNA_DATABASE__URL="$SITE_URL" UNA_MEDIA__LOCAL_PATH="$WORK/media-$which"
    if [ "$which" = restored ]; then UNA_DATABASE__URL="$RESTORED_URL"; fi
    exec "$UNA_BIN" "$@"
}
una_on() { (una_exec "$@"); }

# --- the made-up site ----------------------------------------------------------
load_made_up_site() {
    local fixture="$ROOT/crates/una-importer/tests/fixture"
    mariadb_root -e "CREATE DATABASE $PHP"
    MADE_PHP=1
    cat "$fixture/schema.sql" "$fixture/seed.sql" | mariadb_root "$PHP"
    SOURCE="$MARIADB_ROOT_URL/$PHP"
    FILES="$WORK/storage"
    cp -R "$fixture/storage" "$FILES"
}

# What a day's use changes: a new post, one edited, a new comment, a photo with
# its file, and one post deleted.
change_made_up_site() {
    local now size
    now="$(date +%s)"
    cp "$FILES/bx_albums_files/a/b/harbour.png" "$FILES/bx_photos_photos/a/b/since.png"
    size="$(wc -c < "$FILES/bx_photos_photos/a/b/since.png")"
    mariadb_root "$PHP" <<SQL
SET sql_mode = '';
INSERT INTO bx_posts_posts (id, author, added, changed, published, title, cat, abstract, text, views, featured, allow_view_to, allow_comments, status, status_admin)
VALUES (9001, 2, $now, $now, $now, 'Written since the first import', 1, '', '<p>New.</p>', 0, 0, '3', 1, 'active', 'active');
UPDATE bx_posts_posts SET title = 'Edited since the first import', changed = $now WHERE id = 1;
INSERT INTO bx_posts_cmts (cmt_id, cmt_parent_id, cmt_object_id, cmt_author_id, cmt_level, cmt_text, cmt_time, cmt_replies, cmt_pinned)
VALUES (9001, 0, 1, 2, 0, 'Said since the first import.', $now, 0, 0);
INSERT INTO bx_photos_photos (id, profile_id, remote_id, path, file_name, mime_type, ext, size, added, modified, private)
VALUES (9001, 1, 'since9001', 'a/b/since.png', 'since.png', 'image/png', 'png', $size, $now, $now, 0);
INSERT INTO bx_photos_entries (id, author, added, changed, thumb, title, cat, text, views, featured, allow_view_to, status, status_admin)
VALUES (9001, 1, $now, $now, 9001, 'Taken since the first import', 0, '', 0, 0, '3', 'active', 'active');
DELETE FROM bx_posts_posts WHERE id = 2;
DELETE FROM bx_posts_votes_track WHERE object_id = 2;
SQL
}

# A checksum of every table of the made-up site.
php_checksums() {
    mariadb_root -e "SELECT CONCAT('CHECKSUM TABLE \`', table_schema, '\`.\`', table_name, '\`;') FROM information_schema.tables WHERE table_schema = '$PHP' ORDER BY table_name" \
        | mariadb_root
}

arrived() {
    local got
    got="$(pg_rows "$SITE_URL" -c "$2")"
    [ "$got" = "$3" ] || fail "$1: got '$got', want '$3'"
    echo "  $1: yes"
}

# --- the steps -----------------------------------------------------------------
check_site() { una_on site import --check --source "$SOURCE" ${FILES:+--files "$FILES"}; }

make_site() {
    create_database "$SITE"
    una_on site migrate
    una_on site migrate --status | tail -n 1
}

import_site() {
    local report="$WORK/$1.json"
    shift
    # --no-drain isn't given: home feeds and pictures' copies are made here too.
    una_on site import --source "$SOURCE" ${FILES:+--files "$FILES"} --json "$@" > "$report"
    python3 - "$report" <<'PY'
import json, sys
report = json.load(open(sys.argv[1]))
entities = report["entities"]
total = lambda key: sum(c[key] for c in entities.values())
print(f"  read {total('read')}, written {total('imported')}, removed {total('removed')}")
# An incremental run counts only what it read, so only a run that read
# everything can account for every row.
if report["full"] or sys.argv[1].endswith("first.json"):
    lost = []
    for name, c in sorted(entities.items()):
        skipped = sum(c["skipped"].values())
        if c["skipped"]:
            print(f"  left out of {name}: " + ", ".join(f"{r} {n}" for r, n in sorted(c["skipped"].items())))
        accounted = c["imported_total"] + skipped
        # More than UNA has: a row brought earlier whose item is gone now.
        if accounted > c["source_total"] > 0:
            print(f"  {name}: {accounted - c['source_total']} brought earlier and left out now")
        if accounted < c["source_total"]:
            lost.append(f"{name}: {c['source_total']} in UNA, {c['imported_total']} here, {skipped} left out for a reason")
    if report["not_imported"]:
        print("  no place for: " + ", ".join(f"{k} {n}" for k, n in sorted(report["not_imported"].items())))
    if lost:
        sys.exit("FAIL: rows nothing accounts for:\n  " + "\n  ".join(lost))
    # The importer reads these without saying how many UNA has.
    uncounted = [n for n, c in sorted(entities.items()) if c["source_total"] == 0 and (c["read"] or c["skipped"])]
    if uncounted:
        print("  nothing to hold these against, look at them on the site: " + ", ".join(uncounted))
    # Not rows of UNA's by themselves: held against what the importer read.
    as_read = ["account_role", "account_studio_role", "field_label", "field_list_value", "field_value", "profile_role"]
    print("  held against what was read, look at them on the site: " + ", ".join(n for n in as_read if n in entities))
    print("  every row of the other kinds is here or left out for a reason")
PY
}

back_up() {
    BACKUP="$(UNA_DATABASE__URL="$SITE_URL" scripts/backup.sh --out "$WORK/backups" --media "$WORK/media-site")"
    ls -l "$BACKUP"
}

# The dump is compressed, so the same data is read as text beside it.
backup_has_no_secret() {
    pg pg_dump "$SITE_URL" > "$WORK/data.sql"
    if grep -qF "$SECRET" "$WORK/data.sql" || grep -rqF "$SECRET" "$BACKUP"; then
        fail "the secret key is in the backup"
    fi
    grep -q '^- secret_key: ' "$BACKUP/secrets.txt" || fail "secrets.txt doesn't name secret_key"
    rm "$WORK/data.sql"
    echo "  secret_key is named and its value is not there"
}

restore_backup() {
    create_database "$RESTORED"
    UNA_DATABASE__URL="$RESTORED_URL" scripts/restore.sh --from "$BACKUP" --media "$WORK/media-restored"
}

compare() { scripts/compare-sites.sh "$SITE_URL" "$RESTORED_URL" "$WORK/media-site" "$WORK/media-restored"; }

# A comparison that has only ever agreed proves nothing: it is shown a changed
# title and a changed file, one at a time, each put back after.
compare_notices() {
    local file saved
    must_differ() {
        if compare > "$WORK/compare.out"; then fail "the comparison missed $1"; fi
        echo "  noticed $1"
    }
    # Without its triggers, which would write elsewhere too.
    pg_rows "$RESTORED_URL" -c "SET session_replication_role = replica; UPDATE posts SET title = title || '.' WHERE id = (SELECT min(id) FROM posts)"
    must_differ "a changed title"
    pg_rows "$RESTORED_URL" -c "SET session_replication_role = replica; UPDATE posts SET title = left(title, -1) WHERE id = (SELECT min(id) FROM posts)"
    file="$(find "$WORK/media-restored" -type f | sort | head -n 1)"
    saved="$WORK/one-file"
    cp -p "$file" "$saved"
    printf x >> "$file"
    must_differ "a changed file"
    rm "$file"
    must_differ "a missing file"
    cp -p "$saved" "$file"
    compare
}

serve_restored() {
    una_on restored migrate --status | tail -n 1
    if curl -sS "http://127.0.0.1:$PORT/" >/dev/null 2>&1; then fail "something else answers on port $PORT: set PORT"; fi
    # una_exec, not una_on: the process to stop later is una itself.
    una_exec restored serve --with-worker > "$WORK/serve.log" 2>&1 &
    SERVER_PID=$!
    local ready=0
    for _ in $(seq 1 150); do
        if curl -fsS "http://127.0.0.1:$PORT/readyz" >/dev/null 2>&1; then ready=1; break; fi
        kill -0 "$SERVER_PID" 2>/dev/null || break
        sleep 0.2
    done
    [ "$ready" = 1 ] || { tail -n 20 "$WORK/serve.log" >&2; fail "the restored site didn't start"; }
    if [ "$MADE_UP" = 1 ]; then
        # Its account and password are in the fixture's seed.sql.
        REHEARSAL_EMAIL=ada@example.test REHEARSAL_PASSWORD="correct horse"
    fi
    BASE="http://127.0.0.1:$PORT" MADE_UP="$MADE_UP" EMAIL="${REHEARSAL_EMAIL:-}" PASSWORD="${REHEARSAL_PASSWORD:-}" python3 - <<'PY'
import json, os, urllib.request

BASE = os.environ["BASE"]
MADE_UP = os.environ["MADE_UP"] == "1"

def req(method, path, body=None, token=None):
    headers = {"accept": "application/json"}
    data = None
    if body is not None:
        headers["content-type"] = "application/json"
        data = json.dumps(body).encode()
    if token:
        headers["authorization"] = f"Bearer {token}"
    r = urllib.request.Request(BASE + "/api/v1" + path, data=data, headers=headers, method=method)
    with urllib.request.urlopen(r, timeout=30) as resp:
        raw = resp.read().decode()
        return json.loads(raw) if raw else None

for kind in ["posts", "discussions", "groups", "people", "photos"]:
    n = len(req("GET", f"/{kind}?limit=10")["items"])
    print(f"  guests see {n}{'+' if n == 10 else ''} {kind}")
    assert n or not MADE_UP, kind
photos = [p for p in req("GET", "/photos?limit=1")["items"] if p["media"]]
if photos:
    with urllib.request.urlopen(photos[0]["media"]["url"], timeout=30) as resp:
        size = len(resp.read())
    assert size == photos[0]["media"]["size"], (size, photos[0]["media"])
    print(f"  the newest photo's file is served, {size} bytes")

if os.environ["EMAIL"]:
    login = req("POST", "/auth/login", {"email": os.environ["EMAIL"], "password": os.environ["PASSWORD"], "client": "native"})
    token = login["session"]["token"]
    req("GET", "/me", token=token)
    print("  a member signs in with their password from UNA")
    if MADE_UP:
        post = req("POST", "/posts", {"title": "Written after the switch", "body_html": "<p>Here.</p>", "audience": "public"}, token)
        assert req("GET", f"/posts/{post['id']}", token=token)["title"] == "Written after the switch"
        print("  and writes a post")
        login = req("POST", "/auth/login", {"email": "brook@example.test", "password": "battery staple", "client": "native"})
        req("POST", "/me/delete", {"current_password": "battery staple"}, login["session"]["token"])
        print("  and another deletes their account")
PY
    stop_server
}

way_back() {
    [ "$(php_checksums)" = "$PHP_BEFORE" ] || fail "UNA's database changed since its last write"
    echo "  UNA's database is, table by table, as it was when its writes stopped"
    [ "$(mariadb_root "$PHP" -e "SELECT COUNT(*) FROM bx_posts_posts WHERE title = 'Written after the switch'")" = 0 ] \
        || fail "a post written here is in UNA"
    echo "  the post written after the switch is not in it: going back loses it"
    # docs/cutover.md gives this query, to delete them in UNA again.
    local deleted
    deleted="$(pg_rows "$RESTORED_URL" -c "SELECT i.legacy_id FROM import_ids i JOIN accounts a ON a.id = i.id WHERE i.entity = 'account' AND a.status = 'deleted' ORDER BY 1")"
    [ "$deleted" = 2 ] || fail "accounts deleted here: got '$deleted', want 2"
    [ "$(mariadb_root "$PHP" -e "SELECT COUNT(*) FROM sys_accounts WHERE id = 2")" = 1 ] || fail "account 2 is gone from UNA"
    echo "  the account deleted after the switch is still in it, and named: sys_accounts.id $deleted"
}

if [ "$MADE_UP" = 1 ]; then step "load the made-up site" load_made_up_site; fi
step "check" check_site
step "make the una-rs database" make_site
step "first import" import_site first
if [ "$MADE_UP" = 1 ]; then change_made_up_site; fi
step "import of what changed since" import_site since
if [ "$MADE_UP" = 1 ]; then
    arrived "the new post arrived" "SELECT count(*) FROM posts WHERE title = 'Written since the first import'" 1
    arrived "the edit arrived" "SELECT count(*) FROM posts WHERE title = 'Edited since the first import'" 1
    arrived "the new comment arrived" "SELECT count(*) FROM comments WHERE body LIKE '%Said since the first import.%'" 1
    arrived "the new photo arrived with its file" "SELECT count(*) FROM file_items WHERE title = 'Taken since the first import' AND media_id IS NOT NULL" 1
    arrived "the deleted post is still here" "SELECT count(*) FROM posts p JOIN content c USING (id) WHERE p.title = 'Members: winter bread notes' AND c.state = 'published'" 1
    PHP_BEFORE="$(php_checksums)"
fi
step "final import, --full" import_site final --full
if [ "$MADE_UP" = 1 ]; then
    arrived "the deleted post is gone" "SELECT count(*) FROM posts p JOIN content c USING (id) WHERE p.title = 'Members: winter bread notes' AND c.state = 'published'" 0
fi
step "back up" back_up
backup_has_no_secret
step "restore into another database" restore_backup
step "compare the restored site" compare
if [ "$MADE_UP" = 1 ]; then step "the comparison notices a difference" compare_notices; fi
step "serve the restored site" serve_restored
if [ "$MADE_UP" = 1 ]; then step "the way back" way_back; fi

echo
echo "What each step took:"
printf '%s' "$TIMES"
echo "Rehearsed."
