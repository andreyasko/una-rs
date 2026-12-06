#!/usr/bin/env node
// android:lint — static guardrails for android/una-core/src/main and android/app/src/main.
// Enforces wire-tolerant OpenEnum (no closed `@Serializable enum class`),
// zero `!!` non-null assertions, and zero `TODO(` in production Kotlin sources.
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative } from "node:path";

const androidRoot = new URL("..", import.meta.url).pathname;

function walkKotlin(dir, out = []) {
  if (!existsSync(dir)) return out;
  for (const entry of readdirSync(dir)) {
    const full = join(dir, entry);
    const st = statSync(full);
    if (st.isDirectory()) {
      walkKotlin(full, out);
    } else if (entry.endsWith(".kt")) {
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
    if (trimmed.startsWith("//") || trimmed.startsWith("*")) continue;

    // 1. Refuse closed `@Serializable enum class` unless explicitly justified.
    const prev = i > 0 ? lines[i - 1] : "";
    if (
      /\benum\s+class\s+[A-Za-z_][A-Za-z0-9_]*/.test(line) &&
      (/@Serializable\b/.test(line) || /@Serializable\b/.test(prev)) &&
      !line.includes("android-lint: allow-closed-enum")
    ) {
      issues.push(
        `${fileLabel}:${lineNo}: closed @Serializable enum class — use OpenEnum<Known...> for wire tolerance`
      );
    }

    // 2. Refuse non-null assertion `!!` in production Kotlin code.
    if (/!!/.test(line) && !line.includes("android-lint: allow-bang")) {
      issues.push(`${fileLabel}:${lineNo}: avoid non-null assertion (!!) in production Android code`);
    }

    // 3. Refuse TODO( in production Kotlin code.
    if (/\bTODO\s*\(/.test(line) && !line.includes("android-lint: allow-todo")) {
      issues.push(`${fileLabel}:${lineNo}: avoid TODO() in production Android code`);
    }
  }

  return issues;
}

function runSelfTest() {
  const badClosed = `@Serializable\nenum class ServerKind { A }`;
  const okOpen = `enum class KnownServerKind(override val wireValue: String) : OpenStringRaw { A("a") }`;
  const badBang = `val x = maybe!!`;
  const badTodo = `TODO("finish later")`;

  if (lintSource(badClosed, "bad.kt").length !== 1) {
    console.error("self-test failed: closed @Serializable enum class was not caught");
    process.exit(1);
  }
  if (lintSource(okOpen, "ok.kt").length !== 0) {
    console.error("self-test failed: OpenStringRaw enum was falsely flagged");
    process.exit(1);
  }
  if (lintSource(badBang, "bad_bang.kt").length !== 1) {
    console.error("self-test failed: !! was not caught");
    process.exit(1);
  }
  if (lintSource(badTodo, "bad_todo.kt").length !== 1) {
    console.error("self-test failed: TODO() was not caught");
    process.exit(1);
  }
  console.log("android:lint self-test passed");
}

if (process.argv.includes("--self-test")) {
  runSelfTest();
  process.exit(0);
}

const files = [
  ...walkKotlin(join(androidRoot, "una-core", "src", "main", "kotlin")),
  ...walkKotlin(join(androidRoot, "app", "src", "main", "kotlin")),
];

const allIssues = [];
for (const file of files) {
  const src = readFileSync(file, "utf8");
  allIssues.push(...lintSource(src, relative(androidRoot, file)));
}

if (allIssues.length > 0) {
  console.error(`android:lint failed with ${allIssues.length} issue(s):`);
  for (const issue of allIssues) {
    console.error(`  - ${issue}`);
  }
  process.exit(1);
}

console.log(`android:lint passed (${files.length} Kotlin files checked, 0 issues)`);
