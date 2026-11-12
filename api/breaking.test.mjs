// Run with `node --test` from api/. Each case is the smallest pair of
// documents that shows one rule of breaking.mjs, in the styles openapi.json
// has been written in.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { allowances, findings } from "./breaking.mjs";

const json = (schema) => ({ content: { "application/json": { schema } } });
const ref = (name) => ({ $ref: `#/components/schemas/${name}` });

/** A document with one route, `POST /things/{id}`, around the given schemas. */
function doc(schemas, { body = ref("Input"), answer = ref("Thing"), op = {}, top = {}, path = "/things/{id}" } = {}) {
  return {
    openapi: "3.1.0",
    info: { version: "1.0.0" },
    servers: [{ url: "/api/v1" }],
    paths: {
      [path]: {
        post: {
          operationId: "changeThing",
          parameters: [{ name: "id", in: "path", required: true, schema: { type: "string" } }],
          requestBody: { required: true, ...json(body) },
          responses: { 200: json(answer) },
          ...op,
        },
      },
    },
    components: { schemas },
    ...top,
  };
}

const thing = (properties, required = Object.keys(properties)) => ({ type: "object", required, properties });
const input = thing({ title: { type: "string" } });
const ids = (base, head) => findings(base, head).map((f) => `${f.id} ${f.dir} ${f.label}`);

test("a document doesn't break itself", () => {
  const real = JSON.parse(readFileSync(new URL("../openapi.json", import.meta.url), "utf8"));
  assert.deepEqual(findings(real, real), []);
});

test("a removed route, and what allows it", () => {
  const base = doc({ Input: input, Thing: thing({ id: { type: "string" } }) });
  const head = { ...base, paths: {} };
  const [found, ...rest] = findings(base, head);
  assert.equal(rest.length, 0);
  assert.equal(found.id, "operation-removed");
  assert.equal(found.label, "POST /api/v1/things/{id}");

  const log = (bullet) => allowances(`# Log\n\n## Unreleased\n\n${bullet}\n\n## 1.0.0 (1 January 2026)\n`, "1.0.0");
  const allowed = (bullet) => found.tokens.some((t) => log(bullet).has(t));
  assert.ok(allowed("- **Breaking.** The route is removed. Allows: `POST /things/{id}`."));
  assert.ok(allowed("- **Breaking.** Removed. Allows: `POST /api/v1/things/{thing_id}`."));
  assert.ok(allowed("- **Breaking for apps.** Gone. Allows:\n  `changeThing`."));
  assert.ok(!allowed("- The route is removed. Allows: `POST /things/{id}`."));
  assert.ok(!allowed("- **Breaking.** Removed. Allows: `GET /things/{id}`."));
  assert.ok(!allowed("**Breaking** marks. Allows: `POST /things/{id}`."));
});

test("a Breaking bullet's prose allows nothing; only what follows Allows: does", () => {
  const log = (bullet) => allowances(`## Unreleased\n\n${bullet}\n\n## 1.0.0 (1 January 2026)\n`, "1.0.0");
  // The 0.5c entry's shape: schemas named in passing.
  const prose = "- **Breaking for generated clients.** Unions are `oneOf` of named members: `Target` (`route`, `url`),\n  `Notification`. `Notification.data` was untyped. `GET /me` sends `csrf_token`.";
  assert.deepEqual([...log(prose)], []);
  assert.deepEqual([...log(`${prose} Allows: \`Target.url\`.`)], ["Target.url"]);
  // Not the word inside another, and nothing before it.
  assert.deepEqual([...log("- **Breaking.** `A` disallows: `B`.")], []);
  assert.deepEqual([...log("- **Breaking.** `A` went.\n  Allows: `A.x`,\n  `GET /a/{id}`.")].sort(), ["A.x", "op:GET /a/{}"]);

  // So a removal inside a schema the prose mentions is still a finding.
  const base = doc({ Input: input, Thing: thing({ id: { type: "string" }, read: { type: "boolean" } }) });
  const head = doc({ Input: input, Thing: thing({ id: { type: "string" } }) });
  const [found] = findings(base, head);
  assert.equal(`${found.id} ${found.label}`, "field-removed Thing.read");
  const covered = (bullet) => found.tokens.some((t) => log(bullet).has(t));
  assert.ok(!covered("- **Breaking for generated clients.** `Thing` is written another way."));
  assert.ok(covered("- **Breaking.** `Thing` no longer says whether it was read. Allows: `Thing.read`."));
});

test("allowances are read above the base version's heading only", () => {
  const log =
    "## Unreleased\n\n- **Breaking.** Went. Allows: `A.x`.\n- Grew. Allows: `B`.\n\n## 1.1.0 (2 May 2026)\n\n- **Breaking.** Went. Allows: `C.y`\n  and `D`.\n\n## 1.0.0 (1 January 2026)\n\n- **Breaking.** Went. Allows: `E`.\n";
  assert.deepEqual([...allowances(log, "1.0.0")].sort(), ["A.x", "C.y", "D"]);
  assert.deepEqual([...allowances(log, "1.1.0")], ["A.x"]);
  assert.equal(allowances(log, "0.9.0"), null);
  // "1.0" is not the heading of 1.0.0.
  assert.equal(allowances(log, "1.0"), null);
});

test("the prefix moving into servers and a renamed path parameter are not removals", () => {
  const schemas = { Input: input, Thing: thing({ id: { type: "string" } }) };
  const base = doc(schemas, { path: "/api/v1/things/{id}", top: { servers: undefined } });
  const head = doc(schemas, { path: "/things/{thing_id}" });
  head.paths["/things/{thing_id}"].post.parameters[0].name = "thing_id";
  assert.deepEqual(ids(base, head), []);
});

test("a route under another version prefix is another route", () => {
  const schemas = { Input: input, Thing: thing({ id: { type: "string" } }) };
  const base = doc(schemas);
  const moved = doc(schemas, { top: { servers: [{ url: "/api/v2" }] } });
  const [found, ...rest] = findings(base, moved);
  assert.equal(rest.length, 0);
  assert.equal(`${found.id} ${found.label}`, "operation-removed POST /api/v1/things/{id}");
  // The changelog still names it without the prefix.
  assert.deepEqual(found.tokens, ["op:POST /things/{}", "changeThing"]);
  // Written into the paths, as 0.4 did, it is the same move.
  assert.deepEqual(ids(doc(schemas, { path: "/api/v1/things/{id}", top: { servers: undefined } }), doc(schemas, { path: "/api/v2/things/{id}", top: { servers: undefined } })), [
    "operation-removed request POST /api/v1/things/{id}",
  ]);

  // The whole document: every route is reported, not none.
  const real = JSON.parse(readFileSync(new URL("../openapi.json", import.meta.url), "utf8"));
  const v2 = { ...real, servers: [{ url: "/api/v2" }] };
  const gone = findings(real, v2).filter((f) => f.id === "operation-removed");
  const routes = Object.values(real.paths).flatMap((item) => Object.keys(item).filter((m) => ["get", "put", "post", "delete", "patch"].includes(m)));
  assert.ok(routes.length > 0);
  assert.equal(gone.length, routes.length);
});

test("answers: a field removed, left out or made nullable", () => {
  const base = doc({
    Input: input,
    Thing: thing({ id: { type: "string" }, title: { type: "string" }, cover: { type: "string" }, note: { type: "string" } }, ["id", "title", "cover"]),
  });
  const head = doc({
    Input: input,
    Thing: thing(
      { id: { type: ["string", "null"] }, title: { type: "string" }, note: { type: ["string", "null"] }, added: { type: "integer" } },
      ["id", "note", "added"],
    ),
  });
  assert.deepEqual(ids(base, head).sort(), [
    "field-nullable response Thing.id",
    "field-optional response Thing.title",
    "field-removed response Thing.cover",
  ]);
  const removed = findings(base, head).find((f) => f.id === "field-removed");
  assert.deepEqual(removed.tokens, ["Thing.cover", "Thing"]);
});

test("answers: every nullable style reads the same", () => {
  const styles = [
    { type: ["string", "null"] },
    { oneOf: [{ type: "string" }, { type: "null" }] },
    { oneOf: [ref("Text"), { type: "null" }] },
  ];
  for (const before of styles) {
    for (const after of styles) {
      const base = doc({ Input: input, Text: { type: "string" }, Thing: thing({ note: before }) });
      const head = doc({ Input: input, Text: { type: "string" }, Thing: thing({ note: after }) });
      assert.deepEqual(ids(base, head), []);
    }
  }
});

test("answers: a retyped field, and a type lost", () => {
  const base = doc({ Input: input, Thing: thing({ count: { type: "integer" }, data: { type: "object" }, open: {} }) });
  const head = doc({ Input: input, Thing: thing({ count: { type: "string" }, data: {}, open: { type: "object" } }) });
  assert.deepEqual(ids(base, head).sort(), ["retyped response Thing.count", "retyped response Thing.data"]);
});

test("requests: a new required field, a removed one, a narrowed one", () => {
  const base = doc({
    Input: thing({ title: { type: "string" }, old: { type: "string" }, size: { type: "integer" }, note: { type: ["string", "null"] }, kind: { type: "string" } }, ["title"]),
    Thing: thing({}),
  });
  const head = doc({
    Input: thing(
      { title: { type: "string" }, size: { type: "number" }, note: { type: "string" }, kind: { type: "string", enum: ["a", "b"] }, must: { type: "string" }, may: { type: "string" } },
      ["title", "size", "must"],
    ),
    Thing: thing({}),
  });
  assert.deepEqual(ids(base, head).sort(), [
    "enum-added request Input.kind",
    "field-not-nullable request Input.note",
    "field-removed request Input.old",
    "field-required request Input.must",
    "field-required request Input.size",
  ]);
});

test("requests: a wider type is fine, a narrower one isn't", () => {
  const wide = { type: ["string", "integer"] };
  const narrow = { type: "string" };
  const pair = (before, after) => ids(doc({ Input: thing({ v: before }), Thing: thing({}) }), doc({ Input: thing({ v: after }), Thing: thing({}) }));
  assert.deepEqual(pair(narrow, wide), []);
  assert.deepEqual(pair(wide, narrow), ["retyped request Input.v"]);
  assert.deepEqual(pair({}, narrow), ["retyped request Input.v"]);
  assert.deepEqual(pair(narrow, {}), []);
});

test("one schema is judged once in each direction", () => {
  const before = thing({ a: { type: "string" }, b: { type: "string" } }, ["a"]);
  const after = thing({ a: { type: "string" } }, []);
  const base = doc({ Thing: before }, { body: ref("Thing") });
  const head = doc({ Thing: after }, { body: ref("Thing") });
  assert.deepEqual(ids(base, head).sort(), [
    "field-optional response Thing.a",
    "field-removed request Thing.b",
    "field-removed response Thing.b",
  ]);
});

test("enums: a value removed is a finding, a value added or an opened enum is not", () => {
  const kinds = (values) => ({ type: "string", enum: values });
  const pair = (before, after) =>
    findings(doc({ Input: input, Kind: before, Thing: thing({ kind: ref("Kind") }) }), doc({ Input: input, Kind: after, Thing: thing({ kind: ref("Kind") }) }));
  const [gone, ...rest] = pair(kinds(["a", "b"]), kinds(["a", "c"]));
  assert.equal(rest.length, 0);
  assert.equal(`${gone.id} ${gone.label}`, "enum-removed Kind=b");
  assert.deepEqual(gone.tokens, ["Kind.b", "Kind"]);
  assert.deepEqual(pair(kinds(["a"]), kinds(["a", "b"])), []);

  const open = (name) => ({ anyOf: [ref(name), { type: "string" }] });
  const closed = doc({ Input: input, Kind: kinds(["a", "b"]), Thing: thing({ kind: ref("Kind") }) });
  const opened = doc({ Input: input, Kind: kinds(["a", "b"]), Thing: thing({ kind: open("Kind") }) });
  assert.deepEqual(ids(closed, opened), []);
  const shrunk = doc({ Input: input, Kind: kinds(["a"]), Thing: thing({ kind: open("Kind") }) });
  assert.deepEqual(ids(closed, shrunk), ["enum-removed response Kind=b"]);
});

test("requests: an open enum that is closed takes less; one that stays open doesn't", () => {
  const kinds = (values) => ({ type: "string", enum: values });
  const open = (name) => ({ anyOf: [ref(name), { type: "string" }] });
  const taken = (kind, values = ["a", "b"]) => doc({ Kind: kinds(values), Input: thing({ kind }), Thing: thing({}) });
  assert.deepEqual(ids(taken(open("Kind")), taken(ref("Kind"))), ["enum-added request Input.kind"]);
  // The same tightening from a bare string, which was always reported.
  assert.deepEqual(ids(taken({ type: "string" }), taken(ref("Kind"))), ["enum-added request Input.kind"]);
  assert.deepEqual(ids(taken(ref("Kind")), taken(open("Kind"))), []);
  assert.deepEqual(ids(taken(open("Kind")), taken(open("Kind"))), []);
  // Open on both sides, a value it no longer names is still taken.
  assert.deepEqual(ids(taken(open("Kind")), taken(open("Kind"), ["a"])), []);
  assert.deepEqual(ids(taken(ref("Kind")), taken(open("Kind"), ["a"])), []);
  // Closed on both sides, it isn't.
  assert.deepEqual(ids(taken(ref("Kind")), taken(ref("Kind"), ["a"])), ["enum-removed request Kind=b"]);

  // Found although another field already had `Kind` judged, unchanged.
  const two = (kind) => doc({ Kind: kinds(["a", "b"]), Input: thing({ first: ref("Kind"), kind }), Thing: thing({}) });
  assert.deepEqual(ids(two(open("Kind")), two(ref("Kind"))), ["enum-added request Input.kind"]);
});

test("requests: a lenient body made strict", () => {
  const body = (properties, extra) => ({ ...thing(properties, []), ...extra });
  const strict = { additionalProperties: false };
  const pair = (before, after) => ids(doc({ Input: before, Thing: thing({}) }), doc({ Input: after, Thing: thing({}) }));
  const title = { title: { type: "string" } };
  assert.deepEqual(pair(body(title), body(title, strict)), ["body-strict request Input"]);
  assert.deepEqual(pair(body(title, { additionalProperties: true }), body(title, strict)), ["body-strict request Input"]);
  // Strict already: a new optional field is additive, and so is relaxing.
  assert.deepEqual(pair(body(title, strict), body({ ...title, note: { type: "string" } }, strict)), []);
  assert.deepEqual(pair(body(title, strict), body(title)), []);
  // A nested object of the body counts as well.
  const nested = (extra) => body({ frame: { type: "object", properties: { w: { type: "integer" } }, ...extra } });
  assert.deepEqual(pair(nested({}), nested(strict)), ["body-strict request Input.frame"]);
  // An answer that says it sends nothing else takes nothing from a reader.
  const answer = (extra) => doc({ Input: input, Thing: { ...thing({ id: { type: "string" } }), ...extra } });
  assert.deepEqual(ids(answer({}), answer(strict)), []);

  const [found] = findings(doc({ Input: body(title), Thing: thing({}) }), doc({ Input: body(title, strict), Thing: thing({}) }));
  assert.deepEqual(found.tokens, ["Input", "op:POST /things/{}", "changeThing"]);
});

test("arrays and maps: the item type lost in an answer, or gained in a request", () => {
  const list = { type: "array", items: { type: "string" } };
  const map = { type: "object", additionalProperties: { type: "string" } };
  const answers = (m) => doc({ Input: input, Thing: thing({ m }) });
  assert.deepEqual(ids(answers(list), answers({ type: "array" })), ["retyped response Thing.m[]"]);
  assert.deepEqual(ids(answers(map), answers({ type: "object" })), ["retyped response Thing.m.*"]);
  assert.deepEqual(ids(answers(map), answers({ type: "object", additionalProperties: true })), ["retyped response Thing.m.*"]);
  assert.deepEqual(ids(answers(map), answers({ type: "object", additionalProperties: false })), ["field-removed response Thing.m.*"]);
  // Gaining one tells a reader more.
  assert.deepEqual(ids(answers({ type: "array" }), answers(list)), []);
  assert.deepEqual(ids(answers({ type: "object" }), answers(map)), []);
  // And a changed one is still compared.
  assert.deepEqual(ids(answers(list), answers({ type: "array", items: { type: "integer" } })), ["retyped response Thing.m[]"]);

  const takes = (m) => doc({ Input: thing({ m }, []), Thing: thing({}) });
  assert.deepEqual(ids(takes({ type: "array" }), takes(list)), ["retyped request Input.m[]"]);
  assert.deepEqual(ids(takes({ type: "object" }), takes(map)), ["retyped request Input.m.*"]);
  assert.deepEqual(ids(takes(list), takes({ type: "array" })), []);
  assert.deepEqual(ids(takes(map), takes({ type: "object" })), []);
  assert.deepEqual(ids(takes(map), takes({ type: "object", additionalProperties: false })), ["body-strict request Input.m"]);
});

test("unions: inline members and named members with a mapping are the same union", () => {
  const member = (tag, field) => thing({ type: { type: "string", enum: [tag] }, [field]: { type: "string" } });
  const inline = { oneOf: [member("route", "path"), member("url", "href")] };
  const named = {
    oneOf: [ref("TargetRoute"), ref("TargetUrl")],
    discriminator: { propertyName: "type", mapping: { route: "#/components/schemas/TargetRoute", url: "#/components/schemas/TargetUrl" } },
  };
  const base = doc({ Input: input, Target: inline, Thing: thing({ target: ref("Target") }) });
  const head = doc({ Input: input, Target: named, TargetRoute: member("route", "path"), TargetUrl: member("url", "href"), Thing: thing({ target: ref("Target") }) });
  assert.deepEqual(ids(base, head), []);
  assert.deepEqual(ids(head, base), []);

  const less = structuredClone(head);
  less.components.schemas.Target.oneOf.pop();
  delete less.components.schemas.Target.discriminator.mapping.url;
  const [gone, ...rest] = findings(base, less);
  assert.equal(rest.length, 0);
  assert.equal(`${gone.id} ${gone.label}`, "member-removed Target|url");
  assert.deepEqual(gone.tokens, ["Target.url", "Target"]);

  const thinner = structuredClone(head);
  delete thinner.components.schemas.TargetUrl.properties.href;
  thinner.components.schemas.TargetUrl.required = ["type"];
  assert.deepEqual(ids(base, thinner), ["field-removed response TargetUrl.href"]);
});

test("an object that became a union keeps what every member has", () => {
  const before = thing({ kind: { type: "string" }, at: { type: "string" }, data: {} });
  const member = (kind, data, extra = {}) => thing({ kind: { type: "string", enum: [kind] }, at: { type: "string" }, data, ...extra });
  const union = (names) => ({
    oneOf: names.map(ref),
    discriminator: { propertyName: "kind", mapping: Object.fromEntries(names.map((n) => [n.toLowerCase(), `#/components/schemas/${n}`])) },
  });
  const base = doc({ Input: input, Thing: before });
  const head = doc({ Input: input, Thing: union(["A", "B"]), A: member("a", { type: "object" }), B: member("b", { type: "null" }) });
  assert.deepEqual(ids(base, head), []);

  const lost = structuredClone(head);
  delete lost.components.schemas.B.properties.at;
  lost.components.schemas.B.required = ["kind", "data"];
  assert.deepEqual(ids(base, lost), ["field-removed response Thing.at"]);
});

test("parameters, bodies, statuses and guests", () => {
  const schemas = { Input: input, Thing: thing({}) };
  const q = (name, required) => ({ name, in: "query", required, schema: { type: "string" } });
  const id = { name: "id", in: "path", required: true, schema: { type: "string" } };
  const base = doc(schemas, { op: { parameters: [id, q("old", false), q("soft", false)], security: [{}, { session: [] }] } });
  const head = doc(schemas, {
    op: { parameters: [id, q("soft", true), q("new", true), q("fine", false)], security: [{ session: [] }], responses: { 201: json(ref("Thing")) } },
  });
  assert.deepEqual(ids(base, head).sort(), [
    "guests-refused request POST /api/v1/things/{id}",
    "parameter-removed request POST /api/v1/things/{id} query `old`",
    "parameter-required request POST /api/v1/things/{id} query `new`",
    "parameter-required request POST /api/v1/things/{id} query `soft`",
    "status-removed response POST /api/v1/things/{id} 200",
  ]);

  const noBody = doc(schemas, { op: { requestBody: undefined } });
  assert.deepEqual(ids(noBody, doc(schemas)), ["body-required request POST /api/v1/things/{id} body"]);
  // 0.4 stated no security; that says nothing about guests.
  assert.deepEqual(ids(doc(schemas), doc(schemas, { op: { security: [{ session: [] }] } })), []);
});

test("an inline schema is allowed by its route", () => {
  const base = doc({ Thing: thing({}) }, { body: thing({ a: { type: "string" } }, []) });
  const head = doc({ Thing: thing({}) }, { body: thing({}, []) });
  const [found] = findings(base, head);
  assert.equal(`${found.id} ${found.label}`, "field-removed POST /api/v1/things/{id} body.a");
  assert.deepEqual(found.tokens, ["op:POST /things/{}", "changeThing"]);
});

test("the problem document is compared", () => {
  const problem = (properties) => thing(properties);
  const base = doc({ Input: input, Thing: thing({}), Problem: problem({ code: { type: "string" }, status: { type: "integer" } }) });
  const head = doc({ Input: input, Thing: thing({}), Problem: problem({ code: { type: "string", enum: ["a"] } }) });
  assert.deepEqual(ids(base, head), ["field-removed response Problem.status"]);
});
