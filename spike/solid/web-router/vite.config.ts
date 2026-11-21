import { defineConfig, type Plugin } from 'vite';
import solid from '@solidjs/vite-plugin';

/** Writes sw.js with the build's files, so the worker can cache them ahead of time. */
function serviceWorker(): Plugin {
    return {
        name: 'una-sw',
        apply: 'build',
        async generateBundle(_, bundle) {
            const files = Object.keys(bundle).filter((f) => f.startsWith('assets/')).map((f) => '/' + f);
            const fs = await import('node:fs/promises');
            const src = await fs.readFile(new URL('./src/sw.js', import.meta.url), 'utf8');
            const version = files.join('|').length.toString(36) + '-' + files.map((f) => f.slice(-14, -3)).join('').slice(0, 24);
            this.emitFile({
                type: 'asset',
                fileName: 'sw.js',
                source: `const PRECACHE = ${JSON.stringify(['/app-shell', ...files])};\nconst VERSION = ${JSON.stringify(version)};\n${src}`,
            });
        },
    };
}

export default defineConfig({
    plugins: [solid(), serviceWorker()],
    build: { target: 'es2022', manifest: true, modulePreload: { polyfill: false } },
    // UI SDK: one copy of its core for @ui-sdk/solid and the app (its installation notes).
    optimizeDeps: { exclude: ['@ui-sdk/core'] },
    server: { proxy: { '/api': 'http://127.0.0.1:8130' } },
});
