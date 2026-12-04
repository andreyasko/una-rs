// The desktop app's seam (docs/desktop.md): the web app's own sync worker, with the app's native core underneath
// rather than the wasm one. These check the TypeScript side of it in Node:
//
// - the page hands the worker's calls to the app one at a time, in the order made, and their answers back;
// - the worker drives a store whose calls answer later exactly as one whose calls answer at once: its start, and
//   the outbox's sender (a write is sent once, in order, whatever order the store's answers and the kicks come in);
// - wiping and the offline page's check reach the app's stores, not only OPFS.
//
// The native core's own side is crates/una-sync-host's tests; the two together are what the desktop app runs.
//
//   node --experimental-transform-types scripts/test-desktop.mjs   (pump.ts has parameter properties)

import assert from 'node:assert/strict';

let passed = 0;
const failures = [];
async function test(name, run) {
    try {
        await run();
        passed++;
    } catch (e) {
        failures.push(name);
        console.error(`FAIL  ${name}\n${e.stack ?? e}`);
        process.exitCode = 1;
    }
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

// What a page and a worker have that Node lacks.
const listeners = new Map();
globalThis.addEventListener = (type, fn) => listeners.set(`${type}:${listeners.size}`, fn);
globalThis.removeEventListener = () => {};
let onLine = true;
Object.defineProperty(globalThis, 'navigator', { configurable: true, value: { get onLine() { return onLine; } } });
const tick = (ms = 0) => new Promise((r) => setTimeout(r, ms));
const settle = async () => {
    for (let i = 0; i < 20; i++) await tick(2);
};

// ---------- The page's relay ----------
const { nativeRelay } = await import('../src/app/shared.ts');

await test('the page hands the calls on one at a time, in the order made, whatever order the app answers in', async () => {
    const asked = [];
    let running = 0;
    const ask = async (cmd, args) => {
        running++;
        assert.equal(running, 1, 'one call at a time');
        asked.push([cmd, args.name ?? null, args.id ?? null]);
        // Later calls answer sooner: the relay still keeps them in order.
        await tick(cmd === 'sync_open' ? 15 : 10 - asked.length);
        running--;
        if (cmd === 'sync_open') return 7;
        if (args.name === 'cursor') return null;
        if (args.name === 'doc') throw new Error('document refused');
        return `answer to ${args.name}`;
    };
    const answers = [];
    const relay = nativeRelay((m) => answers.push(m), ask);
    relay.call({ t: 'call', id: 1, name: 'open', args: ['11', '21', 60] });
    relay.call({ t: 'call', id: 2, name: 'cursor', args: [] });
    relay.call({ t: 'call', id: 3, name: 'doc', args: ['secret'] });
    relay.call({ t: 'call', id: 4, name: 'writes', args: [] });
    await settle();
    assert.deepEqual(asked, [['sync_open', null, null], ['sync_call', 'cursor', 7], ['sync_call', 'doc', 7], ['sync_call', 'writes', 7]]);
    assert.deepEqual(
        answers.map((a) => [a.id, a.ok, a.ok ? a.value : a.error]),
        [
            [1, true, 7],
            [2, true, null],
            [3, false, 'document refused'],
            [4, true, 'answer to writes'],
        ],
    );
});

await test('a worker ended without a word has its store closed by the page; one that freed it, not again', async () => {
    const asked = [];
    const ask = async (cmd, args) => (asked.push([cmd, args.id]), cmd === 'sync_open' ? 3 : null);
    const relay = nativeRelay(() => {}, ask);
    relay.close();
    assert.deepEqual(asked, [], 'nothing open yet');
    relay.call({ t: 'call', id: 1, name: 'open', args: ['11', '21', 60] });
    await settle();
    relay.close();
    relay.close();
    assert.deepEqual(asked, [['sync_open', undefined], ['sync_close', 3]]);
    const freed = nativeRelay(() => {}, ask);
    freed.call({ t: 'call', id: 1, name: 'open', args: ['11', '21', 60] });
    freed.call({ t: 'call', id: 2, name: 'free', args: [] });
    await settle();
    asked.length = 0;
    freed.close();
    assert.deepEqual(asked, [], 'free closed it');
});

// ---------- The outbox's sender over a store that answers later ----------
const { Pump } = await import('../src/sync/pump.ts');

/** The core's outbox as far as the sender sees it: one write out at a time, the oldest first. */
function fakeOutbox() {
    let seq = 0;
    let out = null;
    const writes = [];
    const take = (session) => {
        if (out !== null || !session) return null;
        const w = writes.find((x) => x.state === 'pending');
        if (!w) return null;
        out = w.seq;
        w.state = 'in_flight';
        return w;
    };
    return {
        enqueueThenNext(write, now, session) {
            const w = { ...JSON.parse(write), seq: ++seq, state: 'pending', attempts: 0, created_at: now, next_at: now, status: null, code: null, body: JSON.parse(write).body ?? null, slot: null, meta: null };
            writes.push(w);
            return JSON.stringify({ kept: w, next: take(session) });
        },
        nextWrite: (now, session) => {
            const w = take(session);
            return w ? JSON.stringify(w) : undefined;
        },
        settleThenNext(s, outcome, now, session) {
            const w = writes.find((x) => x.seq === s);
            assert.equal(out, s, 'settles the write that is out');
            out = null;
            const ok = JSON.parse(outcome).status < 300;
            if (ok) writes.splice(writes.indexOf(w), 1);
            else w.state = 'pending';
            return JSON.stringify({ settled: { state: ok ? 'sent' : 'retry' }, next: take(session) });
        },
        nextDue: () => undefined,
        signedIn() {},
        online() {},
        writes: () => JSON.stringify(writes),
        dismiss: () => false,
        resend: () => false,
    };
}

/** The same store, each call answered a moment later and not in the order made, as through the page and the app. */
function later(store) {
    const wrapped = {};
    for (const [name, fn] of Object.entries(store)) {
        // The store runs each call as it comes, as the app does (one at a time); only the answer is late.
        wrapped[name] = (...args) => {
            let value;
            try {
                value = fn(...args);
            } catch (e) {
                return tick(Math.random() * 5).then(() => Promise.reject(e));
            }
            return tick(Math.random() * 5).then(() => (value === undefined ? undefined : value));
        };
    }
    return wrapped;
}

async function sends(store) {
    const posted = [];
    globalThis.fetch = async (url, init = {}) => {
        if (url === '/api/v1/me') return new Response(JSON.stringify({ account: { id: '11' }, active_profile_id: '21', csrf_token: 't' }), { status: 200 });
        posted.push(init.headers['idempotency-key']);
        await tick(Math.random() * 4);
        return new Response('{}', { status: 201 });
    };
    const told = [];
    const pump = new Pump(store, { account: '11', profile: '21' }, '/api/v1', '/api/v1/me', (m) => told.push(m), '11/21');
    const kept = [];
    for (const key of ['a', 'b', 'c', 'd']) {
        kept.push(pump.enqueue({ method: 'POST', path: '/conversations/9/messages', body: '{"text":"x"}', key }));
        // Kicks and the network coming back, at the same time as the writes: none of them sends a write twice.
        void pump.kick();
        void pump.online();
    }
    const answers = await Promise.all(kept);
    for (let i = 0; i < 50 && posted.length < 4; i++) await tick(5);
    await settle();
    pump.stop();
    return { posted, answers, told };
}

await test('every write goes once and in order, whether the store answers at once or later', async () => {
    for (const [what, make] of [
        ['at once', () => fakeOutbox()],
        ['later', () => later(fakeOutbox())],
    ]) {
        for (let run = 0; run < 5; run++) {
            const { posted, answers } = await sends(make());
            assert.deepEqual(posted, ['a', 'b', 'c', 'd'], `${what}, run ${run}`);
            assert.ok(answers.every((a) => a.ok), what);
        }
    }
});

await test('offline, a write is kept and not tried; the tabs hear the outbox before the tab hears it is kept', async () => {
    onLine = false;
    try {
        let posts = 0;
        globalThis.fetch = async (url) => (url.endsWith('/me') ? new Response('{}') : (posts++, new Response('{}', { status: 201 })));
        const order = [];
        const pump = new Pump(later(fakeOutbox()), { account: '11', profile: '21' }, '/api/v1', '/api/v1/me', (m) => order.push(m.t), '11/21');
        const answer = await pump.enqueue({ method: 'POST', path: '/conversations/9/messages', body: '{}', key: 'k' });
        order.push('queued');
        await settle();
        pump.stop();
        assert.equal(posts, 0);
        assert.deepEqual(answer, { ok: true, seq: 1, sending: false });
        assert.equal(order.indexOf('writes') < order.indexOf('queued'), true, order.join(' '));
        const last = order.lastIndexOf('writes');
        assert.ok(last >= 0);
    } finally {
        onLine = true;
    }
});

// ---------- Wiping and the offline page, in the app ----------
const local = await import('../src/app/local.ts');

await test('in the desktop app, the stores are the app’s: listed, checked and removed through it', async () => {
    const kept = new Set(['11', '12', '13']);
    const open = new Set(['12']);
    const asked = [];
    globalThis.__TAURI_INTERNALS__ = {
        invoke: async (cmd, args) => {
            asked.push(cmd);
            if (cmd === 'sync_stores') return [...kept];
            if (cmd === 'sync_has') return kept.has(args.account);
            if (cmd === 'sync_remove') {
                if (open.has(args.account)) return false;
                kept.delete(args.account);
                return true;
            }
            throw new Error(`no command ${cmd}`);
        },
    };
    try {
        assert.equal(local.desktop(), true);
        assert.equal(await local.hasStore('11'), true);
        assert.equal(await local.hasStore('99'), false);
        assert.equal(await local.hasStore('../x'), false, 'not an account id: not asked');
        assert.deepEqual((await local.storesHere()).sort(), ['11', '12', '13']);
        // 12's worker lets go a moment later: the sweep waits for it, as for an OPFS directory a worker holds.
        setTimeout(() => open.delete('12'), 300);
        await local.sweep('11');
        assert.deepEqual([...kept], ['11']);
        assert.ok(asked.filter((c) => c === 'sync_remove').length > 2, 'tried again while open');
    } finally {
        delete globalThis.__TAURI_INTERNALS__;
    }
    assert.equal(local.desktop(), false, 'a browser is not the app');
});

// ---------- The desktop layout's rules (src/desktop/model.ts) and the command table ----------
const model = await import('../src/desktop/model.ts');

await test('the pane shows an item’s page, with a comment or none, and nothing else', () => {
    assert.deepEqual(model.paneTarget('/posts/12'), { kind: 'post', id: '12' });
    assert.deepEqual(model.paneTarget('/feed-posts/3/'), { kind: 'feed_post', id: '3' });
    assert.deepEqual(model.paneTarget('/photos/9#comment-4'), { kind: 'photo', id: '9' });
    for (const no of ['/people/1', '/messages/2', '/posts', '/posts/x', '/posts/1/edit', '/posts/1?x=1', '//evil/posts/1', '/posts/1#a b', `/posts/${'1'.repeat(21)}`]) {
        assert.equal(model.paneTarget(no), null, no);
    }
});

await test('the pane’s address keeps the rest of the query and the fragment', () => {
    const at = { pathname: '/notifications', search: '?filter=mentions', hash: '#top' };
    assert.equal(model.withPane(at, '/posts/1'), '/notifications?filter=mentions&pane=%2Fposts%2F1#top');
    assert.equal(model.withPane({ ...at, search: '?filter=mentions&pane=%2Fposts%2F1' }, null), '/notifications?filter=mentions#top');
    assert.equal(model.withPane({ pathname: '/', search: '?pane=%2Fposts%2F1', hash: '' }, null), '/');
});

await test('a window of its own: an item, a conversation, a profile, a group, on this origin and with no query', () => {
    const o = 'https://site.example';
    assert.equal(model.windowPath(`${o}/posts/7#comment-3`, o), '/posts/7#comment-3');
    assert.equal(model.windowPath('/messages/7', o), '/messages/7');
    assert.equal(model.windowPath(`${o}/people/8/photos/`, o), '/people/8/photos');
    assert.equal(model.windowPath(`${o}/groups/3`, o), '/groups/3');
    for (const no of [`https://other.example/posts/7`, `${o}/posts/7?x=1`, `${o}/settings/1`, `${o}/studio/2`, `${o}/sign-in/1`, `${o}/posts`, `${o}/posts/7#a%20b`, 'javascript:alert(1)']) {
        assert.equal(model.windowPath(no, o), null, no);
    }
});

await test('a key is read against the table by its modifiers, its character or its place', () => {
    const press = (key, more = {}) => ({ key, code: '', metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, ...more });
    assert.equal(model.keyMatches('CmdOrCtrl+Enter', press('Enter', { metaKey: true }), true), true);
    assert.equal(model.keyMatches('CmdOrCtrl+Enter', press('Enter', { ctrlKey: true }), true), false, 'Ctrl is not ⌘ on a Mac');
    assert.equal(model.keyMatches('CmdOrCtrl+Enter', press('Enter', { ctrlKey: true }), false), true);
    assert.equal(model.keyMatches('Escape', press('Escape'), true), true);
    assert.equal(model.keyMatches('Escape', press('Escape', { metaKey: true }), true), false);
    assert.equal(model.keyMatches('CmdOrCtrl+N', press('т', { code: 'KeyN', metaKey: true }), true), true, 'a Russian layout');
    assert.equal(model.keyMatches('CmdOrCtrl+[', press('х', { code: 'BracketLeft', metaKey: true }), true), true);
    assert.equal(model.keyMatches('CmdOrCtrl+2', press('2', { metaKey: true, shiftKey: true }), true), false);
    assert.equal(model.keyMatches('Hyper+X', press('x', { metaKey: true }), true), false);
});

await test('the command table: unique ids, a path or an action, worded in both languages', async () => {
    const { readFile } = await import('node:fs/promises');
    const table = JSON.parse(await readFile(new URL('../src/desktop/commands.json', import.meta.url), 'utf8'));
    const ids = table.commands.map((c) => c.id);
    assert.equal(new Set(ids).size, ids.length);
    for (const c of table.commands) {
        assert.ok(/^[a-z]+\.[a-z_]+$/.test(c.id), c.id);
        assert.ok(!!c.path !== !!c.action, `${c.id}: a path or an action`);
        assert.ok(c.en && c.ru, `${c.id}: worded`);
        assert.ok(['main', 'focused'].includes(c.target), c.id);
        if (c.path) assert.ok(c.path.startsWith('/') && !c.path.startsWith('//'), c.id);
    }
});

console.log(`${passed} desktop tests passed${failures.length ? `, ${failures.length} failed` : ''}`);
process.exit();
