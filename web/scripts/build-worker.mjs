// Builds the sync worker's script (src/sync/worker.ts, docs/web-offline.md, "The worker") into one ES module that
// names the core's glue and wasm by the hashed paths scripts/build-sync-core.sh gave them. That script runs this
// once the core's files are in dist:
//
//   node web/scripts/build-worker.mjs /assets/sync-core-<hash>.js /assets/sync-core-<hash>.wasm web/dist/sync-worker.js
//
// The script stays at one path (una-web answers it `no-cache`, with a CSP of its own that allows WebAssembly), so a
// page needn't know the core's hashes; what it names changes with every build of the core.

import { writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { build } from 'vite';

const [glue, wasm, out] = process.argv.slice(2);
if (!glue?.startsWith('/') || !wasm?.startsWith('/') || !out) {
    console.error('usage: node scripts/build-worker.mjs /assets/<glue>.js /assets/<core>.wasm <out>');
    process.exit(2);
}

const root = fileURLToPath(new URL('..', import.meta.url));
const result = await build({
    root,
    configFile: false,
    logLevel: 'warn',
    publicDir: false,
    define: { __UNA_SYNC_GLUE__: JSON.stringify(glue), __UNA_SYNC_WASM__: JSON.stringify(wasm) },
    build: {
        write: false,
        minify: true,
        target: 'es2022',
        copyPublicDir: false,
        reportCompressedSize: false,
        lib: { entry: 'src/sync/worker.ts', formats: ['es'], fileName: () => 'sync-worker.js' },
        // Lib mode leaves an ES module's whitespace for whoever bundles it next; nothing does.
        rolldownOptions: { output: { minify: true } },
    },
});
const chunks = (Array.isArray(result) ? result : [result]).flatMap((r) => r.output).filter((o) => o.type === 'chunk');
if (chunks.length !== 1) {
    console.error(`the worker should be one chunk, not ${chunks.length}: ${chunks.map((c) => c.fileName).join(', ')}`);
    process.exit(1);
}
writeFileSync(out, chunks[0].code);
