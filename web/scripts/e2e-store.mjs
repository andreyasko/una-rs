// Stage 5.4's checks (docs/web-offline.md, "Pages from the store"): an item's page, a profile's, a group's and a
// conversation are kept in the sync worker's store with their versions, so going back to one draws it at once with
// no request and the stream brings what changed meanwhile; offline they open from the store with their pending writes
// in place; a tombstone takes the kept copy out of the store and every tab, and voids a write queued for it; and
// another profile sees nothing kept for the first.
//
// It prints what load/results.md records: for Back to each page, the requests made, the time to drawn and the bytes
// transferred (`MEASURE=1` prints only those, which is how the numbers before 5.4 were taken).
//
// The tabs are targets of the run's own Chrome over a browser-level connection, as in e2e-outbox.mjs, with DevTools'
// "no network" on the tabs and their workers. Run as `me` (the writer, with `counterpart` in their conversation), who
// signs in here; ends signed out.

import { browserClient } from './e2e-sync.mjs';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/**
 * Every tab records the layout shifts no input caused, the view transitions it ran and how long the store took to
 * answer each view it was asked for (src/sync/protocol.ts's `read` and `answer`), from before its first script.
 */
const PRELUDE = `window.__reads = []; { const post = BroadcastChannel.prototype.postMessage; const heard = new WeakSet(); BroadcastChannel.prototype.postMessage = function (m) { if (m?.t === 'read' && m.what?.view) { if (!heard.has(this)) { heard.add(this); this.addEventListener('message', ({ data: a }) => { const read = a?.t === 'answer' && window.__reads.find((r) => r.tab === a.to && r.id === a.id); if (read) { read.ms = performance.now() - read.at; read.had = a.data !== null; } }); } window.__reads.push({ tab: m.tab, id: m.id, view: m.what.view, at: performance.now(), ms: null, had: null }); } return post.call(this, m); }; }
window.__shifts = []; try { new PerformanceObserver((l) => { for (const e of l.getEntries()) if (!e.hadRecentInput) window.__shifts.push({ value: e.value, at: Math.round(e.startTime), moved: (e.sources || []).map((x) => (x.node && x.node.nodeType === 1 ? x.node.tagName.toLowerCase() + (x.node.dataset.ui ? '[' + x.node.dataset.ui + ']' : '') + ' ' + JSON.stringify([x.previousRect.y, x.currentRect.y, x.previousRect.height, x.currentRect.height]) : '?')) }); }).observe({ type: 'layout-shift', buffered: true }); } catch {}
window.__vt = []; if (document.startViewTransition) { const start = document.startViewTransition.bind(document); document.startViewTransition = (arg) => { const t = start(arg); const rec = { types: [...(arg && arg.types ? arg.types : [])], at: performance.now(), ready: 'pending' }; window.__vt.push(rec); t.ready.then(() => (rec.ready = 'ok'), (e) => (rec.ready = String(e && e.name))); return t; }; }`;

/**
 * How long the store has, by view, before the network is asked as well: STORE_ALONE_MS and STORE_READ_MS in
 * src/member/page.tsx, and src/messages/store.ts's 100, a millisecond less for the timer's own grain.
 */
const STORE_HAS_MS = { page: 14, connections: 99, messages: 99 };
/** Times a page is opened again when the store had it and answered too late: a CI machine's worker can be that slow. */
const TRIES = 3;

/** What a page shows once drawn, by what it is. */
export const DRAWN = {
    item: `!!document.querySelector('[data-ui="member-page"]:not([data-pending]) [data-ui="item-view"]') && !document.querySelector('main [aria-busy="true"]:not([data-ui="comment"])')`,
    profile: `!!document.querySelector('[data-ui="member-page"] [data-ui="profile-header"]') && !document.querySelector('main [aria-busy="true"]')`,
    group: `!!document.querySelector('[data-ui="member-page"] [data-ui="group-header"]')`,
    conversation: `document.querySelectorAll('[data-ui="message"]').length > 0 && !document.querySelector('[data-ui="messenger-wait"]')`,
    home: `!!document.querySelector('[data-ui="member-home"]') && !!document.querySelector('[data-ui="feed-card"]')`,
};

export async function storeChecks(t) {
    const { api, check, signInAs, clearSession, me, counterpart, tag, BASE, CDP_PORT } = t;
    const s = 'store';
    const b = await browserClient(CDP_PORT);
    const troubles = [];
    let offline = false;
    const sessions = new Set();
    const attached = new Set();
    /** Each worker's session, by its tab's. */
    const workerOf = new Map();
    const tabOf = new Map();
    const conditions = () => ({ offline, latency: 0, downloadThroughput: -1, uploadThroughput: -1 });
    async function follow(sessionId, waiting) {
        sessions.add(sessionId);
        await b.send('Network.enable', {}, sessionId);
        await b.send('Network.emulateNetworkConditions', conditions(), sessionId);
        for (const method of ['Runtime.enable', 'Log.enable']) await b.send(method, {}, sessionId);
        if (waiting) await b.send('Runtime.runIfWaitingForDebugger', {}, sessionId);
    }
    /** Requests by id: url, method, the tab (page session) they came from, bytes. */
    const requests = new Map();
    b.on((msg) => {
        if (msg.method === 'Target.attachedToTarget') {
            const { sessionId, targetInfo, waitingForDebugger } = msg.params;
            if (attached.has(targetInfo.targetId) && targetInfo.type !== 'page') return;
            attached.add(targetInfo.targetId);
            if (targetInfo.type === 'worker' && msg.sessionId && targetInfo.url.endsWith('/sync-worker.js')) {
                workerOf.set(msg.sessionId, sessionId);
                tabOf.set(sessionId, msg.sessionId);
            }
            if (targetInfo.type !== 'page') void follow(sessionId, waitingForDebugger);
        }
        if (msg.method === 'Target.detachedFromTarget') sessions.delete(msg.params.sessionId);
        if (msg.method === 'Network.requestWillBeSent') {
            const { requestId, request, type } = msg.params;
            requests.set(`${msg.sessionId}:${requestId}`, { url: request.url, method: request.method, type, tab: tabOf.get(msg.sessionId) ?? msg.sessionId, at: Date.now(), bytes: 0, status: null });
        }
        if (msg.method === 'Network.responseReceived') {
            const r = requests.get(`${msg.sessionId}:${msg.params.requestId}`);
            if (r) r.status = msg.params.response.status;
        }
        if (msg.method === 'Network.loadingFinished') {
            const r = requests.get(`${msg.sessionId}:${msg.params.requestId}`);
            if (r) r.bytes = msg.params.encodedDataLength;
        }
        if (msg.method === 'Runtime.exceptionThrown') {
            const what = msg.params.exceptionDetails.exception?.description ?? msg.params.exceptionDetails.text;
            if (!/navigation preload request failed/.test(what)) troubles.push(what);
        }
        if (msg.method === 'Log.entryAdded' && /Content Security Policy/i.test(msg.params.entry.text)) troubles.push(msg.params.entry.text.slice(0, 200));
    });
    await b.send('Target.setDiscoverTargets', { discover: true });

    const pages = new Set();
    async function setOffline(on) {
        offline = on;
        const set = (ids) => Promise.all(ids.map((id) => b.send('Network.emulateNetworkConditions', conditions(), id)));
        const all = [...sessions];
        if (on) await set(all);
        else {
            await set(all.filter((id) => !pages.has(id)));
            await set(all.filter((id) => pages.has(id)));
        }
    }

    const tabs = new Set();
    async function openTab(path) {
        const { result } = await b.send('Target.createTarget', { url: 'about:blank' });
        const targetId = result.targetId;
        attached.add(targetId);
        const sessionId = (await b.send('Target.attachToTarget', { targetId, flatten: true })).result.sessionId;
        for (const method of ['Page.enable', 'Runtime.enable', 'Log.enable']) await b.send(method, {}, sessionId);
        sessions.add(sessionId);
        pages.add(sessionId);
        await b.send('Network.enable', {}, sessionId);
        await b.send('Network.emulateNetworkConditions', conditions(), sessionId);
        await b.send('Target.setAutoAttach', { autoAttach: true, waitForDebuggerOnStart: true, flatten: true }, sessionId);
        await b.send('Page.addScriptToEvaluateOnNewDocument', { source: PRELUDE }, sessionId);
        const tab = {
            sessionId,
            targetId,
            js: async (expression) => {
                const r = await b.send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true }, sessionId);
                if (r.result?.exceptionDetails) throw new Error(`${expression.slice(0, 120)}: ${r.result.exceptionDetails.exception?.description ?? r.result.exceptionDetails.text}`);
                return r.result?.result?.value;
            },
            until: async (expression, ms = 8000) => {
                for (const t0 = Date.now(); Date.now() - t0 < ms; await sleep(50)) if (await tab.js(`(async () => !!(await (${expression})))()`).catch(() => false)) return true;
                return false;
            },
            go: async (to) => {
                await tab.js('window.__old = true').catch(() => {});
                await b.send('Page.navigate', { url: BASE + to }, sessionId);
                return tab.until(`!window.__old && document.documentElement.dataset.ready !== undefined`, 15_000);
            },
            /** Follows a link inside the app, as a click on one would. */
            link: (to) => tab.js(`(() => { const a = document.createElement('a'); a.href = ${JSON.stringify(to)}; a.dataset.e2e = ''; document.querySelector('main').append(a); a.click(); a.remove(); })()`),
            joined: () => tab.until(`performance.getEntriesByName('una-sync-joined').length`, 15_000),
            close: async () => {
                tabs.delete(tab);
                pages.delete(sessionId);
                await b.send('Target.closeTarget', { targetId });
            },
        };
        tabs.add(tab);
        if (path) await tab.go(path);
        return tab;
    }
    const closeAll = async () => {
        for (const tab of [...tabs]) await tab.close();
        await sleep(400);
    };
    /** The requests a tab and its worker made since `since` (the socket's frames aren't requests), but the service worker's. */
    const madeBy = (tab, since) => [...requests.values()].filter((r) => r.tab === tab.sessionId && r.at >= since && !r.url.startsWith('ws') && r.type !== 'WebSocket' && r.type !== 'Ping');

    /**
     * Back to `path` (reached by a link from the home, left by a link to the home): the requests made from Back until a
     * second after the page is drawn, the time from Back to drawn, and the bytes transferred.
     */
    async function back(tab, path, drawn) {
        await tab.link(path);
        const there = await tab.until(drawn, 10_000);
        await sleep(1200);
        await tab.link('/');
        await tab.until(DRAWN.home, 10_000);
        await sleep(800);
        const since = Date.now();
        await tab.js(`window.__vt = []`);
        const ms = await tab.js(`(async () => {
            const t0 = performance.now();
            const seen = new Promise((r) => { const done = () => ${drawn}; if (done()) return r(0); const o = new MutationObserver(() => { if (done()) { o.disconnect(); r(performance.now() - t0); } }); o.observe(document.body, { subtree: true, childList: true, attributes: true }); setTimeout(() => { o.disconnect(); r(-1); }, 8000); });
            history.back();
            return Math.round((await seen) * 10) / 10;
        })()`);
        await sleep(1500);
        const made = madeBy(tab, since);
        const transitions = await tab.js(`window.__vt.map((v) => ({ types: v.types, ready: v.ready }))`);
        return { there, ms, requests: made.length, urls: made.map((r) => `${r.method} ${r.url.replace(BASE, '')} ${r.status}`), bytes: made.reduce((n, r) => n + (r.bytes || 0), 0), transitions };
    }

    /**
     * A page opened before, reached by a link after a reload (the tab's memory is gone; the store isn't): the requests
     * made until a second after it is drawn, the time to drawn and the bytes.
     */
    async function openedAgain(tab, path, drawn) {
        await tab.go('/');
        await tab.until(DRAWN.home, 10_000);
        await tab.joined();
        await sleep(800);
        // The leader's catch-up from the kept cursor (5.2), which now holds the kept views too.
        const caught = await tab.js(`(performance.getEntriesByName('una-sync-caught')[0]?.detail ?? null)`).catch(() => null);
        const since = Date.now();
        await tab.js(`window.__vt = []; window.__reads.length = 0`);
        const ms = await tab.js(`(async () => {
            const t0 = performance.now();
            const seen = new Promise((r) => { const done = () => ${drawn}; const o = new MutationObserver(() => { if (done()) { o.disconnect(); r(performance.now() - t0); } }); o.observe(document.body, { subtree: true, childList: true, attributes: true }); setTimeout(() => { o.disconnect(); r(-1); }, 8000); });
            const a = document.createElement('a'); a.href = ${JSON.stringify(path)}; document.querySelector('main').append(a); a.click(); a.remove();
            return Math.round((await seen) * 10) / 10;
        })()`);
        await sleep(1500);
        const made = madeBy(tab, since);
        const transitions = await tab.js(`window.__vt.map((v) => ({ types: v.types, ready: v.ready }))`);
        return { ms, requests: made.length, urls: made.map((r) => `${r.method} ${r.url.replace(BASE, '')} ${r.status}`), bytes: made.reduce((n, r) => n + (r.bytes || 0), 0), transitions, caught, reads: await tab.js(`window.__reads.map(({ view, ms, had }) => ({ view, ms: ms && Math.round(ms * 10) / 10, had }))`) };
    }
    /**
     * `openedAgain`, once more when the network was asked only because the store, which had the page, answered after
     * the time it is given: by design both are asked then. A page the store didn't have, or one asked of the network
     * though the store answered in time, is what the checks are for, and isn't tried again.
     */
    async function again(tab, what, path, drawn) {
        for (let tries = 1; ; tries++) {
            const n = { ...(await openedAgain(tab, path, drawn)), tries };
            const late = n.reads.some((r) => r.had && r.ms >= STORE_HAS_MS[r.view]);
            if (!late || tries === TRIES || fromStore(what, n)) return n;
        }
    }
    /** What an open page tells una-rs once it has been in view a second (src/member/seen.ts): asks for nothing. */
    const SAID = /^(POST|PUT) \S*\/(content\/\d+\/view|discussions\/\d+\/read)\b/;
    /** Whether a page opened with no request for its data (a conversation: for its messages). */
    function fromStore(what, n) {
        // Data: what the API answers, not a picture of the page (a file the page shows, `/api/v1/files/...`).
        const asked = n.urls.filter((u) => u.includes('/api/v1/') && !u.includes('/api/v1/files/') && !SAID.test(u));
        return n.ms >= 0 && (what === 'conversation' ? !asked.some((u) => /\/messages\?/.test(u)) : asked.length === 0);
    }

    // ---------- Who and what ----------
    const meNow = await api('GET', '/me', undefined, me.token);
    const mine = { account: meNow.account.id, profile: meNow.active_profile_id };
    const them = (await api('GET', '/me', undefined, counterpart.token)).active_profile_id;
    const post = await api('POST', '/feed-posts', { body_html: `<p>Store target ${tag}</p>`, audience: 'public' }, me.token);
    const item = post.object.id;
    await api('POST', `/content/${item}/comments`, { body: `A first comment ${tag}` }, counterpart.token);
    const talk = await api('POST', '/conversations', { member_ids: [them], text: `Store talk ${tag}` }, me.token);
    await api('POST', `/conversations/${talk.id}/messages`, { text: `A reply ${tag}` }, counterpart.token);
    const groups = await api('GET', '/groups?limit=10', undefined, me.token);
    const group = groups.items.find((g) => !g.private && g.visibility !== 'secret') ?? groups.items[0];
    const targets = {
        item: `/feed-posts/${item}`,
        profile: `/people/${them}`,
        group: `/groups/${group.id}`,
        conversation: `/messages/${talk.id}`,
    };

    await clearSession();
    await signInAs(me);
    const home = await openTab('/');
    await home.until(`performance.getEntriesByName('una-sync-ready').length`, 15_000);
    await home.joined();
    await home.until(DRAWN.home, 10_000);

    const numbers = {};
    for (const [what, path] of Object.entries(targets)) numbers[what] = await back(home, path, DRAWN[what]);
    console.log(`[store] Back: ${JSON.stringify(numbers)}`);
    const reloaded = {};
    for (const [what, path] of Object.entries(targets)) reloaded[what] = await again(home, what, path, DRAWN[what]);
    console.log(`[store] After a reload: ${JSON.stringify(reloaded)}`);
    if (process.env.MEASURE) {
        for (const [what, n] of Object.entries(numbers)) check(s, `measured: Back to the ${what}`, n.there && n.ms >= 0, n);
        for (const [what, n] of Object.entries(reloaded)) check(s, `measured: a link to the ${what} after a reload`, n.ms >= 0, n);
        await closeAll();
        b.close();
        await clearSession();
        return;
    }

    const ui = (name) => `document.querySelector('[data-ui="${name}"]')`;
    const api$ = (path) => api('GET', path, undefined, me.token);
    const reqs = (tab, since, re) => madeBy(tab, since).filter((r) => re.test(r.url)).map((r) => `${r.method} ${r.url.replace(BASE, '')}`);

    // ---------- Back draws at once from what is kept, with no request, the transition once ----------
    for (const [what, n] of Object.entries(numbers)) {
        // At once: with no request, in the one transition Back starts; as the transitions' check allows, a plain swap
        // only when the page drew later than READY_MS (300 ms), which CI's slower Linux runner's first Back can.
        const once = n.transitions.length === 1 && n.transitions[0].ready === 'ok' && n.transitions[0].types.includes('back');
        const swapped = n.transitions.length === 0 && n.ms > 300;
        check(s, `Back to the ${what} makes no request and draws at once, its view transition running once`, n.there && n.requests === 0 && n.ms >= 0 && n.ms < 1000 && (once || swapped), n);
    }
    for (const [what, n] of Object.entries(reloaded)) {
        if (what !== 'conversation') check(s, `after a reload, a link to the ${what} draws it from the store: no request for its data`, fromStore(what, n), n);
        else check(s, 'after a reload, a link to the conversation draws its messages from the store: no request for them', fromStore(what, n), n);
    }

    // ---------- A change made elsewhere meanwhile comes from the stream ----------
    {
        await home.link(targets.item);
        await home.until(DRAWN.item, 10_000);
        await sleep(800);
        await home.link('/');
        await home.until(DRAWN.home, 10_000);
        const words = `Commented meanwhile ${tag}`;
        await api('POST', `/content/${item}/comments`, { body: words }, counterpart.token);
        await sleep(600);
        const since = Date.now();
        await home.js('history.back()');
        await home.until(DRAWN.item, 5000);
        const came = await home.until(`document.querySelector('[data-ui="thread"]')?.textContent.includes(${JSON.stringify(words)}) || !!document.querySelector('[data-ui="thread-new"]')`, 6000);
        await sleep(800);
        const asked = reqs(home, since, /\/api\/v1\/(layout|content)\//).filter((r) => !SAID.test(r));
        check(s, 'a comment made elsewhere while the item was left comes with Back from the stream (the page held as a view), with no request for the page or its comments', came && asked.length === 0, { came, asked });
    }
    {
        await home.link(targets.conversation);
        await home.until(DRAWN.conversation, 10_000);
        await sleep(1500);
        await home.link('/');
        await home.until(DRAWN.home, 10_000);
        // Written from another of the member's devices: nothing unread, so the conversation opens at its end, as Back
        // left it (one opened at a read marker online reads around it, as before).
        const words = `Written meanwhile ${tag}`;
        await api('POST', `/conversations/${talk.id}/messages`, { text: words }, me.token);
        await sleep(600);
        const since = Date.now();
        await home.js('history.back()');
        const came = await home.until(`[...document.querySelectorAll('[data-ui="message"]')].some((m) => m.textContent.includes(${JSON.stringify(words)}))`, 6000);
        await sleep(800);
        const asked = reqs(home, since, /\/api\/v1\/conversations\/\d+\/messages/);
        check(s, 'a message sent from another device while the conversation was left comes with Back from the stream, with no request for the messages', came && asked.length === 0, { came, asked });
        await home.link('/');
        await home.until(DRAWN.home, 10_000);
    }

    // ---------- Offline: the pages open from the store, their pending writes in place ----------
    const never = await api('POST', '/feed-posts', { body_html: `<p>Never opened here ${tag}</p>`, audience: 'public' }, counterpart.token);
    {
        const itemTab = await openTab(targets.item);
        await itemTab.until(`!!document.querySelector('[data-ui="comment-box"] textarea')`, 10_000);
        await itemTab.joined();
        const talkTab = await openTab(targets.conversation);
        await talkTab.until(`!!document.querySelector('[data-ui="writer"] [data-ui="editor-text"]')`, 10_000);
        await talkTab.joined();
        await sleep(1200);
        await setOffline(true);
        const comment = `Comment kept offline ${tag}`;
        const message = `Message kept offline ${tag}`;
        await itemTab.js(`document.querySelector('[data-ui="comment-box"] textarea').value = ${JSON.stringify(comment)}`);
        await itemTab.js(`document.querySelector('[data-ui="comment-box"]').requestSubmit()`);
        await itemTab.until(`!!document.querySelector('[data-ui="comment-pending"]')`, 4000);
        await talkTab.js(`document.querySelector('[data-ui="writer"] [data-ui="editor-text"]').focus()`);
        await b.send('Input.insertText', { text: message }, talkTab.sessionId);
        const base = { key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13, nativeVirtualKeyCode: 13, modifiers: 0 };
        await b.send('Input.dispatchKeyEvent', { type: 'keyDown', ...base, text: '\r', unmodifiedText: '\r' }, talkTab.sessionId);
        await b.send('Input.dispatchKeyEvent', { type: 'keyUp', ...base }, talkTab.sessionId);
        await talkTab.until(`!!document.querySelector('[data-ui="message-pending"]')`, 4000);
        await sleep(500);

        const shifted = (tab) => tab.js(`window.__shifts.reduce((n, e) => n + e.value, 0)`);
        const opened = {};
        for (const [what, path] of Object.entries(targets)) {
            const tab = await openTab(path);
            const drawn = await tab.until(DRAWN[what], 12_000);
            let inPlace = true;
            if (what === 'item') inPlace = await tab.until(`[...document.querySelectorAll('[data-ui="comment"][data-pending]')].some((c) => c.textContent.includes(${JSON.stringify(comment)}))`, 8000);
            if (what === 'conversation') inPlace = await tab.until(`[...document.querySelectorAll('[data-ui="message-pending"]')].some((m) => m.textContent.includes(${JSON.stringify(message)}))`, 8000);
            const line = await tab.until(`!!${ui('offline-mark')}`, 4000);
            await sleep(300);
            const shift = Math.round((await shifted(tab)) * 1000) / 1000;
            opened[what] = { drawn, inPlace, line, shift, ...(shift > 0.02 ? { moved: await tab.js(`window.__shifts`) } : {}), ...(drawn ? {} : { main: await tab.js(`document.querySelector('main')?.innerHTML.slice(0, 400) ?? null`) }) };
            await tab.close();
        }
        const all = Object.values(opened).every((o) => o.drawn && o.inPlace && o.line && o.shift <= 0.02);
        check(s, 'offline, an item, a profile, a group and a conversation opened before open from the store with the offline line, a pending comment under its item and a message in its conversation, nothing moving', all, opened);
        const unsaved = await openTab(`/feed-posts/${never.object.id}`);
        const plain = await unsaved.until(`!!${ui('page-unsaved')}`, 12_000);
        check(s, 'offline, a page never opened says plainly it needs a connection', plain && !(await unsaved.js(`document.body.innerText.includes(${JSON.stringify(`Never opened here ${tag}`)})`)), await unsaved.js(`document.querySelector('main')?.innerText.slice(0, 200) ?? null`));
        await unsaved.close();

        await setOffline(false);
        await home.js(`dispatchEvent(new Event('online'))`).catch(() => {});
        let counts = { comments: 0, messages: 0 };
        for (let i = 0; i < 60; i++, await sleep(250)) {
            counts = {
                comments: (await api$(`/content/${item}/comments?limit=50`)).items.filter((c) => c.body.includes(comment)).length,
                messages: (await api$(`/conversations/${talk.id}/messages?limit=50`)).items.filter((m) => (m.text ?? '').includes(message)).length,
            };
            if (counts.comments && counts.messages) break;
        }
        await sleep(1000);
        counts = {
            comments: (await api$(`/content/${item}/comments?limit=50`)).items.filter((c) => c.body.includes(comment)).length,
            messages: (await api$(`/conversations/${talk.id}/messages?limit=50`)).items.filter((m) => (m.text ?? '').includes(message)).length,
        };
        check(s, 'back online, the comment and the message written offline are sent once each', counts.comments === 1 && counts.messages === 1, counts);
        await itemTab.close();
        await talkTab.close();
    }

    // ---------- An item deleted elsewhere goes from the store and every tab; a write queued for it is void ----------
    {
        const doomed = await api('POST', '/feed-posts', { body_html: `<p>Doomed ${tag}</p>`, audience: 'public' }, me.token);
        const doomedItem = doomed.object.id;
        const a = await openTab(`/feed-posts/${doomedItem}`);
        await a.until(`!!document.querySelector('[data-ui="comment-box"] textarea')`, 10_000);
        await a.joined();
        const c = await openTab(`/feed-posts/${doomedItem}`);
        await c.until(DRAWN.item, 10_000);
        await c.joined();
        await sleep(1200);
        // The worker sends nothing for a while (a profile switch's hold, which any tab may ask for): the comment waits.
        const k = `${mine.account}/${mine.profile}`;
        await a.js(`new BroadcastChannel('una-sync-v1').postMessage({ t: 'hold', tab: 'e2e-store', k: ${JSON.stringify(k)} })`);
        await sleep(300);
        const words = `Comment on what goes ${tag}`;
        const since = Date.now();
        await a.js(`document.querySelector('[data-ui="comment-box"] textarea').value = ${JSON.stringify(words)}`);
        await a.js(`document.querySelector('[data-ui="comment-box"]').requestSubmit()`);
        await a.until(`!!document.querySelector('[data-ui="comment-pending"]')`, 4000);
        await sleep(400);
        const del = await fetch(`${BASE}/api/v1/feed-posts/${doomedItem}`, { method: 'DELETE', headers: { authorization: `Bearer ${me.token}` } });
        const goneA = await a.until(`!!${ui('item-gone')}`, 8000);
        const goneC = await c.until(`!!${ui('item-gone')}`, 8000);
        const outboxNow = async () => {
            const state = await a.js(`(async () => { const ch = new BroadcastChannel('una-sync-v1'); return await new Promise((done) => { const t = setTimeout(() => done(null), 3000); ch.onmessage = (m) => { if (m.data?.t === 'answer' && m.data.to === 'e2e-store-read') { clearTimeout(t); ch.close(); done(m.data.data); } }; ch.postMessage({ t: 'read', tab: 'e2e-store-read', k: ${JSON.stringify(k)}, id: 1, what: 'outbox' }); }); })()`);
            return (JSON.parse(state ?? '{}').writes ?? []).find((w) => (w.path ?? '').includes(`/content/${doomedItem}/comments`));
        };
        let mineWrite = await outboxNow();
        for (let i = 0; i < 30 && mineWrite?.state !== 'void'; i++, await sleep(200)) mineWrite = await outboxNow();
        const drawnVoid = await a.until(`[...document.querySelectorAll('[data-ui="outbox-mark"], [data-ui="comment-pending"]')].some((e) => e.dataset.state === 'void' || e.textContent.includes(${JSON.stringify(t.words['web.outbox.line.void'] ?? '')}))`, 3000);
        await a.js(`new BroadcastChannel('una-sync-v1').postMessage({ t: 'hold', tab: 'e2e-store', k: ${JSON.stringify(k)}, release: true })`);
        await sleep(2000);
        const sent = reqs(a, since, new RegExp(`/content/${doomedItem}/comments`)).filter((r) => r.startsWith('POST'));
        check(s, 'an item deleted elsewhere is no longer available in every tab showing it, and a comment queued for it is void and never sent', del.ok && goneA && goneC && mineWrite?.state === 'void' && mineWrite?.about === doomedItem && drawnVoid && sent.length === 0, { deleted: del.status, goneA, goneC, write: mineWrite ? { state: mineWrite.state, about: mineWrite.about } : null, drawnVoid, sent });
        // Discarded where the outbox speaks of it.
        if (mineWrite) await a.js(`new BroadcastChannel('una-sync-v1').postMessage({ t: 'outbox', tab: 'e2e-store', k: ${JSON.stringify(k)}, seq: ${mineWrite.seq}, act: 'dismiss' })`);
        // And from the store: a tab opened with no network finds nothing kept of it.
        offline = true;
        const d = await openTab(`/feed-posts/${doomedItem}`);
        const none = await d.until(`!!${ui('page-unsaved')}`, 12_000);
        const shows = await d.js(`document.body.innerText.includes(${JSON.stringify(`Doomed ${tag}`)})`);
        await d.close();
        offline = false;
        check(s, 'and the store keeps nothing of it: opened with no network, the page says it needs a connection', none && !shows, { none, shows });
        await a.close();
        await c.close();
    }

    // ---------- A refused post has Edit, as a refused message has ----------
    {
        await home.go('/');
        await home.until(DRAWN.home, 10_000);
        await home.joined();
        const k = `${mine.account}/${mine.profile}`;
        const words = `Refused words ${tag}`;
        // Queued as the composer queues a post, with a poll of one option, which una-rs refuses (422).
        const write = {
            method: 'POST',
            path: '/feed-posts',
            body: JSON.stringify({ body_html: `<p>${words}</p>`, audience: 'public', poll: { question: 'Which?', options: ['Only one'], hidden_results: false } }),
            key: `e2e-store-${tag}`,
            meta: JSON.stringify({ author: null, text: words }),
        };
        await home.js(`new BroadcastChannel('una-sync-v1').postMessage({ t: 'write', tab: 'e2e-store-edit', k: ${JSON.stringify(k)}, id: 1, write: ${JSON.stringify(write)} })`);
        const refused = await home.until(`[...document.querySelectorAll('[data-ui="feed-pending"][data-state="refused"]')].some((p) => p.textContent.includes(${JSON.stringify(words)})) && !!document.querySelector('[data-ui="feed-pending"][data-state="refused"] [data-ui="pending-edit"]')`, 10_000);
        await home.js(`document.querySelector('[data-ui="feed-pending"][data-state="refused"] [data-ui="pending-edit"]').click()`);
        const opened = await home.until(`document.querySelector('[data-ui="composer-slot"] [data-ui="editor-text"]')?.textContent.includes(${JSON.stringify(words)})`, 8000);
        const gone = await home.until(`![...document.querySelectorAll('[data-ui="feed-pending"]')].some((p) => p.textContent.includes(${JSON.stringify(words)}))`, 4000);
        check(s, 'a post una-rs refused has Edit: its words go back into the composer, which opens with them, and the pending card goes', refused && opened && gone, { refused, opened, gone });
        // Not posted: the composer is closed again with its draft left as it is.
        await home.js(`document.querySelector('[data-ui="compose-cancel"], [data-ui="compose-discard"]')?.click()`).catch(() => {});
    }

    // ---------- Another profile sees nothing kept for the first ----------
    {
        const org = await api('POST', '/profiles', { kind: 'organization', display_name: `Store Co ${tag}` }, me.token);
        await home.go('/');
        await home.until(DRAWN.home, 10_000);
        await home.joined();
        await home.js(`${ui('menu-trigger')}.click()`);
        const option = `[...document.querySelectorAll('[role^="menuitem"]')].find((e) => e.textContent.includes(${JSON.stringify(`Store Co ${tag}`)}))`;
        await home.until(option, 5000);
        await home.js(`${option}.click()`);
        let acting = null;
        for (let i = 0; i < 40 && acting !== org.id; i++, await sleep(250)) acting = await home.js(`fetch('/api/v1/me', { headers: { accept: 'application/json' } }).then((r) => r.json()).then((m) => m.active_profile_id)`);
        await home.go('/');
        await home.until(`performance.getEntriesByName('una-sync-ready').length || performance.getEntriesByName('una-sync-joined').length`, 15_000);
        await sleep(1500);
        offline = true;
        const seen = {};
        for (const [what, path] of Object.entries({ item: targets.item, profile: targets.profile })) {
            const tab = await openTab(path);
            await tab.until(`!!${ui('page-unsaved')} || !!document.querySelector('[data-ui="member-page"]')`, 12_000);
            seen[what] = {
                // What is drawn instead: the page saying it needs a connection, or the app's own "not known yet" (the
                // second profile's store has no kit yet to draw a page with).
                shows: await tab.js(`document.querySelector('[data-ui="page-unsaved"], [data-ui="me-unknown"], [data-ui="member-page"], main [data-ui]')?.dataset.ui ?? document.body.innerText.slice(0, 80)`),
                unsaved: await tab.js(`!!${ui('page-unsaved')}`),
                kept: await tab.js(`document.body.innerText.includes(${JSON.stringify(`Store target ${tag}`)}) || !!document.querySelector('[data-ui="profile-header"], [data-ui="item-view"]')`),
            };
            await tab.close();
        }
        offline = false;
        check(s, 'acting as another profile of the account, nothing kept for the first is drawn offline: no page of its item or profile', acting === org.id && Object.values(seen).every((v) => !v.kept && v.shows !== 'member-page'), { acting: acting === org.id, seen });
    }

    await closeAll();
    b.close();
    await clearSession();
    check(s, 'nothing refused or thrown in the tabs or their workers', troubles.length === 0, troubles.slice(0, 5));
}
