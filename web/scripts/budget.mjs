// Fails when the JavaScript a first visit loads passes its budget, as the
// server sends it.
//
// The first load is the entry chunk and every chunk it imports statically,
// as Vite's manifest (dist/.vite/manifest.json) records them; lazy routes
// load later and aren't counted. The takeover of a page una-rs rendered
// (docs/web-public.md) waits for more before it renders: the resolved page
// and the message format, with what they import statically, which the
// entry loads beside its own when the page has `una-page`. That set has a
// budget of its own (`--takeover-kb`, 100 KB). Each file counts at the
// larger of what the server's compression makes of it: gzip at level 6 or
// brotli at quality 4 (tower-http's defaults; browsers ask for brotli). The
// CSS a first load waits for is printed beside it but isn't in the budget.
// Run after `npm run build`:
//
//   npm run budget            # 50 KB, 100 KB for the takeover, 56.5 KB for the first view
//   node scripts/budget.mjs --kb 45 --takeover-kb 90 --view-kb 52
//
// The first view adds the lazy chunks the frame asks for at once on every
// page with words (`AT_BOOT`, with what they import statically): the main
// navigation, which draws in the room the first load keeps for it. They
// don't hold up the first paint, but every first visit downloads them, so
// they have a budget of their own (`--view-kb`).
//
// The sync core's worker chunk (scripts/build-sync-core.sh, docs/web-offline.md)
// is reported apart, against a budget of its own (`--sync-kb`, 420 KB): the
// worker's script, the wasm and its JS glue, which the leading tab loads after
// first paint and for signed-in members only, so it is in none of the three
// above. The build
// script names its files in dist/.vite/sync-core.json; without one the
// chunk is reported as not built, and `--require-sync` (CI) fails then. The service worker the same script builds
// (sw.js, stage 5.2) has a line and a budget of its own too (`--sw-kb`, 8 KB).
//
// Lower a budget when the app gets smaller.

import { readFileSync } from 'node:fs';
import { brotliCompressSync, constants, gzipSync } from 'node:zlib';
import { fileURLToPath } from 'node:url';
import { join } from 'node:path';

const args = process.argv.slice(2);
function kbArg(name, fallback) {
    const at = args.indexOf(name);
    const kb = at >= 0 ? Number(args[at + 1]) : fallback;
    if (!Number.isFinite(kb) || kb <= 0) {
        console.error(`${name} takes a positive number`);
        process.exit(2);
    }
    return kb;
}
const budgetKb = kbArg('--kb', 50);
// 100 since 2 December 2026, the owner's call: the takeover sat 10 bytes under 50, and every guest page's <h1> took 0.25 KB more (docs/web-frame.md).
const takeoverKb = kbArg('--takeover-kb', 100);
// 56.5 since 26 December 2026 (58 before): the navigation's chunk has its own icons alone (scripts/icons.mjs), 2.6 KB less.
const viewKb = kbArg('--view-kb', 56.5);
const syncKb = kbArg('--sync-kb', 420);
const swKb = kbArg('--sw-kb', 8);
const requireSync = args.includes('--require-sync');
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

/** The chunks `keys` load before they run: each, and what it imports statically. */
function closure(keys) {
    const files = new Set();
    const styles = new Set();
    const visit = (key) => {
        const chunk = manifest[key];
        if (!chunk || files.has(chunk.file)) return;
        files.add(chunk.file);
        for (const css of chunk.css ?? []) styles.add(css);
        for (const imported of chunk.imports ?? []) visit(imported);
    };
    keys.forEach(visit);
    return { files, styles };
}

/** What the takeover awaits besides the entry: main.tsx and i18n.ts load them before the app renders. */
const TAKEOVER = ['src/pages/resolved.tsx', 'src/app/message.ts', 'src/app/glider.ts'];
for (const key of [...TAKEOVER, ...AT_BOOT]) {
    if (!manifest[key]) {
        console.error(`The manifest has no ${key}: the takeover can't be measured (scripts/budget.mjs, TAKEOVER).`);
        process.exit(2);
    }
}

/** Bytes on the wire: the larger of the two encodings the server may pick. */
const sent = (bytes) =>
    Math.max(
        gzipSync(bytes, { level: 6 }).length,
        brotliCompressSync(bytes, { params: { [constants.BROTLI_PARAM_QUALITY]: 4 } }).length,
    );
const sizes = new Map();
const size = (file) => {
    if (!sizes.has(file)) sizes.set(file, sent(readFileSync(join(dist, file))));
    return sizes.get(file);
};

let over = false;
function measure(name, { files, styles }, shown, limitKb) {
    let total = 0;
    for (const file of files) {
        total += size(file);
        if (!shown.has(file)) console.log(`${(size(file) / 1024).toFixed(1).padStart(7)} KB  ${file}`);
        shown.add(file);
    }
    for (const file of styles) {
        if (!shown.has(file)) console.log(`${(size(file) / 1024).toFixed(1).padStart(7)} KB  ${file} (CSS, not counted)`);
        shown.add(file);
    }
    const kb = total / 1024;
    console.log(`${kb.toFixed(1).padStart(7)} KB  ${name}, compressed (budget ${limitKb} KB)`);
    if (kb > limitKb) {
        console.error(`The ${name} is ${(kb - limitKb).toFixed(1)} KB over its budget.`);
        over = true;
    }
}

const shown = new Set();
measure('first-load JS', closure(entries), shown, budgetKb);
measure('takeover JS (first load and what a rendered page waits for)', closure([...entries, ...TAKEOVER]), shown, takeoverKb);
measure('first-view JS (first load and what the frame asks for at once)', closure([...entries, ...AT_BOOT]), shown, viewKb);

/** The sync worker's chunk, if scripts/build-sync-core.sh put one in this build. */
let sync;
try {
    sync = JSON.parse(readFileSync(join(dist, '.vite/sync-core.json'), 'utf8'));
} catch {
    sync = null;
}
if (sync) {
    const files = new Set([sync.worker, sync.wasm, sync.js].filter(Boolean));
    measure(`sync worker (${sync.variant}: ${sync.worker ? 'script, ' : ''}wasm and glue, after first paint, members only; not in the first load)`, { files, styles: new Set() }, shown, syncKb);
    // The service worker (stage 5.2): registered after first paint by a member's page, fetched by the browser beside it.
    if (sync.sw) measure('service worker (sw.js, registered after first paint, members only)', { files: new Set([sync.sw]), styles: new Set() }, shown, swKb);
} else {
    console.log('    -    sync worker: not built (scripts/build-sync-core.sh)');
    if (requireSync) {
        console.error('No sync worker chunk in the build (dist/.vite/sync-core.json): run scripts/build-sync-core.sh after npm run build.');
        process.exit(2);
    }
}
if (over) process.exit(1);
