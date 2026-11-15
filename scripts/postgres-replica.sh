#!/bin/sh
# Entry point of the compose `replica` profile's standby: a streaming copy
# of the compose Postgres, read-only, for servers started with
# `database.read_url` (load/README.md, "Reading from a replica").
#
# Every start takes a fresh base backup. The standby streams without a
# replication slot, so a stopped standby never makes the primary keep WAL
# for it (a slot would, without bound, on a database people develop on);
# the price is that one left behind further than the primary's retained
# WAL can't catch up, and starting it again is the cure.
set -eu

export PGPASSWORD="$PRIMARY_PASSWORD"
primary="-h $PRIMARY_HOST -U $PRIMARY_USER"

until pg_isready $primary -d postgres -q; do sleep 1; done

# The image's pg_hba.conf lets replication connect only from the primary's
# own loopback, and the primary's settings are the developer's database:
# add one line, once, rather than change the `postgres` service, which
# would recreate the container every server here is using. It persists in
# the primary's volume and admits replication with the password only.
psql $primary -d postgres -v ON_ERROR_STOP=1 -q <<'SQL'
DO $$
DECLARE
  hba text := current_setting('hba_file');
BEGIN
  IF position('una-rs replica' IN pg_read_file(hba)) = 0 THEN
    EXECUTE format(
      'COPY (VALUES (''''), (%L), (%L)) TO PROGRAM %L',
      '# una-rs replica: docker-compose.yml, profile replica',
      'host replication all all scram-sha-256',
      'cat >> ' || hba);
    PERFORM pg_reload_conf();
  END IF;
END
$$;
SQL

data="$PGDATA"
rm -rf "$data"
mkdir -p "$data"
chown postgres:postgres "$data"
chmod 700 "$data"
# The primary reloads its configuration in the background, so the first
# attempt may still be refused.
tries=0
# The connection string goes into the standby's primary_conninfo as given,
# password included, so that streaming can sign in too.
conninfo="host=$PRIMARY_HOST user=$PRIMARY_USER password=$PRIMARY_PASSWORD application_name=una-replica"
until gosu postgres pg_basebackup -d "$conninfo" -D "$data" -X stream -R --checkpoint=fast; do
  tries=$((tries + 1))
  [ "$tries" -lt 30 ] || exit 1
  rm -rf "$data"/*
  sleep 1
done

# A hot standby must allow at least as many connections as the primary.
# Feedback keeps the primary's vacuum from removing rows a long read on
# the standby still needs, which would otherwise cancel that read.
exec gosu postgres postgres \
    -c shared_preload_libraries=pg_stat_statements \
    -c max_connections=300 \
    -c hot_standby_feedback=on
