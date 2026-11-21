// The snapshot guardrail, app side (docs/web-public.md).
//
// una-rs renders pages for guests from minijinja templates
// (crates/una-web/templates/blocks/<renderer>.html), and the app takes the
// page over with a Solid component per template (src/blocks/<renderer>.tsx).
// Each template renders its fixture (crates/una-web/templates/fixtures/) into
// the tree in crates/una-web/templates/snapshots/<renderer>.txt, which
// `cargo test -p una-web` checks; here each component renders the same
// fixture, on the server side of Solid (`renderToString`, compiled for SSR
// as the build compiles it for the DOM), into the same normalized tree
// (scripts/tree.mjs, the twin of the server's). Fails when they differ, when
// a template has no component, and when a component has no template; and
// proves it would, with a component changed on purpose.
//
//   node scripts/test-blocks.mjs

import { readdirSync, readFileSync } from 'node:fs';
import { registerHooks, stripTypeScriptTypes } from 'node:module';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { transform } from '@solidjs/compiler';
import { normalize } from './tree.mjs';

const web = fileURLToPath(new URL('..', import.meta.url));
const templates = fileURLToPath(new URL('../../crates/una-web/templates/', import.meta.url));
const blocks = `${web}src/blocks/`;
const changed = `${web}scripts/fixtures/blocks-changed/`;

// The catalog the components read: the fixture's words, nothing else.
globalThis.__unaWords = {};
const i18n = 'data:text/javascript,' + encodeURIComponent(
    `export const t = (key) => globalThis.__unaWords[key] ?? key;
     export const has = (key) => key in globalThis.__unaWords;
     export const catalog = () => null;`,
);

registerHooks({
    resolve(specifier, context, next) {
        if (/(^|\/)app\/i18n$/.test(specifier)) return { url: i18n, shortCircuit: true };
        if (/^\.\.?\//.test(specifier) && !/\.[cm]?[jt]sx?$/.test(specifier)) {
            for (const ext of ['.tsx', '.ts']) {
                try {
                    return next(`${specifier}${ext}`, context);
                } catch {
                    // Another extension.
                }
            }
        }
        return next(specifier, context);
    },
    load(url, context, next) {
        if (url.endsWith('.tsx')) {
            const source = readFileSync(fileURLToPath(url), 'utf8');
            const { code } = transform(source, { filename: fileURLToPath(url), generate: 'ssr' });
            return { format: 'module', source: stripTypeScriptTypes(code), shortCircuit: true };
        }
        return next(url, context);
    },
});

process.removeAllListeners('warning');
const { renderToString } = await import('@solidjs/web');

let failed = 0;
function expect(name, ok, observed) {
    if (!ok) failed += 1;
    console.log(`${ok ? 'PASS' : 'FAIL'}  ${name}${ok || observed === undefined ? '' : `:\n${observed}`}`);
}

const camel = (name) => name.split('_').map((p) => p[0].toUpperCase() + p.slice(1)).join('');

async function render(file, renderer, fixture) {
    const module = await import(pathToFileURL(file).href);
    const Component = module[camel(renderer)];
    if (typeof Component !== 'function') throw new Error(`${file} exports no ${camel(renderer)}`);
    globalThis.__unaWords = fixture.words;
    return normalize(renderToString(() => Component({ block: fixture.block })));
}

const read = (path) => JSON.parse(readFileSync(path, 'utf8'));
const names = (dir, ext) =>
    readdirSync(dir)
        .filter((f) => f.endsWith(ext))
        .map((f) => f.slice(0, -ext.length));

const fixtures = names(`${templates}fixtures/`, '.json');
const components = names(blocks, '.tsx').filter((n) => n !== 'parts');
expect('every block template has a fixture', fixtures.length >= 12, fixtures.join(', '));

for (const renderer of fixtures) {
    if (!components.includes(renderer)) {
        expect(`${renderer}: the template has a component`, false, `no src/blocks/${renderer}.tsx`);
        continue;
    }
    const fixture = read(`${templates}fixtures/${renderer}.json`);
    let held;
    try {
        held = readFileSync(`${templates}snapshots/${renderer}.txt`, 'utf8');
    } catch {
        expect(`${renderer}: the template has a snapshot`, false, 'cargo test -p una-web writes it (UNA_UPDATE_SNAPSHOTS=1)');
        continue;
    }
    let tree;
    try {
        tree = await render(`${blocks}${renderer}.tsx`, renderer, fixture);
    } catch (e) {
        expect(`${renderer}: the component renders`, false, e.stack);
        continue;
    }
    expect(`${renderer}: the component renders the template's tree`, tree === held, diff(held, tree));
}
for (const renderer of components) {
    expect(`${renderer}: the component has a template`, fixtures.includes(renderer), `no crates/una-web/templates/fixtures/${renderer}.json`);
}

// The guardrail fails for a component that renders another tree: one with a
// class changed, and one that leaves out the byline.
for (const name of names(changed, '.tsx')) {
    const renderer = name.replace(/-.*$/, '');
    const fixture = read(`${templates}fixtures/${renderer}.json`);
    const held = readFileSync(`${templates}snapshots/${renderer}.txt`, 'utf8');
    const tree = await render(`${changed}${name}.tsx`, renderer, fixture);
    expect(`a changed component (${name}) fails the guardrail`, tree !== held);
}

// The two normalizers agree on what doesn't matter, and on what does.
expect(
    'markup that means the same is one tree',
    normalize('<p class="b a b" id=x>Hello <b>world</b> &amp;&#x2f; you</p><!-- c --><img src=\'/i\' alt>') ===
        '<p class="a b" id="x">\n  "Hello"\n  <b>\n    "world"\n  "&/ you"\n<img alt="" src="/i">\n',
);
expect('other markup is another tree', normalize('<p>a</p>') !== normalize('<p>b</p>'));

function diff(held, now) {
    const a = held.split('\n');
    const b = now.split('\n');
    for (let i = 0; i < Math.max(a.length, b.length); i++) {
        if (a[i] !== b[i]) return `line ${i + 1}\n  template:  ${a[i] ?? '(end)'}\n  component: ${b[i] ?? '(end)'}`;
    }
    return '';
}

console.log(failed ? `\n${failed} failed` : '\nall passed');
process.exit(failed ? 1 : 0);
