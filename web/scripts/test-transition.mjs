// The view transition helper's decisions (src/app/transition.ts, docs/web-transitions.md): when a change animates
// (the API, reduced motion, a hidden tab), that the update is the draw and runs once, that a view still loading is
// swapped without a transition and the draw that comes in time has its own, that one runs at a time, that names stay
// unique, that a page drawn later is scrolled when it is drawn, that the update's errors pass through and the transition's own never do, and a section's direction.
// Against a stand-in document whose startViewTransition runs the update a moment later, as a browser does.
//
//   node scripts/test-transition.mjs

import assert from 'node:assert/strict';

let passed = 0;
const tests = [];
const test = (name, run) => tests.push([name, run]);
const later = (ms = 0) => new Promise((r) => setTimeout(r, ms));

/** An element of the stand-in document: attributes only. */
class El {
    constructor(attrs = {}) {
        this.attrs = new Map(Object.entries(attrs));
        this.dataset = new Proxy({}, { get: (_, k) => this.attrs.get(`data-${String(k)}`), set: (_, k, v) => (this.attrs.set(`data-${String(k)}`, String(v)), true), deleteProperty: (_, k) => (this.attrs.delete(`data-${String(k)}`), true) });
    }
    getAttribute(n) {
        return this.attrs.get(n) ?? null;
    }
    setAttribute(n, v) {
        this.attrs.set(n, String(v));
    }
    removeAttribute(n) {
        this.attrs.delete(n);
    }
    hasAttribute(n) {
        return this.attrs.has(n);
    }
}

/** The stand-in: elements, a placeholder on or off, and the transitions started, each settling as a browser's. */
function stage({ api = true, reduce = false, hidden = false } = {}) {
    const root = new El();
    const els = [];
    const started = [];
    const doc = {
        documentElement: root,
        visibilityState: hidden ? 'hidden' : 'visible',
        busy: false,
        querySelector(sel) {
            if (sel === 'main div[aria-busy="true"]:is(:empty, :has(> .ui-wait))') return this.busy ? {} : null;
            throw new Error(`unexpected selector ${sel}`);
        },
        querySelectorAll(sel) {
            let m;
            if (sel === '[data-vt]:not(:root)') return els.filter((e) => e.hasAttribute('data-vt'));
            if ((m = /^\[data-vt="([^"]+)"\]$/.exec(sel))) return [root, ...els].filter((e) => e.getAttribute('data-vt') === m[1]);
            if (sel === '[data-vt-nav], [data-vt-tabs]') return els.filter((e) => e.tabs);
            throw new Error(`unexpected selector ${sel}`);
        },
    };
    if (api)
        doc.startViewTransition = (callback) => {
            let skipped = false;
            let done;
            // Ended before its update has finished (a loaded machine runs the test's timers first): the animation
            // ends as soon as it would start, as a browser's can't end sooner. Without this its `finished` never
            // settled, the module kept it running, and the next test's swap ran at once with no transition.
            let ended = false;
            const t = { callback, vt: root.dataset.vt, skips: 0 };
            const updateCallbackDone = later().then(() => callback());
            t.updateCallbackDone = updateCallbackDone;
            t.ready = updateCallbackDone.then(() => {
                if (skipped) throw Object.assign(new Error('skipped'), { name: 'AbortError' });
            });
            t.finished = updateCallbackDone.then(
                () => (skipped || ended ? undefined : new Promise((r) => (done = r))),
                () => undefined,
            );
            t.end = () => {
                ended = true;
                done?.();
            };
            t.skipTransition = () => {
                skipped = true;
                t.skips++;
                done?.();
            };
            started.push(t);
            return t;
        };
    globalThis.document = doc;
    globalThis.matchMedia = (q) => ({ matches: reduce && q === '(prefers-reduced-motion: reduce)' });
    return { doc, root, els, started, el: (attrs) => (els.push(new El(attrs)), els.at(-1)) };
}

// The modules import their neighbours without extensions, as Vite does: Node is told to try `.ts`.
const { registerHooks } = await import('node:module');
registerHooks({
    resolve(specifier, context, next) {
        try {
            return next(specifier, context);
        } catch (e) {
            if (specifier.startsWith('.') && !/\.[a-z]+$/.test(specifier)) return next(`${specifier}.ts`, context);
            throw e;
        }
    },
});

const T = await import('../src/app/transition.ts');

test('a change animates only with the API, a tab that is seen and motion not reduced', () => {
    stage({ api: false });
    assert.equal(T.animates(), false, 'no API');
    stage({ reduce: true });
    assert.equal(T.animates(), false, 'reduced motion');
    stage({ hidden: true });
    assert.equal(T.animates(), false, 'a hidden tab');
    stage();
    assert.equal(T.animates(), true);
});

test('without the API, and with reduced motion, the update runs at once and nothing starts', async () => {
    for (const s of [stage({ api: false }), stage({ reduce: true })]) {
        let ran = 0;
        const done = T.swap(() => ran++, 'forward');
        assert.equal(ran, 1, 'ran before swap returned');
        await done;
        assert.equal(s.started.length, 0);
        assert.equal(s.root.dataset.vt, undefined);
    }
});

test('with them, the update runs once inside the transition, its plan around it, the motion on <html> while it runs', async () => {
    const s = stage();
    const seen = [];
    const card = s.el();
    const view = s.el();
    const done = T.swap(() => seen.push('update'), 'section', { old: () => (seen.push('old'), T.tag(card, 'media')), new: () => (seen.push('new'), T.tag(view, 'media')) }, 'back');
    assert.deepEqual(seen, ['old'], 'the leaving side is named before its picture; the update waits for it');
    assert.equal(s.root.dataset.vt, 'section back');
    assert.equal(card.dataset.vt, 'media');
    await done;
    assert.deepEqual(seen, ['old', 'update', 'new'], 'the coming side is named once the update has drawn it');
    assert.equal(card.dataset.vt, undefined, 'the name moved');
    assert.equal(view.dataset.vt, 'media');
    assert.equal(s.started.length, 1);
    s.started[0].end();
    await later();
    assert.equal(s.root.dataset.vt, undefined, 'gone with the transition');
    assert.equal(view.dataset.vt, undefined, 'and so are the names');
});

test('a view with a placeholder after its update is swapped without a transition; the draw that comes in time has its own', async () => {
    const s = stage();
    s.doc.busy = true;
    await T.swap(() => {}, 'forward');
    assert.equal(s.started[0].skips, 1, 'skipped: no picture of a placeholder');
    assert.equal(s.root.dataset.vt, undefined);
    s.doc.busy = false;
    let drawn = 0;
    T.arrive(Promise.resolve(), () => drawn++);
    await later(5);
    assert.equal(s.started.length, 2, 'the draw starts a transition of its own');
    assert.equal(s.root.dataset.vt, 'forward', 'with the navigation’s motion');
    assert.equal(drawn, 1, 'and is its update');
    s.started[1].end();
    await later();
});

test('a draw past READY_MS of its navigation is drawn at once, with no transition', async () => {
    const s = stage();
    s.doc.busy = true;
    await T.swap(() => {}, 'forward');
    s.doc.busy = false;
    let drawn = 0;
    T.arrive(later(T.READY_MS + 30), () => drawn++);
    await later(T.READY_MS + 60);
    assert.equal(drawn, 1);
    assert.equal(s.started.length, 1, 'only the skipped one');
});

test('a draw a moment behind its update is taken into the same picture', async () => {
    const s = stage();
    const order = [];
    const done = T.swap(() => T.arrive(Promise.resolve(), () => order.push('draw')), 'back', { new: () => order.push('new') });
    await done;
    assert.deepEqual(order, ['draw', 'new'], 'drawn before the coming side is named');
    assert.equal(s.started.length, 1);
    assert.equal(s.started[0].skips, 0);
    s.started[0].end();
    await later();
});

test('a draw still on its way after the update skips it, and starts its own when it comes in time', async () => {
    const s = stage();
    await T.swap(() => T.arrive(later(20), () => {}), 'back');
    assert.equal(s.started[0].skips, 1);
    await later(40);
    assert.equal(s.started.length, 2);
    s.started[1].end();
    await later();
});

test('to a page drawn later from a held copy, the address changes at once and the draw starts the one transition', async () => {
    const s = stage();
    globalThis.location = { pathname: '/people/1', search: '' };
    globalThis.history = { state: { i: 2 } };
    const stop = T.drawsLater((path) => path === '/people/1');
    let moved = 0;
    let drawn = 0;
    T.go(() => (moved++, T.arrive(later(10), () => drawn++)), 1, s.el());
    assert.equal(moved, 1, 'the address changed at once');
    assert.equal(s.started.length, 0, 'no transition started before the view is drawn');
    await later(30);
    assert.equal(s.started.length, 1, 'the draw started one');
    assert.equal(s.started[0].vt, 'forward');
    assert.equal(drawn, 1);
    assert.equal(s.started[0].skips, 0, 'never skipped');
    s.started[0].end();
    await later();
    // Elsewhere, or once the member page is gone, it is a transition from the start.
    stop();
    T.go(() => moved++, 1, s.el());
    assert.equal(s.started.length, 2);
    await later(5);
    s.started[1].end();
    await later();
});

test('a page drawn later is scrolled when it is drawn, once, and the one being left is not', async () => {
    for (const reduce of [false, true]) {
        stage({ reduce });
        globalThis.location = { pathname: '/discussions/7', search: '' };
        globalThis.history = { state: { i: 2 } };
        const stop = T.drawsLater(() => true);
        let scrolled = 0;
        T.go(() => {}, 1, new El(), () => scrolled++);
        assert.equal(scrolled, 0, 'the page being left stays where its reader is');
        assert.equal(T.landed(), true);
        assert.equal(T.landed(), false, 'once');
        assert.equal(scrolled, 1);
        // A newer navigation's scroll stands in for one whose page never came.
        T.go(() => {}, 1, new El(), () => (scrolled += 10));
        T.go(() => {}, 1, new El(), () => (scrolled += 100));
        T.landed();
        assert.equal(scrolled, 101);
        stop();
        // Drawn with its address: scrolled with it.
        T.go(() => {}, 1, new El(), () => (scrolled = -1));
        await later(5);
        assert.equal(scrolled, -1);
        T.swap(() => {}, 'same');
        await later(5);
    }
});

test('a draw while a transition animates waits for its end, so what it shows is never replaced under it', async () => {
    const s = stage();
    await T.swap(() => {}, 'forward');
    let drawn = 0;
    T.arrive(Promise.resolve(), () => drawn++);
    await later(5);
    assert.equal(drawn, 0);
    s.started[0].end();
    await later();
    assert.equal(drawn, 1);
    assert.equal(s.started.length, 1);
});

test('one at a time: a swap while one runs ends it, its update first, and runs plainly', async () => {
    const s = stage();
    const order = [];
    T.swap(() => order.push('first'), 'forward');
    assert.equal(s.started.length, 1);
    T.swap(() => order.push('second'), 'forward');
    assert.deepEqual(order, ['first', 'second'], 'in order, at once');
    assert.equal(s.started[0].skips, 1);
    assert.equal(s.started.length, 1, 'no second transition');
    assert.equal(s.root.dataset.vt, undefined);
    await later(5);
    assert.deepEqual(order, ['first', 'second'], 'the first update runs once, not again when its callback comes');
});

test('a name is held by one element at a time', () => {
    const s = stage();
    const a = s.el();
    const b = s.el();
    T.tag(a, 'media');
    T.tag(b, 'media');
    T.tag(b, 'media');
    assert.equal(a.dataset.vt, undefined);
    assert.equal(b.dataset.vt, 'media');
    T.tag(null, 'title');
    assert.equal(s.els.filter((e) => e.dataset.vt).length, 1);
});

test('the update’s error passes through; the transition’s own promises are never errors', async () => {
    stage({ api: false });
    assert.throws(() => T.swap(() => {
        throw new Error('plain');
    }, 'same'), /plain/);
    const s = stage();
    const unhandled = [];
    const listen = (e) => unhandled.push(e);
    process.on('unhandledRejection', listen);
    await assert.rejects(T.swap(() => {
        throw new Error('animated');
    }, 'same'), /animated/);
    s.doc.busy = true;
    await T.swap(() => {}, 'forward');
    await later(10);
    process.off('unhandledRejection', listen);
    assert.deepEqual(unhandled.map(String), [], 'a skip and a failed update leave nothing unhandled');
});

test('a section’s direction and axis follow its navigator’s item order and rendered geometry', () => {
    const s = stage();
    const makeLink = (p, active, rect) => ({
        pathname: p.split('?')[0],
        search: '',
        hasAttribute: (n) => n === 'aria-current' && active,
        getBoundingClientRect: () => rect,
    });
    const horiz = s.el();
    horiz.tabs = true;
    horiz.getBoundingClientRect = () => ({ left: 0, top: 0, width: 400, height: 40 });
    horiz.querySelectorAll = () => [
        makeLink('/people/1', false, { left: 0, top: 0, width: 100, height: 40 }),
        makeLink('/people/1/about', true, { left: 100, top: 0, width: 100, height: 40 }),
        makeLink('/people/1/followers', false, { left: 200, top: 0, width: 100, height: 40 }),
    ];
    assert.deepEqual(T.navMove('/people/1/followers'), { dir: 'forward', axis: 'x', nav: horiz });
    assert.deepEqual(T.navMove('/people/1'), { dir: 'back', axis: 'x', nav: horiz });
    assert.equal(T.sectionDir('/people/1/followers'), 'forward');
    assert.equal(T.sectionDir('/people/1'), 'back');
    assert.equal(T.sectionDir('/people/1/about'), null, 'the current one');
    assert.equal(T.sectionDir('/people/2'), null, 'not a section');
    // Through history, only a navigator whose current item is the page being left: an item's page marks its section's.
    assert.equal(T.navMove('/people/1', undefined, '/people/1/about')?.dir, 'back');
    assert.equal(T.navMove('/people/1', undefined, '/people/1/about/more'), null);

    // Vertical navigator (e.g. desktop rail or settings sidebar): items stacked by Y produce axis 'y'.
    const vert = s.el();
    vert.tabs = true;
    vert.getBoundingClientRect = () => ({ left: 0, top: 0, width: 240, height: 300 });
    const vLinks = [
        makeLink('/settings/account', false, { left: 0, top: 0, width: 220, height: 40 }),
        makeLink('/settings/security', true, { left: 0, top: 44, width: 220, height: 40 }),
        makeLink('/settings/privacy', false, { left: 0, top: 88, width: 220, height: 40 }),
    ];
    vert.querySelectorAll = () => vLinks;
    assert.deepEqual(T.navMove('/settings/privacy'), { dir: 'forward', axis: 'y', nav: vert });
    assert.deepEqual(T.navMove('/settings/account'), { dir: 'back', axis: 'y', nav: vert });
});

test('a vertical navigator sets section + vertical + data-vt-active while running and cleans it up', async () => {
    const s = stage();
    globalThis.location = { pathname: '/groups', search: '' };
    globalThis.history = { state: { i: 2 } };
    const rail = s.el();
    rail.tabs = true;
    rail.getBoundingClientRect = () => ({ left: 0, top: 0, width: 240, height: 400 });
    const home = { pathname: '/', search: '', hasAttribute: (n) => n === 'aria-current', getBoundingClientRect: () => ({ left: 8, top: 10, width: 200, height: 44 }), closest: (sel) => (sel.includes('data-vt-nav') ? rail : null) };
    const groups = { pathname: '/groups', search: '', hasAttribute: () => false, getBoundingClientRect: () => ({ left: 8, top: 58, width: 200, height: 44 }), closest: (sel) => (sel.includes('data-vt-nav') ? rail : null) };
    rail.querySelectorAll = () => [home, groups];
    T.go(() => {}, 1, groups);
    assert.equal(s.started.length, 1);
    assert.equal(s.started[0].vt, 'section forward vertical');
    assert.equal(rail.hasAttribute('data-vt-active'), true, 'active nav marked for scoped pinning');
    await later(5);
    s.started[0].end();
    await later();
    assert.equal(rail.hasAttribute('data-vt-active'), false, 'cleaned up when transition ends');
});

test('a peer frame link whose nav has no active item (or the brand) crossfades in place (same)', async () => {
    const s = stage();
    globalThis.location = { pathname: '/videos', search: '' };
    globalThis.history = { state: { i: 2 } };
    const navLink = s.el();
    navLink.closest = (sel) => (sel.includes('.rail') ? {} : null);
    T.go(() => {}, 1, navLink);
    assert.equal(s.started.length, 1);
    assert.equal(s.started[0].vt, 'same');
    await later(5);
    s.started[0].end();
    await later();
});

for (const [name, run] of tests) {
    try {
        await run();
        passed++;
    } catch (e) {
        console.error(`FAIL  ${name}\n${e.stack ?? e}`);
        process.exitCode = 1;
    }
}
console.log(`${passed} of ${tests.length} transition tests passed`);
