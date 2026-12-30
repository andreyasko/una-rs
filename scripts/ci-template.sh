#!/usr/bin/env bash
# Applies migrations/ to template1 of an ephemeral GitHub Actions Postgres
# service container. #[sqlx::test] makes each test's database with a plain
# CREATE DATABASE, which copies template1, so a test finds the migrations there
# and applies none. A test that needs an empty database empties its own.
#
# For the jobs that run scripts/ci-shards.sh, after scripts/ci-postgres.sh (which
# restarts the server) and before the tests: nothing can copy template1 while a
# session is open on it. Not for the upgrade job, whose databases start empty,
# nor for a server of one's own, where every checkout's tests would find these
# migrations: it runs only where CI=true.
#
# Usage: scripts/ci-template.sh <postgres-container-id> <database-url>
#   The url is any database of that server; template1 takes its place.
set -euo pipefail
cd "$(dirname "$0")/.."

PG="${1:?usage: $0 <postgres-container-id> <database-url>}"
URL="${2:?usage: $0 <postgres-container-id> <database-url>}"
[ "${CI:-}" = "true" ] || { echo "$0 changes template1 for every database made later: CI only" >&2; exit 2; }

sqlx migrate run --source migrations --database-url "${URL%/*}/template1" > /dev/null

# What the tests will find: a copy of template1 has every migration.
run_psql() { docker exec "$PG" psql -U una -v ON_ERROR_STOP=1 -qAt "$@"; }
run_psql -d una -c "CREATE DATABASE una_template_check"
applied="$(run_psql -d una_template_check -c "SELECT count(*) FROM _sqlx_migrations WHERE success")"
run_psql -d una -c "DROP DATABASE una_template_check"

files="$(find migrations -name '*.sql' | wc -l | tr -d ' ')"
if [ "$applied" != "$files" ]; then
    echo "a copy of template1 has $applied migrations, migrations/ has $files" >&2
    exit 1
fi
echo "template1 has the $files migrations"
