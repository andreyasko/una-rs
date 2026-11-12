// Run with `node --test` from api/.
import assert from "node:assert/strict";
import test from "node:test";
import { check, isoDate, newer, workspaceVersion } from "./release.mjs";

const cargo = (version) => `[workspace]\nmembers = []\n\n[workspace.package]\nversion = "${version}"\nedition = "2024"\n\n[workspace.dependencies]\nserde = { version = "1" }\n`;
const doc = (version) => ({ info: { version } });
const log = (...sections) => `# API changelog\n\n**Breaking** marks a change.\n\n${sections.join("\n\n")}\n`;
const released = "## 0.4.0 (11 November 2026)\n\n- A thing.";

test("the workspace version is read from its own table", () => {
  assert.equal(workspaceVersion(cargo("0.4.0")), "0.4.0");
  assert.equal(workspaceVersion('[package]\nversion = "9.9.9"\n'), null);
  assert.equal(workspaceVersion('[workspace.package]\nedition = "2024"\n\n[workspace.dependencies]\nversion = "1.0.0"\n'), null);
});

test("versions compare by number", () => {
  assert.ok(newer("0.10.0", "v0.9.3"));
  assert.ok(newer("1.0.0", "v0.99.99"));
  assert.ok(!newer("0.4.0", "v0.4.0"));
  assert.ok(!newer("0.3.9", "v0.4.0"));
});

test("at the last tag, with unreleased work listed: in order", () => {
  const changelog = log("## Unreleased (0.5)\n\n### 0.5a\n\n- More.", released);
  assert.deepEqual(check({ cargo: cargo("0.4.0"), doc: doc("0.4.0"), changelog, lastTag: "v0.4.0" }), []);
});

test("the document must carry the workspace version", () => {
  const [error, ...rest] = check({ cargo: cargo("0.4.0"), doc: doc("0.3.0"), changelog: log(released), lastTag: "v0.4.0" });
  assert.equal(rest.length, 0);
  assert.match(error, /info\.version 0\.3\.0, the workspace is 0\.4\.0/);
});

test("a bumped version needs its section, with a date", () => {
  const bump = (changelog) => check({ cargo: cargo("0.5.0"), doc: doc("0.5.0"), changelog, lastTag: "v0.4.0" });
  assert.match(bump(log(released))[0], /no section for 0\.5\.0/);
  assert.match(bump(log("## 0.5.0", released))[0], /no section for 0\.5\.0/);
  assert.match(bump(log("## 0.5.01 (1 December 2026)", released))[0], /no section for 0\.5\.0/);
  assert.deepEqual(bump(log("## 0.5.0 (1 December 2026)\n\n- More.", released)), []);
});

test("a bumped version leaves nothing under Unreleased", () => {
  const section = "## 0.5.0 (1 December 2026)\n\n- More.";
  const bump = (changelog) => check({ cargo: cargo("0.5.0"), doc: doc("0.5.0"), changelog, lastTag: "v0.4.0" });
  const left = bump(log("## Unreleased (0.5)\n\n### 0.5a\n\n- One.\n  Still one.\n- Two.", section, released));
  assert.equal(left.length, 1);
  assert.match(left[0], /2 entries under "## Unreleased"/);
  assert.deepEqual(bump(log("## Unreleased\n\nNothing yet.", section, released)), []);
});

test("a pushed tag must be the workspace version", () => {
  const changelog = log(released);
  const at = (tag) => check({ cargo: cargo("0.4.0"), doc: doc("0.4.0"), changelog, lastTag: "v0.4.0", tag });
  assert.deepEqual(at("v0.4.0"), []);
  assert.match(at("v0.5.0")[0], /the tag is v0\.5\.0, the workspace is 0\.4\.0/);
  assert.match(at("0.4.0")[0], /must be v0\.4\.0/);
});

/** A document with `GET /old`, deprecated by `mark` when one is given. */
const deprecating = (version, mark, { path = "/old", prefix = "/api/v1" } = {}) => ({
  info: { version },
  ...(prefix ? { servers: [{ url: prefix }] } : {}),
  paths: { [path]: { get: { operationId: "old", ...(mark ? { deprecated: true, "x-una-deprecation": mark } : {}), responses: {} } } },
});
const mark = (deprecated, sunset) => ({ deprecated, sunset, link: "https://example.org/docs/api-changelog#old" });

test("a heading's date is read as written", () => {
  assert.equal(isoDate("1", "December", "2026"), "2026-12-01");
  assert.equal(isoDate("11", "november", "2026"), "2026-11-11");
  assert.equal(isoDate("1", "Decembre", "2026"), null);
  assert.equal(isoDate("0", "May", "2026"), null);
});

test("a new deprecation is dated from the release that carries it", () => {
  const changelog = log("## 0.5.0 (1 December 2026)\n\n- `GET /old` is deprecated.", released);
  const bump = (deprecated, baseDoc = deprecating("0.4.0", null)) =>
    check({ cargo: cargo("0.5.0"), doc: deprecating("0.5.0", mark(deprecated, "2027-06-01")), changelog, lastTag: "v0.4.0", baseDoc });
  // Six months before its own sunset, and already half spent.
  const [error, ...rest] = bump("2026-09-01");
  assert.equal(rest.length, 0);
  assert.match(error, /GET \/api\/v1\/old says deprecated 2026-09-01, but 0\.5\.0 is the release that deprecates it \(2026-12-01\)/);
  assert.deepEqual(bump("2026-12-01"), []);
  assert.deepEqual(bump("2026-12-15"), []);
  // With no release before, every marker is new.
  assert.equal(bump("2026-11-30", null).length, 1);
  // A route the last release didn't have at all is new too.
  assert.equal(bump("2026-11-30", { info: { version: "0.4.0" }, paths: {} }).length, 1);
});

test("before the version is raised, a new deprecation can't predate the last release", () => {
  const changelog = log("## Unreleased (0.5)\n\n- `GET /old` is deprecated.", released);
  const between = (deprecated) =>
    check({ cargo: cargo("0.4.0"), doc: deprecating("0.4.0", mark(deprecated, "2027-06-01")), changelog, lastTag: "v0.4.0", baseDoc: deprecating("0.4.0", null) });
  assert.match(between("2026-05-01")[0], /says deprecated 2026-05-01, before 0\.4\.0 was released \(2026-11-11\)/);
  assert.deepEqual(between("2026-11-13"), []);
});

test("a released deprecation keeps its date, and its sunset doesn't come forward", () => {
  const changelog = log("## 0.6.0 (1 March 2027)\n\n- More.", "## 0.5.0 (1 December 2026)\n\n- `GET /old` is deprecated.", released);
  // 0.5 wrote the prefix into its paths; the operation is the same one.
  const shipped = deprecating("0.5.0", mark("2026-12-01", "2027-06-01"), { path: "/api/v1/old", prefix: null });
  const next = (deprecated, sunset) =>
    check({ cargo: cargo("0.6.0"), doc: deprecating("0.6.0", mark(deprecated, sunset)), changelog, lastTag: "v0.5.0", baseDoc: shipped });
  // Unchanged, though it is before 0.6.0's date: it isn't new.
  assert.deepEqual(next("2026-12-01", "2027-06-01"), []);
  assert.deepEqual(next("2026-12-01", "2027-09-01"), []);
  const [sooner, ...rest] = next("2026-12-01", "2027-04-01");
  assert.equal(rest.length, 0);
  assert.match(sooner, /released with sunset 2027-06-01, now 2027-04-01/);
  assert.match(next("2026-10-01", "2027-06-01")[0], /released as deprecated 2026-12-01, now 2026-10-01/);
  assert.match(next("2027-03-01", "2027-06-01")[0], /released as deprecated 2026-12-01, now 2027-03-01/);
});

test("a new deprecation needs a heading date that can be read", () => {
  const changelog = log("## 0.5.0 (1 Decembre 2026)\n\n- More.", released);
  const args = { cargo: cargo("0.5.0"), changelog, lastTag: "v0.4.0" };
  assert.match(check({ ...args, doc: deprecating("0.5.0", mark("2026-12-01", "2027-06-01")) })[0], /can't be read/);
  assert.deepEqual(check({ ...args, doc: deprecating("0.5.0", null) }), []);
});
