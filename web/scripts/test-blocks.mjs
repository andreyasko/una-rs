// The snapshot guardrail, app side (docs/web-public.md).
//
// una-rs renders pages for guests from minijinja templates
// (crates/una-web/templates/blocks/<renderer>.html), and the app takes the
// page over with a Solid component per template (src/blocks/<renderer>.tsx).
// Each template renders its fixtures (crates/una-web/templates/fixtures/
// <renderer>.json and <renderer>.<case>.json, one for each branch) into the
// trees in crates/una-web/templates/snapshots/<renderer>[.<case>].txt, which
// `cargo test -p una-web` checks; here each component renders the same
// fixtures, on the server side of Solid (`renderToString`, compiled for SSR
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

// Code loaded on intent (frame/intent.tsx): a render on the server draws the stand-in, which loads nothing, so the
// boot that loading needs (app/boot.ts, the browser's) stays out.
const chunks = 'data:text/javascript,' + encodeURIComponent(
    `export const pressed = (load) => ({ get: load });
     export const failed = () => {};
     export const patient = (load) => load;
     export const newBuild = () => Promise.resolve(false);`,
);

registerHooks({
    resolve(specifier, context, next) {
        if (/(^|\/)app\/i18n$/.test(specifier)) return { url: i18n, shortCircuit: true };
        if (/(^|\/)app\/chunks$/.test(specifier)) return { url: chunks, shortCircuit: true };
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

// `media` and `media.video`: the renderer is the name to its first dot.
const fixtures = names(`${templates}fixtures/`, '.json');
const rendererOf = (name) => name.split('.')[0];
const renderers = [...new Set(fixtures.map(rendererOf))];
// Not a block of their own: what the blocks share, and what the page's header shows of one (templates/subject.html),
// and a group's card's picture, which profiles.html draws in place.
const SHARED = new Set(['parts', 'subject', 'group-cover']);
const components = names(blocks, '.tsx').filter((n) => !SHARED.has(n));
expect('every block template has a fixture', renderers.length >= 12, renderers.join(', '));
expect('some templates have a fixture for each branch', fixtures.length > renderers.length, fixtures.join(', '));

for (const name of fixtures) {
    const renderer = rendererOf(name);
    if (!components.includes(renderer)) {
        expect(`${name}: the template has a component`, false, `no src/blocks/${renderer}.tsx`);
        continue;
    }
    const fixture = read(`${templates}fixtures/${name}.json`);
    let held;
    try {
        held = readFileSync(`${templates}snapshots/${name}.txt`, 'utf8');
    } catch {
        expect(`${name}: the template has a snapshot`, false, 'cargo test -p una-web writes it (UNA_UPDATE_SNAPSHOTS=1)');
        continue;
    }
    let tree;
    try {
        tree = await render(`${blocks}${renderer}.tsx`, renderer, fixture);
    } catch (e) {
        expect(`${name}: the component renders`, false, e.stack);
        continue;
    }
    expect(`${name}: the component renders the template's tree`, tree === held, diff(held, tree));
}
for (const renderer of components) {
    expect(`${renderer}: the component has a template`, renderers.includes(renderer), `no crates/una-web/templates/fixtures/${renderer}.json`);
}

// The guardrail fails for a component that renders another tree: one with a
// class changed, one that leaves out the byline, and one whose video differs
// (a branch only a second fixture reaches). `<fixture>-<what>.tsx`.
for (const name of names(changed, '.tsx')) {
    const fixtureName = name.replace(/-.*$/, '');
    const renderer = rendererOf(fixtureName);
    const fixture = read(`${templates}fixtures/${fixtureName}.json`);
    const held = readFileSync(`${templates}snapshots/${fixtureName}.txt`, 'utf8');
    const tree = await render(`${changed}${name}.tsx`, renderer, fixture);
    expect(`a changed component (${name}) fails the guardrail`, tree !== held);
}

// What a page is about, by the server's rule (crates/una-web/src/public/subject.rs, which reads the same cases).
{
    const { nobodyThere, refused } = await import(new URL('../src/blocks/refused.ts', import.meta.url));
    const cases = read(fileURLToPath(new URL('fixtures/page-subjects.json', import.meta.url)));
    for (const { why, cells, status } of cases) {
        const said = refused({ cells });
        expect(`what a page is about: ${why}`, (said?.status ?? null) === status && nobodyThere({ cells }) === (status === 404), said);
    }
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
