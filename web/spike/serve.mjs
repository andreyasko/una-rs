// A static server for the stage 5 spike's pages (docs/stage5-spike.md): web/spike as the root, with the MIME
// types a module worker and WebAssembly need. No COOP/COEP headers: OPFS sync access handles in a dedicated
// worker don't need cross-origin isolation, and the check proves it. Not part of the app.
//
// Under /csp-app/ and /csp-wasm/ the same files carry a Content Security Policy on every answer, as una-web sends
// the app's (crates/una-web/src/csp.rs): `script-src 'self'` with the page's inline scripts allowed by their
// hashes, and under /csp-wasm/ `'wasm-unsafe-eval'` besides (the gate's CSP check).
//
//   PORT=8309 node web/spike/serve.mjs
import { createServer } from 'node:http';
import { createHash } from 'node:crypto';
import { readFile, stat } from 'node:fs/promises';
import { extname, join, normalize } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = fileURLToPath(new URL('.', import.meta.url));
const TYPES = {
    '.html': 'text/html; charset=utf-8',
    '.js': 'text/javascript; charset=utf-8',
    '.mjs': 'text/javascript; charset=utf-8',
    '.json': 'application/json',
    '.wasm': 'application/wasm',
};

/** The app's policy (crates/una-web/src/csp.rs) for a page whose inline scripts are `body`'s, and wasm if `wasm`. */
function policy(body, wasm) {
    const hashes = [...body.toString('utf8').matchAll(/<script[^>]*>([\s\S]*?)<\/script>/g)]
        .filter((m) => m[1].trim())
        .map((m) => ` 'sha256-${createHash('sha256').update(m[1]).digest('base64')}'`)
        .join('');
    return (
        `default-src 'self'; script-src 'self'${wasm ? " 'wasm-unsafe-eval'" : ''}${hashes}; style-src 'self'; ` +
        "img-src 'self' data: blob: https:; media-src 'self' blob: https:; connect-src 'self'; object-src 'none'; " +
        "base-uri 'self'; form-action 'self'; frame-ancestors 'none'"
    );
}

export function serve(port = Number(process.env.PORT ?? 8309)) {
    const server = createServer(async (req, res) => {
        let path = normalize(decodeURIComponent(new URL(req.url, 'http://x').pathname)).replace(/^(\.\.[/\\])+/, '');
        const csp = path.match(/^\/csp-(app|wasm)\//)?.[1];
        if (csp) path = path.slice(`/csp-${csp}`.length);
        let file = join(ROOT, path);
        try {
            if ((await stat(file)).isDirectory()) file = join(file, 'index.html');
            const body = await readFile(file);
            // Cacheable, as built assets are: a reopen then reads them (and V8's compiled wasm) from the cache. Each
            // cold run is a fresh profile with an empty cache.
            const headers = { 'content-type': TYPES[extname(file)] ?? 'application/octet-stream', 'cache-control': 'public, max-age=3600' };
            if (csp) headers['content-security-policy'] = policy(body, csp === 'wasm');
            res.writeHead(200, headers);
            res.end(body);
        } catch {
            res.writeHead(404).end('not found');
        }
    });
    return new Promise((resolve) => server.listen(port, '127.0.0.1', () => resolve(server)));
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
    await serve();
    console.log(`http://localhost:${process.env.PORT ?? 8309}/`);
}
