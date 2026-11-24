// Checks a build and the sources it was made from. Fails when:
//
// 1. dist/una-web.json doesn't allow exactly the inline scripts
//    dist/index.html runs. una-rs answers every page with
//    `script-src 'self'` plus the hashes in una-web.json (crates/una-web),
//    so an inline script whose hash is missing is blocked in the browser,
//    with nothing failing on the server.
// 2. dist/index.html has an inline style: a <style> element or a style=
//    attribute. una-rs's `style-src 'self'` blocks both, and una-web.json
//    carries script hashes only, so there is no way to allow one.
// 3. A Studio module (anything under src/studio/) is in the first load:
//    Studio is a lazy chunk the member entry never imports statically
//    (review.md, stage 2, "One app, one session").
// 4. A Studio module is reachable from the entry, through static or lazy
//    imports, other than through the Studio gate's lazy import of
//    src/studio/studio.tsx or the command palette's
//    (src/frame/palette.tsx) of src/studio/commands.ts, which each make only
//    for viewers who may open Studio. A member page that imports a Studio module, lazy as the page
//    is, puts it in a chunk members download; the bundler may even move it
//    into a chunk shared with Studio, which that page then imports.
// 5. UI SDK is in the first load: the wrappers load lazily
//    (docs/web-ui-sdk.md, "Lazy by default").
// 6. A file outside src/ui/ imports @ui-sdk: only the wrappers do
//    ("One door").
// 7. A control outside src/ui/ isn't drawn by the primitives: a raw
//    <button> or field, an icon button without a name, or a stylesheet
//    giving a control its own shape or size (scripts/controls.mjs,
//    docs/web-controls.md).
//
// The chunks are the ones the una-manifest plugin (vite.config.ts) lists in
// dist/.vite/una-chunks.json: each with what it imports statically and
// lazily and its source modules, so a Studio module bundled into another
// chunk is caught too. Run after `npm run build`:
//
//   node scripts/check-build.mjs [dist] [--src dir]
//
// scripts/test-checks.mjs runs it over fixtures, and over real builds whose
// entry, or a lazy member page, imports Studio, to show each check can fail.

import { createHash } from 'node:crypto';
import { checkControls } from './controls.mjs';
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { join, relative } from 'node:path';

const args = process.argv.slice(2);
const at = args.indexOf('--src');
const src = at >= 0 ? args.splice(at, 2)[1] : fileURLToPath(new URL('../src/', import.meta.url));
const dist = args[0] ?? fileURLToPath(new URL('../dist/', import.meta.url));

let html;
let manifest;
let graph;
try {
    html = readFileSync(join(dist, 'index.html'), 'utf8');
    manifest = JSON.parse(readFileSync(join(dist, 'una-web.json'), 'utf8'));
    graph = JSON.parse(readFileSync(join(dist, '.vite/una-chunks.json'), 'utf8'));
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

// 2. Inline styles, outside comments and scripts (whose text may say "style=").
const markup = html.replace(/<!--[\s\S]*?-->/g, '').replace(/<script(\s[^>]*)?>[\s\S]*?<\/script>/gi, '<script></script>');
const styles = [...markup.matchAll(/<style[\s>]/gi)].length;
const attributes = [...markup.matchAll(/<[a-z][^>]*\sstyle\s*=/gi)].length;
if (styles > 0) failures.push(`index.html has ${styles} <style> element(s): style-src 'self' blocks them; use a stylesheet`);
if (attributes > 0) failures.push(`index.html has ${attributes} style= attribute(s): style-src 'self' blocks them; use a class`);

// 3 and 5. What the first load runs: the entry and what it imports statically.
const chunks = graph.chunks ?? {};
const reach = (from, follow) => {
    const seen = new Set();
    const visit = (name) => {
        if (!chunks[name] || seen.has(name)) return;
        seen.add(name);
        for (const next of follow(chunks[name])) visit(next);
    };
    if (from) visit(from);
    return seen;
};
const firstLoad = reach(graph.entry, (c) => c.imports);
const modules = [...new Set([...firstLoad].flatMap((name) => chunks[name].modules))].sort();
const isStudio = (m) => /(^|\/)src\/studio\//.test(m);
const studio = modules.filter(isStudio);
if (studio.length > 0) failures.push(`Studio modules in the first load (import them lazily): ${studio.join(', ')}`);
const sdk = modules.filter((m) => /node_modules\/@ui-sdk\//.test(m));
if (sdk.length > 0) failures.push(`UI SDK in the first load (load the wrapper that uses it lazily): ${sdk.slice(0, 5).join(', ')}${sdk.length > 5 ? ` and ${sdk.length - 5} more` : ''}`);

// 4. What members can load: every chunk the entry reaches, statically or lazily, but past the gates'
// lazy imports of Studio. Those edges alone lead into Studio's chunks.
// Each gate is followed only from the chunk of the module that guards it: Studio's from the gate, its
// commands from the palette, which import them only for viewers who may open Studio.
const GATES = { 'src/studio/studio.tsx': 'src/frame/studio-gate.tsx', 'src/studio/commands.ts': 'src/frame/palette.tsx' };
const GATE = 'src/studio/studio.tsx';
const gated = (from, to) => GATES[chunks[to]?.facade] !== undefined && from.modules.includes(GATES[chunks[to].facade]);
const member = reach(graph.entry, (c) => [...c.imports, ...c.dynamicImports.filter((d) => !gated(c, d))]);
const leaked = [...member].flatMap((name) => chunks[name].modules.filter(isStudio).map((m) => `${m} (in ${name})`));
if (leaked.length > 0) failures.push(`Studio modules members can load, outside the lazy imports of ${Object.keys(GATES).join(' and ')} by their gates: ${leaked.join(', ')}`);
if (studio.length === 0 && leaked.length === 0 && !Object.values(chunks).some((c) => c.facade === GATE)) {
    failures.push(`No chunk starts at ${GATE}: the Studio gate's lazy import is gone, or the check needs the gate's new name`);
}

// 6. Only src/ui/ imports UI SDK.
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

// 7. The controls.
failures.push(...checkControls(src));

if (failures.length > 0) {
    for (const f of failures) console.error(f);
    process.exit(1);
}
console.log(`${inline.length} inline script(s), each allowed by its hash in una-web.json; no inline style`);
console.log(`${modules.length} first-load modules: no Studio module, nothing of UI SDK`);
console.log(`${member.size} chunks members can load: no Studio module outside the gates' lazy imports`);
console.log('only src/ui/ imports @ui-sdk');
console.log('every control outside src/ui/ is drawn by the primitives (src/ui/controls.css)');
