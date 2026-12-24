#!/usr/bin/env bash
# Compares two una-rs databases, and two media directories: the schema, the rows
# of every table (how many, and a hash of what they say), where each sequence
# stands, and every file's bytes. Prints what differs and exits 1, or says how
# much was the same. A restore is held to it (docs/cutover.md). Nothing may be
# writing to either side.
#
#   scripts/compare-sites.sh URL1 URL2 [MEDIA1 MEDIA2]
#
#   PG_DOCKER  a container whose clients to use, on its own server
set -euo pipefail
. "$(dirname "$0")/pg-client.sh"

[ $# -eq 2 ] || [ $# -eq 4 ] || { sed -n '2,11s/^# \{0,1\}//p' "$0" >&2; exit 2; }

TMP="$(mktemp -d "${TMPDIR:-/tmp}/una-compare.XXXXXX")"
trap 'rm -rf "$TMP"' EXIT

# table|rows|hash, a line each. The hashes of a table's rows are added up, so
# the order they come in doesn't matter and nothing is held in memory.
rows() {
    pg_rows "$1" -F '|' <<'SQL'
SET timezone = 'UTC';
SELECT format(
    'SELECT %L, count(*), coalesce(sum(hashtextextended(t::text, 0)::numeric), 0) FROM %I.%I t',
    n.nspname || '.' || c.relname, n.nspname, c.relname)
FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
WHERE c.relkind IN ('r', 'm') AND n.nspname NOT IN ('pg_catalog', 'information_schema')
ORDER BY n.nspname, c.relname \gexec
SELECT 'sequence ' || schemaname || '.' || sequencename, 1, coalesce(last_value::text, 'unused')
FROM pg_sequences ORDER BY 1;
SQL
}

# Without the token pg_dump makes up for each run.
schema() {
    pg pg_dump "$1" --schema-only --no-owner --no-privileges | grep -vE '^\\(un)?restrict '
}

files() {
    (cd "$1" && find . -type f -exec bash -c '. "$0"; sha256 "$@"' "$2" {} + | sort -k 2)
}

HERE="$(cd "$(dirname "$0")" && pwd)"
rows "$1" > "$TMP/rows.1"
rows "$2" > "$TMP/rows.2"
schema "$1" > "$TMP/schema.1"
schema "$2" > "$TMP/schema.2"
if [ $# -eq 4 ]; then
    files "$3" "$HERE/pg-client.sh" > "$TMP/files.1"
    files "$4" "$HERE/pg-client.sh" > "$TMP/files.2"
fi

# Two empty answers would agree too.
[ -s "$TMP/rows.1" ] || { echo "the first database has no tables" >&2; exit 1; }

same=1
for what in schema rows files; do
    [ -e "$TMP/$what.1" ] || continue
    if ! diff "$TMP/$what.1" "$TMP/$what.2" > "$TMP/$what.diff"; then
        same=0
        echo "different $what (< the first, > the second):"
        head -n 40 "$TMP/$what.diff"
    fi
done
[ "$same" = 1 ] || exit 1

awk -F '|' '!/^sequence / { tables++; rows += $2 } END { printf "same: %d tables, %d rows", tables, rows }' "$TMP/rows.1"
if [ $# -eq 4 ]; then printf ', %d files' "$(wc -l < "$TMP/files.1")"; fi
echo
