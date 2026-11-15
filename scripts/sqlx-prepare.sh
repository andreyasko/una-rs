#!/bin/sh
# Writes .sqlx/ from a database that has the migrations and no rows.
#
# sqlx reads a column's nullability from the query's plan, and the plan
# depends on what is in the tables: a development database with data gave
# one query a different answer than CI's empty one, and CI's check failed.
# An empty database plans the same way everywhere.
#
# The crates' checked queries read SQLX_PLATFORM_DATABASE_URL (their
# sqlx.toml), not DATABASE_URL, so it is set to the same database here.
#
# Usage: scripts/sqlx-prepare.sh [--check]
set -eu
cd "$(dirname "$0")/.."
url=${DATABASE_URL:-$(grep '^DATABASE_URL=' .env | cut -d= -f2-)}
base=${url%/*}
export DATABASE_URL="$base/una_sqlx_prepare_$$" SQLX_OFFLINE=false
export SQLX_PLATFORM_DATABASE_URL="$DATABASE_URL"
trap 'sqlx database drop -y >/dev/null 2>&1 || true' EXIT
sqlx database create
sqlx migrate run >/dev/null
cargo sqlx prepare --workspace "$@" -- --all-targets
