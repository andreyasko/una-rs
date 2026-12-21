// Stage 5.1's checks (docs/web-offline.md, "The worker"): the sync worker keeps one realtime socket for every tab
// of a member's browser. Two tabs of one member make one connection, and a message sent through the API shows in
// both from the stream; closing the leader's tab hands over, and the other tab still gets changes, a held
// conversation's included, also when one is sent 0 to 80 ms after the new worker is ready, twelve handovers over
// (a change made as a socket said hello was lost before una-realtime read such holds again, docs/web-offline.md); nothing is refused by the CSP, in the pages or the worker; a guest loads no worker; and
// where the worker can't run (no Web Locks; its script doesn't load) each tab keeps a socket of its own, as before.
// Signing out in one tab closes the leader's store. It prints what the measurements in load/results.md come from:
// first paint to the worker ready, the handover, and the heaps.
//
// The tabs are targets of the run's own Chrome (one profile, so one origin's storage and one session), driven over a
// browser-level DevTools connection of their own; the run's page waits on about:blank meanwhile. Connections are the
// server's count, `una_realtime_connections` on the admin port (UNA_HTTP__ADMIN_BIND), which it samples every few
// seconds. They sign in as `me` in the run's page and end signed out.

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** A DevTools connection to the browser: targets, and sessions on them (`flatten`). */
export async function browserClient(port) {
    const version = await fetch(`http://127.0.0.1:${port}/json/version`).then((r) => r.json());
    const ws = new WebSocket(version.webSocketDebuggerUrl);
    await new Promise((resolve, reject) => {
        ws.onopen = resolve;
        ws.onerror = reject;
    });
    let seq = 0;
    const waits = new Map();
    const handlers = new Set();
    ws.onmessage = (m) => {
        const msg = JSON.parse(m.data);
        if (msg.id && waits.has(msg.id)) {
            waits.get(msg.id)(msg);
            waits.delete(msg.id);
            return;
        }
        for (const h of handlers) h(msg);
    };
    const send = (method, params = {}, sessionId) =>
        new Promise((resolve) => {
            const id = ++seq;
            const timer = setTimeout(() => {
                waits.delete(id);
                resolve({ error: { message: `timeout: ${method}` } });
            }, 30_000);
            waits.set(id, (msg) => {
                clearTimeout(timer);
                resolve(msg);
            });
            ws.send(JSON.stringify({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
        });
    return { send, on: (h) => (handlers.add(h), () => handlers.delete(h)), close: () => ws.close() };
}

export async function syncChecks(t) {
    const { api, go, js, until, key, check, send, signInAs, clearSession, me, counterpart, writer, tag, BASE, CDP_PORT } = t;
    const s = 'sync';
    const admin = process.env.UNA_HTTP__ADMIN_BIND;
    const b = await browserClient(CDP_PORT);
    /** Errors and CSP refusals in the scenario's tabs and their workers. */
    const troubles = [];
    /** Each worker's session, by the tab whose it is. */
    const workers = new Map();
    b.on((msg) => {
        if (msg.method === 'Target.attachedToTarget' && msg.sessionId) {
            const w = msg.params.sessionId;
            if (msg.params.targetInfo.type === 'worker') {
                workers.set(msg.sessionId, w);
                for (const method of ['Runtime.enable', 'Log.enable']) void b.send(method, {}, w);
            }
        }
        if (msg.method === 'Runtime.exceptionThrown') troubles.push(msg.params.exceptionDetails.exception?.description ?? msg.params.exceptionDetails.text);
        if (msg.method === 'Runtime.consoleAPICalled' && msg.params.type === 'error') troubles.push(msg.params.args.map((a) => a.value ?? a.description).join(' '));
        if (msg.method === 'Log.entryAdded' && /Content Security Policy/i.test(msg.params.entry.text)) troubles.push(msg.params.entry.text.slice(0, 200));
    });

    async function openTab(path, { before, block } = {}) {
        const { result } = await b.send('Target.createTarget', { url: 'about:blank' });
        const targetId = result.targetId;
        const sessionId = (await b.send('Target.attachToTarget', { targetId, flatten: true })).result.sessionId;
        for (const method of ['Page.enable', 'Runtime.enable', 'Log.enable']) await b.send(method, {}, sessionId);
        await b.send('Target.setAutoAttach', { autoAttach: true, waitForDebuggerOnStart: false, flatten: true }, sessionId);
        if (before) await b.send('Page.addScriptToEvaluateOnNewDocument', { source: before }, sessionId);
        if (block) {
            // The worker's script doesn't come: as a network that drops it, or a deploy that lost it.
            b.on((msg) => {
                if (msg.method === 'Fetch.requestPaused' && msg.sessionId === sessionId) void b.send('Fetch.failRequest', { requestId: msg.params.requestId, errorReason: 'Failed' }, sessionId);
            });
            await b.send('Fetch.enable', { patterns: [{ urlPattern: '*/sync-worker.js*' }] }, sessionId);
            // Past the service worker (stage 5.2), which would answer the script from what it kept, as it does offline.
            await b.send('Network.enable', {}, sessionId);
            await b.send('Network.setBypassServiceWorker', { bypass: true }, sessionId);
        }
        const tab = {
            targetId,
            sessionId,
            js: async (expression) => {
                const r = await b.send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true }, sessionId);
                if (r.result?.exceptionDetails) throw new Error(`${expression.slice(0, 120)}: ${r.result.exceptionDetails.text}`);
                return r.result?.result?.value;
            },
            until: async (expression, ms = 8000) => {
                for (const t0 = Date.now(); Date.now() - t0 < ms; await sleep(50)) if (await tab.js(`!!(${expression})`).catch(() => false)) return true;
                return false;
            },
            /** The page's `una-sync-*` marks, with their times since the epoch. */
            marks: () => tab.js(`performance.getEntriesByType('mark').filter((m) => m.name.startsWith('una-sync-')).map((m) => ({ name: m.name, at: performance.timeOrigin + m.startTime, since: m.startTime, detail: m.detail ?? null }))`),
            mark: async (name, ms = 10_000) => ((await tab.until(`performance.getEntriesByName(${JSON.stringify(name)}).length`, ms)) ? (await tab.marks()).find((m) => m.name === name) : null),
            paint: () => tab.js(`performance.getEntriesByName('first-contentful-paint')[0]?.startTime ?? null`),
            heap: async () => {
                await b.send('HeapProfiler.collectGarbage', {}, sessionId);
                const page = (await b.send('Runtime.getHeapUsage', {}, sessionId)).result?.usedSize ?? null;
                const w = workers.get(sessionId);
                let worker = null;
                if (w) {
                    await b.send('HeapProfiler.collectGarbage', {}, w);
                    worker = (await b.send('Runtime.getHeapUsage', {}, w)).result?.usedSize ?? null;
                }
                return { page, worker };
            },
            close: () => b.send('Target.closeTarget', { targetId }),
        };
        await b.send('Page.navigate', { url: BASE + path }, sessionId);
        await tab.until(`document.documentElement.dataset.ready !== undefined`, 10_000);
        return tab;
    }

    /** The server's count of realtime connections, once it reads `want` (it samples every few seconds). */
    async function connections(want, ms = 20_000) {
        let last = null;
        for (const t0 = Date.now(); Date.now() - t0 < ms; await sleep(500)) {
            const text = await fetch(`http://${admin}/metrics`).then((r) => r.text()).catch(() => '');
            const line = text.split('\n').find((l) => l.startsWith('una_realtime_connections'));
            last = line ? Number(line.split(/\s+/).pop()) : null;
            if (last === want) return last;
        }
        return last;
    }
    const syncWorkers = async () => ((await b.send('Target.getTargets')).result?.targetInfos ?? []).filter((x) => x.type === 'worker' && x.url.endsWith('/sync-worker.js')).length;

    const ids = {
        me: (await api('GET', '/me', undefined, me.token)).active_profile_id,
        them: (await api('GET', '/me', undefined, counterpart.token)).active_profile_id,
        writer: (await api('GET', '/me', undefined, writer.token)).active_profile_id,
    };
    const talk = await api('POST', '/conversations', { member_ids: [ids.them, ids.writer], title: `Sync ${tag}`, text: 'Opening line' }, me.token);
    const row = `document.querySelector('[data-ui="conversation-row"][data-id="${talk.id}"] [data-ui="conversation-excerpt"]')`;
    const shows = (tab, text, ms = 8000) => tab.until(`${row}?.textContent.includes(${JSON.stringify(text)})`, ms);
    const say = (text) => api('POST', `/conversations/${talk.id}/messages`, { text }, counterpart.token);
    const numbers = {};

    // ---------- A guest loads no worker ----------
    // Whoever the run's page was, it is nobody's now and leaves (its worker with it).
    await clearSession();
    await send('Page.navigate', { url: 'about:blank' });
    {
        const guest = await openTab('/');
        await sleep(2500);
        const loaded = await guest.js(`performance.getEntriesByType('resource').map((r) => r.name).filter((n) => /sync-worker|sync-core-|realtime-/.test(n))`);
        const marks = await guest.marks();
        check(s, 'a guest loads no worker, no core and no realtime module', loaded.length === 0 && marks.length === 0 && (await syncWorkers()) === 0, { loaded, marks });
        await guest.close();
    }

    // ---------- Two tabs of one member: one connection ----------
    await signInAs(me);
    // The first worker of the run's browser (run alone, of a fresh profile: the core not cached, the pool not made).
    {
        const marks = `performance.getEntriesByType('mark').filter((m) => m.name.startsWith('una-'))`;
        await until(`${marks}.some((m) => m.name === 'una-sync-ready')`, 20_000);
        numbers.first_in_profile = await js(`(() => { const p = performance.getEntriesByName('first-contentful-paint')[0]?.startTime ?? null; const at = (n) => performance.getEntriesByName(n)[0]?.startTime ?? null; const r = performance.getEntriesByName('una-sync-ready')[0]; return { paint: p, start: at('una-sync-start'), ready: at('una-sync-ready'), live: at('una-realtime-live'), times: r?.detail?.times ?? null, memory: r?.detail?.info?.memory ?? null }; })()`);
    }
    // Leaving a page while its worker opens the store: Chrome 158 hung the renderer for two minutes when the page went
    // into the back-forward cache then, until the worker was ended in `pagehide` (app/shared.ts).
    {
        const slow = [];
        for (const delay of [0, 10, 20, 30, 40, 60, 80, 120]) {
            await go('/');
            await sleep(delay);
            const t0 = Date.now();
            await send('Page.navigate', { url: BASE + '/messages' });
            const ok = await until(`document.documentElement.dataset.ready !== undefined && location.pathname === '/messages'`, 10_000);
            if (!ok || Date.now() - t0 > 5000) slow.push({ delay, ms: Date.now() - t0 });
        }
        check(s, 'leaving a page while its worker boots never holds the next page up', slow.length === 0, slow);
    }
    // The run's page steps aside: the scenario's tabs are the browser's.
    await send('Page.navigate', { url: 'about:blank' });
    await connections(0, 8000);
    const first = await openTab('/messages');
    const ready = await first.mark('una-sync-ready', 15_000);
    const info = ready?.detail?.info;
    const fresh = ready?.detail?.times;
    check(
        s,
        'the first tab leads: its worker opened the store on OPFS, SQLite 3.54 or later, synchronous FULL',
        info?.store === 'sqlite' && /^3\.(5[4-9]|[6-9]\d)/.test(info.sqlite) && info.synchronous === 2,
        { info, times: fresh },
    );
    const paint = await first.paint();
    const started = (await first.marks()).find((m) => m.name === 'una-sync-start');
    check(s, 'it started the worker after the first paint', paint !== null && !!started && started.since >= paint, { paint, start: started?.since ?? null });
    numbers.paint_to_start_ms = started && paint !== null ? Math.round(started.since - paint) : null;
    const live = async (tab) => {
        await tab.mark('una-realtime-live', 10_000);
        const p = await tab.paint();
        const l = await tab.js(`performance.getEntriesByName('una-realtime-live')[0]?.startTime ?? null`);
        return p !== null && l !== null ? Math.round(l - p) : null;
    };
    numbers.paint_to_live_ms = { worker: await live(first) };
    numbers.wasm_memory = info?.memory ?? null;
    numbers.paint_to_ready_ms = ready && paint !== null ? Math.round(ready.since - paint) : null;
    numbers.start_to_ready_ms = fresh?.total_ms ?? null;
    numbers.first_open = fresh;
    let second = await openTab('/messages');
    const joined = await second.mark('una-sync-joined', 12_000);
    const secondMarks = (await second.marks()).map((m) => m.name);
    check(s, 'the second tab joins it and starts no worker of its own', !!joined && !secondMarks.includes('una-sync-start') && (await syncWorkers()) === 1, secondMarks);
    const one = await connections(1);
    check(s, 'two tabs of one member make one realtime connection', one === 1, { connections: one });
    numbers.heap_worker_mode = { leader: await first.heap(), follower: await second.heap() };

    // ---------- A change through the API, in both tabs from the stream ----------
    const hello = `Both tabs hear this ${tag}`;
    await say(hello);
    const inFirst = await shows(first, hello);
    const inSecond = await shows(second, hello);
    check(s, 'a message sent through the API shows in both tabs, from the stream', inFirst && inSecond, { first: inFirst, second: inSecond });

    // ---------- The leader's tab closes: the other takes over ----------
    // What the tab hears on the channel meanwhile, to say what happened if a check below fails.
    await second.js(`(() => { window.__heard = []; const c = new BroadcastChannel('una-sync-v1'); c.onmessage = (e) => window.__heard.push([Math.round(performance.now()), e.data.t, e.data.text ? e.data.text.slice(0, 3000) : e.data.status ?? '']); window.__heardOn = c; })()`);
    const closedAt = Date.now();
    await first.close();
    const took = await second.mark('una-sync-leader', 10_000);
    const tookReady = await second.mark('una-sync-ready', 10_000);
    numbers.handover = {
        lock_ms: took ? Math.round(took.at - closedAt) : null,
        ready_ms: tookReady ? Math.round(tookReady.at - closedAt) : null,
        tries: tookReady?.detail?.times?.open_tries ?? null,
        times: tookReady?.detail?.times ?? null,
    };
    check(s, "closing the leader's tab hands over: the other takes the lock and opens the store, resuming", !!took?.detail?.takeover && !!tookReady?.detail?.resumed, numbers.handover);
    const after = `After the handover ${tag}`;
    await say(after);
    const stillHears = await shows(second, after, 10_000);
    check(s, 'after the handover the remaining tab still gets changes to the conversation it holds', stillHears, {
        row: await second.js(`${row}?.textContent ?? null`),
        marks: (await second.marks()).map((m) => [m.name, Math.round(m.since)]),
        ...(stillHears ? {} : { heard: await second.js('window.__heard'), now: Math.round(await second.js('performance.now()')) }),
    });
    const stillOne = await connections(1);
    check(s, 'and the browser still has one connection', stillOne === 1, { connections: stillOne });
    numbers.heap_after_handover = await second.heap();

    // ---------- Handover after handover, a message sent 0 to 80 ms after each new worker is ready ----------
    // Where a change made as the new socket says hello lands: in its first frame, pushed, or nowhere.
    {
        const listen = (tab) =>
            tab.js(`(() => { window.__heard = []; const c = new BroadcastChannel('una-sync-v1'); c.onmessage = (e) => window.__heard.push([Math.round(performance.now()), e.data.t, e.data.text ? e.data.text.slice(0, 3000) : e.data.status ?? '']); window.__heardOn = c; })()`);
        const missed = [];
        const offsets = [0, 0, 5, 10, 15, 20, 25, 30, 40, 60, 80, 0];
        for (const [i, offset] of offsets.entries()) {
            const next = await openTab('/messages');
            await next.mark('una-sync-joined', 12_000);
            await listen(next);
            await second.close();
            const ready = await next.mark('una-sync-ready', 10_000);
            await sleep(offset);
            const line = `Handover ${i} at ${offset} ms ${tag}`;
            const sentAt = Math.round(await next.js('performance.now()'));
            await say(line);
            if (!(await shows(next, line, 8000))) missed.push({ offset, sentAt, ready: ready && Math.round(ready.since), marks: (await next.marks()).map((m) => [m.name, Math.round(m.since)]), heard: await next.js('window.__heard'), row: await next.js(`${row}?.textContent ?? null`) });
            second = next;
        }
        check(s, `${offsets.length} handovers more, each with a message sent 0 to 80 ms after the new worker is ready: every one shows`, missed.length === 0, missed.slice(0, 2));
    }

    // ---------- A leader that goes without a word (its renderer ended): taken over all the same ----------
    // The browser ends the leader's renderer as its task manager would (chrome://kill): no pagehide, so no `gone`, and
    // nothing of it left to hold the lock. Not Page.crash: on CI's Ubuntu runner the crashed renderer held the lock and
    // its socket for over a minute, through the checks below too, though its tab was closed (most likely its process
    // lived on while the host's crash handler took it in), and on Linux Page.crash never answers.
    const third = await openTab('/messages');
    await third.mark('una-sync-joined', 12_000);
    const crashedAt = Date.now();
    await b.send('Page.navigate', { url: 'chrome://kill', transitionType: 'typed' }, second.sessionId);
    const crashTook = await third.mark('una-sync-leader', 10_000);
    const crashReady = await third.mark('una-sync-ready', 10_000);
    numbers.crash_handover = { lock_ms: crashTook ? Math.round(crashTook.at - crashedAt) : null, ready_ms: crashReady ? Math.round(crashReady.at - crashedAt) : null };
    const afterCrash = `After a crash ${tag}`;
    await say(afterCrash);
    const crashTaken = !!crashTook?.detail?.takeover && !!crashReady?.detail?.resumed && (await shows(third, afterCrash, 10_000));
    check(s, "a leader whose renderer ended without a word is taken over too: the next tab takes the lock, resumes, and hears of the conversation", crashTaken, {
        ...numbers.crash_handover,
        takeover: crashTook?.detail ?? null,
        resumed: crashReady?.detail?.resumed ?? null,
        // Who holds the lock, when nobody took it over.
        ...(crashTaken ? {} : { locks: await third.js(`navigator.locks.query().then((q) => ({ held: q.held.map((l) => l.name), pending: q.pending.map((l) => l.name) }))`).catch(() => null), marks: (await third.marks()).map((m) => m.name) }),
    });
    await second.close();

    // ---------- Back to a page the browser kept: it asks who is signed in, and streams again ----------
    await third.js('window.__kept = true');
    const historyAt = (await b.send('Page.getNavigationHistory', {}, third.sessionId)).result;
    await b.send('Page.navigate', { url: BASE + '/people' }, third.sessionId);
    await third.until(`location.pathname === '/people' && document.documentElement.dataset.ready !== undefined`, 10_000);
    await b.send('Page.navigateToHistoryEntry', { entryId: historyAt.entries[historyAt.currentIndex].id }, third.sessionId);
    await third.until(`location.pathname === '/messages'`, 10_000);
    const restored = await third.js('window.__kept === true');
    // Why the browser didn't keep it, when it didn't (Chrome's own words).
    const notKept = restored ? null : await third.js(`(() => { const r = performance.getEntriesByType('navigation')[0]?.notRestoredReasons; const all = []; const walk = (n) => { if (!n) return; for (const x of n.reasons ?? []) all.push(x.reason ?? x); for (const c of n.children ?? []) walk(c); }; walk(r); return all; })()`).catch(() => null);
    const readies = async () => (await third.marks()).filter((m) => m.name === 'una-sync-ready').length;
    const before = restored ? 1 : 0;
    const again = await third.until(`performance.getEntriesByName('una-sync-ready').length > ${before}`, 10_000);
    const backLine = `Back again ${tag}`;
    await say(backLine);
    const hearsBack = await shows(third, backLine, 10_000);
    const backOne = await connections(1);
    check(s, 'back to a page the browser kept (or loaded again), the stream starts again: one connection, and the message shows', again && hearsBack && backOne === 1, { restored, notKept, readies: await readies(), connections: backOne });
    const leader = third;

    // ---------- Signing out in another tab closes the leader's store ----------
    await go('/');
    await until(`document.querySelector('[data-ui="menu-trigger"]')`, 8000);
    await js(`document.querySelector('[data-ui="menu-trigger"]').focus()`);
    await key('ArrowUp');
    // Up from the account menu's display tools, its last items, to Sign out above them.
    await until(`document.activeElement?.getAttribute('role')?.startsWith('menuitem')`, 5000);
    for (let i = 0; i < 5 && !(await js(`document.activeElement?.textContent.includes('Sign out')`)); i++) await key('ArrowUp');
    await until(`document.activeElement?.textContent.includes('Sign out')`, 5000);
    await key('Enter');
    await until(`document.querySelector('[data-ui="guest-home"]')`, 8000);
    const closedStore = await (async () => {
        for (const t0 = Date.now(); Date.now() - t0 < 8000; await sleep(100)) if ((await syncWorkers()) === 0) return true;
        return false;
    })();
    const leaderOut = await leader.until(`!document.querySelector('[data-ui="menu-trigger"]')`, 8000);
    const none = await connections(0);
    check(s, "signing out in a tab ends the stream in every tab at once: the leader's worker closes its store and goes, and the leader's page knows nobody", closedStore && leaderOut && none === 0, { workers: await syncWorkers(), leaderOut, at: await leader.js('location.pathname'), connections: none });
    await leader.close();
    await send('Page.navigate', { url: 'about:blank' });

    // ---------- Where no worker can run: a socket in each tab, as before ----------
    await signInAs(me);
    await send('Page.navigate', { url: 'about:blank' });
    await connections(0, 8000);
    for (const [why, options] of [
        ['without Web Locks', { before: `Object.defineProperty(Navigator.prototype, 'locks', { get: () => undefined, configurable: true });` }],
        ["when the worker's script doesn't load", { block: true }],
    ]) {
        const a = await openTab('/messages', options);
        const c = await openTab('/messages', options);
        await sleep(1500);
        const two = await connections(2);
        const line = `Each its own ${why} ${tag}`;
        await say(line);
        const both = (await shows(a, line)) && (await shows(c, line));
        const marks = [...(await a.marks()), ...(await c.marks())].map((m) => m.name);
        const targets = ((await b.send('Target.getTargets')).result?.targetInfos ?? []).map((x) => `${x.type}:${x.url.replace(BASE, '')}`);
        check(s, `${why}, each tab keeps a socket of its own: two connections, and the message shows in both`, two === 2 && both && !marks.includes('una-sync-ready'), { connections: two, both, marks, targets });
        if (why === 'without Web Locks') {
            numbers.heap_page_mode = { page: (await a.heap()).page };
            numbers.paint_to_live_ms.page = await live(a);
        }
        await a.close();
        await c.close();
        await connections(0, 8000);
    }

    check(s, 'nothing refused or thrown in the tabs or their workers', troubles.length === 0, troubles.slice(0, 5));
    console.log(`sync numbers: ${JSON.stringify(numbers)}`);
    b.close();
    await clearSession();
    return numbers;
}
