#!/usr/bin/env bash
# Restores a backup scripts/backup.sh made, into an empty database and an empty
# media directory. It overwrites nothing. docs/cutover.md says how it is used.
#
#   UNA_DATABASE__URL=postgres://... scripts/restore.sh --from BACKUP [--media DIR]
#
#   --from BACKUP  the directory backup.sh printed
#   --media DIR    where the files go: what [media] local_path will say. Left out
#                  only for a backup of a site whose media is in a bucket.
#   PG_DOCKER      a container whose clients to use, on its own server
#
# UNA_DATABASE__DIRECT_URL is used when it is set. No una process may be running
# on the database, before the restore or during it.
set -euo pipefail
. "$(dirname "$0")/pg-client.sh"
umask 077

usage() {
    sed -n '2,13s/^# \{0,1\}//p' "$0" >&2
    exit 2
}

FROM="" MEDIA=""
while [ $# -gt 0 ]; do
    [ $# -ge 2 ] || usage
    case "$1" in
        --from) FROM="$2" ;;
        --media) MEDIA="$2" ;;
        *) usage ;;
    esac
    shift 2
done
URL="${UNA_DATABASE__DIRECT_URL:-${UNA_DATABASE__URL:-}}"
[ -n "$URL" ] && [ -n "$FROM" ] || usage
[ -f "$FROM/SHA256SUMS" ] || { echo "$FROM isn't a whole backup: it has no SHA256SUMS" >&2; exit 1; }

echo "checking the backup..." >&2
(cd "$FROM" && sha256 -c SHA256SUMS >/dev/null) || { echo "$FROM is damaged" >&2; exit 1; }

if [ -f "$FROM/media.tar" ]; then
    [ -n "$MEDIA" ] || { echo "the backup has media: say where it goes with --media" >&2; exit 2; }
    if [ -d "$MEDIA" ] && [ -n "$(ls -A "$MEDIA")" ]; then
        echo "$MEDIA isn't empty" >&2
        exit 1
    fi
fi
tables="$(pg_rows "$URL" -c "SELECT count(*) FROM pg_tables WHERE schemaname NOT IN ('pg_catalog', 'information_schema')")"
[ "$tables" = 0 ] || { echo "the database isn't empty: it has $tables tables" >&2; exit 1; }

echo "database..." >&2
# One transaction: it is all there or none of it is.
pg pg_restore "$URL" --no-owner --no-privileges --single-transaction --exit-on-error < "$FROM/database.dump"
# A dump carries no statistics, and queries are planned badly without them.
pg_rows "$URL" -c 'ANALYZE'

if [ -f "$FROM/media.tar" ]; then
    echo "media..." >&2
    mkdir -p "$MEDIA"
    # -p: as readable as they were, whatever the umask above.
    tar -C "$MEDIA" -xpf "$FROM/media.tar"
else
    cat "$FROM/media-bucket.txt" >&2
fi

echo "Restored. Before starting it: give it the secrets $FROM/secrets.txt names, and run una migrate --status." >&2
