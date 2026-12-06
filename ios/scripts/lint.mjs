#!/usr/bin/env node
// ios:lint — static guardrails for ios/Sources and ios/App.
// Enforces wire-tolerant open enums (no closed `enum ...: String, Codable` on
// server fields), no `try!`/`as!`, and no `fatalError(` in production sources.
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative } from "node:path";

const iosRoot = new URL("..", import.meta.url).pathname;

function walkSwift(dir, out = []) {
  for (const entry of readdirSync(dir)) {
    const full = join(dir, entry);
    const st = statSync(full);
    if (st.isDirectory()) {
      walkSwift(full, out);
    } else if (entry.endsWith(".swift")) {
      out.push(full);
    }
  }
  return out;
}

export function lintSource(source, fileLabel) {
  const issues = [];
  const lines = source.split(/\r?\n/);

  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i];
    const lineNo = i + 1;
    const trimmed = line.trim();
    if (trimmed.startsWith("//")) continue;

    // 1. Refuse closed raw-string Codable/Decodable enums unless explicitly justified.
    //    Extensible server enums MUST use OpenEnum<Known...> (OpenStringRaw).
    if (
      /\benum\s+[A-Za-z_][A-Za-z0-9_]*\s*:\s*[^\{]*\bString\b[^\{]*\b(Codable|Decodable)\b/.test(line) &&
      !line.includes("ios-lint: allow-closed-enum")
    ) {
      issues.push(
        `${fileLabel}:${lineNo}: closed String Codable/Decodable enum — use OpenEnum<Known...> for wire tolerance`
      );
    }

    // 2. Refuse force try! and force cast as! in production code.
    if (/\b(?:try|as)!(?![=A-Za-z0-9_])/.test(line) && !line.includes("ios-lint: allow-force")) {
      issues.push(`${fileLabel}:${lineNo}: avoid force operator (try! / as!) in production iOS code`);
    }

    // 3. Refuse fatalError( in production code.
    if (/\bfatalError\s*\(/.test(line) && !line.includes("ios-lint: allow-fatal")) {
      issues.push(`${fileLabel}:${lineNo}: avoid fatalError() in production iOS code`);
    }
  }

  return issues;
}

function runSelfTest() {
  const badClosed = `public enum ServerKind: String, Codable { case a }`;
  const okOpen = `public enum KnownServerKind: String, OpenStringRaw { case a }`;
  const badTry = `let x = try! JSONDecoder().decode(Int.self, from: data)`;
  const badFatal = `fatalError("boom")`;

  if (lintSource(badClosed, "bad.swift").length !== 1) {
    console.error("self-test failed: closed Codable enum was not caught");
    process.exit(1);
  }
  if (lintSource(okOpen, "ok.swift").length !== 0) {
    console.error("self-test failed: OpenStringRaw enum was falsely flagged");
    process.exit(1);
  }
  if (lintSource(badTry, "bad_try.swift").length !== 1) {
    console.error("self-test failed: try! was not caught");
    process.exit(1);
  }
  if (lintSource(badFatal, "bad_fatal.swift").length !== 1) {
    console.error("self-test failed: fatalError was not caught");
    process.exit(1);
  }
  console.log("ios:lint self-test passed");
}

if (process.argv.includes("--self-test")) {
  runSelfTest();
  process.exit(0);
}

const files = [
  ...walkSwift(join(iosRoot, "Sources")),
  ...walkSwift(join(iosRoot, "App")),
];

const allIssues = [];
for (const file of files) {
  const src = readFileSync(file, "utf8");
  allIssues.push(...lintSource(src, relative(iosRoot, file)));
}

if (allIssues.length > 0) {
  console.error(`ios:lint failed with ${allIssues.length} issue(s):`);
  for (const issue of allIssues) {
    console.error(`  - ${issue}`);
  }
  process.exit(1);
}

console.log(`ios:lint passed (${files.length} Swift files checked, 0 issues)`);
