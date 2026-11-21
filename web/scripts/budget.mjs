// Fails when the JavaScript a first visit loads passes its budget, as the
// server sends it.
//
// The first load is the entry chunk and every chunk it imports statically,
// as Vite's manifest (dist/.vite/manifest.json) records them; lazy routes
// load later and aren't counted. Each file counts at the larger of what the
// server's compression makes of it: gzip at level 6 or brotli at quality 4
// (tower-http's defaults; browsers ask for brotli). The CSS a first load
// waits for is printed beside it but isn't in the budget.
//
// The first view adds the lazy chunks the frame asks for at once on every
// page with words (`AT_BOOT`, with what they import statically): the main
// navigation, which draws in the room the first load keeps for it. They
// don't hold up the first paint, but every first visit downloads them, so
// they have a budget of their own (`--view-kb`) and are never left out of
// the figure. Run after `npm run build`:
//
//   npm run budget            # 50 KB, and 57 KB for the first view
//   node scripts/budget.mjs --kb 45 --view-kb 52
//
// docs/review.md (web client track) sets the budget; lower it when the app
// gets smaller.

import { readFileSync } from 'node:fs';
import { brotliCompressSync, constants, gzipSync } from 'node:zlib';
import { fileURLToPath } from 'node:url';
import { join } from 'node:path';

const args = process.argv.slice(2);
const at = args.indexOf('--kb');
const budgetKb = at >= 0 ? Number(args[at + 1]) : 50;
const viewAt = args.indexOf('--view-kb');
const viewBudgetKb = viewAt >= 0 ? Number(args[viewAt + 1]) : 57;
if (![budgetKb, viewBudgetKb].every((n) => Number.isFinite(n) && n > 0)) {
    console.error('--kb and --view-kb take a positive number');
    process.exit(2);
}
/** The lazy modules the frame imports at once, on every page with words (src/frame/frame.tsx). */
const AT_BOOT = ['src/frame/nav.tsx'];

const dist = fileURLToPath(new URL('../dist/', import.meta.url));
let manifest;
try {
    manifest = JSON.parse(readFileSync(join(dist, '.vite/manifest.json'), 'utf8'));
} catch (e) {
    console.error(`No build to measure (${e.message}): run npm run build first.`);
    process.exit(2);
}

const entries = Object.keys(manifest).filter((key) => manifest[key].isEntry);
if (entries.length === 0) {
    console.error('The manifest names no entry chunk.');
    process.exit(2);
}

const files = new Set();
const styles = new Set();
const visit = (key, into = files) => {
    const chunk = manifest[key];
    if (!chunk || files.has(chunk.file) || into.has(chunk.file)) return;
    into.add(chunk.file);
    for (const css of chunk.css ?? []) styles.add(css);
    for (const imported of chunk.imports ?? []) visit(imported, into);
};
entries.forEach((key) => visit(key));
const atBoot = new Set();
for (const key of AT_BOOT) {
    if (!manifest[key]) {
        console.error(`${key} isn't in the manifest: update AT_BOOT in scripts/budget.mjs.`);
        process.exit(2);
    }
    visit(key, atBoot);
}

/** Bytes on the wire: the larger of the two encodings the server may pick. */
const sent = (bytes) =>
    Math.max(
        gzipSync(bytes, { level: 6 }).length,
        brotliCompressSync(bytes, { params: { [constants.BROTLI_PARAM_QUALITY]: 4 } }).length,
    );

let total = 0;
for (const file of files) {
    const size = sent(readFileSync(join(dist, file)));
    total += size;
    console.log(`${(size / 1024).toFixed(1).padStart(7)} KB  ${file}`);
}
for (const file of styles) {
    const size = sent(readFileSync(join(dist, file)));
    console.log(`${(size / 1024).toFixed(1).padStart(7)} KB  ${file} (CSS, not counted)`);
}
const kb = total / 1024;
console.log(`${kb.toFixed(1).padStart(7)} KB  first-load JS, compressed (budget ${budgetKb} KB)`);
let view = total;
for (const file of atBoot) {
    const size = sent(readFileSync(join(dist, file)));
    view += size;
    console.log(`${(size / 1024).toFixed(1).padStart(7)} KB  ${file} (asked at once)`);
}
const viewKb = view / 1024;
console.log(`${viewKb.toFixed(1).padStart(7)} KB  first-view JS, with what the frame asks for at once (budget ${viewBudgetKb} KB)`);
let over = false;
if (kb > budgetKb) {
    console.error(`The first load is ${(kb - budgetKb).toFixed(1)} KB over its budget.`);
    over = true;
}
if (viewKb > viewBudgetKb) {
    console.error(`The first view is ${(viewKb - viewBudgetKb).toFixed(1)} KB over its budget.`);
    over = true;
}
if (over) process.exit(1);
