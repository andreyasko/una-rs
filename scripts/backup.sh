#!/usr/bin/env bash
# Backs up a una-rs site: its database, its media, and the names of the
# secrets a restore needs. docs/cutover.md says how it is used.
#
#   UNA_DATABASE__URL=postgres://... scripts/backup.sh --out DIR --media DIR
#   UNA_DATABASE__URL=postgres://... scripts/backup.sh --out DIR --media-bucket NAME
#
#   --out DIR            where to write; the backup is a new directory in it
#   --media DIR          [media] local_path: its files are copied
#   --media-bucket NAME  [media] s3_bucket: its name is noted, and nothing copied
#   --config FILE        una.toml, to say which secrets it holds (never their values)
#   PG_DOCKER            a container whose pg_dump to use, on its own server
#
# UNA_DATABASE__DIRECT_URL is used when it is set: pg_dump needs a session, which
# a pooler in transaction mode doesn't give. The site may be running. The
# database is copied first, as of one moment, and the media after it, so every
# file a row names is in the copy unless it was deleted in between.
#
# The backup holds everything members wrote, private messages included, and the
# hashes of their passwords. It is readable by its owner alone and not encrypted.
set -euo pipefail
. "$(dirname "$0")/pg-client.sh"
umask 077

usage() {
    sed -n '2,24s/^# \{0,1\}//p' "$0" >&2
    exit 2
}

# The files, by GNU tar's rules where it is GNU tar: it exits 1 when files were
# added or deleted while it read, as a running site's are, and 2 when it couldn't
# read one. A file is written whole before a row names it, so 1 loses nothing
# the database just copied needs. Another tar's 1 may be anything, and fails.
copy_media() {
    local rc=0
    # COPYFILE_DISABLE: macOS's tar would add a file of attributes beside each.
    COPYFILE_DISABLE=1 tar -C "$MEDIA" -cf "$DIR/media.tar" . || rc=$?
    if [ "$rc" = 1 ] && [[ "$(tar --version)" == *"GNU tar"* ]]; then
        echo "files were added or deleted meanwhile: the site is running" >&2
        rc=0
    fi
    return "$rc"
}

OUT="" MEDIA="" BUCKET="" CONFIG=""
while [ $# -gt 0 ]; do
    [ $# -ge 2 ] || usage
    case "$1" in
        --out) OUT="$2" ;;
        --media) MEDIA="$2" ;;
        --media-bucket) BUCKET="$2" ;;
        --config) CONFIG="$2" ;;
        *) usage ;;
    esac
    shift 2
done
URL="${UNA_DATABASE__DIRECT_URL:-${UNA_DATABASE__URL:-}}"
[ -n "$URL" ] && [ -n "$OUT" ] || usage
# One of the two, so that nobody finds out at the restore that media was left out.
if [ -n "$MEDIA" ] && [ -n "$BUCKET" ]; then usage; fi
if [ -z "$MEDIA" ] && [ -z "$BUCKET" ]; then usage; fi
[ -z "$MEDIA" ] || [ -d "$MEDIA" ] || { echo "--media $MEDIA: not a directory" >&2; exit 2; }
[ -z "$CONFIG" ] || [ -r "$CONFIG" ] || { echo "--config $CONFIG: can't be read" >&2; exit 2; }

# Before anything is written: another database than una's stops here.
LAST_MIGRATION="$(pg_rows "$URL" -c 'SELECT max(version) FROM _sqlx_migrations')"
[ -n "$LAST_MIGRATION" ] || { echo "the database has no una-rs migrations" >&2; exit 1; }
VERSION="$(pg_rows "$URL" -c 'SHOW server_version')"

NAME="una-$(date -u +%Y%m%dT%H%M%SZ)"
DONE="$OUT/$NAME"
# Named for what it is until it is whole, so half a backup isn't taken for one.
DIR="$DONE.partial"
mkdir -p "$OUT"
[ ! -e "$DONE" ] || { echo "$DONE exists" >&2; exit 1; }
mkdir "$DIR"

echo "database..." >&2
pg pg_dump "$URL" --format=custom --no-owner --no-privileges > "$DIR/database.dump"

if [ -n "$MEDIA" ]; then
    echo "media..." >&2
    copy_media
else
    cat > "$DIR/media-bucket.txt" <<EOF
The media is in the bucket "$BUCKET" and is not in this backup.
Restore it with the bucket's own versions or copy, to a moment no earlier than
this backup's.
EOF
fi

# The secrets, by name. A name is taken only from this list, so no line of the
# configuration file can end up here, whatever is in it.
secrets() {
    cat <<'EOF'
secret_key|always: it seals two-factor secrets and agents' API keys in the database, which can't be read without it, and signs links and unsubscribe addresses
database.url|always, and direct_url and read_url where they are set
mail.smtp_url|where [mail] transport is smtp
realtime.valkey_url|where it is set
push.apns_key|where pushes go out through Apple (or the file apns_key_path names)
push.fcm_service_account|where they go out through Firebase (or fcm_service_account_path)
push.onesignal_api_key|where they go out through OneSignal (or onesignal_api_key_path)
push.vapid_private_key|where browsers subscribe (or vapid_private_key_path): with another key every browser has to subscribe again
sign_in.providers.<id>.client_secret|for each provider (or client_secret_path)
sign_in.providers.<id>.key|for Apple (or key_path)
payments.stripe_secret_key|where [payments] provider is stripe (or stripe_secret_key_path)
payments.stripe_webhook_secret|as above (or stripe_webhook_secret_path)
web.cdn.api_token|where a CDN is purged
spam.akismet_key|where it is set
AWS_ACCESS_KEY_ID|where [media] backend is s3, in the environment, with AWS_SECRET_ACCESS_KEY
EOF
}

# Whether this environment or --config sets a key of that list.
found_in() {
    local key="$1" leaf pattern
    leaf="${key##*.}"
    pattern="$(printf 'UNA_%s' "$key" | sed 's/<id>/[A-Z0-9_]+/; s/\./__/g' | tr '[:lower:]' '[:upper:]' | sed 's/^UNA_AWS/AWS/')"
    if env | grep -qE "^$pattern(_PATH)?="; then
        printf ' [set in the environment]'
    elif [ -n "$CONFIG" ] && grep -qE "^[[:space:]]*$leaf(_path)?[[:space:]]*=[[:space:]]*\"[^\"]" "$CONFIG"; then
        printf ' [set in %s]' "$(basename "$CONFIG")"
    fi
}

{
    echo "What this backup leaves out and a restore needs. The values are not here:"
    echo "keep them, and the configuration file, where the site's other secrets are."
    echo
    while IFS='|' read -r key why; do
        echo "- $key: $why$(found_in "$key")"
    done < <(secrets)
    echo
    echo "Files that a *_path key names are to be kept as the secrets they are."
} > "$DIR/secrets.txt"

{
    echo "taken: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
    echo "postgres: $VERSION"
    echo "last migration: $LAST_MIGRATION"
    echo "media: $(if [ -n "$MEDIA" ]; then echo media.tar; else echo "bucket $BUCKET, not copied"; fi)"
} > "$DIR/backup.txt"

(cd "$DIR" && sha256 -- * > SHA256SUMS)
mv "$DIR" "$DONE"
echo "$DONE"
