#!/usr/bin/env node
// Writes .build/openapi.json: the checked-in openapi.json with the shims
// below applied, for the generators to read.
//
// A shim papers over something in the document that a generator refuses,
// so the generate-and-compile checks can run before the document is fixed.
// Each one is a finding in docs/api-clients.md with the change to spec.rs
// that removes the need for it. A shim that no longer changes anything
// fails the run, so it is deleted when its fix lands. The lint reads the
// real document, never this copy.
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";

const here = new URL(".", import.meta.url);
const doc = JSON.parse(readFileSync(new URL("../openapi.json", here), "utf8"));
const METHODS = ["get", "put", "post", "delete", "patch", "options", "head", "trace"];

const shims = {
  // OpenAPI requires `description` on every response. Both generators
  // stop on its absence: openapi-generator's validation (444 errors) and
  // OpenAPIKit's parser.
  "response-description"() {
    let n = 0;
    for (const item of Object.values(doc.paths)) {
      for (const method of METHODS) {
        for (const [status, response] of Object.entries(item[method]?.responses ?? {})) {
          if (response.description === undefined && response.$ref === undefined) {
            response.description = `Status ${status}.`;
            n += 1;
          }
        }
      }
    }
    return n;
  },
  // openapi-generator's validator wants `identifier` (or `url`) on a 3.1
  // license. The specification makes both optional, so this one is the
  // validator being strict; an SPDX identifier is cheap to add all the same.
  "license-identifier"() {
    const license = doc.info?.license;
    if (!license || license.identifier !== undefined || license.url !== undefined) return 0;
    license.identifier = "MIT";
    return 1;
  },
};

let stale = false;
for (const [name, apply] of Object.entries(shims)) {
  const n = apply();
  console.log(`shim ${name}: ${n} change${n === 1 ? "" : "s"}`);
  if (n === 0) {
    console.error(`shim ${name} changed nothing: the document is fixed, delete the shim from api/prepare.mjs`);
    stale = true;
  }
}
if (stale) process.exit(1);

mkdirSync(new URL(".build/", here), { recursive: true });
writeFileSync(new URL(".build/openapi.json", here), JSON.stringify(doc, null, 2));

// The copy the Swift generator reads. swift-openapi-generator 1.14.4 skips
// `{type: "null"}`, and with it the whole property, so the document's one
// nullable form leaves a Swift client without any of its 397 nullable
// properties (docs/api-clients.md, finding S1). What it does understand:
// `type: [T, "null"]` for a schema with a type, and for a `$ref` an
// optional property, which decodes `null` and absence alike. This is a
// translation for one generator, not a shim: the document stays as it is.
let rewritten = 0;
const swift = structuredClone(doc);
(function walk(node) {
  if (Array.isArray(node)) return node.forEach(walk);
  if (!node || typeof node !== "object") return;
  for (const [name, property] of Object.entries(node.properties ?? {})) {
    const members = property?.oneOf;
    if (!Array.isArray(members) || members.length !== 2 || members[1]?.type !== "null") continue;
    const { oneOf, ...rest } = property;
    const [inner] = members;
    if (typeof inner.type === "string") {
      node.properties[name] = { ...inner, ...rest, type: [inner.type, "null"] };
    } else {
      node.properties[name] = { ...inner, ...rest };
      if (node.required) node.required = node.required.filter((r) => r !== name);
    }
    rewritten += 1;
  }
  Object.values(node).forEach(walk);
})(swift);
console.log(`swift: ${rewritten} nullable properties rewritten`);
writeFileSync(new URL(".build/openapi.swift.json", here), JSON.stringify(swift, null, 2));
