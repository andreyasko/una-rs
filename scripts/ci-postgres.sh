#!/usr/bin/env bash
# Configures an ephemeral GitHub Actions Postgres 18 service container to match
# docker-compose.yml (pg_stat_statements, max_connections=300) and disables
# crash-durability fsyncs so hundreds of per-test #[sqlx::test] databases are
# made and written to quickly without altering SQL, MVCC or trigger semantics.
#
# Usage: scripts/ci-postgres.sh <container-id>
set -euo pipefail

PG="${1:?usage: $0 <postgres-container-id>}"

docker exec "$PG" psql -U una -d una -v ON_ERROR_STOP=1 \
    -c "ALTER SYSTEM SET shared_preload_libraries = 'pg_stat_statements'" \
    -c "ALTER SYSTEM SET max_connections = 300" \
    -c "ALTER SYSTEM SET fsync = off" \
    -c "ALTER SYSTEM SET synchronous_commit = off" \
    -c "ALTER SYSTEM SET full_page_writes = off" \
    -c "ALTER SYSTEM SET shared_buffers = '256MB'" \
    -c "ALTER SYSTEM SET checkpoint_timeout = '30min'" \
    -c "ALTER SYSTEM SET max_wal_size = '2GB'"

docker restart "$PG"

for _ in $(seq 1 30); do
    if docker exec "$PG" pg_isready -U una -d una >/dev/null 2>&1; then
        break
    fi
    sleep 1
done

docker exec "$PG" psql -U una -d una -v ON_ERROR_STOP=1 -Atc "SHOW shared_preload_libraries" \
    | grep -q pg_stat_statements
