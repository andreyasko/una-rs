// Builds the service worker (src/sync/sw.ts, docs/web-offline.md, "The service worker") into dist/sw.js: one classic
// script, naming this build (an id of its shell, its files and the sync worker's script, so every build's worker is
// new bytes and the browser installs it) and the files it keeps: every JS and CSS file of the build but Studio's
// (a chunk all of whose modules are src/studio/ or UI SDK's), and the sync core's glue and wasm.
// scripts/build-sync-core.sh runs it once the core and the sync worker's script are in the build, and names it in
// .vite/sync-core.json (`sw`), which una-web checks at start:
//
//   node web/scripts/build-sw.mjs [web/dist]
//
// It stays at one path, /sw.js, in every build: the worker's scope is the whole site, and una-web answers it
// `no-cache`, so a deploy's new worker is seen at the next page's check.

import { createHash } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { build } from 'vite';

const root = fileURLToPath(new URL('..', import.meta.url));
const dist = resolve(process.argv[2] ?? join(root, 'dist'));
const read = (path) => readFileSync(join(dist, path));
const json = (path) => JSON.parse(read(path).toString('utf8'));

const manifest = json('.vite/manifest.json');
const chunks = json('.vite/una-chunks.json').chunks;
const sync = json('.vite/sync-core.json');
if (!sync.worker || !sync.js || !sync.wasm) {
    console.error('build-sw: .vite/sync-core.json names no sync worker: run scripts/build-sync-core.sh');
    process.exit(2);
}

/** A chunk that is Studio's alone: what only Studio loads, which no page a member opens offline needs. */
const studio = (file) => {
    const modules = chunks[file]?.modules ?? [];
    return modules.length > 0 && modules.every((m) => m.startsWith('src/studio/') || m.includes('node_modules/@ui-sdk/'));
};
const files = new Set();
for (const chunk of Object.values(manifest)) {
    if (!chunk.file.startsWith('assets/') || studio(chunk.file)) continue;
    if (/\.(js|css)$/.test(chunk.file)) files.add(chunk.file);
    for (const css of chunk.css ?? []) files.add(css);
}
files.add(sync.js);
files.add(sync.wasm);
const precache = [...files].sort().map((f) => `/${f}`);

const id = createHash('sha256');
id.update(read('index.html'));
id.update(JSON.stringify(precache));
id.update(read(sync.worker));
const buildId = id.digest('hex').slice(0, 16);

const result = await build({
    root,
    configFile: false,
    logLevel: 'warn',
    publicDir: false,
    define: { __UNA_BUILD__: JSON.stringify(buildId), __UNA_PRECACHE__: JSON.stringify(precache) },
    build: {
        write: false,
        minify: true,
        target: 'es2022',
        copyPublicDir: false,
        reportCompressedSize: false,
        // A classic script: every browser with service workers runs one, and module workers aren't everywhere.
        lib: { entry: 'src/sync/sw.ts', formats: ['iife'], name: 'unaServiceWorker', fileName: () => 'sw.js' },
        rolldownOptions: { output: { minify: true } },
    },
});
const out = (Array.isArray(result) ? result : [result]).flatMap((r) => r.output).filter((o) => o.type === 'chunk');
if (out.length !== 1) {
    console.error(`build-sw: the worker should be one chunk, not ${out.length}`);
    process.exit(1);
}
writeFileSync(join(dist, 'sw.js'), out[0].code);
writeFileSync(join(dist, '.vite/sync-core.json'), JSON.stringify({ ...sync, sw: 'sw.js' }, null, 2) + '\n');
const bytes = precache.reduce((n, f) => n + read(f.slice(1)).length, 0);
console.log(`sw.js: build ${buildId}, ${precache.length} files to keep (${(bytes / 1024).toFixed(0)} KB raw)`);
