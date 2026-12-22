import { createHash } from 'node:crypto';
import { defineConfig, type Plugin } from 'vite';
import solid from '@solidjs/vite-plugin';

/**
 * Writes `una-web.json` beside the build: what una-rs reads from it besides
 * the files themselves (crates/una-web). `script_hashes` are the CSP hashes
 * of the inline scripts in index.html, which una-rs adds to `script-src`;
 * there are none today, and an inline script added later is allowed by its
 * hash with no change to the server: index.html has one, the theme
 * bootstrap. `first_load` is the entry chunk and what it imports
 * statically, which scripts/budget.mjs measures; the chunk graph, with
 * each chunk's source modules, goes to `.vite/una-chunks.json` for
 * scripts/check-build.mjs.
 */
function unaManifest(): Plugin {
    return {
        name: 'una-manifest',
        apply: 'build',
        // After Vite's own HTML plugin, which adds index.html to the bundle
        // in its generateBundle: before it, there is no page to read the
        // inline scripts of, and script_hashes would always be empty.
        enforce: 'post',
        generateBundle(_, bundle) {
            const html = bundle['index.html'];
            if (!html || html.type !== 'asset') this.error('una-manifest: no index.html in the bundle');
            const source = String(html.source);
            const script_hashes: string[] = [];
            for (const m of source.matchAll(/<script(\s[^>]*)?>([\s\S]*?)<\/script>/gi)) {
                const attributes = m[1] ?? '';
                // Files and data run nothing inline.
                if (/\ssrc=/i.test(attributes) || /type=["']?application\/json/i.test(attributes)) continue;
                script_hashes.push('sha256-' + createHash('sha256').update(m[2]).digest('base64'));
            }
            const entry = Object.values(bundle).find((c) => c.type === 'chunk' && c.isEntry);
            const first_load = new Set<string>();
            const visit = (name: string) => {
                const chunk = bundle[name];
                if (!chunk || chunk.type !== 'chunk' || first_load.has(name)) return;
                first_load.add(name);
                chunk.imports.forEach(visit);
            };
            if (entry) visit(entry.fileName);
            // Every chunk with what it imports, statically and lazily, and its source modules, for
            // scripts/check-build.mjs: no Studio module and nothing of UI SDK may be in the first load, and no
            // Studio module may be reachable from the entry but through the Studio gate's lazy import. In .vite/,
            // which una-rs never serves.
            const root = process.cwd().replace(/\\/g, '/') + '/';
            const rel = (id: string) => id.replace(/\\/g, '/').replace(root, '').replace(/^\0/, '');
            const chunks: Record<string, { imports: string[]; dynamicImports: string[]; facade: string | null; modules: string[] }> = {};
            for (const c of Object.values(bundle)) {
                if (c.type !== 'chunk') continue;
                chunks[c.fileName] = {
                    imports: c.imports,
                    dynamicImports: c.dynamicImports,
                    facade: c.facadeModuleId ? rel(c.facadeModuleId) : null,
                    modules: c.moduleIds.map(rel).sort(),
                };
            }
            this.emitFile({
                type: 'asset',
                fileName: '.vite/una-chunks.json',
                source: JSON.stringify({ entry: entry?.fileName ?? null, chunks }, null, 2) + '\n',
            });
            this.emitFile({
                type: 'asset',
                fileName: 'una-web.json',
                source: JSON.stringify({ format: 1, script_hashes, first_load: [...first_load] }, null, 2) + '\n',
            });
        },
    };
}

// `npm run dev`: where una serve listens (UNA_API), and the origin it trusts, its http.public_url: read from
// UNA_HTTP__PUBLIC_URL, the variable una serve itself reads, with both defaults una.example.toml's.
const api = new URL(process.env.UNA_API ?? 'http://127.0.0.1:8080').origin;
const trusted = new URL(process.env.UNA_HTTP__PUBLIC_URL ?? 'http://localhost:8080').origin;

export default defineConfig({
    plugins: [solid(), unaManifest()],
    build: {
        target: 'es2022',
        // Hashed names under assets/, which una-rs caches for a year.
        assetsDir: 'assets',
        manifest: true,
        modulePreload: { polyfill: false },
        rolldownOptions: {
            output: {
                // Solid in one chunk, with the app's own small modules every page loads. Left to itself the bundler cuts them into
                // three or four first-load chunks (what the lazy UI SDK chunks share with the
                // entry), each compressed on its own: 2.9 KB more on the wire for the same code. The router is
                // the app's own (src/app/router.tsx).
                // The beam and the orb (src/ui) in one lazy chunk: apart they are six files, which the entry's list of
                // chunks names for every screen that shows one, and the first view has no room for the names.
                codeSplitting: { groups: [{ debugName: 'solid', name: (id: string) => (/[\\/]node_modules[\\/](solid-js|@solidjs)[\\/]/.test(id) || /[\\/]src[\\/]app[\\/](api|i18n|boot|message-simple|storage|notify|chunks|embedded|navigation|session|site)\.ts$/.test(id) ? 'solid' : null) }, { debugName: 'busy', name: (id: string) => (/[\\/]src[\\/]ui[\\/](orb|orb-frames|wait|beam|effects)\.(tsx?|css)$/.test(id) ? 'busy' : null) }] },
            },
        },
    },
    // UI SDK: one copy of its core for @ui-sdk/solid and the app (its installation notes).
    optimizeDeps: { exclude: ['@ui-sdk/core'] },
    // `npm run dev` beside `una serve`: the API on the same origin, as in production. The proxy would pass
    // the browser's Origin (http://localhost:5173) through, which una-rs refuses on writes, sign-in and the
    // socket's handshake (403 origin_not_allowed) unless its config names the dev server; so the page's own
    // origin is rewritten to the one una-rs trusts. Only that one: a request from another site keeps its Origin and is
    // refused as it would be in production. A build is served by una-rs itself, with no proxy.
    server: {
        proxy: {
            '/api': {
                target: api,
                ws: true,
                configure: (proxy) => {
                    type Incoming = { headers: { origin?: string; host?: string } };
                    const rewrite = (out: { setHeader(name: string, value: string): void }, req: Incoming) => {
                        if (req.headers.origin && req.headers.origin === `http://${req.headers.host}`) out.setHeader('origin', trusted);
                    };
                    const events = proxy as unknown as { on(event: string, f: (out: never, req: never) => void): void };
                    events.on('proxyReq', rewrite);
                    events.on('proxyReqWs', rewrite);
                },
            },
        },
    },
});
