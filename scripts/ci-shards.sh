#!/usr/bin/env bash
# Runs one of the four balanced workspace test shards so CI compiles only that
# shard's test binaries and stays well inside runner disk and time budgets.
#
# Shards are a strict mathematical partition of the Cargo workspace:
#   importer  - una-importer (only shard needing MariaDB 12)
#   modules   - feature modules (messages, timeline, posts, groups, ...)
#   core      - core platform crates with large DB suites (identity, fields, admin, ...)
#   platform  - every remaining workspace crate (--workspace --exclude ...),
#               including bin/una (guardrails, commands, seed) and any newly
#               added crate automatically.
#
# Usage:
#   scripts/ci-shards.sh --check                 # verify partition against Cargo.toml
#   scripts/ci-shards.sh --print-args <shard>    # print cargo nextest package args
#   scripts/ci-shards.sh <shard> [nextest args]  # run that shard with cargo nextest
set -euo pipefail
cd "$(dirname "$0")/.."

IMPORTER_PKGS=(una-importer)
MODULES_PKGS=(
    una-messages
    una-timeline
    una-posts
    una-groups
    una-discussions
    una-events
    una-albums
    una-files
    una-invites
    una-contact
    una-agents
    una-threads
    una-workspaces
)
CORE_PKGS=(
    una-identity
    una-fields
    una-admin
    una-kernel
)

check_partition() {
    local workspace_pkgs
    workspace_pkgs="$(cargo metadata --no-deps --format-version 1 | python3 -c '
import json, sys
m = json.load(sys.stdin)
for p in sorted(p["name"] for p in m["packages"]):
    print(p)
')"
    local all_named=("${IMPORTER_PKGS[@]}" "${MODULES_PKGS[@]}" "${CORE_PKGS[@]}")

    # Check for duplicates among named shards.
    local dupes
    dupes="$(printf '%s\n' "${all_named[@]}" | sort | uniq -d)"
    if [ -n "$dupes" ]; then
        echo "Duplicate packages across CI shards: $dupes" >&2
        exit 1
    fi

    # Check every named package actually exists in the workspace.
    local missing=()
    for pkg in "${all_named[@]}"; do
        if ! printf '%s\n' "$workspace_pkgs" | grep -Fxq "$pkg"; then
            missing+=("$pkg")
        fi
    done
    if [ "${#missing[@]}" -gt 0 ]; then
        echo "CI shard names package(s) absent from workspace: ${missing[*]}" >&2
        exit 1
    fi

    # Print catch-all platform shard contents for visibility.
    local platform_count=0
    while IFS= read -r pkg; do
        local in_named=0
        for n in "${all_named[@]}"; do
            if [ "$pkg" = "$n" ]; then in_named=1; break; fi
        done
        if [ "$in_named" -eq 0 ]; then
            platform_count=$((platform_count + 1))
        fi
    done <<< "$workspace_pkgs"

    echo "CI shards OK: importer=${#IMPORTER_PKGS[@]}, modules=${#MODULES_PKGS[@]}, core=${#CORE_PKGS[@]}, platform=${platform_count} (catch-all)"
}

if [ $# -lt 1 ]; then
    echo "usage: $0 --check | --print-args <shard> | <importer|modules|core|platform> [nextest args...]" >&2
    exit 2
fi

PRINT_ONLY=0
if [ "$1" = "--print-args" ]; then
    PRINT_ONLY=1
    shift
    if [ $# -lt 1 ]; then
        echo "usage: $0 --print-args <importer|modules|core|platform>" >&2
        exit 2
    fi
fi

SHARD="$1"
shift

if [ "$SHARD" = "--check" ]; then
    check_partition
    exit 0
fi

ARGS=()
case "$SHARD" in
    importer)
        for p in "${IMPORTER_PKGS[@]}"; do ARGS+=(-p "$p"); done
        ;;
    modules)
        for p in "${MODULES_PKGS[@]}"; do ARGS+=(-p "$p"); done
        ;;
    core)
        for p in "${CORE_PKGS[@]}"; do ARGS+=(-p "$p"); done
        ;;
    platform)
        ARGS+=(--workspace)
        for p in "${IMPORTER_PKGS[@]}" "${MODULES_PKGS[@]}" "${CORE_PKGS[@]}"; do
            ARGS+=(--exclude "$p")
        done
        ;;
    *)
        echo "unknown shard '$SHARD' (expected: importer, modules, core, platform)" >&2
        exit 2
        ;;
esac

if [ "$PRINT_ONLY" -eq 1 ]; then
    printf '%s\n' "${ARGS[@]}"
    exit 0
fi

exec cargo nextest run "${ARGS[@]}" --locked --no-fail-fast --test-threads "${NEXTEST_THREADS:-8}" "$@"
