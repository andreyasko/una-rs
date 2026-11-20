// Fails when the JavaScript a first visit loads passes its budget, gzipped.
//
// The first load is the entry chunk and every chunk it imports statically,
// as Vite's manifest (dist/.vite/manifest.json) records them; lazy routes
// load later and aren't counted. Run after `npm run build`:
//
//   npm run budget            # 50 KB
//   node scripts/budget.mjs --kb 45
//
// docs/review.md (web client track) sets the budget; lower it when the app
// gets smaller.

import { readFileSync } from 'node:fs';
import { gzipSync } from 'node:zlib';
import { fileURLToPath } from 'node:url';
import { join } from 'node:path';

const args = process.argv.slice(2);
const at = args.indexOf('--kb');
const budgetKb = at >= 0 ? Number(args[at + 1]) : 50;
if (!Number.isFinite(budgetKb) || budgetKb <= 0) {
    console.error('--kb takes a positive number');
    process.exit(2);
}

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
const visit = (key) => {
    const chunk = manifest[key];
    if (!chunk || files.has(chunk.file)) return;
    files.add(chunk.file);
    for (const imported of chunk.imports ?? []) visit(imported);
};
entries.forEach(visit);

let total = 0;
for (const file of files) {
    const bytes = readFileSync(join(dist, file));
    const gzipped = gzipSync(bytes, { level: 9 }).length;
    total += gzipped;
    console.log(`${(gzipped / 1024).toFixed(1).padStart(7)} KB  ${file}`);
}
const kb = total / 1024;
console.log(`${kb.toFixed(1).padStart(7)} KB  first load, gzipped (budget ${budgetKb} KB)`);
if (kb > budgetKb) {
    console.error(`The first load is ${(kb - budgetKb).toFixed(1)} KB over its budget.`);
    process.exit(1);
}
