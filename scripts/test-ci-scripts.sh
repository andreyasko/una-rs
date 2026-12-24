#!/usr/bin/env bash
# Self-tests for the CI helper scripts, and a check that the tool versions
# pinned in several files agree.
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

# 3b. The native library runs the job that generates its bindings, not the site or image.
out="$(run_changes "crates/una-sync-ffi/src/lib.rs")"
assert_eq "sync-ffi rust" "$(val_of "$out" rust)" "true"
assert_eq "sync-ffi sync_core" "$(val_of "$out" sync_core)" "true"
assert_eq "sync-ffi site" "$(val_of "$out" site)" "false"
assert_eq "sync-ffi web" "$(val_of "$out" web)" "false"
assert_eq "sync-ffi image" "$(val_of "$out" image)" "false"
out="$(run_changes "crates/una-sync-host/src/lib.rs")"
assert_eq "sync-host rust" "$(val_of "$out" rust)" "true"
assert_eq "sync-host sync_core" "$(val_of "$out" sync_core)" "false"
assert_eq "sync-host site" "$(val_of "$out" site)" "false"
assert_eq "sync-host image" "$(val_of "$out" image)" "false"

# 4. A module, a server crate or a migration changes what the browser suite is
# answered: Rust, site, image and web, whose shards then run before the merge.
out="$(run_changes "modules/posts/src/lib.rs")"
assert_eq "module rust" "$(val_of "$out" rust)" "true"
assert_eq "module site" "$(val_of "$out" site)" "true"
assert_eq "module web" "$(val_of "$out" web)" "true"
assert_eq "module sync_core" "$(val_of "$out" sync_core)" "false"
assert_eq "module deny" "$(val_of "$out" deny)" "false"
for path in crates/una-kernel/src/jobs.rs crates/una-layout/i18n/en.json migrations/20261224000129_layout_tabs.sql; do
    out="$(run_changes "$path")"
    assert_eq "$path rust" "$(val_of "$out" rust)" "true"
    assert_eq "$path web" "$(val_of "$out" web)" "true"
done
for path in crates/una-importer/src/lib.rs crates/una-testkit/src/lib.rs una.example.toml load/fanout/src/main.rs; do
    out="$(run_changes "$path")"
    assert_eq "$path rust" "$(val_of "$out" rust)" "true"
    assert_eq "$path web" "$(val_of "$out" web)" "false"
done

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

TMP="$(mktemp -d "${TMPDIR:-/tmp}/una-ci-scripts.XXXXXX")"
trap 'rm -rf "$TMP"' EXIT

# 13. wasm-bindgen-cli is the crate's version, and binaryen one version, wherever they are pinned.
WASM_PINS=(Dockerfile deploy/railway/una.Dockerfile .github/workflows/ci.yml)
check_wasm_pins() {
    local root="$1" bindgen binaryen file found
    bindgen="$(sed -n 's/^wasm-bindgen = "=\(.*\)"$/\1/p' "$root/crates/una-sync-wasm/Cargo.toml")"
    [ -n "$bindgen" ] || fail "crates/una-sync-wasm/Cargo.toml pins no wasm-bindgen version"
    binaryen="$(grep -oE 'version_[0-9]+' "$root/Dockerfile" | head -n 1)" || fail "Dockerfile pins no binaryen version"
    for file in "${WASM_PINS[@]}"; do
        # The install line, and in ci.yml the cache key.
        found="$(sed -nE 's/.*wasm-bindgen-cli(-| --version )([0-9][0-9A-Za-z.]*).*/\2/p' "$root/$file" | sort -u)"
        assert_eq "$file wasm-bindgen-cli" "$found" "$bindgen"
        found="$(grep -oE 'version_[0-9]+' "$root/$file" | sort -u)" || true
        assert_eq "$file binaryen" "$found" "$binaryen"
    done
}
check_wasm_pins .
for file in crates/una-sync-wasm/Cargo.toml "${WASM_PINS[@]}"; do
    mkdir -p "$TMP/pins/$(dirname "$file")"
    cp "$file" "$TMP/pins/$file"
done
check_wasm_pins "$TMP/pins"
# A bump that misses a file fails, whichever line it misses.
expect_pin_failure() {
    local file="$1" edit="$2" out
    sed -E "$edit" "$file" > "$TMP/pins/$file"
    if cmp -s "$file" "$TMP/pins/$file"; then fail "'$edit' changes nothing in $file"; fi
    if out="$(check_wasm_pins "$TMP/pins" 2>&1)"; then fail "pins agree after '$edit' in $file"; fi
    case "$out" in "FAIL: "*) ;; *) fail "'$edit' in $file: $out" ;; esac
    cp "$file" "$TMP/pins/$file"
}
expect_pin_failure crates/una-sync-wasm/Cargo.toml 's/^(wasm-bindgen = "=).*"/\10.0.1"/'
for file in "${WASM_PINS[@]}"; do
    expect_pin_failure "$file" 's/(wasm-bindgen-cli --version )[0-9.]+/\10.0.1/'
    expect_pin_failure "$file" 's/wasm-bindgen-cli/another-cli/'
    expect_pin_failure "$file" 's/version_[0-9]+/version_1/'
done
expect_pin_failure .github/workflows/ci.yml 's/(wasm-bindgen-cli-)[0-9.]+/\10.0.1/'

# 14. The link checker reads what GitHub renders, and names what is broken and where.
DOCS="$TMP/docs-links"
mkdir -p "$DOCS/docs/private" "$DOCS/neo" "$DOCS/scripts"
git -C "$DOCS" init -q
printf '/docs/private\n/built.md\n' > "$DOCS/.gitignore"
echo '# Notes' > "$DOCS/docs/private/review.md"
echo '# Built' > "$DOCS/built.md"
printf '# NEO\n\n[not read](gone.md)\n' > "$DOCS/neo/README.md"
cat > "$DOCS/docs/guide.md" <<'MD'
# Guide

## Adoption & `una_core` loading (28 November)
## Twice
## Twice
### _Emphasis_ and a [link](../README.md)
### See [`una_core`](../README.md)
<a id="By-hand"></a>
```sh
# Not a heading
```
MD
cat > "$DOCS/README.md" <<'MD'
# Read me

[file](docs/guide.md), [folder](docs/), [into neo](neo/README.md#neo), [web](https://example.com/gone.md),
[here](#read-me), [root](/docs/guide.md "Titled"), [query](docs/guide.md?plain=1), [a wrapped
link](docs/guide.md#adoption--una_core-loading-28-november), [second](docs/guide.md#twice-1),
[emphasis](docs/guide.md#emphasis-and-a-link), [linked code](docs/guide.md#see-una_core), [by hand](docs/guide.md#By-hand), [by name][name].

[name]: docs/guide.md#twice

`[code](gone.md)` and `code that
wraps [too](gone.md)`

- ```md
  [fenced](gone.md)
  ```

<!-- [comment](gone.md) -->
MD
links_out() { node scripts/check-doc-links.mjs --root "$DOCS" 2>&1; }
out="$(links_out)" || fail "links that are fine: $out"
assert_eq "links that are fine" "$out" "Links in 2 Markdown files are fine (0 exceptions)."

cat > "$DOCS/docs/broken.md" <<'MD'
[file](gone.md) and [wrapped
link](guide.md#gone), [repeat](guide.md#twice-2), [in code](guide.md#not-a-heading)
[case](Guide.md) [ignored](../built.md) [outside](../../elsewhere.md)
[notes](private/review.md) [notes](https://github.com/o/r/blob/main/docs/private/review.md)

[name]: gone-too.md

- a stray ` tick, [then a link](gone.md)
- another ` tick
<img src="gone.png"> <https://github.com/o/r/blob/main/docs/private/review.md>
<!--
## Commented out
-->
[comment](#commented-out)
MD
want="docs/broken.md:1: (gone.md) no file docs/gone.md
docs/broken.md:2: (guide.md#gone) no heading #gone in docs/guide.md
docs/broken.md:2: (guide.md#twice-2) no heading #twice-2 in docs/guide.md
docs/broken.md:2: (guide.md#not-a-heading) no heading #not-a-heading in docs/guide.md
docs/broken.md:3: (Guide.md) no file docs/Guide.md
docs/broken.md:3: (../built.md) no file built.md
docs/broken.md:3: (../../elsewhere.md) no file ../elsewhere.md
docs/broken.md:4: (private/review.md) links into docs/private
docs/broken.md:4: (https://github.com/o/r/blob/main/docs/private/review.md) links into docs/private
docs/broken.md:6: (gone-too.md) no file docs/gone-too.md
docs/broken.md:8: (gone.md) no file docs/gone.md
docs/broken.md:10: (gone.png) no file docs/gone.png
docs/broken.md:10: (https://github.com/o/r/blob/main/docs/private/review.md) links into docs/private
docs/broken.md:14: (#commented-out) no heading #commented-out in docs/broken.md
14 problems with links in 3 Markdown files."
rc=0
out="$(links_out)" || rc=$?
assert_eq "broken links exit code" "$rc" "1"
assert_eq "broken links" "$out" "$want"

# An exception allows its link in its file only, and has to go when the link is mended.
printf '# Open pull request.\ndocs/broken.md gone.md\n' > "$DOCS/scripts/doc-link-exceptions.txt"
echo '[file](gone.md)' > "$DOCS/docs/broken.md"
out="$(links_out)" || fail "an excepted link: $out"
echo '[file](gone.md)' > "$DOCS/docs/other.md"
if links_out >/dev/null; then fail "an exception covers another file"; fi
rm "$DOCS/docs/other.md"
echo '[file](guide.md)' > "$DOCS/docs/broken.md"
rc=0
out="$(links_out)" || rc=$?
assert_eq "stale exception exit code" "$rc" "1"
assert_eq "stale exception" "${out%%$'\n'*}" "exception no longer needed, remove it: docs/broken.md gone.md"

# 15. The browser suite's shards: every scenario in exactly one, and the workflow's matrix is their list.
node web/scripts/e2e-shards.mjs --check
node --test web/scripts/test-e2e-shards.mjs >/dev/null || fail "web/scripts/test-e2e-shards.mjs"

# 16. The workflows: every job has a timeout, a merge's run on main is cancelled by nothing, and the gate has every lane.
node scripts/check-workflows.mjs || fail "the workflows"
WF="$TMP/workflows"
expect_workflow_failure() {
    local file="$1" edit="$2" want="$3" out
    rm -rf "$WF"
    cp -R .github/workflows "$WF"
    sed -E "$edit" ".github/workflows/$file" > "$WF/$file"
    if cmp -s ".github/workflows/$file" "$WF/$file"; then fail "'$edit' changes nothing in $file"; fi
    if out="$(node scripts/check-workflows.mjs "$WF" 2>&1)"; then fail "the workflows are fine after '$edit' in $file"; fi
    case "$out" in *"$want"*) ;; *) fail "'$edit' in $file says: $out" ;; esac
}
expect_workflow_failure ci.yml '/^    timeout-minutes: 60$/d' "ci.yml: the job image has no timeout"
expect_workflow_failure release.yml '/^    timeout-minutes:/d' "release.yml: the job changelog has no timeout"
expect_workflow_failure neo.yml 's/^  group: .*/  group: neo-${{ github.ref }}/' "neo.yml: runs on main share a concurrency group"
expect_workflow_failure ci.yml '/^      - web-e2e$/d' "ci.yml: CI Gate doesn't wait for web-e2e"
expect_workflow_failure ci.yml 's/^    if: always\(\)$/    if: success()/' "ci.yml: CI Gate doesn't always run"
expect_workflow_failure ci.yml 's/^    name: CI Gate$/    name: Gate/' "ci.yml: no job is called CI Gate"
# What the gate's step makes of the lanes' results, by the step's own script.
if command -v jq >/dev/null 2>&1; then
    node scripts/check-workflows.mjs --gate-script > "$TMP/gate.sh"
    gate() { NEEDS="$1" bash -e "$TMP/gate.sh" >/dev/null; }
    gate '{"a":{"result":"success"},"b":{"result":"skipped"}}' || fail "the gate refuses lanes that passed or were skipped"
    for result in failure cancelled ""; do
        if gate '{"a":{"result":"success"},"b":{"result":"'"$result"'"}}'; then fail "the gate passes a lane that ended '$result'"; fi
    done
fi

echo "All CI script checks passed."
