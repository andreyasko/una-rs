#!/usr/bin/env node
// Fails on a relative link in a Markdown file whose file or heading isn't
// there, and on any link into docs/private, which readers don't have.
//
//   node scripts/check-doc-links.mjs [--root <dir>] [--exceptions <file>]
//
// It reads the .md files outside neo/ that git tracks, or would (untracked and
// not ignored), and looks for targets in the same list, so a file that is only
// on this machine, or differs in case, counts as missing. Links to the web
// aren't followed. Code isn't read. A #fragment is checked when the target is
// Markdown.
//
// The exceptions file (scripts/doc-link-exceptions.txt under the root) allows
// a broken link: "<file> <link as written>" a line, # for comments. An entry
// that no broken link needs fails the check too.
import { execFileSync } from "node:child_process";
import { existsSync, lstatSync, readFileSync } from "node:fs";
import { dirname, join, posix, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const PRIVATE = "docs/private";

/** `text` with everything but its line breaks turned into spaces. */
const blank = (text) => text.replace(/[^\n]/g, " ");

/** Blanks fenced code blocks, keeping every offset. */
function withoutFences(text) {
  let fence = null;
  return text
    .split("\n")
    .map((line) => {
      const body = line.replace(/^[\s>]*/, "");
      if (fence) {
        const end = /^(`+|~+)\s*$/.exec(body);
        if (end && end[1][0] === fence[0] && end[1].length >= fence.length) fence = null;
        return blank(line);
      }
      const start = /^(?:(?:[-*+]|\d+[.)])\s+)*(`{3,}(?=[^`]*$)|~{3,})/.exec(body);
      if (!start) return line;
      fence = start[1];
      return blank(line);
    })
    .join("\n");
}

const withoutComments = (text) => text.replace(/<!--[\s\S]*?-->/g, blank);

/**
 * Blanks code spans and comments. A span may wrap, but not past its paragraph:
 * a blank line, list item, table row or heading ends it.
 */
function withoutCode(text) {
  return withoutComments(
    text.replace(
      /(?<![`\\])(`+)(?!`)((?:(?!\n[ \t>]*(?:\n|[-*+][ \t]|\d+[.)][ \t]|\||#{1,6}[ \t]))[\s\S])*?[^`])\1(?!`)/g,
      blank,
    ),
  );
}

/** The fragment GitHub gives a heading, before the -1, -2 of a repeated one. */
function slug(heading) {
  // The words a reader sees: a code span's as they are, a link's text, no tags or emphasis.
  const seen = heading
    .replace(/(`+)[^`]+\1|!?\[((?:[^[\]`]|`[^`]*`)*)\]\([^)]*\)/g, (all, code, words) => (code ? all : words))
    .split(/(`+[^`]+`+)/)
    .map((part, i) =>
      i % 2 === 1
        ? part
        : part
            .replace(/<[^>]*>/g, "")
            .replace(/(?<![\p{L}\p{N}])_+(?=\S)|(?<=\S)_+(?![\p{L}\p{N}])/gu, ""),
    )
    .join("");
  return seen
    .trim()
    .toLowerCase()
    .replace(/[^\p{L}\p{M}\p{N}\p{Pc}\- ]/gu, "")
    .replaceAll(" ", "-");
}

/** Every fragment a Markdown file answers to. */
function anchors(text) {
  const found = new Set(["", "top"]);
  const repeats = new Map();
  const body = withoutComments(withoutFences(text));
  for (const [, heading] of body.matchAll(/^ {0,3}#{1,6}[ \t]+(.*?)(?:[ \t]+#+)?[ \t]*$/gm)) {
    const base = slug(heading);
    let name = base;
    while (repeats.has(name)) {
      repeats.set(base, repeats.get(base) + 1);
      name = `${base}-${repeats.get(base)}`;
    }
    repeats.set(name, 0);
    found.add(name);
  }
  for (const [, , name] of withoutCode(body).matchAll(/<[a-z][^>]*\s(?:id|name)=(["'])(.*?)\1/gi)) found.add(name);
  return found;
}

/** The links of a Markdown file, inline, by definition and in HTML, with their lines. */
function links(text) {
  const body = withoutCode(withoutFences(text));
  const inline = /(?<!\\)\]\(\s*(<[^>\n]*>|(?:[^\s()]|\([^\s()]*\))*)(?:\s+(?:"[^"]*"|'[^']*'|\([^)]*\)))?\s*\)/g;
  const definition = /^ {0,3}\[[^\]^][^\]]*\]:[ \t]*\n?[ \t]*(<[^>\n]*>|\S+)/gm;
  const html = /<[a-z][^>]*\s(?:href|src)=["']([^"']*)["']/gi;
  const autolink = /<(https?:\/\/[^\s>]*)>/gi;
  const found = [];
  for (const [pattern, opening] of [[inline, "("], [definition, "]:"], [html, "="], [autolink, "<"]]) {
    for (const m of body.matchAll(pattern)) {
      const at = m.index + m[0].indexOf(m[1], m[0].indexOf(opening) + 1);
      found.push({ at, link: m[1].replace(/^<(.*)>$/, "$1") });
    }
  }
  return found
    .sort((a, b) => a.at - b.at)
    .map(({ at, link }) => ({ link, line: text.slice(0, at).split("\n").length }));
}

function decoded(part) {
  try {
    return decodeURIComponent(part);
  } catch {
    return part;
  }
}

/** The broken links under `root`: `{ file, line, link, why }`. */
function check(root) {
  // Listed but gone from disk is a file being moved or deleted.
  const files = execFileSync("git", ["ls-files", "-z", "--cached", "--others", "--exclude-standard"], {
    cwd: root,
    encoding: "utf8",
    maxBuffer: 64 * 1024 * 1024,
  })
    .split("\0")
    .filter((file) => file && lstatSync(join(root, file), { throwIfNoEntry: false }));
  const targets = new Set(["."]);
  for (const file of files) {
    for (let path = file; path !== "."; path = posix.dirname(path)) targets.add(path);
  }

  const read = (file) => readFileSync(join(root, file), "utf8").replaceAll("\r\n", "\n");
  const headings = new Map();
  const has = (file, fragment) => {
    if (!headings.has(file)) headings.set(file, anchors(read(file)));
    return headings.get(file).has(fragment);
  };

  const why = (file, link) => {
    if (/^([a-z][a-z0-9+.-]*:|\/\/)/i.test(link)) {
      return /\/docs\/private([/?#]|$)/.test(link) ? `links into ${PRIVATE}` : null;
    }
    const [address, fragment] = link.split(/#(.*)/s);
    const path = decoded(address.replace(/\?.*$/s, ""));
    // GitHub reads a leading slash from the root of the repository.
    const from = path.startsWith("/") ? "." : posix.dirname(file);
    const target = path ? posix.join(from, `./${path}`).replace(/\/$/, "") : file;
    if (target === PRIVATE || target.startsWith(`${PRIVATE}/`)) return `links into ${PRIVATE}`;
    if (link === "" || !targets.has(target)) return `no file ${target}`;
    if (fragment === undefined || !target.endsWith(".md")) return null;
    return has(target, decoded(fragment)) ? null : `no heading #${decoded(fragment)} in ${target}`;
  };

  const sources = files.filter((file) => file.endsWith(".md") && !file.startsWith("neo/")).sort();
  const broken = sources.flatMap((file) =>
    links(read(file))
      .map(({ line, link }) => ({ file, line, link, why: why(file, link) }))
      .filter((found) => found.why),
  );
  return { broken, count: sources.length };
}

function option(name, fallback) {
  const at = process.argv.indexOf(name);
  if (at < 0) return fallback;
  if (!process.argv[at + 1]) {
    console.error(`${name} needs a value`);
    process.exit(2);
  }
  return process.argv[at + 1];
}

const root = resolve(option("--root", join(dirname(fileURLToPath(import.meta.url)), "..")));
const list = resolve(option("--exceptions", join(root, "scripts/doc-link-exceptions.txt")));
const exceptions = (existsSync(list) ? readFileSync(list, "utf8") : "")
  .split("\n")
  .map((line) => line.trim())
  .filter((line) => line && !line.startsWith("#"))
  .map((line) => line.split(/\s+/).join(" "));

const { broken, count } = check(root);
const name = ({ file, link }) => `${file} ${link}`;
const failures = broken
  .filter((found) => !exceptions.includes(name(found)))
  .map(({ file, line, link, why }) => `${file}:${line}: (${link}) ${why}`);
for (const entry of exceptions) {
  if (!broken.some((found) => name(found) === entry)) failures.push(`exception no longer needed, remove it: ${entry}`);
}
if (failures.length > 0) {
  console.error(failures.join("\n"));
  console.error(`${failures.length} problems with links in ${count} Markdown files.`);
  process.exit(1);
}
console.log(`Links in ${count} Markdown files are fine (${exceptions.length} exceptions).`);
