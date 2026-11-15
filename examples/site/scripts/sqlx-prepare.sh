#!/bin/sh
# Writes .sqlx/ for the site's own checked queries, from a database that
# has una-rs's migrations and the site's modules' and no rows.
#
# sqlx reads a column's nullability from the query's plan, and the plan
# depends on what is in the tables, so a development database with data
# can answer differently than CI's empty one. An empty database plans the
# same way everywhere.
#
# una-rs's crates read SQLX_PLATFORM_DATABASE_URL, left unset here, so they
# compile from una-rs's own .sqlx/ and nothing of theirs lands in this one.
#
# Usage: scripts/sqlx-prepare.sh [--check]
set -eu
cd "$(dirname "$0")/.."
url=${DATABASE_URL:-$(grep '^DATABASE_URL=' .env | cut -d= -f2-)}
base=${url%/*}
export DATABASE_URL="$base/site_sqlx_prepare_$$" SQLX_OFFLINE=false
unset SQLX_PLATFORM_DATABASE_URL
# una-rs's migrations are beside its una-db crate, wherever cargo has the
# checkout: a path here, a git checkout in a site's own repository.
una_db=$(cargo metadata --format-version 1 --locked \
    | grep -o '"manifest_path":"[^"]*/una-db/Cargo.toml"' | head -n 1 | cut -d'"' -f4)
platform="$(dirname "$una_db")/../../migrations"
trap 'sqlx database drop -y >/dev/null 2>&1 || true' EXIT
sqlx database create
sqlx migrate run --source "$platform" >/dev/null
for dir in modules/*/migrations; do
    sqlx migrate run --source "$dir" --ignore-missing >/dev/null
done
cargo sqlx prepare --workspace "$@" -- --all-targets
