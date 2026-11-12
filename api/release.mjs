#!/usr/bin/env node
// Fails when the workspace version, openapi.json and docs/api-changelog.md
// disagree about the release, so that a version can't be bumped or tagged
// without its changelog section.
//
//   node release.mjs [--tag vX.Y.Z]
//
// - `info.version` in openapi.json is the workspace version in Cargo.toml.
// - The changelog has a heading "## X.Y.Z (D Month YYYY)" for it.
// - Once the version is ahead of the last v* tag, "## Unreleased" holds no
//   entries: they belong under the new version's heading.
// - With --tag (a tag push), the tag is "v" plus the workspace version.
// - An operation's `x-una-deprecation` that the last release didn't have
//   is dated no earlier than the heading's date, and one it had keeps its
//   `deprecated` date and doesn't bring its `sunset` forward. The six
//   months of notice (docs/api-versioning.md) count from a release; the
//   guardrail in bin/una/tests/guardrails.rs measures them between the
//   marker's own dates, so the first of those must not be in the past.
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { fileURLToPath, pathToFileURL } from "node:url";
import { operations } from "./breaking.mjs";

const MARK = "x-una-deprecation";
const MONTHS = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];

/** "D Month YYYY" as `YYYY-MM-DD`, or null when it isn't a date. */
export function isoDate(day, month, year) {
  const m = MONTHS.indexOf(month.toLowerCase());
  const d = Number(day);
  if (m < 0 || d < 1 || d > 31) return null;
  return `${year}-${String(m + 1).padStart(2, "0")}-${String(d).padStart(2, "0")}`;
}

/** The deprecation markers of a document, by operation. */
function deprecations(doc) {
  const out = new Map();
  for (const [key, { op, label }] of operations(doc)) {
    const mark = op[MARK];
    if (mark && typeof mark === "object") out.set(key, { mark, label });
  }
  return out;
}

/** The `version` of `[workspace.package]`, or null. */
export function workspaceVersion(cargo) {
  const lines = cargo.split("\n");
  const start = lines.findIndex((line) => line.trim() === "[workspace.package]");
  if (start < 0) return null;
  for (const line of lines.slice(start + 1)) {
    if (line.startsWith("[")) break;
    const m = /^version\s*=\s*"([^"]+)"/.exec(line);
    if (m) return m[1];
  }
  return null;
}

/** Whether semver `a` is after `b`, by the three numbers only. */
export function newer(a, b) {
  const parts = (v) => v.replace(/^v/, "").split(/[-+]/)[0].split(".").map(Number);
  const [x, y] = [parts(a), parts(b)];
  for (let i = 0; i < 3; i += 1) {
    if ((x[i] ?? 0) !== (y[i] ?? 0)) return (x[i] ?? 0) > (y[i] ?? 0);
  }
  return false;
}

/**
 * What is wrong, as a list of sentences; empty when the release is in
 * order. `lastTag` is the newest v* tag or null when there is none, and
 * `tag` the tag being pushed, if this is a tag push. `baseDoc` is
 * openapi.json at the release before, or null when there is none: a
 * deprecation it doesn't have is new.
 */
export function check({ cargo, doc, changelog, lastTag = null, tag = null, baseDoc = null }) {
  const version = workspaceVersion(cargo);
  if (!version) return ["Cargo.toml has no version under [workspace.package]"];
  const errors = [];
  if (doc.info?.version !== version) {
    errors.push(`openapi.json says info.version ${doc.info?.version}, the workspace is ${version}: regenerate it (cargo run -p una -- openapi --out openapi.json)`);
  }

  const lines = changelog.split("\n");
  const escaped = version.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const heading = new RegExp(`^## ${escaped} \\((\\d{1,2}) (\\w+) (\\d{4})\\)$`);
  const dated = lines.map((line) => heading.exec(line)).find(Boolean);
  if (!dated) {
    errors.push(`docs/api-changelog.md has no section for ${version}: add "## ${version} (D Month YYYY)"`);
  }
  const released = dated ? isoDate(dated[1], dated[2], dated[3]) : null;

  // ISO dates compare as strings. Without a heading there is nothing to
  // measure a new marker from, and that is already an error above.
  const shipped = baseDoc ? deprecations(baseDoc) : new Map();
  // Until the version is raised, the release that will carry a new marker
  // has no date yet; it can't be before the last one's.
  const pending = lastTag !== null && !newer(version, lastTag) && tag === null;
  for (const [key, { mark, label }] of deprecations(doc)) {
    if (typeof mark.deprecated !== "string" || typeof mark.sunset !== "string") continue;
    const before = shipped.get(key)?.mark;
    if (before) {
      if (before.deprecated !== mark.deprecated) {
        errors.push(`${label}: released as deprecated ${before.deprecated}, now ${mark.deprecated}: the date a release announced doesn't move`);
      }
      if (typeof before.sunset === "string" && mark.sunset < before.sunset) {
        errors.push(`${label}: released with sunset ${before.sunset}, now ${mark.sunset}: a sunset may move later, not earlier`);
      }
    } else if (dated && !released) {
      errors.push(`${label} is newly deprecated, and the date of "## ${version} (${dated[1]} ${dated[2]} ${dated[3]})" can't be read to check its notice against`);
    } else if (released && mark.deprecated < released) {
      errors.push(
        pending
          ? `${label} says deprecated ${mark.deprecated}, before ${version} was released (${released}), which doesn't have it: the notice counts from the release that deprecates`
          : `${label} says deprecated ${mark.deprecated}, but ${version} is the release that deprecates it (${released}): the notice counts from the release`,
      );
    }
  }

  if (lastTag && newer(version, lastTag)) {
    const start = lines.findIndex((line) => /^## Unreleased\b/.test(line));
    if (start >= 0) {
      const rest = lines.slice(start + 1);
      const end = rest.findIndex((line) => line.startsWith("## "));
      const entries = rest.slice(0, end < 0 ? rest.length : end).filter((line) => line.startsWith("- ")).length;
      if (entries > 0) {
        errors.push(
          `docs/api-changelog.md still has ${entries} entr${entries === 1 ? "y" : "ies"} under "## Unreleased" and the workspace is at ${version}, after ${lastTag}: move them under "## ${version} (D Month YYYY)"`,
        );
      }
    }
  }

  if (tag !== null && tag !== `v${version}`) {
    errors.push(`the tag is ${tag}, the workspace is ${version}: the tag must be v${version}`);
  }
  return errors;
}

function main() {
  const here = new URL(".", import.meta.url);
  const args = process.argv.slice(2);
  let tag = null;
  if (args.length === 2 && args[0] === "--tag") [, tag] = args;
  else if (args.length !== 0) {
    console.error("usage: node release.mjs [--tag vX.Y.Z]");
    process.exit(1);
  }

  let lastTag = null;
  try {
    // On a tag push the tag itself is the newest; the rule about
    // "Unreleased" is about the one before, which the pull request that
    // bumped the version was already held to.
    lastTag = execFileSync("git", ["describe", "--tags", "--abbrev=0", "--match", "v[0-9]*"], {
      cwd: fileURLToPath(here),
      encoding: "utf8",
      stdio: ["ignore", "pipe", "pipe"],
    }).trim();
  } catch {
    console.error("no v* tag: fetch tags (fetch-depth: 0)");
    process.exit(1);
  }

  // The release before: on a tag push that is the tag under this one, so
  // that what this release deprecates is held to this release's date.
  const git = (...argv) => execFileSync("git", argv, { cwd: fileURLToPath(here), encoding: "utf8", maxBuffer: 1 << 28, stdio: ["ignore", "pipe", "pipe"] });
  let baseTag = lastTag;
  if (tag !== null) {
    try {
      baseTag = git("describe", "--tags", "--abbrev=0", "--match", "v[0-9]*", "HEAD^").trim();
    } catch {
      // The first release has none before it.
      baseTag = null;
    }
  }
  let baseDoc = null;
  if (baseTag) {
    try {
      baseDoc = JSON.parse(git("show", `${baseTag}:openapi.json`));
    } catch {
      console.error(`can't read openapi.json at ${baseTag}`);
      process.exit(1);
    }
  }

  const read = (path) => readFileSync(new URL(path, here), "utf8");
  const errors = check({
    cargo: read("../Cargo.toml"),
    doc: JSON.parse(read("../openapi.json")),
    changelog: read("../docs/api-changelog.md"),
    lastTag,
    tag,
    baseDoc,
  });
  if (errors.length === 0) {
    console.log(`release ${workspaceVersion(read("../Cargo.toml"))}: versions and changelog agree (last tag ${lastTag})`);
    return;
  }
  for (const error of errors) console.error(error);
  process.exit(1);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) main();
