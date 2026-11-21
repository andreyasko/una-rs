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
 * statically, which scripts/budget.mjs measures; the source modules in
 * those chunks go to `.vite/una-first-load.json` for scripts/check-build.mjs.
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
            // The source modules the first load runs, for scripts/check-build.mjs: no Studio
            // module and nothing of UI SDK may be among them. In .vite/, which una-rs never serves.
            const root = process.cwd().replace(/\\/g, '/') + '/';
            const modules = new Set<string>();
            for (const name of first_load) {
                const chunk = bundle[name];
                if (chunk?.type !== 'chunk') continue;
                for (const id of chunk.moduleIds) modules.add(id.replace(/\\/g, '/').replace(root, '').replace(/^\0/, ''));
            }
            this.emitFile({
                type: 'asset',
                fileName: '.vite/una-first-load.json',
                source: JSON.stringify({ chunks: [...first_load], modules: [...modules].sort() }, null, 2) + '\n',
            });
            this.emitFile({
                type: 'asset',
                fileName: 'una-web.json',
                source: JSON.stringify({ format: 1, script_hashes, first_load: [...first_load] }, null, 2) + '\n',
            });
        },
    };
}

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
                // Solid and its router in one chunk. Left to itself the bundler cuts them into
                // three or four first-load chunks (what the lazy UI SDK chunks share with the
                // entry), each compressed on its own: 2.9 KB more on the wire for the same code.
                codeSplitting: { groups: [{ debugName: 'solid', name: (id: string) => (/[\\/]node_modules[\\/](solid-js|@solidjs)[\\/]/.test(id) ? 'solid' : null) }] },
            },
        },
    },
    // UI SDK: one copy of its core for @ui-sdk/solid and the app (its installation notes).
    optimizeDeps: { exclude: ['@ui-sdk/core'] },
    // `npm run dev` beside `una serve`: the API on the same origin, as in production.
    server: {
        proxy: {
            '/api': { target: process.env.UNA_API ?? 'http://127.0.0.1:8080', ws: true },
        },
    },
});
