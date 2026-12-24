// Stage 5.3's checks (docs/web-offline.md, "The outbox"): writes a member makes with no network are kept in the sync
// worker's outbox and sent once it is back, each once. Offline, a post, a reaction, a comment and a message each show
// at once where they belong, marked as waiting; they survive a reload offline and show in another tab; back online
// they are sent once each (the server's rows counted), also with the worker ended while a write was out and with the
// network dropping after the server had the request, and the marks go. A refused write says why where it was made; a
// session that ended (401) holds the queue until the member signs in again, then sends it; signing out with a write
// waiting asks first; another account signing in on the browser sees nothing of the queue and sends none of it;
// online-only actions are disabled offline with their reason; and a tab where no worker runs still sends directly.
// It prints what load/results.md records: a write made to it shown, per kind.
//
// "No network" is DevTools' (`Network.emulateNetworkConditions`) on the tabs and their workers, as in
// e2e-offline.mjs, and the tabs are targets of the run's own Chrome over a browser-level connection. The worker's own
// requests are held or dropped with `Fetch` on the worker's session. Run as `me` (the other member, with `counterpart`
// in their conversation) and `second` (the writer), who sign in here; ends signed out.

import { BUDGET } from './e2e-layout.mjs';
import { browserClient } from './e2e-sync.mjs';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** Every tab records the layout shifts no input caused, from before its first script. */
const SHIFTS = `window.__shifts = []; try { new PerformanceObserver((l) => { for (const e of l.getEntries()) if (!e.hadRecentInput) window.__shifts.push({ value: e.value, at: Math.round(e.startTime), moved: (e.sources || []).map((x) => (x.node && x.node.nodeType === 1 ? x.node.tagName.toLowerCase() + (x.node.dataset.ui ? '[' + x.node.dataset.ui + ']' : '') : '?')) }); }).observe({ type: 'layout-shift', buffered: true }); } catch {}`;

/** What a page of the origin keeps of the outbox's accounts: their OPFS stores. */
const STORES = `(async () => { const root = await navigator.storage.getDirectory(); const out = []; for await (const name of root.keys()) if (name.startsWith('.una-sync-')) out.push(name); return out; })()`;

export async function outboxChecks(t) {
    const { api, check, send, signInAs, clearSession, words, me, counterpart, second, tag, BASE, CDP_PORT } = t;
    const s = 'outbox';
    const b = await browserClient(CDP_PORT);
    const troubles = [];
    let offline = false;
    const sessions = new Set();
    const attached = new Set();
    /** Each tab's worker's session, by the tab's. */
    const workerOf = new Map();
    const conditions = () => ({ offline, latency: 0, downloadThroughput: -1, uploadThroughput: -1 });
    async function follow(sessionId, waiting) {
        sessions.add(sessionId);
        await b.send('Network.enable', {}, sessionId);
        await b.send('Network.emulateNetworkConditions', conditions(), sessionId);
        for (const method of ['Runtime.enable', 'Log.enable']) await b.send(method, {}, sessionId);
        if (waiting) await b.send('Runtime.runIfWaitingForDebugger', {}, sessionId);
    }
    /** What the scenario's workers sent: every write, with its key. */
    const writes = [];
    const statuses = new Map();
    /** The writes the server answered with a kept answer (`Idempotent-Replayed`). */
    const replays = new Set();
    b.on((msg) => {
        if (msg.method === 'Target.attachedToTarget') {
            const { sessionId, targetInfo, waitingForDebugger } = msg.params;
            if (attached.has(targetInfo.targetId) && targetInfo.type !== 'page') return;
            attached.add(targetInfo.targetId);
            if (targetInfo.type === 'worker' && msg.sessionId && targetInfo.url.endsWith('/sync-worker.js')) workerOf.set(msg.sessionId, sessionId);
            if (targetInfo.type !== 'page') void follow(sessionId, waitingForDebugger);
        }
        if (msg.method === 'Target.detachedFromTarget') sessions.delete(msg.params.sessionId);
        if (msg.method === 'Network.requestWillBeSent' && msg.params.request.method !== 'GET' && /\/api\/v1\/(feed-posts|content|conversations|notifications|profiles)/.test(msg.params.request.url))
            writes.push({ id: msg.params.requestId, url: msg.params.request.url, method: msg.params.request.method, key: msg.params.request.headers['idempotency-key'] ?? msg.params.request.headers['Idempotency-Key'] ?? null, from: msg.sessionId });
        if (msg.method === 'Network.responseReceived') {
            statuses.set(msg.params.requestId, msg.params.response.status);
            const headers = msg.params.response.headers ?? {};
            if (Object.keys(headers).some((h) => h.toLowerCase() === 'idempotent-replayed')) replays.add(msg.params.requestId);
        }
        if (msg.method === 'Network.loadingFailed') statuses.set(msg.params.requestId, `failed ${msg.params.errorText}`);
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
            // The workers first, then the pages, whose `online` asks them to send.
            await set(all.filter((id) => !pages.has(id)));
            await set(all.filter((id) => pages.has(id)));
        }
    }

    const tabs = new Set();
    async function openTab(path, { block = false } = {}) {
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
        await b.send('Page.addScriptToEvaluateOnNewDocument', { source: SHIFTS }, sessionId);
        if (block) {
            // No worker here: its script doesn't come (and the service worker, which would answer it, is passed by).
            b.on((msg) => {
                if (msg.method === 'Fetch.requestPaused' && msg.sessionId === sessionId) void b.send('Fetch.failRequest', { requestId: msg.params.requestId, errorReason: 'Failed' }, sessionId);
            });
            await b.send('Fetch.enable', { patterns: [{ urlPattern: '*/sync-worker.js*' }] }, sessionId);
            await b.send('Network.setBypassServiceWorker', { bypass: true }, sessionId);
        }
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
            type: (text) => b.send('Input.insertText', { text }, sessionId),
            enter: async () => {
                const base = { key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13, nativeVirtualKeyCode: 13, modifiers: 0 };
                await b.send('Input.dispatchKeyEvent', { type: 'keyDown', ...base, text: '\r', unmodifiedText: '\r' }, sessionId);
                await b.send('Input.dispatchKeyEvent', { type: 'keyUp', ...base }, sessionId);
            },
            joined: () => tab.until(`performance.getEntriesByName('una-sync-joined').length`, 15_000),
            leads: () => tab.js(`performance.getEntriesByName('una-sync-leader').length > 0 && performance.getEntriesByName('una-sync-ready').length > 0`),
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
    const ui = (name) => `document.querySelector('[data-ui="${name}"]')`;
    const count = (selector) => `document.querySelectorAll(${JSON.stringify(selector)}).length`;
    /** The tab whose worker holds the store now. */
    async function leader() {
        for (let i = 0; i < 100; i++) {
            for (const tab of tabs) if ((await tab.leads().catch(() => false)) && workerOf.has(tab.sessionId)) return tab;
            await sleep(100);
        }
        return null;
    }
    /** Holds or drops the requests to `pattern` the leader's worker sends, as `act` says; returns how to stop. */
    async function intercept(pattern, act) {
        const lead = await leader();
        const w = lead && workerOf.get(lead.sessionId);
        if (!w) return null;
        // A dedicated worker's requests may pause in its own session or in its page's, as Chrome routes them: both.
        const where = [w, lead.sessionId];
        const off = b.on((msg) => msg.method === 'Fetch.requestPaused' && where.includes(msg.sessionId) && act(msg.params, msg.sessionId));
        for (const at of where) await b.send('Fetch.enable', { patterns: [pattern] }, at);
        return { lead, stop: async () => (off(), await Promise.all(where.map((at) => b.send('Fetch.disable', {}, at)))) };
    }

    /** Measures, in the page, from `run` (an expression that starts the write) to `shown` being drawn. */
    const shownAfter = (tab, run, shown) =>
        tab.js(`(async () => {
            const t0 = performance.now();
            const seen = new Promise((r) => { const o = new MutationObserver(() => { if (${shown}) { o.disconnect(); r(performance.now() - t0); } }); o.observe(document.body, { subtree: true, childList: true, attributes: true }); setTimeout(() => { o.disconnect(); r(-1); }, 5000); });
            ${run};
            return Math.round((await seen) * 10) / 10;
        })()`);

    const numbers = {};
    const meNow = await api('GET', '/me', undefined, me.token);
    const mine = { account: meNow.account.id, profile: meNow.active_profile_id };
    const them = (await api('GET', '/me', undefined, counterpart.token)).active_profile_id;
    const target = await api('POST', '/feed-posts', { body_html: `<p>Outbox target ${tag}</p>`, audience: 'public' }, me.token);
    const item = target.object.id;
    const talk = await api('POST', '/conversations', { member_ids: [them], text: `Outbox talk ${tag}` }, me.token);
    const words$ = { post: `Posted offline ${tag}`, comment: `Commented offline ${tag}`, message: `Messaged offline ${tag}` };
    const rows = {
        posts: async (text) => (await api('GET', `/profiles/${mine.profile}/timeline?limit=30`, undefined, me.token)).items.filter((a) => (a.object.card?.body_html ?? a.object.card?.text ?? '').includes(text)).length,
        comments: async (text) => (await api('GET', `/content/${item}/comments?limit=50`, undefined, me.token)).items.filter((c) => c.body.includes(text)).length,
        messages: async (text) => (await api('GET', `/conversations/${talk.id}/messages?limit=50`, undefined, me.token)).items.filter((m) => (m.text ?? '').includes(text)).length,
        reaction: async () => (await api('GET', `/content/${item}/social`, undefined, me.token)).mine?.reaction ?? null,
    };
    const thread = `document.querySelector('[data-ui="thread"]')`;
    const messageWith = (text) => `[...document.querySelectorAll('[data-ui="message"] [data-ui="message-body"]')].filter((m) => m.textContent.includes(${JSON.stringify(text)})).length`;
    const card = `[data-ui="feed-card"][data-item="${item}"]`;

    await clearSession();
    await signInAs(me);
    await send('Page.navigate', { url: 'about:blank' });

    // ---------- Offline: each write shows at once, waiting ----------
    const home = await openTab('/');
    await home.until(`performance.getEntriesByName('una-sync-ready').length`, 15_000);
    await home.joined();
    await home.until(`!!document.querySelector('${card}')`, 10_000);
    const itemTab = await openTab(`/feed-posts/${item}`);
    await itemTab.until(`!!document.querySelector('[data-ui="comment-box"] textarea')`, 10_000);
    await itemTab.joined();
    const talkTab = await openTab(`/messages/${talk.id}`);
    await talkTab.until(`!!document.querySelector('[data-ui="writer"] [data-ui="editor-text"]')`, 10_000);
    await talkTab.joined();
    const profileTab = await openTab(`/people/${them}`);
    await profileTab.until(`!!${ui('profile-follow')}`, 10_000);
    await profileTab.joined();
    const followedBefore = await profileTab.js(`${ui('profile-follow')}.getAttribute('aria-pressed') === 'true'`);
    // A notification that comes by the stream while the tabs are open, so the store keeps it unread.
    await api('POST', `/content/${item}/comments`, { body: `A comment to be notified of ${tag}` }, counterpart.token);
    let note = null;
    for (let i = 0; i < 50 && !note; i++, await sleep(200)) note = (await api('GET', '/notifications?limit=10', undefined, me.token)).items.find((n) => n.kind === 'social.comment' && !n.read) ?? null;
    // The composer's code, which comes on intent: without a network only what has been read can open.
    await home.js(`${ui('compose-open')}.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }))`);
    const composer = await home.until(`performance.getEntriesByType('resource').some((r) => /\\/assets\\/composer-[^/]*\\.js$/.test(r.name) && r.responseStatus === 200)`, 10_000);
    if (!composer) throw new Error('the composer’s code did not come');
    await sleep(1500);

    await setOffline(true);
    // A post, from the home's composer.
    await home.js(`${ui('compose-open')}?.click()`);
    await home.until(`!!${ui('editor-text')}`, 8000);
    await home.js(`${ui('editor-text')}.focus()`);
    await home.type(words$.post);
    numbers.post_shown_ms = await shownAfter(home, `${ui('compose-submit')}.click()`, `[...document.querySelectorAll('[data-ui="feed-pending"]')].some((p) => p.textContent.includes(${JSON.stringify(words$.post)}))`);
    const postWaiting = await home.until(`document.querySelector('[data-ui="feed-pending"]')?.dataset.state === 'waiting'`, 4000);
    // A reaction, on a card of the home.
    numbers.reaction_shown_ms = await shownAfter(home, `document.querySelector('${card} [data-ui="react"]').click()`, `document.querySelector('${card} [data-ui="react"]')?.getAttribute('aria-pressed') === 'true'`);
    // A comment, under its item.
    await itemTab.js(`document.querySelector('[data-ui="comment-box"] textarea').value = ${JSON.stringify(words$.comment)}`);
    numbers.comment_shown_ms = await shownAfter(itemTab, `document.querySelector('[data-ui="comment-box"]').requestSubmit()`, `document.querySelector('[data-ui="comment"][data-pending] [data-ui="comment-pending"]')`);
    const commentWaiting = await itemTab.until(`document.querySelector('[data-ui="comment-pending"]')?.dataset.state === 'waiting'`, 4000);
    // A message, in its conversation.
    await talkTab.js(`document.querySelector('[data-ui="writer"] [data-ui="editor-text"]').focus()`);
    await talkTab.type(words$.message);
    const enter = talkTab.enter();
    numbers.message_shown_ms = await shownAfter(talkTab, `void 0`, `[...document.querySelectorAll('[data-ui="message-pending"]')].some((p) => p.textContent.includes(${JSON.stringify(words$.message)}))`);
    await enter;
    const messageWaiting = await talkTab.until(`document.querySelector('[data-ui="message-pending"]')?.dataset.state === 'failed'`, 4000);
    const fast = Object.values(numbers).every((ms) => ms >= 0 && ms < 500);
    check(s, 'offline, a post, a reaction, a comment and a message each show at once where they belong, marked as waiting', fast && postWaiting && commentWaiting && messageWaiting, { ...numbers, postWaiting, commentWaiting, messageWaiting });
    const line = await home.until(`${ui('outbox-mark')}?.textContent.includes('4')`, 4000);
    check(s, 'a calm line at the foot of the window says how many changes will be sent once the network is back', line, await home.js(`${ui('outbox-mark')}?.textContent ?? null`));

    // Online-only actions say so, offline.
    const disabled = await home.js(`(() => { const f = document.querySelector('${card} [data-ui="favorite"]'); const a = ${ui('compose-attach')}; return { favorite: f ? [f.getAttribute('aria-disabled'), f.title] : null, attach: a ? [a.getAttribute('aria-disabled'), a.title] : null }; })()`);
    const reason = words['web.offline.needs_network'];
    check(s, 'online-only actions (saving an item, attaching a file) are disabled offline, with their reason', (!disabled.favorite || (disabled.favorite[0] === 'true' && disabled.favorite[1] === reason)) && (!disabled.attach || (disabled.attach[0] === 'true' && disabled.attach[1] === reason)) && (disabled.favorite || disabled.attach), disabled);

    // Another tab, and a reload, offline.
    const other = await openTab('/');
    const inOther = await other.until(`[...document.querySelectorAll('[data-ui="feed-pending"]')].some((p) => p.textContent.includes(${JSON.stringify(words$.post)})) && document.querySelector('${card} [data-ui="react"]')?.getAttribute('aria-pressed') === 'true'`, 10_000);
    check(s, 'another tab of the browser shows them too: the pending post on its home, the reaction counted', inOther, await other.js(`({ pending: ${count('[data-ui="feed-pending"]')}, pressed: document.querySelector('${card} [data-ui="react"]')?.getAttribute('aria-pressed') ?? null, mark: ${ui('offline-mark')}?.textContent ?? null })`));
    await home.go('/');
    const reloaded = await home.until(`[...document.querySelectorAll('[data-ui="feed-pending"]')].some((p) => p.textContent.includes(${JSON.stringify(words$.post)})) && document.querySelector('${card} [data-ui="react"]')?.getAttribute('aria-pressed') === 'true' && ${ui('outbox-mark')}?.textContent.includes('4')`, 12_000);
    check(s, 'they survive a reload offline (the home drawn from the store, the post and the reaction from the outbox, the four counted)', reloaded, await home.js(`({ pending: ${count('[data-ui="feed-pending"]')}, mark: ${ui('outbox-mark')}?.textContent ?? null, offline: ${ui('offline-mark')}?.textContent ?? null })`));
    await other.close();

    // Notifications seen offline are marked read by their ids, and a follow is drawn as made: both wait too.
    const notes = await openTab('/notifications');
    const drawnNote = note && (await notes.until(`!!document.querySelector('[data-ui="notification"][data-id="${note.id}"]')`, 10_000));
    // Seen, it keeps its new look for this visit (as online); opened again, it is drawn read from the outbox's mark.
    await notes.until(`${ui('outbox-mark')}?.textContent.includes('5')`, 5000);
    if (drawnNote) await notes.go('/notifications');
    const markedHere = drawnNote && (await notes.until(`document.querySelector('[data-ui="notification"][data-id="${note.id}"]') && !document.querySelector('[data-ui="notification"][data-id="${note.id}"]').hasAttribute('data-unread')`, 8000));
    await profileTab.js(`${ui('profile-follow')}.click()`);
    const followedHere = await profileTab.until(`${ui('profile-follow')}.getAttribute('aria-pressed') === ${JSON.stringify(followedBefore ? 'false' : 'true')}`, 3000);
    const sixth = await home.until(`${ui('outbox-mark')}?.textContent.includes('6')`, 4000);
    check(s, 'offline, a notification seen is marked read (drawn read when opened again) and a follow is drawn as made, and both wait (the line counts six)', !!note && drawnNote && markedHere && followedHere && sixth, { note: !!note, drawnNote, markedHere, followedHere, mark: await home.js(`${ui('outbox-mark')}?.textContent ?? null`) });
    await notes.close();

    // ---------- Back online: each sent once, the marks gone ----------
    // The home in front, so it paints (a tab behind others draws nothing, and reports no shift).
    await b.send('Page.bringToFront', {}, home.sessionId);
    await sleep(300);
    const visible = await home.js(`document.visibilityState === 'visible'`);
    const onlineAt = await home.js('performance.now()');
    // The offline line goes first: the home's GET /me answers while the worker that holds the outbox is held at a
    // pause, so its line still counts what will be sent. A slower machine goes in this order by itself (CI did), and
    // the outbox's line, drawn above the offline line, then dropped into its place: the shift measured below. Where
    // that line is, every 10 ms until it goes: it stays where it was drawn.
    await home.js(`(() => { const tops = (window.__lineTops = []); const look = () => { const line = ${ui('outbox-mark')}; if (!line) return clearInterval(timer); const top = Math.round(line.getBoundingClientRect().top); if (tops.at(-1) !== top) tops.push(top); }; const timer = setInterval(look, 10); look(); })()`);
    const held = workerOf.get((await leader())?.sessionId);
    if (held) {
        await b.send('Debugger.enable', {}, held);
        await b.send('Debugger.pause', {}, held);
    }
    await setOffline(false);
    const offlineFirst = await home.until(`!${ui('offline-mark')} && !!${ui('outbox-mark')}`, 10_000);
    if (held) {
        await b.send('Debugger.resume', {}, held);
        await b.send('Debugger.disable', {}, held);
    }
    const sentAll = await home.until(`!${ui('feed-pending')} && !${ui('outbox-mark')} && [...document.querySelectorAll('[data-ui="feed-card"]')].filter((c) => c.textContent.includes(${JSON.stringify(words$.post)})).length === 1`, 20_000);
    const commentIn = await itemTab.until(`!document.querySelector('[data-ui="comment"][data-pending]') && [...document.querySelectorAll('[data-ui="comment-body"]')].filter((c) => c.textContent.includes(${JSON.stringify(words$.comment)})).length === 1`, 15_000);
    const messageIn = await talkTab.until(`!${ui('message-pending')} && ${messageWith(words$.message)} === 1`, 15_000);
    await sleep(1500);
    const counted = { posts: await rows.posts(words$.post), comments: await rows.comments(words$.comment), messages: await rows.messages(words$.message), reaction: await rows.reaction() };
    check(s, 'back online, each is sent once (one post, one comment, one message, the reaction) and the pending marks go, in every tab', sentAll && commentIn && messageIn && counted.posts === 1 && counted.comments === 1 && counted.messages === 1 && counted.reaction !== null, { sentAll, commentIn, messageIn, counted });
    const lineTops = await home.js('window.__lineTops');
    check(s, "and the offline line going first moves nothing: the outbox's line, drawn above it, stays where it was drawn until it goes", !!held && offlineFirst && lineTops.length === 1, { held: !!held, offlineFirst, tops: lineTops });
    const readThere = note ? ((await api('GET', '/notifications?limit=20', undefined, me.token)).items.find((n) => n.id === note.id)?.read ?? null) : null;
    const followsThere = (await api('GET', `/profiles/${them}/connections`, undefined, me.token)).viewer?.following ?? null;
    check(s, 'and the notification is read on the server, and the follow made there', readThere === true && followsThere === !followedBefore, { readThere, followsThere, followedBefore });
    // The server's card took the pending one's place: nothing on the home moved (e2e-layout.mjs's budget).
    const moved = (await home.js('window.__shifts')).filter((x) => x.at >= onlineAt);
    const shift = Math.round(moved.reduce((a, x) => a + x.value, 0) * 10000) / 10000;
    numbers.replace_shift = shift;
    // The recorder sees a shift when there is one: a line put above the feed with no input moves it.
    const before = await home.js('window.__shifts.length');
    await home.js(`(() => { const d = document.createElement('div'); d.style.height = '40px'; d.id = 'shift-probe'; document.querySelector('[data-ui="feed"]').prepend(d); })()`);
    const probed = await home.until(`window.__shifts.length > ${before}`, 3000);
    await home.js(`document.getElementById('shift-probe')?.remove()`);
    check(s, `the server's post takes the pending card's place without layout shift: at most ${BUDGET} (the tab painting, and a shift put there on purpose seen)`, visible && probed && shift <= BUDGET, { visible, probed, shift, moved: moved.slice(0, 6) });
    await profileTab.close();

    // ---------- The worker ended while a write was out: sent again with its key, once ----------
    let talkNow = talkTab;
    {
        const text = `While the worker went ${tag}`;
        await setOffline(true);
        await talkTab.js(`document.querySelector('[data-ui="writer"] [data-ui="editor-text"]').focus()`);
        await talkTab.type(text);
        await talkTab.enter();
        await talkTab.until(`!!${ui('message-pending')}`, 4000);
        let held = null;
        const hold = await intercept({ urlPattern: `*/api/v1/conversations/${talk.id}/messages`, requestStage: 'Response' }, (p) => p.request.method === 'POST' && (held ??= p.requestId));
        const start = writes.length;
        await setOffline(false);
        for (let i = 0; i < 100 && !held; i++) await sleep(100);
        // The server has it (held at its answer): the leader's tab closes, and its worker with it.
        const lead = hold?.lead;
        const wasTalk = lead === talkTab;
        if (lead) await lead.close();
        const back = wasTalk ? await openTab(`/messages/${talk.id}`) : talkTab;
        talkNow = back;
        const shown = await back.until(`!${ui('message-pending')} && ${messageWith(text)} === 1`, 20_000);
        await sleep(1000);
        const tries = writes.slice(start).filter((w) => w.url.endsWith(`/conversations/${talk.id}/messages`) && w.method === 'POST');
        const stored = await rows.messages(text);
        check(s, 'a write out when its worker ended is sent again by the next worker with the same key: stored once, shown once', !!held && shown && stored === 1 && tries.length >= 2 && new Set(tries.map((w) => w.key)).size === 1, { held: !!held, shown, stored, tries: tries.length, keys: new Set(tries.map((w) => w.key)).size, leader: lead === home ? 'home' : lead === itemTab ? 'item' : lead === talkTab ? 'talk' : 'other' });
    }
    await talkNow.until(`!!document.querySelector('[data-ui="writer"] [data-ui="editor-text"]')`, 10_000);
    await talkNow.joined();
    // The item's tab may have led, and gone: one on the item again for the comment below.
    const itemNow = tabs.has(itemTab) ? itemTab : await openTab(`/feed-posts/${item}`);
    await itemNow.until(`!!document.querySelector('[data-ui="comment-box"] textarea')`, 10_000);
    await itemNow.joined();

    // ---------- The network dropped after the server had the request: sent again with its key, once ----------
    {
        const text = `Answer lost on the way ${tag}`;
        await setOffline(true);
        await talkNow.js(`document.querySelector('[data-ui="writer"] [data-ui="editor-text"]').focus()`);
        await talkNow.type(text);
        await talkNow.enter();
        await talkNow.until(`!!${ui('message-pending')}`, 4000);
        let dropped = 0;
        const drop = await intercept({ urlPattern: `*/api/v1/conversations/${talk.id}/messages`, requestStage: 'Response' }, (p, w) => {
            if (p.request.method === 'POST' && dropped++ === 0) void b.send('Fetch.failRequest', { requestId: p.requestId, errorReason: 'ConnectionReset' }, w);
            else void b.send('Fetch.continueResponse', { requestId: p.requestId }, w);
        });
        const start = writes.length;
        await setOffline(false);
        const shown = await talkNow.until(`!${ui('message-pending')} && ${messageWith(text)} === 1`, 20_000);
        await drop?.stop();
        const tries = writes.slice(start).filter((w) => w.url.endsWith(`/conversations/${talk.id}/messages`) && w.method === 'POST');
        const stored = await rows.messages(text);
        check(s, 'a write whose answer was lost after the server had it is sent again by itself with the same key: stored once, shown once', dropped >= 1 && shown && stored === 1 && tries.length >= 2 && new Set(tries.map((w) => w.key)).size === 1, { dropped, shown, stored, tries: tries.length });
    }

    // ---------- A refusal is said where the write was made ----------
    {
        await setOffline(true);
        await talkNow.js(`document.querySelector('[data-ui="writer"] [data-ui="editor-text"]').focus()`);
        await talkNow.type('x'.repeat(4100));
        await talkNow.enter();
        await talkNow.until(`!!${ui('message-pending')}`, 4000);
        await setOffline(false);
        const refused = await talkNow.until(`document.querySelector('[data-ui="message-pending"][data-state="refused"]')`, 15_000);
        const said = await talkNow.js(`document.querySelector('[data-ui="message-pending"][data-state="refused"] .msg-failed')?.textContent ?? null`);
        await talkNow.js(`document.querySelector('[data-ui="message-discard"]')?.click()`);
        const discarded = await talkNow.until(`!${ui('message-pending')}`, 4000);
        check(s, 'a write the server refuses once back online is shown where it was made, in the catalog’s words for its code, and Discard takes it away', refused && said === words['problem.too_long'] && discarded, { refused, said, discarded });
    }

    // ---------- Online, but nothing answers: the write waits, and goes once something does ----------
    {
        const text = `While nothing answered ${tag}`;
        let failing = true;
        const cut = await intercept({ urlPattern: '*/api/v1/conversations/*' }, (p, at) =>
            void b.send(failing ? 'Fetch.failRequest' : 'Fetch.continueRequest', failing ? { requestId: p.requestId, errorReason: 'ConnectionRefused' } : { requestId: p.requestId }, at),
        );
        await talkNow.js(`document.querySelector('[data-ui="writer"] [data-ui="editor-text"]').focus()`);
        await talkNow.type(text);
        await talkNow.enter();
        const waits = await talkNow.until(`document.querySelector('[data-ui="message-pending"]')?.dataset.state === 'failed'`, 10_000);
        failing = false;
        await talkNow.js(`document.querySelector('[data-ui="message-retry"]')?.click()`);
        const shown = await talkNow.until(`!${ui('message-pending')} && ${messageWith(text)} === 1`, 15_000);
        await cut?.stop();
        const stored = await rows.messages(text);
        check(s, 'with the browser online but nothing answering, a message says it waits (not "Sending"), and goes once, by Try again, when the server answers', !!cut && waits && shown && stored === 1, { cut: !!cut, waits, shown, stored });
    }

    // ---------- The session ended (401): the queue waits for a sign-in, then goes ----------
    {
        const text = `After signing in again ${tag}`;
        await setOffline(true);
        await itemNow.js(`document.querySelector('[data-ui="comment-box"] textarea').value = ${JSON.stringify(text)}`);
        await itemNow.js(`document.querySelector('[data-ui="comment-box"]').requestSubmit()`);
        await itemNow.until(`document.querySelector('[data-ui="comment"][data-pending]')`, 4000);
        // The browser's session ends, as an expiry or a sign-out elsewhere would: every session but the check's own.
        await api('POST', '/me/sessions/revoke-others', undefined, me.token);
        await setOffline(false);
        await sleep(3000);
        const notSent = (await rows.comments(text)) === 0;
        const signInTab = await openTab('/sign-in');
        const said = await signInTab.until(`!!${ui('sign-in-outbox')}`, 8000);
        await signInTab.close();
        check(s, 'after the session ends, nothing is sent, and the sign-in page says the changes will be sent after signing in', notSent && said, { notSent, said });
        await closeAll();
        // Signed in again, the run's page leads (no other tab is open): its worker sends what waited. It stays on the
        // page until then, as a member would: left while the write is out, the server holds its key a minute
        // (crates/una-kernel/src/idempotency.rs) before a resend runs.
        await signInAs(me);
        let stored = 0;
        for (let i = 0; i < 80 && stored === 0; i++) {
            await sleep(250);
            stored = await rows.comments(text);
        }
        await sleep(1500);
        stored = await rows.comments(text);
        await send('Page.navigate', { url: 'about:blank' });
        const tried = writes.filter((w) => w.url.endsWith(`/content/${item}/comments`)).map((w) => `${w.key?.slice(0, 8)} ${statuses.get(w.id) ?? '?'}`);
        check(s, 'signed in again as the same member, the waiting comment is sent, once', stored === 1, { stored, tried });
    }

    // ---------- Its answer lost, the session ended, signed in again as the same member: sent again by itself, once ----------
    {
        // una-rs keeps a key a week for the account (crates/una-kernel/src/idempotency.rs), so a write that may have
        // run goes again by itself in the next session of the same account and profile, and is answered once.
        const text = `Answer lost, then signed in again ${tag}`;
        const tab = await openTab(`/feed-posts/${item}`);
        await tab.until(`!!document.querySelector('[data-ui="comment-box"] textarea')`, 10_000);
        await tab.joined();
        let held = null;
        const hold = await intercept({ urlPattern: `*/api/v1/content/${item}/comments`, requestStage: 'Response' }, (p) => p.request.method === 'POST' && (held ??= p.requestId));
        const start = writes.length;
        await tab.js(`document.querySelector('[data-ui="comment-box"] textarea').value = ${JSON.stringify(text)}`);
        await tab.js(`document.querySelector('[data-ui="comment-box"]').requestSubmit()`);
        for (let i = 0; i < 100 && !held; i++) await sleep(100);
        // The server has it; its answer never comes back: the tab goes, and its worker with the write out.
        const landed = await rows.comments(text);
        await closeAll();
        await hold?.stop().catch(() => {});
        // The browser's session ends, and the member signs in again, in a tab whose worker this check watches:
        // another session of the same account.
        await api('POST', '/me/sessions/revoke-others', undefined, me.token);
        const back = await openTab('/sign-in');
        await back.until(`document.querySelector('input[name=email]')`, 10_000);
        // In front, as the tabs just closed can leave no tab holding the keyboard, which Enter needs.
        await b.send('Page.bringToFront', {}, back.sessionId);
        await back.js(`document.querySelector('input[name=email]').focus()`);
        await back.type(me.email);
        await back.js(`document.querySelector('input[name=password]').focus()`);
        await back.type(me.password);
        await back.enter();
        const signedIn = await back.until(`${ui('member-home')}`, 10_000);
        // Where the sign-in stopped, when it did.
        const at = signedIn ? undefined : await back.js(`({ path: location.pathname, email: document.querySelector('input[name=email]')?.value.length, password: document.querySelector('input[name=password]')?.value.length, focus: document.hasFocus(), said: document.querySelector('[role=alert]')?.textContent })`);
        const tries = () => writes.slice(start).filter((w) => w.url.endsWith(`/content/${item}/comments`) && w.method === 'POST');
        for (let i = 0; i < 80 && !tries().slice(1).some((w) => statuses.has(w.id)); i++) await sleep(250);
        await sleep(1500);
        const stored = await rows.comments(text);
        const sent = tries();
        const again = sent.slice(1).filter((w) => statuses.get(w.id) === 201);
        const replayed = again.some((w) => replays.has(w.id));
        await back.go(`/feed-posts/${item}`);
        await back.until(`!!document.querySelector('[data-ui="comment-box"] textarea')`, 10_000);
        // What the outbox still holds reaches the page once it has joined the worker.
        await back.joined();
        await sleep(1000);
        const left = await back.js(`({ pending: document.querySelectorAll('[data-ui="comment"][data-pending]').length, unsure: document.querySelectorAll('[data-state="unsure"]').length })`);
        await closeAll();
        check(
            s,
            'a write whose answer was lost, sent again by itself after the session ended and the same member signed in again: the kept answer, stored once, never "May not have been sent"',
            !!held && landed === 1 && signedIn && stored === 1 && sent.length >= 2 && new Set(sent.map((w) => w.key)).size === 1 && again.length >= 1 && replayed && left.pending === 0 && left.unsure === 0,
            { held: !!held, landed, signedIn, at, stored, tries: sent.map((w) => `${w.key?.slice(0, 8)} ${statuses.get(w.id) ?? '?'}${replays.has(w.id) ? ' replayed' : ''}`), left },
        );
    }

    // ---------- No worker: the page sends it itself ----------
    {
        const text = `Sent by the page ${tag}`;
        const alone = await openTab(`/messages/${talk.id}`, { block: true });
        const fellBack = await alone.until(`performance.getEntriesByName('una-sync-page').length`, 20_000);
        await alone.until(`!!document.querySelector('[data-ui="writer"] [data-ui="editor-text"]')`, 10_000);
        await alone.js(`document.querySelector('[data-ui="writer"] [data-ui="editor-text"]').focus()`);
        await alone.type(text);
        await alone.enter();
        const shown = await alone.until(`!${ui('message-pending')} && ${messageWith(text)} === 1`, 15_000);
        const stored = await rows.messages(text);
        const sentBy = writes.filter((w) => w.url.endsWith(`/conversations/${talk.id}/messages`) && w.from === alone.sessionId).length;
        check(s, 'where no worker runs, a message is sent by the page itself (no outbox), once', fellBack && shown && stored === 1 && sentBy >= 1, { fellBack, shown, stored, sentBy });
        await closeAll();
    }

    // ---------- Another account signing in: nothing of the queue seen or sent ----------
    {
        const text = `Never as anyone else ${tag}`;
        const first = await openTab('/');
        await first.until(`performance.getEntriesByName('una-sync-ready').length`, 15_000);
        await first.joined();
        await setOffline(true);
        await first.js(`${ui('compose-open')}?.click()`);
        await first.until(`!!${ui('editor-text')}`, 8000);
        await first.js(`${ui('editor-text')}.focus()`);
        await first.type(text);
        await first.js(`${ui('compose-submit')}.click()`);
        const queued = await first.until(`!!${ui('feed-pending')}`, 4000);
        await closeAll();
        // The session ends without a sign-out here; the store stays, for this account's next sign-in.
        await clearSession();
        await setOffline(false);
        await signInAs(second);
        await send('Page.navigate', { url: 'about:blank' });
        const theirs = await openTab('/');
        await theirs.until(`performance.getEntriesByName('una-sync-ready').length`, 15_000);
        await theirs.joined();
        await sleep(3000);
        const seen = await theirs.js(`(async () => ({ pending: ${count('[data-ui="feed-pending"]')}, mark: ${ui('outbox-mark')}?.textContent ?? null, text: document.body.innerText.includes(${JSON.stringify(text)}), stores: await ${STORES} }))()`);
        const nowhere = (await rows.posts(text)) === 0 && (await api('GET', `/profiles/${(await api('GET', '/me', undefined, second.token)).active_profile_id}/timeline?limit=20`, undefined, second.token)).items.every((a) => !JSON.stringify(a).includes(text));
        const sentAs = writes.filter((w) => w.url.endsWith('/feed-posts')).length;
        check(s, "another account signing in on the browser sees nothing of the first's queue, and none of it is sent", queued && seen.pending === 0 && seen.mark === null && !seen.text && seen.stores.length === 1 && nowhere, { queued, seen, nowhere, posts: sentAs });

        // ---------- Acting as another profile while a write is out: not until it has its answer ----------
        {
            const org = await api('POST', '/profiles', { kind: 'organization', display_name: `Outbox Co ${tag}` }, second.token);
            const person = (await api('GET', '/me', undefined, second.token)).active_profile_id;
            await theirs.go('/');
            await theirs.until(`!!${ui('compose-open')}`, 10_000);
            await theirs.joined();
            const text = `Only as the person ${tag}`;
            let held = null;
            let heldAt = null;
            const out = await intercept({ urlPattern: '*/api/v1/feed-posts' }, (p, at) => {
                if (p.request.method !== 'POST' || held) return;
                held = p.requestId;
                heldAt = at;
            });
            await theirs.js(`${ui('compose-open')}.click()`);
            await theirs.until(`!!${ui('editor-text')}`, 8000);
            await theirs.js(`${ui('editor-text')}.focus()`);
            await theirs.type(text);
            await theirs.js(`${ui('compose-submit')}.click()`);
            for (let i = 0; i < 60 && !held; i++) await sleep(100);
            // The account menu's profiles: the organization, then "Switch anyway" (a change waits).
            await theirs.js(`${ui('menu-trigger')}.click()`);
            const option = `[...document.querySelectorAll('[role^="menuitem"]')].find((e) => e.textContent.includes(${JSON.stringify(`Outbox Co ${tag}`)}))`;
            await theirs.until(option, 5000);
            await theirs.js(`${option}.click()`);
            const asked = await theirs.until(`!!${ui('unsent-go')}`, 5000);
            await theirs.js(`${ui('unsent-go')}?.click()`);
            await sleep(5500);
            const still = await theirs.js(`fetch('/api/v1/me', { headers: { accept: 'application/json' } }).then((r) => r.json()).then((m) => m.active_profile_id)`);
            // Answered: the post is the person's, and nothing went as the organization.
            if (held) await b.send('Fetch.continueRequest', { requestId: held }, heldAt);
            await out?.stop();
            await sleep(2500);
            const byPerson = (await api('GET', `/profiles/${person}/timeline?limit=10`, undefined, second.token)).items.filter((a) => JSON.stringify(a).includes(text)).length;
            const byOrg = (await api('GET', `/profiles/${org.id}/timeline?limit=10`, undefined, second.token)).items.filter((a) => JSON.stringify(a).includes(text)).length;
            check(s, 'acting as another profile waits for a write that is out: the switch is refused while it has no answer, and the write is the profile’s it was made as', !!held && asked && still === person && byOrg === 0 && byPerson <= 1, { held: !!held, asked, still: still === person, byPerson, byOrg });
            await theirs.go('/');
            await theirs.until(`!!document.querySelector('[data-ui="feed-card"] [data-ui="react"]')`, 10_000);
            await theirs.joined();
        }

        // ---------- Signing out with a write waiting asks first ----------
        // A reaction held on its way (the request paused before the server has it): it waits, unsent.
        await theirs.until(`!!document.querySelector('[data-ui="feed-card"] [data-ui="react"]')`, 10_000);
        const hold = await intercept({ urlPattern: '*/api/v1/content/*/reaction' }, () => {});
        await theirs.js(`document.querySelector('[data-ui="feed-card"] [data-ui="react"]').click()`);
        await sleep(500);
        const signOut = async () => {
            await theirs.js(`${ui('menu-trigger')}.click()`);
            const item = `[...document.querySelectorAll('[role="menuitem"], [role="menu"] button')].find((e) => e.textContent.trim() === ${JSON.stringify(words['menu.sign_out'])})`;
            await theirs.until(item, 5000);
            await theirs.js(`${item}.click()`);
        };
        await signOut();
        const asked = await theirs.until(`!!${ui('unsent-cancel')}`, 5000);
        const title = asked ? await theirs.js(`document.querySelector('[role="dialog"] h2, [role="dialog"] [id]')?.textContent ?? null`) : null;
        await theirs.js(`${ui('unsent-cancel')}?.click()`);
        await sleep(600);
        const stayed = await theirs.js(`!!${ui('member-home')} && !${ui('unsent-cancel')}`);
        await signOut();
        await theirs.until(`!!${ui('unsent-go')}`, 5000);
        await theirs.js(`${ui('unsent-go')}?.click()`);
        const out = await theirs.until(`!!${ui('guest-home')}`, 10_000);
        let left = null;
        for (let i = 0; i < 40; i++) {
            left = await theirs.js(STORES);
            if (left.length === 0) break;
            await sleep(250);
        }
        await hold?.stop().catch(() => {});
        check(s, 'signing out with a change waiting asks first ("1 change hasn’t been sent"); Cancel stays signed in, and signing out anyway removes the store', asked && stayed && out && left?.length === 0, { asked, title, stayed, out, left });
        await closeAll();
    }

    check(s, 'nothing refused or thrown in the tabs or their workers', troubles.length === 0, troubles.slice(0, 5));
    console.log(`outbox numbers: ${JSON.stringify(numbers)}`);
    b.close();
    await clearSession();
    await send('Page.navigate', { url: 'about:blank' });
    return numbers;
}
