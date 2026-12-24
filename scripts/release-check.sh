#!/usr/bin/env bash
# The decisions .github/workflows/release.yml makes about a tag, kept here so
# scripts/test-ci-scripts.sh can try them.
#
#   scripts/release-check.sh version
#       The workspace's version, from Cargo.toml.
#   git tag --list | scripts/release-check.sh tags vX.Y.Z
#       The image tags of that release, a line each: X.Y.Z, and `latest` when no
#       released version is newer. Fails for a tag that isn't vX.Y.Z.
#   gh run list --json event,status,conclusion ... | scripts/release-check.sh ci-passed
#       Fails unless a run of every lane passed: one of a push to main, or one
#       started by hand. A pull request's run skips lanes, so it doesn't count.
set -euo pipefail

usage() {
    sed -n '2,14s/^# \{0,1\}//p' "$0" >&2
    exit 2
}

RELEASE='^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$'

case "${1:-}" in
    version)
        version="$(sed -n '/^\[workspace\.package\]$/,/^\[/s/^version = "\(.*\)"$/\1/p' "$(dirname "$0")/../Cargo.toml")"
        [ -n "$version" ] || { echo "Cargo.toml has no version under [workspace.package]" >&2; exit 1; }
        echo "$version"
        ;;
    tags)
        tag="${2:?usage: $0 tags vX.Y.Z}"
        [[ "$tag" =~ $RELEASE ]] || { echo "$tag isn't a release: vX.Y.Z" >&2; exit 1; }
        newest="$({ cat; echo "$tag"; } | grep -E "$RELEASE" | sort -V | tail -n 1)"
        echo "${tag#v}"
        if [ "$tag" = "$newest" ]; then echo latest; fi
        ;;
    ci-passed)
        jq -e 'any(.[]; (.event == "push" or .event == "workflow_dispatch") and .status == "completed" and .conclusion == "success")' >/dev/null \
            || { echo "CI hasn't passed on this commit with every lane. If it is still running, re-run this when it is done; if its run was cancelled, start CI by hand on the tag." >&2; exit 1; }
        ;;
    *) usage ;;
esac
