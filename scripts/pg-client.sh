# Sourced by backup.sh, restore.sh, compare-sites.sh and rehearse-cutover.sh.
# shellcheck shell=bash

# pg <psql|pg_dump|pg_restore> <database url> [arguments]
#
# Runs a Postgres client on a database. The password goes in PGPASSWORD, never
# on the command line, where every user of the machine can read it. With
# PG_DOCKER the client is the one inside that container, on the container's own
# server: the url's host and port are then not used.
pg() {
    local tool="$1" url="$2" password="" user database
    shift 2
    if [[ "$url" =~ ^(postgres(ql)?://[^:/@]*):([^@]*)@(.*)$ ]]; then
        password="${BASH_REMATCH[3]}"
        url="${BASH_REMATCH[1]}@${BASH_REMATCH[4]}"
        # Percent-decoded, a backslash of its own kept as one.
        password="${password//\\/\\\\}"
        password="$(printf '%b' "${password//%/\\x}")"
    fi
    if [ -n "${PG_DOCKER:-}" ]; then
        [[ "$url" =~ ^postgres(ql)?://([^@/]*)@[^/]*/([^?]+) ]] \
            || { echo "a database url is postgres://user:password@host/database" >&2; return 2; }
        user="${BASH_REMATCH[2]}" database="${BASH_REMATCH[3]}"
        PGPASSWORD="$password" docker exec -i -e PGPASSWORD "$PG_DOCKER" "$tool" -U "$user" -d "$database" "$@"
    elif [ -n "$password" ]; then
        PGPASSWORD="$password" "$tool" -d "$url" "$@"
    else
        "$tool" -d "$url" "$@"
    fi
}

# psql that stops at the first error and prints rows alone.
pg_rows() {
    local url="$1"
    shift
    pg psql "$url" -X -q -At -v ON_ERROR_STOP=1 "$@"
}

sha256() {
    if command -v sha256sum >/dev/null; then sha256sum "$@"; else shasum -a 256 "$@"; fi
}
