#!/usr/bin/env bash
# Self-tests for CI helper scripts (scripts/ci-changes.sh and scripts/ci-shards.sh).
set -euo pipefail
cd "$(dirname "$0")/.."

fail() {
    echo "FAIL: $*" >&2
    exit 1
}

assert_eq() {
    local desc="$1" got="$2" want="$3"
    if [ "$got" != "$want" ]; then
        fail "$desc: got '$got', want '$want'"
    fi
}

run_changes() {
    local input="$1"
    shift
    printf '%s\n' "$input" | GITHUB_OUTPUT="" CI_FULL=false scripts/ci-changes.sh --stdin "$@"
}

val_of() {
    printf '%s\n' "$1" | sed -n "s/^$2=//p"
}

# 1. Docs-only PR skips all heavy lanes.
out="$(run_changes "README.md")"
assert_eq "docs-only rust" "$(val_of "$out" rust)" "false"
assert_eq "docs-only site" "$(val_of "$out" site)" "false"
assert_eq "docs-only sync_core" "$(val_of "$out" sync_core)" "false"
assert_eq "docs-only web" "$(val_of "$out" web)" "false"
assert_eq "docs-only image" "$(val_of "$out" image)" "false"
assert_eq "docs-only deny" "$(val_of "$out" deny)" "false"
assert_eq "docs-only full" "$(val_of "$out" full)" "false"

# 2. Web-only PR runs web & image (not Rust test shards or site).
out="$(run_changes "web/src/app/router.tsx")"
assert_eq "web-only rust" "$(val_of "$out" rust)" "false"
assert_eq "web-only site" "$(val_of "$out" site)" "false"
assert_eq "web-only sync_core" "$(val_of "$out" sync_core)" "false"
assert_eq "web-only web" "$(val_of "$out" web)" "true"
assert_eq "web-only image" "$(val_of "$out" image)" "true"
assert_eq "web-only deny" "$(val_of "$out" deny)" "false"

# 3. Sync-core change triggers Rust, sync_core, web and image.
out="$(run_changes "crates/una-sync-core/src/lib.rs")"
assert_eq "sync-core rust" "$(val_of "$out" rust)" "true"
assert_eq "sync-core sync_core" "$(val_of "$out" sync_core)" "true"
assert_eq "sync-core web" "$(val_of "$out" web)" "true"
assert_eq "sync-core image" "$(val_of "$out" image)" "true"

# 4. Feature module change triggers Rust, site, image (not web/sync_core/deny).
out="$(run_changes "modules/posts/src/lib.rs")"
assert_eq "module rust" "$(val_of "$out" rust)" "true"
assert_eq "module site" "$(val_of "$out" site)" "true"
assert_eq "module web" "$(val_of "$out" web)" "false"
assert_eq "module sync_core" "$(val_of "$out" sync_core)" "false"
assert_eq "module deny" "$(val_of "$out" deny)" "false"

# 5. Nested Cargo.toml triggers cargo-deny too.
out="$(run_changes "modules/posts/Cargo.toml")"
assert_eq "nested Cargo.toml deny" "$(val_of "$out" deny)" "true"
assert_eq "nested Cargo.toml rust" "$(val_of "$out" rust)" "true"

# 6. examples/site change triggers only site.
out="$(run_changes "examples/site/src/main.rs")"
assert_eq "site-only rust" "$(val_of "$out" rust)" "false"
assert_eq "site-only site" "$(val_of "$out" site)" "true"
assert_eq "site-only web" "$(val_of "$out" web)" "false"

# 7. --full turns every lane on.
out="$(run_changes "README.md" --full)"
assert_eq "full rust" "$(val_of "$out" rust)" "true"
assert_eq "full web" "$(val_of "$out" web)" "true"
assert_eq "full image" "$(val_of "$out" image)" "true"
assert_eq "full full" "$(val_of "$out" full)" "true"

# 8. CI workflow self-change runs all core lanes.
out="$(run_changes ".github/workflows/ci.yml")"
assert_eq "ci.yml rust" "$(val_of "$out" rust)" "true"
assert_eq "ci.yml site" "$(val_of "$out" site)" "true"
assert_eq "ci.yml sync_core" "$(val_of "$out" sync_core)" "true"
assert_eq "ci.yml web" "$(val_of "$out" web)" "true"
assert_eq "ci.yml deny" "$(val_of "$out" deny)" "true"

# 9. Upgrade fixture change triggers Rust / U1 upgrade lane.
out="$(run_changes "fixtures/upgrade/v0.6.0.sql.gz")"
assert_eq "upgrade fixture rust" "$(val_of "$out" rust)" "true"
assert_eq "upgrade fixture web" "$(val_of "$out" web)" "false"

# 10. The skills and guides compiled into una-server trigger Rust, site and image.
for path in .agents/skills/una-module/SKILL.md docs/access-model.md docs/api-changelog.md docs/code-style.md docs/sync-design.md docs/upgrade.md; do
    out="$(run_changes "$path")"
    assert_eq "$path rust" "$(val_of "$out" rust)" "true"
    assert_eq "$path site" "$(val_of "$out" site)" "true"
    assert_eq "$path image" "$(val_of "$out" image)" "true"
    assert_eq "$path web" "$(val_of "$out" web)" "false"
done
out="$(run_changes "AGENTS.md")"
assert_eq "AGENTS.md rust" "$(val_of "$out" rust)" "true"
assert_eq "AGENTS.md site" "$(val_of "$out" site)" "false"

# 11. Shard partition matches Cargo workspace exactly, and catch-all excludes every named shard.
scripts/ci-shards.sh --check
assert_eq "importer args" "$(scripts/ci-shards.sh --print-args importer | tr '\n' ' ')" "-p una-importer "
platform_args="$(scripts/ci-shards.sh --print-args platform)"
printf '%s\n' "$platform_args" | grep -Fxq -- "--workspace" || fail "platform shard missing --workspace"
printf '%s\n' "$platform_args" | grep -Fxq -- "una-importer" || fail "platform shard missing --exclude una-importer"
printf '%s\n' "$platform_args" | grep -Fxq -- "una-messages" || fail "platform shard missing --exclude una-messages"
printf '%s\n' "$platform_args" | grep -Fxq -- "una-identity" || fail "platform shard missing --exclude una-identity"

# 12. Local verification runner rejects unknown lanes (exit 2) and writes JSON on --dry-run.
scripts/verify.sh --help >/dev/null
rc=0
scripts/verify.sh --skip no-such-lane >/dev/null 2>&1 || rc=$?
assert_eq "verify unknown skip exit code" "$rc" "2"
scripts/verify.sh --all --dry-run >/dev/null
python3 -c '
import json
with open("test-results/verify.json") as f:
    doc = json.load(f)
assert doc["result"] == "passed", doc
ids = [s["id"] for s in doc["steps"]]
assert ids == ["ci-scripts", "fmt-lint", "sqlx", "rust-tests", "openapi", "upgrade", "web", "e2e"], ids
'

echo "All CI script checks passed."
