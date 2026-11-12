#!/usr/bin/env node
// Fails when openapi.json breaks a client of the last tagged release and
// docs/api-changelog.md doesn't say so.
//
//   node breaking.mjs [--base <file|git-ref>] [--head <file>] [--changelog <file>]
//
// The base is openapi.json at the last v* tag unless --base names a file or
// a git ref. The rules are the "breaking" list of docs/api-versioning.md,
// read by direction: what a server may stop sending, and what it may start
// refusing. A finding is allowed by a "- **Breaking" bullet above the base
// version's heading in the changelog that names it in backticks after the
// word "Allows:": `METHOD /path` or `operationId` for an operation,
// `Schema.field`, `Schema.value` or `Schema` for the rest. Backticks in the
// rest of the bullet are prose and allow nothing.
//
// The check reads the checked-in document; ci.yml's "OpenAPI document is
// current" step is what ties that to the code.
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { fileURLToPath, pathToFileURL } from "node:url";

const METHODS = ["get", "put", "post", "delete", "patch", "options", "head", "trace"];
// Two documents that recurse without ever meeting on a pair of named
// schemas would never end; nothing real nests this deep.
const MAX_DEPTH = 64;

// ---------------------------------------------------------------------------
// Reading a schema
// ---------------------------------------------------------------------------

function pointer(ref) {
  const m = /^#\/components\/([^/]+)\/(.+)$/.exec(ref);
  return m ? { section: m[1], name: m[2].replaceAll("~1", "/").replaceAll("~0", "~") } : null;
}

/** Follows `$ref`s. `name` is the last `components.schemas` name passed. */
export function deref(doc, node) {
  let name = null;
  const seen = new Set();
  while (node && typeof node === "object" && typeof node.$ref === "string") {
    const at = pointer(node.$ref);
    if (!at || seen.has(node.$ref)) return { node: {}, name };
    seen.add(node.$ref);
    if (at.section === "schemas") name = at.name;
    node = doc.components?.[at.section]?.[at.name];
  }
  return { node: node && typeof node === "object" ? node : {}, name };
}

function isNull(doc, schema) {
  return deref(doc, schema).node.type === "null";
}

function jsonType(value) {
  if (value === null) return "null";
  if (Array.isArray(value)) return "array";
  if (typeof value === "number") return Number.isInteger(value) ? "integer" : "number";
  return typeof value;
}

/** `allOf` as one object: the members' properties, `required` and type. */
function merged(doc, node) {
  if (!Array.isArray(node.allOf)) return node;
  const out = { ...node, properties: { ...node.properties }, required: [...(node.required ?? [])] };
  delete out.allOf;
  for (const member of node.allOf) {
    const part = merged(doc, deref(doc, member).node);
    Object.assign(out.properties, part.properties);
    out.required.push(...(part.required ?? []));
    for (const key of ["type", "enum", "items", "additionalProperties", "oneOf", "anyOf", "discriminator"]) {
      if (out[key] === undefined && part[key] !== undefined) out[key] = part[key];
    }
  }
  return out;
}

/**
 * A schema in the one form the comparison reads, whichever of the
 * document's styles it was written in:
 *
 * - `kind`: "any" (no constraint), "union" (`oneOf` of several members,
 *   or of one under a discriminator, besides null) or "plain";
 * - `nullable`: `type: [T, "null"]` or a `{type: "null"}` member;
 * - `types`, `enum`, and `open` for `anyOf: [<enum>, {type: string}]`,
 *   which is an enum that admits other values;
 * - `name`: the component it came from, if any.
 */
export function shape(doc, schema) {
  let { node, name } = deref(doc, schema);
  let nullable = false;
  let members = null;
  let open = false;
  for (let hops = 0; hops < MAX_DEPTH; hops += 1) {
    node = merged(doc, node);
    const alts = node.oneOf ?? node.anyOf;
    if (!Array.isArray(alts)) break;
    let rest = alts.filter((m) => !isNull(doc, m));
    if (rest.length !== alts.length) nullable = true;
    if (rest.length > 1) {
      // An enum beside its own bare type is that enum, open.
      const bare = (m) => {
        const n = deref(doc, m).node;
        return typeof n.type === "string" && !n.enum && !n.properties && !n.items && !n.oneOf && !n.anyOf && !n.allOf;
      };
      const closed = rest.filter((m) => !bare(m));
      if (closed.length === 1 && Array.isArray(deref(doc, closed[0]).node.enum)) {
        rest = closed;
        open = true;
      }
    }
    // A discriminated union that is down to one member is still a union.
    if (rest.length !== 1 || node.discriminator) {
      members = rest;
      break;
    }
    const inner = deref(doc, rest[0]);
    node = inner.node;
    name = inner.name ?? name;
  }

  if (members && members.length > 0) {
    return { kind: "union", doc, node, name, nullable, members: nameMembers(doc, node, members) };
  }

  let types = node.type === undefined ? [] : [].concat(node.type);
  if (types.includes("null")) nullable = true;
  types = types.filter((t) => t !== "null");
  let values = Array.isArray(node.enum) ? node.enum : "const" in node ? [node.const] : null;
  if (values && values.includes(null)) nullable = true;
  if (values) values = values.filter((v) => v !== null);
  if (types.length === 0) {
    if (node.properties || node.additionalProperties !== undefined || node.required) types = ["object"];
    else if (node.items) types = ["array"];
    else if (values) types = [...new Set(values.map(jsonType))];
  }
  types.sort();
  const kind = types.length === 0 ? "any" : "plain";
  return { kind, doc, node, name, nullable, types, enum: values, open };
}

function singleValue(doc, member, property) {
  if (member.kind !== "plain") return undefined;
  const raw = member.node.properties?.[property];
  if (raw === undefined) return undefined;
  const s = shape(doc, raw);
  return s.kind === "plain" && s.enum?.length === 1 ? s.enum[0] : undefined;
}

/**
 * Names a union's members so that the same member is found in a document
 * that writes it differently: by the discriminator's mapping, else by the
 * member's one value of the tag property, else by its component's name.
 * 0.4 wrote unions as inline members with no discriminator, and 0.5c as
 * named members with a mapping; only the tag's value is in both.
 */
function nameMembers(doc, node, members) {
  const byRef = new Map(Object.entries(node.discriminator?.mapping ?? {}).map(([key, ref]) => [ref, key]));
  const shapes = members.map((m) => shape(doc, m));
  let tag = node.discriminator?.propertyName;
  if (!tag) {
    const candidates = Object.keys(shapes[0]?.node?.properties ?? {}).filter((p) =>
      shapes.every((s) => singleValue(doc, s, p) !== undefined),
    );
    if (candidates.length === 1) [tag] = candidates;
  }
  const out = new Map();
  members.forEach((member, i) => {
    let key = typeof member.$ref === "string" ? byRef.get(member.$ref) : undefined;
    if (key === undefined && tag) key = singleValue(doc, shapes[i], tag);
    if (key === undefined) key = shapes[i].name ?? `#${i + 1}`;
    out.set(String(key), member);
  });
  return out;
}

/**
 * A union read as an object: what every member has. A schema that was an
 * object in one document and is a union in the other still promises this
 * much. Null when a member isn't an object.
 */
function flattened(union) {
  const { doc } = union;
  const shapes = [...union.members.values()].map((m) => shape(doc, m));
  if (shapes.some((s) => s.kind !== "plain" || !s.types.includes("object"))) return null;
  const [first, ...others] = shapes;
  const properties = {};
  for (const [name, raw] of Object.entries(first.node.properties ?? {})) {
    if (!others.every((s) => s.node.properties?.[name] !== undefined)) continue;
    const raws = shapes.map((s) => s.node.properties[name]);
    if (raws.every((r) => JSON.stringify(r) === JSON.stringify(raw))) {
      properties[name] = raw;
      continue;
    }
    // The members disagree: keep what they share, the type and the values.
    // A member that is itself a union of objects is an object here.
    const each = raws.map((r) => {
      const s = shape(doc, r);
      if (s.kind !== "union") return s;
      return flattened(s) ? { ...s, kind: "plain", types: ["object"], enum: null } : { ...s, kind: "any" };
    });
    if (each.some((s) => s.kind !== "plain")) {
      properties[name] = {};
      continue;
    }
    const types = [...new Set(each.flatMap((s) => s.types))];
    if (each.some((s) => s.nullable)) types.push("null");
    properties[name] = { type: types };
    if (each.every((s) => s.enum)) properties[name].enum = [...new Set(each.flatMap((s) => s.enum))];
  }
  const required = (first.node.required ?? []).filter((r) => others.every((s) => (s.node.required ?? []).includes(r)));
  return { type: "object", properties, required };
}

// ---------------------------------------------------------------------------
// Comparing
// ---------------------------------------------------------------------------

const subset = (a, b) => a.every((x) => b.includes(x));
const same = (a, b) => a.length === b.length && subset(a, b);
const widened = (types) => types.map((t) => (t === "integer" ? "number" : t));

function typeLine(s) {
  if (s.kind === "any") return "any";
  if (s.kind === "union") return `one of ${[...s.members.keys()].join(", ")}`;
  return s.types.join(" or ");
}

/** Where a finding is, and the changelog tokens that allow it. */
function child(names, where, suffix, tokenFor) {
  if (names.length === 0) return { label: `${where.label}${suffix}`, tokens: where.tokens };
  return {
    label: `${names[0]}${suffix}`,
    tokens: names.flatMap((n) => [tokenFor(n), n]).filter(Boolean),
  };
}

function compare(ctx, baseRaw, headRaw, dir, where, opt = {}) {
  const depth = opt.depth ?? 0;
  if (depth > MAX_DEPTH) return;
  let b = shape(ctx.base, baseRaw);
  let h = shape(ctx.head, headRaw);
  const add = (id, at, detail) => ctx.add(id, dir, at, detail);

  // Nullability belongs to this place, not to the schema it refers to. In
  // an answer, a property that could be left out could already be empty.
  if (dir === "response") {
    if (h.nullable && !b.nullable && !opt.baseOptional) add("field-nullable", where, "can be null now");
  } else if (b.nullable && !h.nullable) {
    add("field-not-nullable", where, "no longer takes null");
  }

  // Whether an enum is open belongs to this place too: the schema it
  // names can be unchanged, and already judged from a place that uses it
  // closed. A request field that took any value now takes a fixed set.
  const only = (s) => `only ${s.enum.map((v) => `\`${v}\``).join(", ")} are taken now`;
  if (dir === "request" && b.open && h.kind === "plain" && h.enum && !h.open) add("enum-added", where, only(h));

  if (b.kind === "any" || h.kind === "any") {
    // An answer may gain a type and a request may lose one; the reverse
    // takes away something a client relied on.
    const lost = dir === "response" ? h.kind === "any" && b.kind !== "any" : b.kind === "any" && h.kind !== "any";
    if (lost) add("retyped", where, `${typeLine(b)} became ${typeLine(h)}`);
    return;
  }

  const names = [...new Set([h.name, b.name].filter(Boolean))];
  if (b.name && h.name) {
    const key = `${dir} ${b.name} ${h.name}`;
    if (ctx.memo.has(key)) return;
    ctx.memo.add(key);
  }
  // A schema both documents call by one name is reported under that name;
  // anything else under the place that uses it.
  const self = b.name && b.name === h.name ? { label: b.name, tokens: [b.name, ...where.tokens] } : where;
  const next = { depth: depth + 1 };

  if (b.kind === "union" && h.kind === "union") {
    for (const [key, member] of b.members) {
      const at = child(names, where, `|${key}`, (n) => `${n}.${key}`);
      if (!h.members.has(key)) add("member-removed", at, `the member \`${key}\` is gone`);
      else compare(ctx, member, h.members.get(key), dir, at, next);
    }
    return;
  }
  if (b.kind === "union" || h.kind === "union") {
    const flatB = b.kind === "union" ? flattened(b) : null;
    const flatH = h.kind === "union" ? flattened(h) : null;
    if ((b.kind === "union" && !flatB) || (h.kind === "union" && !flatH)) {
      add("retyped", self, `${typeLine(b)} became ${typeLine(h)}`);
      return;
    }
    if (flatB) b = { ...shape(ctx.base, flatB), name: b.name };
    if (flatH) h = { ...shape(ctx.head, flatH), name: h.name };
  }

  const fits = dir === "response" ? same(b.types, h.types) : subset(widened(b.types), widened(h.types));
  if (!fits) {
    add("retyped", self, `${typeLine(b)} became ${typeLine(h)}`);
    return;
  }

  if (b.enum && h.enum) {
    for (const value of b.enum) {
      if (h.enum.includes(value)) continue;
      // An open request enum still takes a value it no longer names.
      if (dir === "request" && h.open) continue;
      const at = child(names, where, `=${value}`, (n) => `${n}.${value}`);
      add("enum-removed", at, `the value \`${value}\` is gone`);
    }
  }
  if (dir === "request" && h.enum && !h.open && !b.enum) add("enum-added", self, only(h));

  if (h.types.includes("object")) {
    const baseProps = b.node.properties ?? {};
    const headProps = h.node.properties ?? {};
    const baseReq = b.node.required ?? [];
    const headReq = h.node.required ?? [];
    for (const [name, baseProp] of Object.entries(baseProps)) {
      const at = child(names, where, `.${name}`, (n) => `${n}.${name}`);
      if (!(name in headProps)) {
        add("field-removed", at, dir === "response" ? "no longer sent" : "no longer taken; a strict body refuses it");
        continue;
      }
      const wasRequired = baseReq.includes(name);
      const isRequired = headReq.includes(name);
      if (dir === "response" && wasRequired && !isRequired) add("field-optional", at, "can be left out now");
      if (dir === "request" && isRequired && !wasRequired) add("field-required", at, "must be sent now");
      compare(ctx, baseProp, headProps[name], dir, at, { ...next, baseOptional: !wasRequired });
    }
    if (dir === "request") {
      for (const name of headReq) {
        if (name in baseProps || !(name in headProps)) continue;
        add("field-required", child(names, where, `.${name}`, (n) => `${n}.${name}`), "new, and must be sent");
      }
    }
    // Absent or `true` takes anything; `false` refuses a field it doesn't
    // know; a schema is a map's value type.
    const baseExtra = b.node.additionalProperties ?? true;
    const headExtra = h.node.additionalProperties ?? true;
    const entries = child(names, where, ".*", (n) => `${n}.*`);
    if (dir === "request" && headExtra === false && baseExtra !== false) {
      add("body-strict", self, "refuses a field it doesn't know now");
    } else if (dir === "response" && headExtra === false && typeof baseExtra === "object") {
      add("field-removed", entries, "the map's entries are no longer sent");
    } else if (baseExtra !== false && headExtra !== false && (baseExtra !== true || headExtra !== true)) {
      // `{}` reads as "any", so a map that loses its value type in an
      // answer, or gains one in a request, is a retyping like any field's.
      const any = (extra) => (extra === true ? {} : extra);
      compare(ctx, any(baseExtra), any(headExtra), dir, entries, next);
    }
  }
  // The same for an array's items: none stated is "any".
  if (h.types.includes("array") && (b.node.items || h.node.items)) {
    compare(ctx, b.node.items ?? {}, h.node.items ?? {}, dir, child(names, where, "[]", () => null), next);
  }
}

// ---------------------------------------------------------------------------
// Operations
// ---------------------------------------------------------------------------

const unversioned = (path) => path.replace(/^\/api\/v\d+(?=\/|$)/, "");
const unnamed = (path) => path.replace(/\{[^}]*\}/g, "{}");
/** The token an operation is known by, whatever its parameters are called. */
const opToken = (method, path) => `op:${method.toUpperCase()} ${unnamed(unversioned(path))}`;

/**
 * The document's operations by method and full path. 0.4 wrote `/api/v1`
 * into every path and 0.5 into `servers`, so the key is the path with the
 * `servers` prefix put back: a route that moves to another version prefix
 * is gone from this one. A path parameter may be renamed, so the key has
 * no parameter names. `token` is what the changelog calls the operation,
 * which has no prefix.
 */
export function operations(doc) {
  const prefix = (doc.servers?.[0]?.url ?? "").replace(/\/$/, "");
  const out = new Map();
  for (const [path, item] of Object.entries(doc.paths ?? {})) {
    for (const method of METHODS) {
      const op = item?.[method];
      if (!op) continue;
      const full = prefix + path;
      out.set(`${method.toUpperCase()} ${unnamed(full)}`, {
        op,
        token: opToken(method, full),
        label: `${method.toUpperCase()} ${full}`,
        pathNames: [...full.matchAll(/\{([^}]*)\}/g)].map((m) => m[1]),
        parameters: [...(item.parameters ?? []), ...(op.parameters ?? [])].map((p) => deref(doc, p).node),
        security: op.security ?? doc.security,
      });
    }
  }
  return out;
}

function contents(doc, holder) {
  const out = new Map();
  for (const [type, media] of Object.entries(deref(doc, holder).node.content ?? {})) {
    // A stream's frames aren't one body; realtime.asyncapi.yaml and the
    // route's own description are their contract.
    if (type !== "text/event-stream") out.set(type, media?.schema ?? {});
  }
  return out;
}

function successes(doc, op) {
  const out = new Map();
  for (const [code, response] of Object.entries(op.responses ?? {})) {
    if (/^2(\d\d|XX)$/i.test(code)) out.set(code.toUpperCase(), response);
  }
  return out;
}

function compareOperation(ctx, b, h) {
  const tokens = [...new Set([b.token, b.op.operationId, h.op.operationId].filter(Boolean))];
  const at = (suffix) => ({ label: `${b.label}${suffix}`, tokens });
  ctx.via = b.label;

  // Parameters. Path parameters are matched by position, the rest by name.
  const find = (side, where, name) => side.parameters.find((p) => p.in === where && p.name === name);
  b.pathNames.forEach((name, i) => {
    const before = find(b, "path", name);
    const after = find(h, "path", h.pathNames[i]);
    if (before?.schema && after?.schema) compare(ctx, before.schema, after.schema, "request", at(` {${name}}`));
  });
  for (const before of b.parameters) {
    if (before.in === "path") continue;
    const where = at(` ${before.in} \`${before.name}\``);
    const after = find(h, before.in, before.name);
    if (!after) {
      ctx.add("parameter-removed", "request", where, "no longer taken");
      continue;
    }
    if (after.required && !before.required) ctx.add("parameter-required", "request", where, "must be sent now");
    if (before.schema && after.schema) compare(ctx, before.schema, after.schema, "request", where);
  }
  for (const after of h.parameters) {
    if (after.in === "path" || !after.required || find(b, after.in, after.name)) continue;
    ctx.add("parameter-required", "request", at(` ${after.in} \`${after.name}\``), "new, and must be sent");
  }

  // The request body.
  const bodyB = b.op.requestBody ? deref(ctx.base, b.op.requestBody).node : null;
  const bodyH = h.op.requestBody ? deref(ctx.head, h.op.requestBody).node : null;
  if (bodyH?.required && !bodyB?.required) {
    ctx.add("body-required", "request", at(" body"), bodyB ? "must be sent now" : "new, and must be sent");
  }
  if (bodyB && bodyH) {
    const typesH = contents(ctx.head, bodyH);
    for (const [type, schema] of contents(ctx.base, bodyB)) {
      if (!typesH.has(type)) ctx.add("body-required", "request", at(" body"), `\`${type}\` is no longer taken`);
      else compare(ctx, schema, typesH.get(type), "request", at(" body"));
    }
  }

  // What it answers on success.
  const answersH = successes(ctx.head, h.op);
  for (const [code, response] of successes(ctx.base, b.op)) {
    if (!answersH.has(code)) {
      ctx.add("status-removed", "response", at(` ${code}`), "no longer answered");
      continue;
    }
    const typesH = contents(ctx.head, answersH.get(code));
    for (const [type, schema] of contents(ctx.base, response)) {
      if (!typesH.has(type)) ctx.add("status-removed", "response", at(` ${code}`), `\`${type}\` is no longer answered`);
      else compare(ctx, schema, typesH.get(type), "response", at(` ${code}`));
    }
  }

  // 0.4 documented no security at all, so only a route that said guests
  // may call it can be seen to stop saying so.
  const open = (security) => Array.isArray(security) && security.some((s) => Object.keys(s).length === 0);
  if (open(b.security) && !open(h.security)) ctx.add("guests-refused", "request", at(""), "guests may no longer call it");
}

/** Every way `head` breaks a client written against `base`. */
export function findings(base, head) {
  const out = [];
  const seen = new Set();
  const ctx = {
    base,
    head,
    memo: new Set(),
    via: null,
    add(id, dir, where, detail) {
      const key = `${id} ${dir} ${where.label}`;
      if (seen.has(key)) return;
      seen.add(key);
      out.push({ id, dir, label: where.label, detail, tokens: where.tokens, via: ctx.via });
    },
  };
  const before = operations(base);
  const after = operations(head);
  for (const [key, b] of before) {
    const h = after.get(key);
    if (!h) {
      const tokens = [b.token, b.op.operationId].filter(Boolean);
      ctx.via = b.label;
      ctx.add("operation-removed", "request", { label: b.label, tokens }, "the route is gone");
      continue;
    }
    compareOperation(ctx, b, h);
  }
  // The problem document is every route's failure answer; once is enough.
  if (base.components?.schemas?.Problem && head.components?.schemas?.Problem) {
    ctx.via = "every route's failure answer";
    const ref = { $ref: "#/components/schemas/Problem" };
    compare(ctx, ref, ref, "response", { label: "Problem", tokens: ["Problem"] });
  }
  return out;
}

// ---------------------------------------------------------------------------
// The changelog
// ---------------------------------------------------------------------------

function token(span) {
  const text = span.replace(/\s+/g, " ").trim();
  const m = /^(GET|PUT|POST|DELETE|PATCH|OPTIONS|HEAD|TRACE) (\/\S*)$/.exec(text);
  return m ? opToken(m[1], m[2]) : text;
}

/**
 * What the changelog admits to since the base release: the backtick spans
 * that follow `Allows:` in the `- **Breaking` bullets above the base
 * version's heading. The rest of a bullet is prose; a schema it mentions
 * in passing would otherwise excuse every later change to that schema.
 * Null when the heading isn't there, since the scope is then unknown.
 */
export function allowances(changelog, baseVersion) {
  const lines = changelog.split("\n");
  const heading = new RegExp(`^## ${baseVersion.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}(?![\\w.-])`);
  const end = lines.findIndex((line) => heading.test(line));
  if (end < 0) return null;
  const allowed = new Set();
  let entry = null;
  const close = () => {
    if (entry !== null) {
      const at = entry.search(/\bAllows:/);
      if (at >= 0) for (const [, span] of entry.slice(at).matchAll(/`([^`]+)`/g)) allowed.add(token(span));
    }
    entry = null;
  };
  for (const line of lines.slice(0, end)) {
    if (line.startsWith("- ") || line.startsWith("#")) close();
    if (/^- \*\*Breaking\b[^*]*\*\*/.test(line)) entry = line;
    else if (entry !== null) entry += ` ${line}`;
  }
  close();
  return allowed;
}

/** The token to suggest: the narrowest one, written as the changelog writes it. */
function suggestion(finding) {
  const [first] = finding.tokens;
  if (first.startsWith("op:")) return `\`${finding.via ?? first.slice(3)}\``;
  return `\`${first}\``;
}

// ---------------------------------------------------------------------------
// The command
// ---------------------------------------------------------------------------

function fail(message) {
  console.error(message);
  process.exit(1);
}

function main() {
  const here = new URL(".", import.meta.url);
  const args = process.argv.slice(2);
  const opt = { base: null, head: fileURLToPath(new URL("../openapi.json", here)), changelog: fileURLToPath(new URL("../docs/api-changelog.md", here)) };
  for (let i = 0; i < args.length; i += 2) {
    const name = args[i].replace(/^--/, "");
    if (!args[i].startsWith("--") || !(name in opt) || args[i + 1] === undefined) {
      fail("usage: node breaking.mjs [--base <file|git-ref>] [--head <file>] [--changelog <file>]");
    }
    opt[name] = args[i + 1];
  }

  const git = (...argv) => execFileSync("git", argv, { cwd: fileURLToPath(here), encoding: "utf8", maxBuffer: 1 << 28, stdio: ["ignore", "pipe", "pipe"] });
  let baseText;
  let baseName = opt.base;
  if (opt.base && existsSync(opt.base)) {
    baseText = readFileSync(opt.base, "utf8");
  } else {
    if (!baseName) {
      try {
        baseName = git("describe", "--tags", "--abbrev=0", "--match", "v[0-9]*").trim();
      } catch {
        // A shallow clone has no tags. Passing then would be a check that
        // checks nothing.
        fail("no v* tag: fetch tags (fetch-depth: 0)");
      }
    }
    try {
      baseText = git("show", `${baseName}:openapi.json`);
    } catch {
      fail(`can't read openapi.json at ${baseName}: not a file, and not a git ref that has one`);
    }
  }

  const base = JSON.parse(baseText);
  const head = JSON.parse(readFileSync(opt.head, "utf8"));
  const baseVersion = base.info?.version;
  if (typeof baseVersion !== "string") fail(`${baseName}: the document has no info.version`);
  const allowed = allowances(readFileSync(opt.changelog, "utf8"), baseVersion);
  if (!allowed) fail(`${opt.changelog} has no "## ${baseVersion}" heading: can't tell which entries are newer than ${baseName}`);

  const all = findings(base, head);
  const open = all.filter((f) => !f.tokens.some((t) => allowed.has(t)));
  console.log(`${baseName} (${baseVersion}) to ${opt.head}: ${all.length} breaking change${all.length === 1 ? "" : "s"}, ${all.length - open.length} in the changelog`);
  if (open.length === 0) return;

  console.error(`\n${open.length} not in the changelog:\n`);
  for (const f of open) {
    const reached = f.via && !f.label.startsWith(f.via) ? ` (reached from ${f.via})` : "";
    console.error(`  ${f.id} (${f.dir}): ${f.label}: ${f.detail}${reached}`);
    console.error(`    add above "## ${baseVersion}" in docs/api-changelog.md: - **Breaking.** <what changed, for a reader>. Allows: ${suggestion(f)}.`);
  }
  console.error("\nEither take the change back, or record it: a top-level bullet that starts \"- **Breaking\" and names it in backticks after \"Allows:\".");
  process.exit(1);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) main();
