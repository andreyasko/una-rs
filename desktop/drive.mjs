// The desktop app's automated run (docs/desktop.md, "The automated run"): the real app, a debug build of
// desktop/src-tauri, against a una serve of its own (desktop/serve-e2e.sh), driven through the app's debug hook
// (src-tauri/src/drive.rs: JavaScript in the window's page, `drive_report` back). macOS's web view has no DevTools
// protocol to attach to and tauri-driver has no macOS backend, so this is the way in. It checks, in the app's own
// web view and with its native store:
//
// - with no server chosen, the app asks for one on its own page; choosing one starts it again on that server, and
//   it is remembered;
// - signing in starts the web app's sync worker with the native core (SQLite under FULL, a file in the account's
//   directory), and the stream goes through it: a message sent through the API reaches the store and the page;
// - quitting, and starting the app again with the server down, opens the member's page from the service worker
//   and the native store, under the offline line, with the conversation the stream brought;
// - a write made offline goes into the native store's outbox and, once the server is back, is sent once;
// - another account signing in removes the first's store; signing out from the menu removes the last one;
// - windows of their own (docs/desktop.md, "Windows"): a double-click on a row opens its conversation in a second
//   window, whose page joins the main window's leader: one native store open for both, one holder of the leader's
//   Web Lock as either window sees it, the stream's frames reaching both over BroadcastChannel; reloading the main
//   window hands the store to the item window and back, and closing the item window closes nothing else;
// - the item window is refused opening windows, removing stores and choosing a server, and its sign-in page loads
//   in the main window instead;
// - a pop-up menu (popup.rs) answers the item chosen, and a row's context menu acts on it; a menu bar command
//   (menu.rs) reaches the page; ⌘Enter on a row opens its window again, and another account signing in closes it.
//
//   cargo build -p una && (cd web && npm run build) && scripts/build-sync-core.sh
//   (cd desktop/src-tauri && cargo build)
//   PSQL="docker exec -i una-rs-postgres-1 psql" PORT=8880 ADMIN_PORT=8881 E2E_DB=una_e2e_d56 node desktop/drive.mjs
//
// The app's data for the run is its own (a web view data store and a sync directory made for it), not the app's.
// Quit a copy of the app you run yourself first: its single instance would take the run's start.
//
// With WEB_DIR set to another build of the web app (one from before this stage, say), it only signs in and checks
// what the worker runs on: `EXPECT=wasm` for a build without the native seam, whose worker runs the wasm core on
// OPFS in WebKit.

import { spawn, spawnSync } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { existsSync, mkdtempSync, openSync, readdirSync, rmSync, writeSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { createInterface } from 'node:readline';
import { DatabaseSync } from 'node:sqlite';
import { fileURLToPath } from 'node:url';

const HERE = fileURLToPath(new URL('.', import.meta.url));
const PORT = Number(process.env.PORT ?? 8480);
const BASE = `http://localhost:${PORT}`;
const API = `${BASE}/api/v1`;
const APP = process.env.UNA_DESKTOP_BIN ?? join(HERE, 'src-tauri/target/debug/una-rs-desktop');
const DATA = mkdtempSync(join(tmpdir(), 'una-desktop-drive-'));
const SYNC = join(DATA, 'sync');
const STORE_ID = randomBytes(16).toString('hex');
const STORES = join(SYNC, `http_localhost_${PORT}`);
const EXPECT = process.env.EXPECT ?? 'native';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let passed = 0;
let failed = 0;
function check(name, ok, detail) {
    if (ok) passed++;
    else failed++;
    console.log(`${ok ? 'ok  ' : 'FAIL'}  ${name}${ok || detail === undefined ? '' : `  ${JSON.stringify(detail)}`}`);
}

// ---------- The server ----------
let server = null;
async function serverUp(fresh) {
    server = spawn(join(HERE, 'serve-e2e.sh'), [], { env: { ...process.env, FRESH: fresh ? '1' : '0', PORT: String(PORT) }, stdio: ['ignore', 'ignore', 'inherit'] });
    for (let i = 0; i < 150; i++, await sleep(200)) {
        if (await fetch(`http://127.0.0.1:${PORT}/healthz`).then((r) => r.ok, () => false)) return;
    }
    throw new Error('the server did not start');
}
async function serverDown() {
    const s = server;
    server = null;
    if (!s) return;
    s.kill('SIGTERM');
    await new Promise((r) => (s.exitCode !== null ? r() : s.once('exit', r)));
    for (let i = 0; i < 50 && (await fetch(`http://127.0.0.1:${PORT}/healthz`).then(() => true, () => false)); i++) await sleep(100);
}
async function api(method, path, body, token) {
    const headers = { accept: 'application/json' };
    if (body !== undefined) headers['content-type'] = 'application/json';
    if (token) headers.authorization = `Bearer ${token}`;
    const r = await fetch(API + path, { method, headers, body: body === undefined ? undefined : JSON.stringify(body) });
    const text = await r.text();
    if (!r.ok) throw new Error(`${method} ${path}: ${r.status} ${text}`);
    return text ? JSON.parse(text) : null;
}
const signIn = async (n) => (await api('POST', '/auth/login', { email: `seed${n}@example.test`, password: 'password', client: 'native' })).session.token;

// ---------- The app ----------
let app = null;
/** The app's process: the one started, or the one it started again with a server chosen (which keeps its pipes). */
let appPid = null;
let readied = null;
const waiting = new Map();
let seq = 0;
/** Who waits for the next `#state`. */
const stated = [];
/**
 * The app's standard input: a FIFO of the run's own, not a pipe of the child's, which Node closes when that child
 * exits. The app started again with a server chosen keeps reading it.
 */
let control = null;
function controlFd() {
    if (control === null) {
        const path = join(DATA, 'control');
        spawnSync('mkfifo', [path]);
        control = openSync(path, 'r+');
    }
    return control;
}
/** Resolves at the next `DRIVE ready <pid>`: the app started, or started itself again. */
const nextReady = () => new Promise((r) => (readied = r));
function launch(args) {
    const child = spawn(APP, args, {
        env: { ...process.env, UNA_DESKTOP_DRIVE: '1', UNA_DESKTOP_DRIVE_STORE: STORE_ID, UNA_DESKTOP_DRIVE_DATA: SYNC },
        stdio: [controlFd(), 'pipe', 'inherit'],
    });
    app = child;
    createInterface({ input: child.stdout }).on('line', (line) => {
        if (!line.startsWith('DRIVE ')) return;
        const text = line.slice(6);
        if (text.startsWith('ready ')) {
            appPid = Number(text.slice(6));
            return readied?.();
        }
        try {
            const m = JSON.parse(text);
            if (m.state) return stated.shift()?.(m.state);
            waiting.get(m.id)?.(m);
            waiting.delete(m.id);
        } catch {
            // Not one of ours.
        }
    });
}
/** Starts the app (with `args`; none: the server it saved) and waits for the server's page. */
async function appUp(args = []) {
    const up = nextReady();
    launch(args);
    await up;
    await until(`document.readyState === 'complete' && location.origin === ${JSON.stringify(BASE)}`, 20_000);
}
const alive = (pid) => {
    try {
        process.kill(pid, 0);
        return true;
    } catch {
        return false;
    }
};
async function appDown() {
    const pid = appPid;
    appPid = null;
    app = null;
    if (!pid) return;
    try {
        process.kill(pid, 'SIGTERM');
    } catch {
        // Gone already.
    }
    for (let i = 0; i < 50 && alive(pid); i++) await sleep(100);
}
/** Runs `body` (the body of an async function, in the page) and answers what it returns. */
const run = (body, ms) => runIn(null, body, ms);
/** The same in the window labelled `label` (the main window's page when null). */
function runIn(label, body, ms = 10_000) {
    const id = ++seq;
    const code = `(async () => { const R = (m) => window.__TAURI_INTERNALS__.invoke('drive_report', { text: JSON.stringify(m) }); try { const v = await (async () => { ${body} })(); await R({ id: ${id}, ok: true, v }); } catch (e) { await R({ id: ${id}, ok: false, e: String(e && e.stack ? e.name + ': ' + e.message + ' ' + e.stack : e) }); } })();`;
    return new Promise((resolve, reject) => {
        const timer = setTimeout(() => {
            waiting.delete(id);
            reject(new Error(`no answer in ${ms} ms to: ${body.slice(0, 120)}`));
        }, ms);
        waiting.set(id, (m) => {
            clearTimeout(timer);
            m.ok ? resolve(m.v) : reject(new Error(m.e));
        });
        writeSync(controlFd(), (label ? `@${label} ` : '') + code.replace(/\n\s*/g, ' ') + '\n');
    });
}
const js = (expr, ms) => run(`return (${expr});`, ms);
const jsIn = (label, expr, ms) => runIn(label, `return (${expr});`, ms);
/** The app's windows and its open stores (`#state`, drive.rs): `{ windows: [label], open: [[id, tag]] }`. */
function appState() {
    const answer = new Promise((r) => stated.push(r));
    writeSync(controlFd(), '#state\n');
    return Promise.race([answer, sleep(5000).then(() => null)]);
}
async function stateUntil(test, ms = 10_000) {
    let last = null;
    for (const t0 = Date.now(); Date.now() - t0 < ms; await sleep(200)) if (test((last = await appState()))) return last;
    return last;
}
async function untilIn(label, expr, ms = 10_000) {
    let last;
    for (const t0 = Date.now(); Date.now() - t0 < ms; await sleep(200)) {
        try {
            if ((last = await jsIn(label, expr, 3000))) return last;
        } catch {
            // Between loads.
        }
    }
    return last ?? null;
}
const itemOf = (st) => st?.windows.find((w) => w.startsWith('item-')) ?? null;
/** The leader's Web Lock as a window sees it: who holds it and who waits. */
const LOCKS = `navigator.locks.query().then((q) => ({ held: q.held.filter((l) => l.name === 'una-sync-v1').length, pending: q.pending.filter((l) => l.name === 'una-sync-v1').length }))`;
const LAYER = `performance.getEntriesByName('una-desktop').length > 0`;
async function until(expr, ms = 10_000) {
    const t0 = Date.now();
    let last;
    while (Date.now() - t0 < ms) {
        try {
            last = await js(expr, 3000);
            if (last) return last;
        } catch {
            // The page is between loads.
        }
        await sleep(200);
    }
    return last ?? null;
}
const ready = `performance.getEntriesByName('una-sync-ready')[0]?.detail ?? null`;
const text = (s) => `document.body.innerText.includes(${JSON.stringify(s)})`;

/** The native store as kept on disk, read beside the app (SQLite lets a reader in while the app writes). */
function kept(account) {
    const path = join(STORES, account, 'una-sync.db');
    if (!existsSync(path)) return null;
    const db = new DatabaseSync(path, { readOnly: true });
    try {
        const meta = Object.fromEntries(db.prepare('SELECT key, value FROM meta').all().map((r) => [r.key, r.value]));
        const lists = db.prepare('SELECT list, id FROM list_entries').all();
        const outbox = db.prepare('SELECT key, state FROM outbox').all();
        return { meta, lists, outbox };
    } finally {
        db.close();
    }
}
const accounts = () => (existsSync(STORES) ? readdirSync(STORES) : []);

async function main() {
    await serverUp(true);

    // ---------- Choosing the server ----------
    const first = nextReady();
    launch([]);
    await first;
    // Its script has run once it has focused the field (the form is there before it listens).
    const picker = await until(`location.protocol === 'tauri:' && document.activeElement?.id === 'url'`, 15_000);
    check('with no server chosen, the app asks for one on its own page', !!picker);
    const again = nextReady();
    const before = appPid;
    await js(`(document.getElementById('url').value = ${JSON.stringify(`localhost:${PORT}`)}, document.getElementById('form').requestSubmit(), true)`).catch(() => {});
    await Promise.race([again, sleep(20_000)]);
    const opened = await until(`document.readyState === 'complete' && location.origin === ${JSON.stringify(BASE)}`, 20_000);
    check('choosing one starts the app again, on that server, and remembers it', !!opened && appPid !== before && existsSync(join(SYNC, 'server.json')), { opened, before, now: appPid });

    // ---------- Signing in: the worker on the native core, and the stream through it ----------
    const login = await run(`const r = await fetch('/api/v1/auth/login', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ email: 'seed2@example.test', password: 'password', client: 'web' }) }); return r.status;`);
    check('signs in in the app’s web view, with the web session’s cookie', login === 200, login);
    await js(`(location.reload(), true)`).catch(() => {});
    await sleep(500);
    const info = await until(ready, 20_000);
    if (EXPECT === 'wasm') {
        check('a build without the native seam runs its worker on the wasm core, on OPFS in WebKit', info?.info?.store === 'sqlite' && !info.info.native && info.info.memory > 0, info);
        return;
    }
    check('the sync worker runs on the native core: SQLite 3.54.1 under FULL, no wasm', info?.info?.native === true && info.info.synchronous === 2 && info.info.sqlite === '3.54.1' && info.info.memory === 0, info);
    const me = await run(`const r = await fetch('/api/v1/me', { headers: { accept: 'application/json' } }); return r.json();`);
    const account = me.account.id;
    const profile = me.active_profile_id;
    check('the store is a file in the account’s own directory', existsSync(join(STORES, account, 'una-sync.db')), accounts());
    await until(`performance.getEntriesByName('una-realtime-live').length > 0 || document.querySelector('[data-ui="live"]') !== null`, 10_000);
    await js(`(window.__frames = [], new BroadcastChannel('una-sync-v1').onmessage = (e) => e.data.t === 'frame' && window.__frames.push(e.data.text), true)`);

    const writer = await signIn(3);
    const talk = await api('POST', '/conversations', { member_ids: [profile], text: 'Hello from the stream' }, writer);
    const heard = await until(`window.__frames.some((f) => f.includes(${JSON.stringify(talk.id)}))`, 15_000);
    check('a message sent through the API comes to the page through the native worker’s socket', !!heard);
    let store = null;
    for (let i = 0; i < 50; i++, await sleep(200)) {
        store = kept(account);
        if (store?.lists.some((e) => e.list === 'inbox' && e.id === talk.id)) break;
    }
    check('… and is kept in the native store’s inbox', !!store?.lists.some((e) => e.list === 'inbox' && e.id === talk.id), store?.lists);
    // ---------- The window closed (hidden): the stream goes on, and the store answers ----------
    writeSync(controlFd(), '#hide\n');
    await sleep(1000);
    await api('POST', `/conversations/${talk.id}/messages`, { text: 'While hidden' }, writer);
    const heardHidden = await until(`window.__frames.some((f) => f.includes('While hidden'))`, 15_000);
    let keptHidden = false;
    for (let i = 0; i < 50 && !keptHidden; i++, await sleep(200)) {
        const disk = new DatabaseSync(join(STORES, account, 'una-sync.db'), { readOnly: true });
        try {
            keptHidden = (disk.prepare("SELECT data FROM entities WHERE kind = 'conversation' AND id = ?").get(talk.id)?.data ?? '').includes('While hidden');
        } finally {
            disk.close();
        }
    }
    const answered = await run(`
        const ch = new BroadcastChannel('una-sync-v1');
        const answer = new Promise((resolve) => (ch.onmessage = (e) => e.data.t === 'answer' && e.data.id === 4141 && resolve(e.data.data)));
        ch.postMessage({ t: 'read', tab: 'drive', k: ${JSON.stringify(`${account}/${profile}`)}, id: 4141, what: 'outbox' });
        const m = await Promise.race([answer, new Promise((r) => setTimeout(() => r(null), 5000))]);
        ch.close();
        return m;`);
    check('with the window closed (hidden), a message still comes through the stream, is kept natively, and the store goes on answering', !!heardHidden && keptHidden && answered !== null, { heardHidden, keptHidden, answered });
    writeSync(controlFd(), '#show\n');
    await sleep(500);

    // The inbox page reads its first page and keeps it (what the offline page is drawn from).
    await js(`(history.pushState(null, '', '/messages'), dispatchEvent(new PopStateEvent('popstate')), true)`);
    await until(text('While hidden'), 10_000);
    await sleep(1500);
    // The conversation's page, kept as a view (stage 5.4) for opening offline.
    const go = (path) => js(`(history.pushState(null, '', ${JSON.stringify(path)}), dispatchEvent(new PopStateEvent('popstate')), true)`);
    await go(`/messages/${talk.id}`);
    await until(`location.pathname === '/messages/${talk.id}' && ${text('Hello from the stream')}`, 10_000);
    let view = null;
    for (let i = 0; i < 40; i++, await sleep(250)) if ((view = kept(account)?.lists.find((e) => e.list === 'view:messages' && e.id === talk.id))) break;
    check('the conversation’s page is kept as a view in the native store', !!view, kept(account)?.lists.map((e) => e.list));

    // ---------- A window of its own, sharing the main window's store ----------
    const alone = await stateUntil((st) => st?.open.length === 1);
    check('before: one window, one store open, the main window’s', alone?.windows.join() === 'main' && alone.open.length === 1 && alone.open[0][1] === 'main', alone);
    const row = `document.querySelector('[data-ui="conversation-row"][data-id="${talk.id}"]')`;
    await go('/messages');
    await until(`${LAYER} && !!${row}`, 10_000);
    await js(`(${row}.dispatchEvent(new MouseEvent('dblclick', { bubbles: true, cancelable: true })), true)`);
    const two = await stateUntil((st) => !!itemOf(st));
    const second = itemOf(two);
    const shows = second && (await untilIn(second, `location.pathname === '/messages/${talk.id}' && document.documentElement.dataset.window === 'item' && document.body.innerText.includes('Hello from the stream')`, 20_000));
    check('a double-click on a conversation’s row opens it in a window of its own, without the frame’s navigation', !!second && !!shows, { two, shows });
    const joined = second && (await untilIn(second, `performance.getEntriesByName('una-sync-joined')[0]?.detail ?? null`, 15_000));
    const both = await stateUntil((st) => st?.windows.length === 2);
    const locks = [await js(LOCKS).catch((e) => String(e)), second && (await jsIn(second, LOCKS).catch((e) => String(e)))];
    check(
        'its page joins the main window’s leader: one native store open for both, the main window’s, and one holder of the leader’s lock as either window sees it',
        joined?.leader === false && both?.open.length === 1 && both.open[0][1] === 'main' && locks.every((l) => l?.held === 1 && l.pending >= 1),
        { joined, both, locks },
    );
    await jsIn(second, `(window.__frames = [], new BroadcastChannel('una-sync-v1').onmessage = (e) => e.data.t === 'frame' && window.__frames.push(e.data.text), true)`);
    await api('POST', `/conversations/${talk.id}/messages`, { text: 'To both windows' }, writer);
    const inMain = await until(`window.__frames.some((f) => f.includes('To both windows'))`, 15_000);
    const inItem = await untilIn(second, `window.__frames.some((f) => f.includes('To both windows')) && document.body.innerText.includes('To both windows')`, 15_000);
    check('a message the stream brings reaches both windows’ pages over BroadcastChannel, and the item window draws it', !!inMain && !!inItem, { inMain, inItem });

    // What the item window may not do.
    const refused = await runIn(
        second,
        `const tryIt = (cmd, args) => window.__TAURI_INTERNALS__.invoke(cmd, args).then(() => 'allowed', (e) => String(e));
        return { open: await tryIt('open_window', { path: '/messages/${talk.id}' }), remove: await tryIt('sync_remove', { account: '1' }), server: await tryIt('set_server', { url: 'http://localhost:1' }), popup: await tryIt('popup_menu', { entries: [], x: 0, y: 0 }) };`,
    );
    check(
        'the item window is refused opening a window, removing a store and choosing a server; the pop-up menu command it has checks what it is given',
        ['open', 'remove', 'server'].every((k) => refused?.[k] && refused[k] !== 'allowed' && /not allowed|denied/i.test(refused[k])) && /1 to 40/.test(refused?.popup ?? ''),
        refused,
    );
    await jsIn(second, `(location.assign('/sign-in'), true)`).catch(() => {});
    const signInMain = await until(`location.pathname === '/sign-in' || location.pathname === '/'`, 10_000);
    const stayed = await untilIn(second, `location.pathname === '/messages/${talk.id}'`, 5000);
    check('a sign-in page loaded in the item window loads in the main window instead, the item window staying where it is', !!signInMain && !!stayed, { main: await js('location.pathname').catch(() => null), stayed });

    // The main window loading a page again (back to the inbox, a full load, as a reload is): the item window's
    // page takes the lead and the store, then hands nothing back.
    await js(`(location.assign('/messages'), true)`).catch(() => {});
    const handed = await stateUntil((st) => st?.open.length === 1 && st.open[0][1] === second, 20_000);
    const took = await untilIn(second, `performance.getEntriesByName('una-sync-leader').length > 0`, 10_000);
    await until(`location.pathname === '/messages' && document.readyState === 'complete' && performance.getEntriesByName('una-sync-joined').length > 0`, 20_000);
    const settled = await stateUntil((st) => st?.open.length === 1, 5000);
    const mainJoined = await js(`performance.getEntriesByName('una-sync-joined')[0]?.detail ?? null`);
    check('the main window’s page loaded again: the item window’s page leads and its store is the one open, and the main window joins it', !!handed && !!took && settled?.open.length === 1 && settled.open[0][1] === second && mainJoined?.leader === false, { handed, took, settled, mainJoined });

    // A pop-up menu: the item chosen (`#pick`, as a click), a separator never; a row's context menu acts. On the
    // inbox, once its page is up (the main window was left on the sign-in page, which sends a member home).
    await go('/messages');
    await until(`${LAYER} && !!${row}`, 10_000);
    writeSync(controlFd(), '#pick 2\n');
    const picked = await js(`window.__TAURI_INTERNALS__.invoke('popup_menu', { entries: [{ kind: 'item', text: 'One' }, { kind: 'separator' }, { kind: 'item', text: 'Two & three' }], x: 20, y: 20 })`);
    writeSync(controlFd(), '#pick 1\n');
    const separator = await js(`window.__TAURI_INTERNALS__.invoke('popup_menu', { entries: [{ kind: 'item', text: 'One' }, { kind: 'separator' }], x: 20, y: 20 })`);
    const tooMany = await js(`window.__TAURI_INTERNALS__.invoke('popup_menu', { entries: Array.from({ length: 41 }, (_, i) => ({ kind: 'item', text: 'x' + i })), x: 0, y: 0 }).then(() => 'allowed', (e) => String(e))`);
    writeSync(controlFd(), '#pick 0\n');
    await js(`(${row}.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 40, clientY: 40 })), true)`);
    const followed = await until(`location.pathname === '/messages/${talk.id}'`, 5000);
    check('a pop-up menu answers the item chosen and never a separator, refuses 41 entries, and a row’s context menu (Open) acts on its row', picked === 2 && separator === null && /1 to 40/.test(tooMany) && !!followed, { picked, separator, tooMany, followed });

    // A menu bar command reaches the page, which acts on it as the table says.
    writeSync(controlFd(), '#menu go.notifications\n');
    const commanded = await until(`location.pathname === '/notifications' && performance.getEntriesByName('una-command').some((m) => m.detail === 'go.notifications')`, 5000);
    check('a menu bar command (Go → Notifications) reaches the page and is run by the page', !!commanded, await js('location.pathname').catch(() => null));

    // Closing the item window closes its store; the main window's page takes the lead again.
    writeSync(controlFd(), `#close ${second}\n`);
    const closed = await stateUntil((st) => st?.windows.join() === 'main' && st.open.length === 1 && st.open[0][1] === 'main', 20_000);
    check('closing the item window closes its store, and the main window’s page leads again with one store open', !!closed, closed ?? (await appState()));

    // ---------- Offline at launch ----------
    await appDown();
    await serverDown();
    // Started as a person starts it: no address given, the one chosen.
    await appUp();
    const offline = await until(`document.body.innerText.includes('You’re offline')`, 20_000);
    check('started with the server down, the app opens the member’s page from the store, under the offline line', !!offline);
    const nativeOffline = await until(ready, 10_000);
    check('… its worker on the native core', nativeOffline?.info?.native === true, nativeOffline);
    await js(`(history.pushState(null, '', '/messages'), dispatchEvent(new PopStateEvent('popstate')), true)`);
    const drawn = await until(text('To both windows'), 10_000);
    check('… and the inbox, with the conversation the stream brought (its newest message, sent to both windows)', !!drawn);
    await go(`/messages/${talk.id}`);
    const thread = await until(`location.pathname === '/messages/${talk.id}' && ${text('Hello from the stream')} && !${text('Not saved on this device')}`, 10_000);
    check('… and the conversation’s page, from its kept view', !!thread);

    // ---------- A write made offline, sent once when the server is back ----------
    const k = `${account}/${profile}`;
    const key = `drive-${randomBytes(6).toString('hex')}`;
    const queued = await run(`
        const ch = new BroadcastChannel('una-sync-v1');
        const answer = new Promise((resolve) => (ch.onmessage = (e) => e.data.t === 'queued' && e.data.id === 4242 && resolve(e.data)));
        ch.postMessage({ t: 'write', tab: 'drive', k: ${JSON.stringify(k)}, id: 4242, write: { method: 'POST', path: '/conversations/${talk.id}/messages', body: JSON.stringify({ text: 'Written offline' }), key: ${JSON.stringify(key)} } });
        const m = await Promise.race([answer, new Promise((r) => setTimeout(() => r(null), 5000))]);
        ch.close();
        return m;`);
    check('offline, a message goes into the outbox', queued?.ok === true, queued);
    const waitingNow = kept(account)?.outbox ?? [];
    check('… which is the native store’s', waitingNow.some((w) => w.key === key), waitingNow);
    await serverUp(false);
    let sent = [];
    for (let i = 0; i < 120; i++, await sleep(500)) {
        const page = await api('GET', `/conversations/${talk.id}/messages?limit=30`, undefined, writer).catch(() => null);
        sent = (page?.items ?? []).filter((m) => (m.text ?? m.body ?? JSON.stringify(m)).includes('Written offline'));
        if (sent.length) break;
    }
    await sleep(3000);
    const after = await api('GET', `/conversations/${talk.id}/messages?limit=30`, undefined, writer);
    sent = after.items.filter((m) => JSON.stringify(m).includes('Written offline'));
    check('once the server is back, the write is sent, once', sent.length === 1, sent.length);
    let left = null;
    for (let i = 0; i < 20; i++, await sleep(250)) if ((left = kept(account)?.outbox ?? []).length === 0) break;
    check('… and leaves the outbox', left?.length === 0, left);

    // ---------- ⌘Enter on a row opens its window again; another account closes it ----------
    await go('/messages');
    await until(`${LAYER} && !!${row}`, 10_000);
    await js(`(() => { const a = ${row}.querySelector('a'); a.focus(); a.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', code: 'Enter', metaKey: true, bubbles: true, cancelable: true })); return true; })()`);
    const again2 = await stateUntil((st) => !!itemOf(st));
    check('⌘Enter on a focused row opens its conversation in a window of its own', !!itemOf(again2), again2);

    // ---------- Another account, then signing out ----------
    await run(`await fetch('/api/v1/auth/login', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ email: 'seed4@example.test', password: 'password', client: 'web' }) }); location.reload(); return true;`).catch(() => {});
    await sleep(1000);
    await until(ready, 20_000);
    const other = (await run(`const r = await fetch('/api/v1/me'); return r.json();`)).account.id;
    let stores = [];
    for (let i = 0; i < 40; i++, await sleep(250)) if ((stores = accounts()).length === 1) break;
    check('another account signing in: the first’s store is removed, theirs is the only one', stores.length === 1 && stores[0] === other, stores);
    const switched = await stateUntil((st) => st?.windows.join() === 'main', 10_000);
    check('… and the first account’s item window is closed', switched?.windows.join() === 'main', switched);

    await until(`!!document.querySelector('[data-ui="menu-trigger"]')`, 10_000);
    await js(`(document.querySelector('[data-ui="menu-trigger"]').click(), true)`);
    const item = `[...document.querySelectorAll('[role="menuitem"], [role="menu"] button')].find((e) => e.textContent.trim() === 'Sign out')`;
    await until(`!!${item}`, 5000);
    await js(`(${item}.click(), true)`);
    await until(`!!document.querySelector('[data-ui="guest-home"]')`, 10_000);
    for (let i = 0; i < 40; i++, await sleep(250)) if ((stores = accounts()).length === 0) break;
    check('signing out from the menu removes the store', stores.length === 0, stores);
}

try {
    await main();
} catch (e) {
    failed++;
    console.error(e);
} finally {
    await appDown();
    await serverDown();
    rmSync(DATA, { recursive: true, force: true });
}
console.log(`${passed} passed, ${failed} failed`);
process.exit(failed ? 1 : 0);
