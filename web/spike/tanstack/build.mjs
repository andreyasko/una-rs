// Bundles app.js (minified, ES module) into dist/ and prints its sizes, with TanStack DB alone and the outbox
// package alone for scale (docs/stage5-spike.md). Not part of the app.
import { build } from 'esbuild';
import { brotliCompressSync, constants, gzipSync } from 'node:zlib';
import { writeFileSync, mkdirSync } from 'node:fs';

const opts = { bundle: true, minify: true, format: 'esm', target: 'es2022', platform: 'browser', define: { 'process.env.NODE_ENV': '"production"' }, write: false, logLevel: 'error' };
const size = (label, code) => {
    const buf = Buffer.from(code);
    const gz = gzipSync(buf, { level: 9 }).length;
    const br = brotliCompressSync(buf, { params: { [constants.BROTLI_PARAM_QUALITY]: 11 } }).length;
    console.log(`${label.padEnd(34)} raw ${String(buf.length).padStart(8)}  gzip ${String(gz).padStart(7)}  brotli ${String(br).padStart(7)}`);
};
mkdirSync('dist', { recursive: true });
const app = await build({ ...opts, entryPoints: ['app.js'] });
writeFileSync('dist/app.js', app.outputFiles[0].contents);
size('the flow (app.js, bundled)', app.outputFiles[0].text);
for (const [label, code] of [
    ['@tanstack/db as app.js uses it', "export { createCollection, createIndexedDB, createLiveQueryCollection, createTransaction, eq, indexedDBCollectionOptions, localOnlyCollectionOptions } from '@tanstack/db'"],
    ['@tanstack/offline-transactions', "export { startOfflineExecutor } from '@tanstack/offline-transactions'"],
]) {
    const out = await build({ ...opts, stdin: { contents: code, resolveDir: '.', loader: 'js' } });
    size(label, out.outputFiles[0].text);
}
