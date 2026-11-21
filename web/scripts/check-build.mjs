// Checks a build and the sources it was made from. Fails when:
//
// 1. dist/una-web.json doesn't allow exactly the inline scripts
//    dist/index.html runs. una-rs answers every page with
//    `script-src 'self'` plus the hashes in una-web.json (crates/una-web),
//    so an inline script whose hash is missing is blocked in the browser,
//    with nothing failing on the server.
// 2. A Studio module (anything under src/studio/) is in the first load:
//    Studio is a lazy chunk the member entry never imports statically
//    (review.md, stage 2, "One app, one session").
// 3. UI SDK is in the first load: the wrappers load lazily
//    (docs/web-ui-sdk.md, "Lazy by default").
// 4. A file outside src/ui/ imports @ui-sdk: only the wrappers do
//    ("One door").
//
// The first load's modules are the ones the una-manifest plugin
// (vite.config.ts) lists in dist/.vite/una-first-load.json: the entry chunk
// and every chunk it imports statically, module by module, so a Studio
// module bundled into the entry is caught too. Run after `npm run build`:
//
//   node scripts/check-build.mjs [dist] [--src dir]
//
// scripts/test-checks.mjs runs it over fixtures, and over a real build whose
// entry imports Studio, to show each check can fail.

import { createHash } from 'node:crypto';
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { join, relative } from 'node:path';

const args = process.argv.slice(2);
const at = args.indexOf('--src');
const src = at >= 0 ? args.splice(at, 2)[1] : fileURLToPath(new URL('../src/', import.meta.url));
const dist = args[0] ?? fileURLToPath(new URL('../dist/', import.meta.url));

let html;
let manifest;
let firstLoad;
try {
    html = readFileSync(join(dist, 'index.html'), 'utf8');
    manifest = JSON.parse(readFileSync(join(dist, 'una-web.json'), 'utf8'));
    firstLoad = JSON.parse(readFileSync(join(dist, '.vite/una-first-load.json'), 'utf8'));
} catch (e) {
    console.error(`No build to check (${e.message}): run npm run build first.`);
    process.exit(2);
}

const failures = [];

// 1. Inline scripts and their hashes.
const inline = [];
for (const m of html.matchAll(/<script(\s[^>]*)?>([\s\S]*?)<\/script>/gi)) {
    const attributes = m[1] ?? '';
    if (/\ssrc=/i.test(attributes) || /type=["']?application\/json/i.test(attributes)) continue;
    inline.push('sha256-' + createHash('sha256').update(m[2]).digest('base64'));
}
const listed = new Set(manifest.script_hashes ?? []);
const missing = inline.filter((hash) => !listed.has(hash));
const extra = [...listed].filter((hash) => !inline.includes(hash));
if (missing.length > 0) failures.push(`Inline scripts una-web.json doesn't allow: ${missing.join(', ')} (the CSP would block them: see the una-manifest plugin in vite.config.ts)`);
if (extra.length > 0) failures.push(`Hashes in una-web.json no inline script has: ${extra.join(', ')}`);

// 2 and 3. What the first load runs.
const modules = firstLoad.modules ?? [];
const studio = modules.filter((m) => /(^|\/)src\/studio\//.test(m));
if (studio.length > 0) failures.push(`Studio modules in the first load (import them lazily): ${studio.join(', ')}`);
const sdk = modules.filter((m) => /node_modules\/@ui-sdk\//.test(m));
if (sdk.length > 0) failures.push(`UI SDK in the first load (load the wrapper that uses it lazily): ${sdk.slice(0, 5).join(', ')}${sdk.length > 5 ? ` and ${sdk.length - 5} more` : ''}`);

// 4. Only src/ui/ imports UI SDK.
const IMPORT = /(?:\bfrom\s*|\bimport\s*\(\s*|\bimport\s+)['"](@ui-sdk\/[^'"]*)['"]/g;
const walk = (dir) =>
    readdirSync(dir).flatMap((name) => {
        const path = join(dir, name);
        return statSync(path).isDirectory() ? walk(path) : /\.(tsx?|jsx?|mjs)$/.test(name) ? [path] : [];
    });
for (const file of walk(src)) {
    const rel = relative(src, file).split('\\').join('/');
    if (rel.startsWith('ui/')) continue;
    for (const m of readFileSync(file, 'utf8').matchAll(IMPORT)) failures.push(`${rel} imports ${m[1]}: only src/ui/ may`);
}

if (failures.length > 0) {
    for (const f of failures) console.error(f);
    process.exit(1);
}
console.log(`${inline.length} inline script(s), each allowed by its hash in una-web.json`);
console.log(`${modules.length} first-load modules: no Studio module, nothing of UI SDK`);
console.log('only src/ui/ imports @ui-sdk');
