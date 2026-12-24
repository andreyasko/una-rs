// What a list keeps past its first page and across Back, and how a change made anywhere in the tab reaches its rows
// (src/lists/controls.tsx, `useMore`, and src/lists/kept.ts), in Node, with the app's words, router and requests
// stood in for.
//
//   node scripts/test-lists.mjs
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createRequire, registerHooks, stripTypeScriptTypes } from 'node:module';
import { fileURLToPath, pathToFileURL } from 'node:url';

const req = createRequire(import.meta.url);
const { transform } = await import(pathToFileURL(req.resolve('@solidjs/compiler')));
const data = (s) => 'data:text/javascript,' + encodeURIComponent(s);
/** The list's requests for a next page, answered by the test; and whether the page came by Back. */
const answers = (globalThis.answers = []);
const arrival = (globalThis.arrival = { back: false });
globalThis.history = { state: { i: 0 } };
globalThis.requestAnimationFrame = (f) => f();
globalThis.document = { querySelector: () => null };
globalThis.CSS = { escape: (x) => x };
// Node gets Solid's server build, where nothing is read again: the browser's instead.
const solid = pathToFileURL(req.resolve('solid-js').replace(/server\.(c?js)$/, 'solid.js')).href;
const web = ['ssr', 'escape', 'createComponent', 'ssrElement', 'ssrAttribute', 'ssrHydrationKey', 'ssrStyle', 'ssrClassName', 'ssrGroup', 'mergeProps', 'memo', 'Show'];
const stubs = [
    [/^solid-js$/, solid],
    [/app\/i18n$/, data('export const t = (k) => k; export const has = () => true;')],
    [/app\/router$/, data('export const arrival = globalThis.arrival;')],
    [/more-page$/, data('export const morePage = (e, c) => new Promise((r) => globalThis.answers.push({ e, c, r }));')],
    [/^@solidjs\/web$/, data(web.map((n) => `export const ${n} = () => {};`).join(''))],
];
registerHooks({
    resolve(specifier, context, next) {
        for (const [re, url] of stubs) if (re.test(specifier)) return { url, shortCircuit: true };
        if (/^\.\.?\//.test(specifier) && !/\.[cm]?[jt]sx?$/.test(specifier))
            for (const e of ['.tsx', '.ts']) {
                try {
                    return next(`${specifier}${e}`, context);
                } catch {}
            }
        return next(specifier, context);
    },
    load(url, context, next) {
        if (!url.endsWith('controls.tsx')) return next(url, context);
        // Its button isn't pressed here: what it calls is read from outside.
        const was = readFileSync(fileURLToPath(url), 'utf8');
        const src = was.replace('return { items, count, next, busy, More };', 'return { items, count, next, busy, More, load, failed };');
        assert.notEqual(src, was, 'useMore answers what this test reads');
        const { code } = transform(src, { filename: fileURLToPath(url), generate: 'ssr' });
        return { format: 'module', source: stripTypeScriptTypes(code), shortCircuit: true };
    },
});
const S = await import('solid-js');
const { useMore } = await import('../src/lists/controls.tsx');
const K = await import('../src/lists/kept.ts');
const { tell } = await import('../src/social/bus.ts');

const row = (id, x = {}) => ({ id: String(id), title: `t${id}`, stats: { score: 1, comments: 2 }, viewer: { vote: null }, ...x });
const page = (ids, next) => ({ items: ids.map((i) => row(i)), next_cursor: next ?? null });
const tick = () => new Promise((r) => setTimeout(r, 5));
function mount(block) {
    let out, dispose;
    const [b, setB] = S.createSignal(block);
    S.createRoot((d) => {
        dispose = d;
        out = useMore({ get block() { return b(); }, search: '' });
        S.createEffect(out.items, () => {});
    });
    S.flush();
    return { ...out, set: (v) => (setB(() => v), S.flush()), dispose };
}
const ids = (l) => l.items().map((x) => x.id).join();
/** Reads the next page, answered with `answer`. */
async function more(l, answer) {
    const p = l.load(true);
    await tick();
    answers.pop().r(answer);
    await p;
    await tick();
    S.flush();
}

const tests = [];
const test = (name, run) => tests.push([name, run]);

test('a list’s next pages are added, no item twice, and a newer first page keeps them', async () => {
    const l = mount({ endpoint: '/a', data: page([1, 2, 3], 'c1') });
    await more(l, page([3, 4, 5], 'c2'));
    assert.equal(ids(l), '1,2,3,4,5');
    l.set({ endpoint: '/a', data: page([9, 1, 2], 'c1b') });
    assert.equal(ids(l), '9,1,2,3,4,5', 'the row pushed off the first page stays too');
    l.dispose();
});

test('an answer that comes after the list changed is dropped, and leaves nothing busy or failed', async () => {
    const l = mount({ endpoint: '/b', data: page([1, 2, 3], 'c1') });
    const p = l.load(true);
    await tick();
    const late = answers.pop();
    l.set({ endpoint: '/c', data: page([20, 21], 'x') });
    assert.equal(l.busy(), false);
    late.r(page([6, 7]));
    await p;
    await tick();
    S.flush();
    assert.equal(ids(l), '20,21');
    await more(l, null);
    assert.equal(l.failed(), true);
    l.set({ endpoint: '/b', data: page([1, 2, 3], 'c1') });
    assert.equal(l.failed(), false);
    assert.equal(ids(l), '1,2,3');
    l.dispose();
});

test('Back shows the pages that were read; a new visit starts afresh', async () => {
    const first = () => ({ endpoint: '/d', data: page([1, 2, 3], 'c1') });
    let l = mount(first());
    await more(l, page([4]));
    l.dispose();
    arrival.back = true;
    l = mount(first());
    assert.equal(ids(l), '1,2,3,4');
    l.dispose();
    arrival.back = false;
    l = mount(first());
    assert.equal(ids(l), '1,2,3');
    l.dispose();
});

test('a vote, a comment and a changed row show in every copy read before them, and a copy read after is as it came', () => {
    const l = mount({ endpoint: '/e', data: page([31, 32, 33], 'c1') });
    tell({ type: 'voted', item: '33', score: 7, vote: 1 });
    tell({ type: 'counted', item: '31', comments: 9 });
    K.changeRow(row(32, { title: 'new' }));
    tell({ type: 'voted', item: '32', score: null, vote: -1 });
    S.flush();
    const [a, b, c] = l.items();
    assert.deepEqual([c.stats.score, c.viewer.vote, a.stats.comments], [7, 1, 9]);
    assert.deepEqual([b.title, b.stats.score, b.viewer.vote], ['new', 1, -1]);
    l.set({ endpoint: '/e2', data: page([31, 32, 33], 'c1') });
    assert.deepEqual([l.items()[1].title, l.items()[0].stats.comments], ['t32', 2]);
    l.dispose();
});

test('a deleted item leaves every list; one with more pages left isn’t empty', () => {
    const l = mount({ endpoint: '/f', data: page([41, 42], 'c1') });
    tell({ type: 'deleted', item: '41' });
    tell({ type: 'deleted', item: '42' });
    S.flush();
    assert.equal(ids(l), '');
    assert.ok(l.count() > 0);
    l.set({ endpoint: '/f', data: page([], null) });
    assert.equal(l.count(), 0);
    l.dispose();
});

test('an answer asked for by the profile before isn’t kept for the next', async () => {
    const l = mount({ endpoint: '/g', data: page([50], 'q') });
    const p = l.load(true);
    await tick();
    K.forgetLists();
    answers.pop().r(page([51]));
    await p;
    await tick();
    S.flush();
    assert.equal(ids(l), '50');
    l.dispose();
});

let passed = 0;
for (const [name, run] of tests) {
    try {
        await run();
        passed++;
    } catch (e) {
        console.error(`FAIL  ${name}\n${e.stack ?? e}`);
        process.exitCode = 1;
    }
}
console.log(`${passed} of ${tests.length} list tests passed`);
