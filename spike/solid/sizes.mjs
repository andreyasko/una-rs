// Builds web-router in each of the variants docs/web-ui-sdk.md's size table lists and prints their gzipped sizes.
//   cd web-router && npm ci && cd .. && node sizes.mjs [--json out.json]
// Each variant is a production build (Vite's API with the project's vite.config.ts) into a temporary directory,
// with src/main.tsx and src/ui-demo.tsx replaced in memory by the variant's text: nothing in the tree changes.
// Sizes are bytes of `gzip -9 -c`. "first load" is the entry chunk and the chunks it imports statically.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.join(path.dirname(fileURLToPath(import.meta.url)), 'web-router');
const { build } = await import(path.join(root, 'node_modules/vite/dist/node/index.js'));
const main = fs.readFileSync(path.join(root, 'src/main.tsx'), 'utf8');
const ROUTE = /^.*\{ path: '\/ui', component: lazy\(\(\) => import\('\.\/ui-demo'\)\.then\(\(m\) => \(\{ default: m\.UiCheck \}\)\)\) \},\n/m;
if (!ROUTE.test(main)) throw new Error("src/main.tsx no longer has the lazy /ui route this script rewrites");

const mains = {
    /** As committed: /ui is a lazy route. */
    lazy: main,
    /** Before UI SDK: no /ui route. */
    none: main.replace(ROUTE, ''),
    /** /ui imported with the entry. */
    eager: "import { UiCheck } from './ui-demo';\n" + main.replace(ROUTE, "        { path: '/ui', component: UiCheck },\n"),
};

/** A page with only some of the wrappers, each used once as the committed page uses it. */
function page(parts) {
    const has = (p) => parts.includes(p);
    return [
        "import './ui/ui.css';",
        has('combobox') && "import { AsyncCombobox } from './ui/combobox';",
        has('dialog') && "import { Dialog, DialogButton } from './ui/dialog';",
        has('radio') && "import { Choice } from './ui/radio';",
        "const load = async (q: string, signal: AbortSignal) => (await (await fetch('/api/v1/search/profiles?q=' + encodeURIComponent(q), { signal })).json()).map((p: any) => ({ value: p.id, label: p.display_name }));",
        "const text = { loading: 'Searching…', failed: \"Couldn't search.\", count: (n: number) => n + ' people', empty: (q: string) => 'Nobody matches ' + q, show: 'Show people' };",
        "const role = { label: 'Role', name: 'role', defaultValue: 'member', options: [{ value: 'member', label: 'Member' }, { value: 'admin', label: 'Admin' }] };",
        'export function UiCheck() {',
        '    return (',
        '        <main>',
        has('combobox') && '            <AsyncCombobox label="Person" load={load} text={text} />',
        has('dialog') && `            <Dialog trigger="Invite…" title="Invite" closeLabel="Close">${has('radio') ? '<Choice {...role} />' : ''}<DialogButton value="cancel">Cancel</DialogButton></Dialog>`,
        has('radio') && !has('dialog') && '            <Choice {...role} />',
        '        </main>',
        '    );',
        '}',
    ].filter(Boolean).join('\n') + '\n';
}

const VARIANTS = [
    { name: 'Before UI SDK (no /ui route)', main: 'none' },
    { name: 'Combobox, dialog and radio (the committed page), eager', main: 'eager' },
    { name: 'Combobox alone, eager', main: 'eager', page: ['combobox'] },
    { name: 'Dialog alone, eager', main: 'eager', page: ['dialog'] },
    { name: 'Radio alone, eager', main: 'eager', page: ['radio'] },
    { name: 'Dialog and radio, eager', main: 'eager', page: ['dialog', 'radio'] },
    { name: 'Combobox, dialog and radio on a lazy route (as committed)', main: 'lazy' },
    { name: 'Combobox alone, lazy', main: 'lazy', page: ['combobox'] },
    { name: 'Dialog alone, lazy', main: 'lazy', page: ['dialog'] },
    { name: 'Radio alone, lazy', main: 'lazy', page: ['radio'] },
];

const gz = (file) => execFileSync('gzip', ['-9', '-c', file], { maxBuffer: 1 << 26 }).length;

async function measure(v) {
    const out = fs.mkdtempSync(path.join(os.tmpdir(), 'una-sizes-'));
    const replace = {
        [path.join(root, 'src/main.tsx')]: mains[v.main],
        ...(v.page ? { [path.join(root, 'src/ui-demo.tsx')]: page(v.page) } : {}),
    };
    await build({
        root,
        configFile: path.join(root, 'vite.config.ts'),
        logLevel: 'silent',
        build: { outDir: out, emptyOutDir: true },
        plugins: [{ name: 'size-variant', enforce: 'pre', load: (id) => replace[id.split('?')[0]] }],
    });
    const manifest = JSON.parse(fs.readFileSync(path.join(out, '.vite/manifest.json'), 'utf8'));
    const size = (f) => gz(path.join(out, f));
    const entryKey = Object.keys(manifest).find((k) => manifest[k].isEntry);
    const first = new Set();
    (function walk(k) { if (first.has(k)) return; first.add(k); for (const i of manifest[k].imports ?? []) walk(i); })(entryKey);
    const firstJs = [...first].reduce((n, k) => n + size(manifest[k].file), 0);
    const chunk = (match) => Object.entries(manifest).find(([k, c]) => match(k, c) && !first.has(k))?.[1];
    const ui = chunk((k) => k === 'src/ui-demo.tsx');
    const sheet = chunk((k, c) => (c.name ?? k).includes('sheet-presentation'));
    const announce = chunk((k, c) => (c.name ?? k) === 'announce');
    const studio = chunk((k) => k === 'src/studio.tsx');
    const r = {
        variant: v.name,
        firstLoadJs: firstJs,
        firstLoadFiles: [...first].map((k) => manifest[k].file),
        uiChunkJs: ui ? size(ui.file) : null,
        uiChunkCss: ui?.css ? ui.css.reduce((n, f) => n + size(f), 0) : null,
        sheetChunk: sheet ? size(sheet.file) : null,
        announceChunk: announce ? size(announce.file) : null,
        studioChunk: studio ? size(studio.file) : null,
    };
    fs.rmSync(out, { recursive: true, force: true });
    return r;
}

const rows = [];
for (const v of VARIANTS) {
    const r = await measure(v);
    rows.push(r);
    console.log(`${r.variant}: first load ${r.firstLoadJs}; /ui chunk ${r.uiChunkJs ?? '–'} JS + ${r.uiChunkCss ?? '–'} CSS; sheet ${r.sheetChunk ?? '–'}; announce ${r.announceChunk ?? '–'}; studio ${r.studioChunk ?? '–'}`);
}
const out = process.argv.indexOf('--json');
if (out > 0) fs.writeFileSync(process.argv[out + 1], JSON.stringify(rows, null, 2) + '\n');
