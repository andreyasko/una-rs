#!/usr/bin/env python3
"""Does in the current site what `una make kind` printed, for CI.

It takes the lines from the output itself, so steps that don't work, or that
leave something out, fail the site's build or its tests.
"""

import re
import sys
from pathlib import Path


def put(path, anchor, text):
    file = Path(path)
    was = file.read_text()
    if was.count(anchor) != 1:
        sys.exit(f"{path} has {was.count(anchor)} of {anchor!r}")
    file.write_text(was.replace(anchor, text))


def main():
    printed = Path(sys.argv[1]).read_text()
    steps = re.split(r"^  \d+\. ", printed, flags=re.M)[1:]
    crates = "".join(line.strip() + "\n" for line in steps[0].splitlines()[1:])
    put("Cargo.toml", "[workspace.dependencies]\n", "[workspace.dependencies]\n" + crates)
    dependency = re.search(r"`(.+)`", steps[1])[1]
    put("site/Cargo.toml", "\n[dependencies]\n", f"\n[dependencies]\n{dependency}\n")
    module = re.search(r"`(.+)`", steps[2])[1]
    put("site/src/modules.rs", "    modules\n}", f"    modules.push({module});\n    modules\n}}")
    budget, seed = steps[3].split("// in budgets()")[1].split("// in seed()")
    seed, exported = seed.split("// in exported()")
    guardrails = "site/tests/guardrails.rs"
    budgets = "-> Vec<Budget> {\n    vec!["
    put(guardrails, budgets, budgets + budget)
    put(guardrails, "async fn seed(app: &TestApp) {\n", "async fn seed(app: &TestApp) {" + seed)
    parts = "-> Vec<(&'static str, Exported)> {\n    vec!["
    put(guardrails, parts, parts + exported)


main()
