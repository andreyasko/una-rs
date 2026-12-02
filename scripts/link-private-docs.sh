#!/bin/sh
# Links docs/private to the maintainers' notes, which live outside the
# repository (the development plan and its scorecard, the marketing plan).
# They are at $UNA_PRIVATE_DOCS, or else in una-rs-private beside the main
# checkout. Run it in the main checkout and in each worktree. A clone without
# the notes gets no link and loses nothing it can build or test.
set -eu
root=$(git rev-parse --show-toplevel)
main=$(cd "$(git rev-parse --git-common-dir)/.." && pwd)
notes=${UNA_PRIVATE_DOCS:-"$(dirname "$main")/una-rs-private"}
if [ ! -d "$notes" ]; then
    echo "No private notes at $notes; nothing linked." >&2
    exit 0
fi
ln -sfn "$notes" "$root/docs/private"
echo "docs/private -> $notes"
