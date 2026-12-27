#!/usr/bin/env bash
# Classifies changed paths for .github/workflows/ci.yml so pull requests run
# only the lanes they can affect, while pushes to main, workflow_dispatch and
# PRs labelled `full-ci` run everything (full=true).
#
# Writes KEY=true|false lines to $GITHUB_OUTPUT (or stdout when unset).
#
# Usage:
#   scripts/ci-changes.sh                    # inspects git diff from CI env
#   scripts/ci-changes.sh --stdin            # reads newline-separated paths
set -euo pipefail

FULL="${CI_FULL:-false}"
USE_STDIN=0
while [ $# -gt 0 ]; do
    case "$1" in
        --stdin) USE_STDIN=1; shift ;;
        --full) FULL=true; shift ;;
        *) echo "usage: $0 [--stdin] [--full]" >&2; exit 2 ;;
    esac
done

emit() {
    if [ -n "${GITHUB_OUTPUT:-}" ]; then
        printf '%s=%s\n' "$1" "$2" >> "$GITHUB_OUTPUT"
    else
        printf '%s=%s\n' "$1" "$2"
    fi
}

emit_all() {
    local val="$1"
    local full_val="$2"
    emit rust "$val"
    emit site "$val"
    emit sync_core "$val"
    emit web "$val"
    emit image "$val"
    emit deny "$val"
    emit full "$full_val"
}

if [ "$FULL" = "true" ]; then
    emit_all true true
    exit 0
fi

FILES=""
if [ "$USE_STDIN" -eq 1 ]; then
    FILES="$(cat)"
else
    BASE="${CI_BASE_SHA:-}"
    HEAD="${CI_HEAD_SHA:-HEAD}"
    if [ -n "$BASE" ] && git cat-file -e "${BASE}^{commit}" 2>/dev/null; then
        FILES="$(git diff --name-only "$BASE...$HEAD")"
    elif git rev-parse --verify HEAD^ >/dev/null 2>&1; then
        FILES="$(git diff --name-only HEAD^ HEAD)"
    else
        # Fail safe: if we cannot compute a diff, run all lanes.
        emit_all true false
        exit 0
    fi
fi

rust=false
site=false
sync_core=false
web=false
image=false
deny=false

while IFS= read -r path; do
    [ -z "$path" ] && continue
    case "$path" in
        # CI self-changes exercise every core lane.
        .github/workflows/ci.yml|scripts/ci-changes.sh|scripts/ci-shards.sh|scripts/ci-postgres.sh|scripts/ci-template.sh|scripts/ci-upgrade-check.sh|scripts/test-ci-scripts.sh|scripts/verify.sh)
            rust=true; site=true; sync_core=true; web=true; image=true; deny=true ;;

        # Release upgrade snapshots exercise the Rust / U1 upgrade gate.
        fixtures/upgrade/*)
            rust=true ;;

        # Workspace lockfile / toolchain / lint config touch everything.
        Cargo.toml|Cargo.lock|rust-toolchain.toml|rustfmt.toml|clippy.toml)
            rust=true; site=true; sync_core=true; web=true; image=true; deny=true ;;

        deny.toml)
            deny=true ;;

        # Sync core crates & build script drive both Rust tests and the web worker.
        crates/una-sync-core/*|crates/una-sync-sqlite/*|crates/una-sync-wasm/*|scripts/build-sync-core.sh)
            rust=true; sync_core=true; web=true; image=true ;;

        # The core as a native library: the sync-core job generates its Swift and
        # Kotlin bindings. The server doesn't link it.
        crates/una-sync-ffi/*)
            rust=true; sync_core=true ;;

        # Only the desktop app, a workspace of its own, links this one.
        crates/una-sync-host/*)
            rust=true ;;

        # Server/web boundary crates and embedded assets affect both Rust and web.
        crates/una-web/*|crates/una-api/*|crates/una-server/*|bin/una/*|openapi.json)
            rust=true; site=true; web=true; image=true ;;

        # No part of the server the browser suite runs against: the importer, and the tests' own kit.
        crates/una-importer/*|crates/una-testkit/*)
            rust=true; site=true; image=true ;;

        # What the server answers with: the browser suite runs against it, so its shards run too.
        crates/*|modules/*|migrations/*)
            rust=true; site=true; web=true; image=true ;;

        # Load tests, sqlx caches, config/docs guarded by Rust tests.
        load/fanout/*|.sqlx/*|una.example.toml|docs/operations.md|docs/realtime.asyncapi.yaml|scripts/sqlx-prepare.sh)
            rust=true; site=true; image=true ;;

        # Compiled into una-server (`una docs`, `una skills sync`).
        .agents/skills/*|docs/access-model.md|docs/api-changelog.md|docs/code-style.md|docs/sync-design.md|docs/upgrade.md)
            rust=true; site=true; image=true ;;

        # A test holds it to naming every skill.
        AGENTS.md)
            rust=true ;;

        # External site example, and what its job runs, only need the site lane.
        examples/site/*|scripts/follow-make-kind.py)
            site=true ;;

        # Web app & shared generated schema / message fixtures.
        web/*|neo/packages/una-rs-client/src/schema.ts|neo/packages/una-rs-client/test/message-cases.json)
            web=true; image=true ;;

        # Container build files.
        Dockerfile|.dockerignore|deploy/*)
            web=true; image=true ;;
    esac

    # Any nested Cargo.toml can change the dependency graph for cargo-deny.
    case "$path" in
        */Cargo.toml)
            deny=true ;;
    esac
done <<< "$FILES"

emit rust "$rust"
emit site "$site"
emit sync_core "$sync_core"
emit web "$web"
emit image "$image"
emit deny "$deny"
emit full false
