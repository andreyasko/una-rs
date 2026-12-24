#!/usr/bin/env bash
# Single-command local verification gate for una-rs, writing a machine-readable
# report to test-results/verify.json (gitignored).
#
# By default inspects local changes against origin/main (plus unstaged/untracked
# files) via scripts/ci-changes.sh and runs only affected lanes. Pass --all to
# run every lane.
#
# Usage:
#   scripts/verify.sh [--all] [--skip <lane>[,<lane>...]] [--full-e2e] [--dry-run]
#
# Lanes:
#   ci-scripts  test-ci-scripts.sh, check-doc-links.mjs (+ actionlint if installed)
#   fmt-lint    cargo fmt --all --check && cargo clippy --workspace --all-targets
#   sqlx        scripts/sqlx-prepare.sh --check
#   rust-tests  cargo nextest run --workspace (or cargo test)
#   openapi     una openapi --out openapi.json && git diff --exit-code openapi.json
#   upgrade     scripts/ci-upgrade-check.sh (U1 prior-release migration gate)
#   web         typecheck, vite build, sync-core, check-build, npm test, budget
#   e2e         web/scripts/e2e-server.sh (E2E_ONLY=smoke by default; all of it with --full-e2e, as CI runs it in shards)
set -euo pipefail
cd "$(dirname "$0")/.."

ALL_LANES=(ci-scripts fmt-lint sqlx rust-tests openapi upgrade web e2e)

RUN_ALL=0
FULL_E2E=0
DRY_RUN=0
SKIP_LANES=()

is_valid_lane() {
    local candidate="$1"
    for l in "${ALL_LANES[@]}"; do
        [ "$l" = "$candidate" ] && return 0
    done
    return 1
}

is_skipped() {
    local candidate="$1"
    [ "${#SKIP_LANES[@]}" -eq 0 ] && return 1
    for l in "${SKIP_LANES[@]}"; do
        [ "$l" = "$candidate" ] && return 0
    done
    return 1
}

while [ $# -gt 0 ]; do
    case "$1" in
        --all) RUN_ALL=1; shift ;;
        --full-e2e) FULL_E2E=1; shift ;;
        --dry-run) DRY_RUN=1; shift ;;
        --skip)
            [ $# -ge 2 ] || { echo "--skip requires a lane name" >&2; exit 2; }
            IFS=',' read -r -a parts <<< "$2"
            for p in "${parts[@]}"; do
                is_valid_lane "$p" || { echo "unknown lane '$p' (valid: ${ALL_LANES[*]})" >&2; exit 2; }
                SKIP_LANES+=("$p")
            done
            shift 2
            ;;
        --skip=*)
            IFS=',' read -r -a parts <<< "${1#--skip=}"
            for p in "${parts[@]}"; do
                is_valid_lane "$p" || { echo "unknown lane '$p' (valid: ${ALL_LANES[*]})" >&2; exit 2; }
                SKIP_LANES+=("$p")
            done
            shift
            ;;
        -h|--help)
            sed -n '2,22p' "$0"
            exit 0
            ;;
        *)
            echo "unknown option '$1' (use --help)" >&2
            exit 2
            ;;
    esac
done

# Auto-detect local compose Postgres container when PG_DOCKER / PSQL aren't set.
detect_pg_docker() {
    if [ -n "${PG_DOCKER:-}" ]; then
        return 0
    fi
    if command -v docker >/dev/null 2>&1 && docker ps --format '{{.Names}}' 2>/dev/null | grep -Fxq "una-rs-postgres-1"; then
        export PG_DOCKER="una-rs-postgres-1"
    fi
}

# Classify local changes when --all is not passed.
WANT_RUST=true
WANT_WEB=true
if [ "$RUN_ALL" -eq 0 ]; then
    changed_files="$(
        {
            if git rev-parse --verify origin/main >/dev/null 2>&1; then
                git diff --name-only origin/main...HEAD
            fi
            git diff --name-only
            git diff --cached --name-only
            git ls-files --others --exclude-standard
        } | sort -u
    )"
    if [ -n "$changed_files" ]; then
        flags="$(printf '%s\n' "$changed_files" | scripts/ci-changes.sh --stdin)"
        WANT_RUST="$(printf '%s\n' "$flags" | sed -n 's/^rust=//p')"
        WANT_WEB="$(printf '%s\n' "$flags" | sed -n 's/^web=//p')"
    else
        WANT_RUST=false
        WANT_WEB=false
    fi
fi

lane_reason_to_skip() {
    local lane="$1"
    if is_skipped "$lane"; then
        echo "skipped by --skip"
        return 0
    fi
    if [ "$RUN_ALL" -eq 1 ]; then
        return 1
    fi
    case "$lane" in
        ci-scripts) return 1 ;;
        fmt-lint|sqlx|rust-tests|openapi|upgrade)
            if [ "$WANT_RUST" = "true" ]; then return 1; fi
            echo "no Rust/SQL changes"
            return 0
            ;;
        web)
            if [ "$WANT_WEB" = "true" ]; then return 1; fi
            echo "no web/sync changes"
            return 0
            ;;
        e2e)
            if [ "$WANT_WEB" = "true" ]; then return 1; fi
            echo "no web/server changes"
            return 0
            ;;
    esac
    return 1
}

# The caller turns errexit off to read a lane's status, so every command but
# the last needs its own `|| return`; without it a later one hides its failure.
run_lane_cmd() {
    local lane="$1"
    case "$lane" in
        ci-scripts)
            scripts/test-ci-scripts.sh || return
            node scripts/check-doc-links.mjs || return
            if command -v actionlint >/dev/null 2>&1; then
                actionlint .github/workflows/ci.yml
            fi
            ;;
        fmt-lint)
            cargo fmt --all --check || return
            cargo clippy --workspace --all-targets --locked -- -D warnings
            ;;
        sqlx)
            scripts/sqlx-prepare.sh --check
            ;;
        rust-tests)
            if command -v cargo-nextest >/dev/null 2>&1; then
                cargo nextest run --workspace --locked --no-fail-fast --test-threads "${NEXTEST_THREADS:-8}"
            else
                cargo test --workspace --locked --no-fail-fast
            fi
            ;;
        openapi)
            cargo run --quiet --locked -p una -- openapi --out openapi.json || return
            git diff --exit-code openapi.json
            ;;
        upgrade)
            detect_pg_docker
            cargo build --locked -p una || return
            PG_ADMIN_URL="${PG_ADMIN_URL:-postgres://una:una@localhost:55432/postgres}" \
                scripts/ci-upgrade-check.sh
            ;;
        web)
            (cd web && npm run typecheck && npm run build) || return
            if [ -f target/sync-core/lean/pkg/sync_bg.wasm ] && ! command -v wasm-bindgen >/dev/null 2>&1; then
                scripts/build-sync-core.sh --prebuilt target/sync-core/lean/pkg || return
            else
                scripts/build-sync-core.sh || return
            fi
            (cd web && npm run check-build && npm test && npm run budget -- --require-sync)
            ;;
        e2e)
            detect_pg_docker
            cargo build --locked -p una || return
            if [ -n "${PG_DOCKER:-}" ] && [ -z "${PSQL:-}" ]; then
                export PSQL="docker exec -i $PG_DOCKER psql"
            fi
            if [ "$FULL_E2E" -eq 1 ]; then
                web/scripts/e2e-server.sh
            else
                E2E_ONLY=smoke web/scripts/e2e-server.sh
            fi
            ;;
    esac
}

mkdir -p test-results
REPORT_FILE="test-results/verify.json"
STEPS_NDJSON="$(mktemp "${TMPDIR:-/tmp}/una-verify-steps.XXXXXX")"
trap 'rm -f "$STEPS_NDJSON"' EXIT

COMMIT="$(git rev-parse HEAD 2>/dev/null || echo unknown)"
DIRTY=false
[ -n "$(git status --porcelain 2>/dev/null)" ] && DIRTY=true
STARTED_AT="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
OVERALL="passed"
FAILED=0

now_ms() {
    python3 -c 'import time; print(int(time.time() * 1000))'
}

record_step() {
    local id="$1" status="$2" code="$3" dur="$4" detail="$5"
    python3 -c '
import json, sys
print(json.dumps({
    "id": sys.argv[1],
    "status": sys.argv[2],
    "exitCode": int(sys.argv[3]),
    "durationMs": int(sys.argv[4]),
    "detail": sys.argv[5],
}))
' "$id" "$status" "$code" "$dur" "$detail" >> "$STEPS_NDJSON"
}

for lane in "${ALL_LANES[@]}"; do
    if [ "$FAILED" -eq 1 ]; then
        echo "[not_run] $lane"
        record_step "$lane" "not_run" 0 0 "stopped after earlier failure"
        continue
    fi
    if reason="$(lane_reason_to_skip "$lane")"; then
        echo "[skip]    $lane ($reason)"
        record_step "$lane" "skipped" 0 0 "$reason"
        continue
    fi
    if [ "$DRY_RUN" -eq 1 ]; then
        echo "[plan]    $lane"
        record_step "$lane" "skipped" 0 0 "dry-run"
        continue
    fi

    echo "=== Running lane: $lane ==="
    t0="$(now_ms)"
    set +e
    run_lane_cmd "$lane"
    rc=$?
    set -e
    t1="$(now_ms)"
    dur=$((t1 - t0))

    if [ "$rc" -eq 0 ]; then
        echo "[pass]    $lane (${dur}ms)"
        record_step "$lane" "passed" 0 "$dur" ""
    else
        echo "[FAIL]    $lane (exit $rc, ${dur}ms)" >&2
        record_step "$lane" "failed" "$rc" "$dur" "lane failed"
        OVERALL="failed"
        FAILED=1
    fi
done

FINISHED_AT="$(date -u +%Y-%m-%dT%H:%M:%SZ)"

python3 - "$REPORT_FILE" "$STEPS_NDJSON" "$COMMIT" "$DIRTY" "$STARTED_AT" "$FINISHED_AT" "$OVERALL" <<'PY'
import json, sys
out_path, steps_path, commit, dirty, started, finished, overall = sys.argv[1:]
steps = []
with open(steps_path) as f:
    for line in f:
        line = line.strip()
        if line:
            steps.append(json.loads(line))
report = {
    "commit": commit,
    "dirty": dirty == "true",
    "startedAt": started,
    "finishedAt": finished,
    "result": overall,
    "steps": steps,
}
with open(out_path, "w") as f:
    json.dump(report, f, indent=2)
    f.write("\n")
PY

echo "Verification report written to $REPORT_FILE (result: $OVERALL)"
[ "$FAILED" -eq 0 ]
