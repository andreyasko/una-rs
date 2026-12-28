// Stage 5.2's checks (docs/web-offline.md, "Opening offline", "The service worker", "Wiping"): a member who opened the
// app online opens the home, the notifications and the inbox with no network, drawn from the account's store at
// their final size and marked as saved; back online, a message and a post made meanwhile show; another member signing
// in removes the first's store, and their pages have nothing of the first's; signing out (in a tab whose worker is
// another tab's) leaves nothing of the account (its OPFS directory, the service worker and its caches, the pointer);
// a page of another session draws nothing; a guest gets no service worker; and a new build is picked up by a reload,
// online and then offline. It prints what load/results.md records: offline open
// to first contentful paint and to the items drawn, the catch-up on reconnect, and the store's size.
//
// "No network" is DevTools': `Network.emulateNetworkConditions` offline on the tab, on every worker it starts (held
// at their start until they are offline too) and on the service worker, so the service worker's own fetches fail as
// the page's do and it answers from what it kept. The tabs are targets of the run's own Chrome, driven over a
// browser-level connection, as e2e-sync.mjs's are; the run's page waits on about:blank. The new build is a copy of
// web/dist with a marker in its shell and its service worker built again for it (scripts/build-sw.mjs), served by a
// server started on the same port in place of the run's (scripts/e2e-server.sh's E2E_SERVER_PID_FILE), and the run's
// build is put back after. Run as the other member (who signs in once) and then the writer (once); ends signed out.

import { spawn } from 'node:child_process';
import { cpSync, mkdtempSync, openSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { BUDGET } from './e2e-layout.mjs';
import { browserClient } from './e2e-sync.mjs';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const DIST = fileURLToPath(new URL('../dist', import.meta.url));

/** What every tab records from before its first script: layout shifts no input caused, and when each list first drew. */
const RECORD = `
window.__shifts = [];
try { new PerformanceObserver((l) => { for (const e of l.getEntries()) if (!e.hadRecentInput) window.__shifts.push({ value: e.value, at: Math.round(e.startTime), moved: (e.sources || []).map((s) => (s.node && s.node.nodeType === 1 ? s.node.tagName.toLowerCase() + (s.node.dataset.ui ? '[' + s.node.dataset.ui + ']' : '') : '?')) }); }).observe({ type: 'layout-shift', buffered: true }); } catch {}
window.__drawn = {};
const __want = { feed: '[data-ui="feed-card"]', note: '[data-ui="notification"]', row: '[data-ui="conversation-row"]', mark: '[data-ui="offline-mark"]', home: '[data-ui="member-home"]' };
new MutationObserver(() => { for (const [k, q] of Object.entries(__want)) if (!(k in window.__drawn) && document.querySelector(q)) window.__drawn[k] = Math.round(performance.now()); }).observe(document, { subtree: true, childList: true });
`;

/** What a page of the origin can see of what the browser keeps: OPFS's account stores, the service worker, its caches, the pointer. */
const KEPT = `(async () => {
    const root = await navigator.storage.getDirectory();
    const stores = [];
    for await (const name of root.keys()) if (name.startsWith('.una-sync-')) stores.push(name);
    const caches_ = [];
    for (const name of await caches.keys()) {
        const keys = (await (await caches.open(name)).keys()).map((r) => new URL(r.url).pathname);
        caches_.push({ name, keys });
    }
    const workers = (await navigator.serviceWorker.getRegistrations()).map((r) => r.active?.scriptURL ?? r.installing?.scriptURL ?? null);
    return { stores, caches: caches_, workers, pointer: localStorage.getItem('una.offline'), controlled: !!navigator.serviceWorker.controller };
})()`;

/** The size of what the browser keeps of the account: its OPFS directory's files, and the service worker's caches. */
const SIZES = `(async () => {
    const sum = async (dir) => { let n = 0; for await (const [, h] of dir.entries()) n += h.kind === 'file' ? (await h.getFile()).size : await sum(h); return n; };
    const root = await navigator.storage.getDirectory();
    const stores = {};
    for await (const [name, h] of root.entries()) if (name.startsWith('.una-sync-')) stores[name] = await sum(h);
    let cached = 0;
    for (const name of await caches.keys()) for (const r of await (await caches.open(name)).matchAll()) cached += (await r.clone().arrayBuffer()).byteLength;
    return { stores, cached, estimate: await navigator.storage.estimate().then((e) => e.usage).catch(() => null) };
})()`;

export async function offlineChecks(t) {
    const { api, check, send, signInAs, clearSession, admin, confirmed, me, counterpart, second, tag, BASE, CDP_PORT } = t;
    const s = 'offline';
    const b = await browserClient(CDP_PORT);
    const troubles = [];
    const logs = [];
    let offline = false;
    /** Realtime streams the server answered, in every tab and worker. */
    let streams = 0;
    /** The sessions whose network follows `offline`: the tabs, their workers, the service workers. */
    const sessions = new Set();
    const attached = new Set();
    const conditions = () => ({ offline, latency: 0, downloadThroughput: -1, uploadThroughput: -1 });
    async function follow(sessionId, waiting) {
        sessions.add(sessionId);
        await b.send('Network.enable', {}, sessionId);
        await b.send('Network.emulateNetworkConditions', conditions(), sessionId);
        for (const method of ['Runtime.enable', 'Log.enable']) await b.send(method, {}, sessionId);
        if (waiting) await b.send('Runtime.runIfWaitingForDebugger', {}, sessionId);
    }
    b.on((msg) => {
        if (msg.method === 'Target.attachedToTarget') {
            const { sessionId, targetInfo, waitingForDebugger } = msg.params;
            if (attached.has(targetInfo.targetId) && targetInfo.type !== 'page') return;
            attached.add(targetInfo.targetId);
            if (targetInfo.type !== 'page') void follow(sessionId, waitingForDebugger);
        }
        if (msg.method === 'Target.targetCreated' && msg.params.targetInfo.type === 'service_worker' && !attached.has(msg.params.targetInfo.targetId)) {
            void b.send('Target.attachToTarget', { targetId: msg.params.targetInfo.targetId, flatten: true });
        }
        if (msg.method === 'Target.detachedFromTarget') sessions.delete(msg.params.sessionId);
        if (msg.method === 'Network.webSocketHandshakeResponseReceived') streams++;
        if (msg.method === 'Runtime.exceptionThrown') {
            const what = msg.params.exceptionDetails.exception?.description ?? msg.params.exceptionDetails.text;
            // Chrome's own word on a navigation preload the offline emulation failed, which the worker answers from
            // what it kept: not the app's.
            if (!/navigation preload request failed/.test(what)) troubles.push(what);
        }
        if (msg.method === 'Runtime.consoleAPICalled' && ['warning', 'error'].includes(msg.params.type)) logs.push(msg.params.args.map((a) => a.value ?? a.description).join(' ').slice(0, 300));
        if (msg.method === 'Log.entryAdded' && /Content Security Policy/i.test(msg.params.entry.text)) troubles.push(msg.params.entry.text.slice(0, 200));
    });
    await b.send('Target.setDiscoverTargets', { discover: true });
    for (const target of (await b.send('Target.getTargets')).result?.targetInfos ?? [])
        if (target.type === 'service_worker' && !attached.has(target.targetId)) await b.send('Target.attachToTarget', { targetId: target.targetId, flatten: true });

    /** The network goes or comes back everywhere at once; coming back, the workers' first, then the pages', whose `online` asks them for a round. */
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

    async function openTab(path) {
        const { result } = await b.send('Target.createTarget', { url: 'about:blank' });
        const targetId = result.targetId;
        attached.add(targetId);
        const sessionId = (await b.send('Target.attachToTarget', { targetId, flatten: true })).result.sessionId;
        for (const method of ['Page.enable', 'Runtime.enable', 'Log.enable']) await b.send(method, {}, sessionId);
        sessions.add(sessionId);
        await b.send('Network.enable', {}, sessionId);
        await b.send('Network.emulateNetworkConditions', conditions(), sessionId);
        // Its workers wait at their start until their network is the tab's.
        await b.send('Target.setAutoAttach', { autoAttach: true, waitForDebuggerOnStart: true, flatten: true }, sessionId);
        await b.send('Page.addScriptToEvaluateOnNewDocument', { source: RECORD }, sessionId);
        const tab = {
            sessionId,
            js: async (expression) => {
                const r = await b.send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true }, sessionId);
                if (r.result?.exceptionDetails) throw new Error(`${expression.slice(0, 120)}: ${r.result.exceptionDetails.exception?.description ?? r.result.exceptionDetails.text}`);
                return r.result?.result?.value;
            },
            until: async (expression, ms = 8000) => {
                // Awaited: an expression may be a promise (the caches, the service worker).
                for (const t0 = Date.now(); Date.now() - t0 < ms; await sleep(50)) if (await tab.js(`(async () => !!(await (${expression})))()`).catch(() => false)) return true;
                return false;
            },
            go: async (to) => {
                await tab.js('window.__old = true').catch(() => {});
                await b.send('Page.navigate', { url: BASE + to }, sessionId);
                return tab.until(`!window.__old && document.documentElement.dataset.ready !== undefined`, 15_000);
            },
            close: () => b.send('Target.closeTarget', { targetId }),
        };
        if (path) await tab.go(path);
        return tab;
    }
    const ui = (name) => `document.querySelector('[data-ui="${name}"]')`;
    const count = (name) => `document.querySelectorAll('[data-ui="${name}"]').length`;

    /** Waits for no layout shift for a second, and answers their sum. */
    async function settled(tab) {
        let seen = -1;
        for (let quiet = 0; quiet < 1000; ) {
            const n = await tab.js('window.__shifts.length');
            quiet = n === seen ? quiet + 250 : 0;
            seen = n;
            await sleep(250);
        }
        const shifts = await tab.js('window.__shifts');
        return { sum: Math.round(shifts.reduce((a, e) => a + e.value, 0) * 10000) / 10000, shifts };
    }
    const timings = (tab) =>
        tab.js(`({ paint: Math.round(performance.getEntriesByName('first-contentful-paint')[0]?.startTime ?? -1), drawn: window.__drawn, kit: Math.round(performance.getEntriesByName('una-offline-kit')[0]?.startTime ?? -1), shell: !document.getElementById('una-first') && !document.getElementById('una-page') })`);

    /** Starts the server again on the same port, serving `dir` (the run's own build: `null`). */
    async function restartServer(dir) {
        const file = process.env.E2E_SERVER_PID_FILE;
        if (!file || !process.env.UNA_BIN) return false;
        const pid = Number(readFileSync(file, 'utf8').trim());
        try {
            process.kill(pid, 'SIGTERM');
        } catch {
            // Gone already.
        }
        for (let i = 0; i < 200; i++) {
            try {
                process.kill(pid, 0);
            } catch {
                break;
            }
            await sleep(50);
        }
        const out = openSync(process.env.E2E_SERVER_LOG ?? '/dev/null', 'a');
        const env = { ...process.env, UNA_WEB__DIR: dir ?? DIST };
        const child = spawn(process.env.UNA_BIN, ['serve', '--with-worker'], { env, stdio: ['ignore', out, out], detached: true });
        child.unref();
        writeFileSync(file, String(child.pid));
        for (let i = 0; i < 200; i++) {
            if (await fetch(`${BASE}/healthz`).then((r) => r.ok, () => false)) return true;
            await sleep(100);
        }
        return false;
    }

    const numbers = {};
    const ids = {
        me: (await api('GET', '/me', undefined, me.token)),
        them: (await api('GET', '/me', undefined, counterpart.token)).active_profile_id,
        second: (await api('GET', '/me', undefined, second.token)),
    };
    const mine = { account: ids.me.account.id, profile: ids.me.active_profile_id, name: ids.me.profiles.find((p) => p.id === ids.me.active_profile_id)?.display_name };
    const talk = await api('POST', '/conversations', { member_ids: [ids.them], title: `Only the first's ${tag}`, text: 'Kept for the first alone' }, me.token);
    const post = await api('POST', '/feed-posts', { body_html: `<p>Offline post ${tag}</p>` }, me.token);
    await api('POST', `/content/${post.object.id}/comments`, { body: `A comment to be notified of ${tag}` }, counterpart.token);
    for (let i = 0; i < 50 && !(await api('GET', '/notifications?limit=5', undefined, me.token)).items.some((n) => n.kind === 'social.comment'); i++) await sleep(200);
    const row = `document.querySelector('[data-ui="conversation-row"][data-id="${talk.id}"]')`;

    // ---------- A guest: no service worker, nothing kept ----------
    await clearSession();
    await send('Page.navigate', { url: 'about:blank' });
    {
        // In the whole run an earlier scenario's member left without signing out (its cookies cleared): the guest's
        // first page removes the service worker and its caches that session left; its store stays, drawn for nobody
        // (docs/web-offline.md, "Wiping"). Run alone, the browser has none of it to begin with.
        const guest = await openTab('/');
        await sleep(2500);
        await guest.go('/');
        await sleep(1000);
        const kept = await guest.js(KEPT);
        const drawn = await guest.js(`!!${ui('offline-mark')} || !!${ui('member-home')}`);
        check(s, 'a guest gets no service worker, no caches and no pointer, and nothing of a member is drawn', kept.workers.length === 0 && kept.caches.length === 0 && kept.pointer === null && !kept.controlled && !drawn, { ...kept, drawn });
        await guest.close();
    }

    // ---------- Online first: the store keeps the home, the notifications and the inbox ----------
    await signInAs(me);
    await send('Page.navigate', { url: 'about:blank' });
    let tab = await openTab('/');
    await tab.until(`performance.getEntriesByName('una-sync-ready').length`, 15_000);
    // Installed (its cache made, all or nothing), it takes the page over (`clients.claim`), and a page loaded after is
    // under it from its start.
    const installed = await tab.until(`caches.keys().then((k) => k.some((n) => n.startsWith('una-app-')))`, 30_000);
    const claimed = await tab.until(`navigator.serviceWorker.controller`, 10_000);
    await tab.go('/');
    const controlled = installed && (await tab.until(`navigator.serviceWorker.controller`, 5000));
    numbers.claimed = claimed;
    // Each page's lists reach the store once its tab joined the worker (after the first paint): left sooner, a page
    // keeps nothing, and the next one reads its own.
    const joined = () => tab.until(`performance.getEntriesByName('una-sync-joined').length`, 10_000).then(() => sleep(300));
    await tab.go('/notifications');
    await tab.until(`${count('notification')} > 0`, 10_000);
    await joined();
    // A cold start in a tab of its own (a page loaded in the same tab may find its last worker still answering, and
    // take over from it, saying the kept cursor): its socket starts a cursor of its own, and the worker catches the
    // store up from the kept one with `POST /sync`.
    {
        await tab.close();
        await sleep(500);
        tab = await openTab('/notifications');
        const caught = await tab.until(`performance.getEntriesByName('una-sync-caught').length`, 15_000);
        numbers.caught_ms = caught ? await tab.js(`Math.round(performance.getEntriesByName('una-sync-caught')[0].detail.ms)`) : null;
        const behind = caught ? null : { ...(await tab.js(`({ behind: performance.getEntriesByName('una-sync-behind').map((m) => m.detail), ready: performance.getEntriesByName('una-sync-ready')[0]?.detail?.resumed ?? null, marks: performance.getEntriesByType('mark').map((m) => m.name) })`)), logs: logs.slice(-8) };
        check(s, "a member's page in a tab of its own: its worker's socket starts a cursor of its own, and the worker catches the store up from the kept one", caught, { caught_ms: numbers.caught_ms, behind });
    }
    // An old address through the service worker: the server's redirect, as without one.
    await tab.go(`/profiles/${mine.profile}`);
    const redirected = await tab.js('location.pathname');
    check(s, "under the service worker, a page's redirect is the server's (/profiles/<id> to /people/<id>)", redirected === `/people/${mine.profile}`, { redirected });
    await tab.go('/messages');
    await tab.until(`!!${row}`, 10_000);
    await joined();
    await tab.go('/');
    await tab.until(`${count('feed-card')} > 0`, 10_000);
    await sleep(1500);
    const kept = await tab.js(KEPT);
    const shellText = await tab.js(`caches.keys().then((k) => caches.open(k.find((n) => n.startsWith('una-app-')))).then((c) => c.match('/app-shell')).then((r) => r ? r.text() : '')`);
    const keys = kept.caches.flatMap((c) => c.keys);
    check(s, "online, a member's page registers the service worker, which keeps the bare shell, the sync worker's script and the build's files", controlled && keys.includes('/app-shell') && keys.includes('/sync-worker.js') && keys.some((k) => k.startsWith('/assets/')), { controlled, caches: kept.caches.map((c) => ({ name: c.name, files: c.keys.length })) });
    check(
        s,
        'its caches hold nothing of anyone: no API answer, no page as the network answered it, and the shell carries no first answers, name or email',
        keys.every((k) => k === '/app-shell' || k === '/sync-worker.js' || /^\/assets\/[^/]+$/.test(k)) && !/una-first|una-page/.test(shellText) && !shellText.includes(me.email) && !(mine.name && shellText.includes(mine.name)),
        keys.filter((k) => !/^\/assets\//.test(k)),
    );
    check(s, "the account's store is in its own OPFS directory, and the pointer names this session", kept.stores.length === 1 && kept.stores[0] === `.una-sync-${mine.account}` && JSON.parse(kept.pointer ?? '{}').account === mine.account, { stores: kept.stores, pointer: kept.pointer && JSON.parse(kept.pointer).account });
    numbers.after_session = await tab.js(SIZES);
    // Each page below opens alone, as a browser started with no network does: its tab leads, and starts the worker.
    await tab.close();

    // ---------- Offline: the home, the notifications and the inbox from the store ----------
    await setOffline(true);
    for (const [name, path, ready, list] of [
        ['the home', '/', `${count('feed-card')} > 0 && !!${ui('member-home')}`, 'feed'],
        ['the notifications', '/notifications', `${count('notification')} > 0`, 'note'],
        ['the inbox', '/messages', `!!${row}`, 'row'],
    ]) {
        const page = await openTab(path);
        const drawn = await page.until(`${ready} && !!${ui('offline-mark')}`, 10_000);
        const shift = await settled(page);
        const at = await timings(page);
        numbers[`open_${list}`] = { paint_ms: at.paint, drawn_ms: at.drawn[list] ?? null, kit_ms: at.kit, mark_ms: at.drawn.mark ?? null };
        const text = drawn ? await page.js(`${ui('offline-mark')}.textContent`) : null;
        const why = drawn ? null : await page.js(`({ marks: performance.getEntriesByType('mark').map((m) => m.name), kit: performance.getEntriesByName('una-offline-kit')[0]?.detail ?? null, text: document.querySelector('main')?.innerText.slice(0, 300), pointer: !!localStorage.getItem('una.offline'), worker: !!document.querySelector('meta[name="una-sync-worker"]'), logs: ${JSON.stringify(logs.slice(-6))} })`);
        check(s, `offline, ${name} opens from the store with the offline mark`, drawn && at.shell && /offline|сети/i.test(text ?? ''), { drawn, text, at, url: await page.js('location.href'), why });
        check(s, `and draws at its final size: at most ${BUDGET} of layout shift`, shift.sum <= BUDGET, shift);
        check(s, 'and draws its list at once, in the first paint’s frame or the one after', at.drawn[list] !== undefined && at.paint >= 0 && at.drawn[list] - at.paint < 100, at);
        await page.close();
    }
    // A page the store doesn't keep isn't the kept shell, and neither is sign-in: the network's or nothing.
    {
        const other = await openTab(null);
        await b.send('Page.navigate', { url: `${BASE}/sign-in` }, other.sessionId);
        await sleep(1500);
        const signIn = await other.js(`({ href: location.href, app: !!document.getElementById('app') })`);
        await b.send('Page.navigate', { url: `${BASE}/settings/security` }, other.sessionId);
        await sleep(1500);
        const security = await other.js(`({ href: location.href, app: !!document.getElementById('app') })`);
        check(s, 'offline, sign-in and settings are never drawn from the kept shell', !signIn.app && !security.app, { signIn, security });
        await other.close();
    }

    // ---------- Back online: what changed meanwhile shows, on the home and in the inbox ----------
    // The home leads (its worker started at once, from the store); the inbox joins it.
    const home = await openTab('/');
    await home.until(`${count('feed-card')} > 0 && !!${ui('offline-mark')}`, 10_000);
    const inbox = await openTab('/messages');
    await inbox.until(`!!${row} && !!${ui('offline-mark')}`, 10_000);
    const meanwhile = `Sent while you were away ${tag}`;
    await api('POST', `/conversations/${talk.id}/messages`, { text: meanwhile }, counterpart.token);
    const posted = await api('POST', '/feed-posts', { body_html: `<p>Posted while away ${tag}</p>` }, me.token);
    const back = Date.now();
    await setOffline(false);
    const shows = await inbox.until(`${row}?.textContent.includes(${JSON.stringify(meanwhile)})`, 30_000);
    numbers.catch_up_ms = shows ? Date.now() - back : null;
    // The new post waits behind "N new posts" (the stream's, or the page asked for again), or is in the feed.
    const arrived = await home.until(`!!${ui('feed-new')} || !!document.querySelector('[data-ui="feed-card"][data-id="${posted.id}"]')`, 30_000);
    numbers.home_catch_up_ms = arrived ? Date.now() - back : null;
    const markGone = (await inbox.until(`!${ui('offline-mark')}`, 15_000)) && (await home.until(`!${ui('offline-mark')}`, 15_000));
    const resumed = await home.js(`performance.getEntriesByName('una-sync-ready')[0]?.detail?.resumed ?? null`);
    const live = await home.until(`${ui('live')}?.textContent === ${JSON.stringify(t.words['web.live.live'])}`, 10_000);
    check(s, 'back online, a message sent meanwhile shows in the inbox from the stream', shows, { catch_up_ms: numbers.catch_up_ms });
    check(s, 'and a post made meanwhile reaches the home drawn from the store, whose worker said the kept cursor; the offline mark goes from both', arrived && markGone && resumed === true && live, { home_catch_up_ms: numbers.home_catch_up_ms, markGone, resumed, live });
    numbers.after_reconnect = await inbox.js(SIZES);
    await inbox.close();
    tab = home;

    // ---------- A switch turned while the network was gone ----------
    {
        // The hint of it is sent once, to who is connected: the page asks anew when its stream opens again.
        await confirmed(admin);
        const were = (await api('GET', '/admin/settings', undefined, admin.token)).find((g) => g.key === 'feature_switches').value;
        const react = `!!document.querySelector('[data-ui="feed-card"] [data-ui="react"]')`;
        const offered = await tab.until(react, 10_000);
        await tab.js(`(window.__page = 'the same', true)`);
        try {
            // An open socket outlives DevTools' "no network": the server starting again ends it. Whether the page hears
            // of that while it is offline is Chrome's: with a frame on its way as the network goes, it holds the end
            // back until the network is there again. So what counts is that a stream opened after the restart.
            await setOffline(true);
            const restarted = await restartServer(null);
            const before = streams;
            await api('PUT', '/admin/settings/feature_switches', { ...were, reactions_enabled: false }, admin.token);
            await sleep(500);
            const held = await tab.js(react);
            await setOffline(false);
            const followed = await tab.until(`!(${react})`, 30_000);
            check(s, 'reactions switched off while the network was gone: back online, the open page offers them no more, with no reload', offered && restarted && held && followed && streams > before && (await tab.js(`window.__page === 'the same'`)), { offered, restarted, held, followed, reopened: streams - before });
        } finally {
            if (offline) await setOffline(false);
            await api('PUT', '/admin/settings/feature_switches', were, admin.token);
        }
        // The feed may have been read again before `/me` was: its items come again, though `/me` never said less.
        check(s, 'and offers them again once they are on', await tab.until(react, 15_000));
    }

    // ---------- Another session's page draws nothing ----------
    {
        const cookies = (await b.send('Storage.getCookies')).result.cookies.filter((c) => c.name === 'una_csrf');
        await b.send('Storage.setCookies', { cookies: cookies.map((c) => ({ ...c, value: 'not-this-session' })) });
        await setOffline(true);
        const stranger = await openTab('/');
        await sleep(2500);
        const sees = await stranger.js(`({ mark: !!${ui('offline-mark')}, cards: ${count('feed-card')}, text: document.body.innerText.slice(0, 200) })`);
        check(s, "offline, a page whose session isn't the one the store was kept for draws nothing of it", !sees.mark && sees.cards === 0 && !sees.text.includes(mine.name ?? '\u0000'), sees);
        await stranger.close();
        await setOffline(false);
        await b.send('Storage.setCookies', { cookies });
    }

    // ---------- A new build: a reload picks it up, online and then offline ----------
    {
        const marker = `<!-- e2e build ${tag} -->`;
        const dir = mkdtempSync(join(tmpdir(), 'una-e2e-build-'));
        cpSync(DIST, dir, { recursive: true });
        writeFileSync(join(dir, 'index.html'), readFileSync(join(dir, 'index.html'), 'utf8').replace('</body>', `${marker}</body>`));
        await new Promise((resolve, reject) => {
            const p = spawn(process.execPath, [fileURLToPath(new URL('./build-sw.mjs', import.meta.url)), dir], { stdio: 'ignore' });
            p.on('exit', (code) => (code === 0 ? resolve() : reject(new Error(`build-sw: ${code}`))));
        });
        const before = (await tab.js(KEPT)).caches.map((c) => c.name);
        const restarted = await restartServer(dir);
        await tab.go('/');
        const fresh = await tab.js(`document.documentElement.outerHTML.includes(${JSON.stringify(marker)})`);
        const swapped = await tab.until(`caches.keys().then((k) => k.filter((n) => n.startsWith('una-app-'))).then((k) => k.length === 1 && !${JSON.stringify(before)}.includes(k[0]))`, 20_000);
        const after = (await tab.js(KEPT)).caches.map((c) => c.name);
        check(s, "after a deploy, a reload is the new build's, and its service worker takes over with a cache of its own, the old one gone", restarted && fresh && swapped, { restarted, fresh, before, after });
        await setOffline(true);
        await tab.go('/');
        const offlineFresh = await tab.js(`document.documentElement.outerHTML.includes(${JSON.stringify(marker)}) && !!${ui('offline-mark')}`);
        check(s, "and offline, a reload draws the new build's shell, not a stuck old one", offlineFresh, { offlineFresh });
        await setOffline(false);
        const put = await restartServer(null);
        await tab.go('/');
        // Its worker installs again (an install the network fails midway would leave the last one, and say so).
        const back = await tab.until(`caches.keys().then((k) => k.filter((n) => n.startsWith('una-app-'))).then((k) => k.length === 1 && !${JSON.stringify(after)}.includes(k[0]))`, 20_000);
        rmSync(dir, { recursive: true, force: true });
        check(s, "the run's build is served again, and its service worker takes over again", put && back, { put, back });
    }

    // ---------- Another account signs in: nothing of the first's stays, or shows ----------
    // The first's session ends without the app's sign-out (its cookies gone, as when it ended elsewhere and someone
    // else signs in): the next member's sign-in removes the first's store.
    await tab.close();
    await clearSession();
    await signInAs(second);
    await send('Page.navigate', { url: 'about:blank' });
    tab = await openTab('/');
    await tab.until(`performance.getEntriesByName('una-sync-ready').length`, 15_000);
    await tab.until(`navigator.serviceWorker.controller`, 20_000);
    await tab.go('/messages');
    await tab.until(`performance.getEntriesByName('una-sync-joined').length`, 10_000);
    let theirs = null;
    for (const t0 = Date.now(); Date.now() - t0 < 8000; await sleep(250)) {
        theirs = await tab.js(KEPT);
        if (theirs.stores.length === 1) break;
    }
    check(
        s,
        "another account signing in on this browser removes the first's store: theirs is the only one, and the pointer is theirs",
        theirs.stores.length === 1 && theirs.stores[0] === `.una-sync-${ids.second.account.id}` && JSON.parse(theirs.pointer ?? '{}').account === ids.second.account.id,
        { stores: theirs.stores, pointer: theirs.pointer && JSON.parse(theirs.pointer).account },
    );
    await setOffline(true);
    const leaked = [];
    for (const path of ['/', '/notifications', '/messages']) {
        const page = await openTab(path);
        const drawn = await page.until(`!!${ui('offline-mark')}`, 10_000);
        const text = await page.js('document.body.innerText');
        // What only the first sees: their conversation with one other (the writer isn't in it), and their address.
        for (const own of [talk.title, me.email]) if (text.includes(own)) leaked.push({ path, own });
        if (!drawn) leaked.push({ path, drawn });
        await page.close();
    }
    check(s, "offline, the next member's pages are drawn from their own store, with nothing of the first's: not their conversation, nor their address", leaked.length === 0, leaked);
    await setOffline(false);

    // ---------- Signing out, with the store's worker in another tab ----------
    await tab.go('/');
    const follower = await openTab('/messages');
    const joinedLeader = await follower.until(`performance.getEntriesByName('una-sync-joined').length && !performance.getEntriesByName('una-sync-start').length`, 10_000);
    /** Signs out from the account menu, as a person does, and answers what the browser keeps once all of it is gone (or ten seconds on). */
    async function signOut(from) {
        await from.until(`!!${ui('menu-trigger')}`, 8000);
        await from.js(`${ui('menu-trigger')}.click()`);
        const item = `[...document.querySelectorAll('[role="menuitem"], [role="menu"] button')].find((e) => e.textContent.trim() === ${JSON.stringify(t.words['menu.sign_out'])})`;
        await from.until(item, 5000);
        await from.js(`${item}.click()`);
        await from.until(`!!${ui('guest-home')}`, 10_000);
        let left = null;
        for (const t0 = Date.now(); Date.now() - t0 < 10_000; await sleep(250)) {
            left = await from.js(`${KEPT}.then((k) => ({ ...k, wipe: localStorage.getItem('una.wipe') }))`);
            if (left.stores.length === 0 && left.caches.length === 0 && left.workers.length === 0 && left.pointer === null && left.wipe === null) break;
        }
        return left;
    }
    const gone = await signOut(follower);
    check(
        s,
        "signing out in a tab whose worker is another tab's removes the account's store, the service worker, its caches and the pointer, and leaves nothing to retry",
        joinedLeader && gone.stores.length === 0 && gone.caches.length === 0 && gone.workers.length === 0 && gone.pointer === null && gone.wipe === null,
        { joinedLeader, ...gone },
    );
    await follower.close();
    await tab.close();

    check(s, 'nothing refused or thrown in the tabs, their workers or the service worker', troubles.length === 0, troubles.slice(0, 5));
    console.log(`offline numbers: ${JSON.stringify(numbers)}`);
    b.close();
    await clearSession();
    await send('Page.navigate', { url: 'about:blank' });
    return numbers;
}
