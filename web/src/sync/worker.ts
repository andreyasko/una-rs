/**
 * The sync worker (docs/web-offline.md, "The worker"): the Rust core with SQLite on OPFS, and the one realtime
 * socket for every tab of the browser. The tab holding the leader's lock starts it (app/shared.ts) with who the
 * session is; it opens that account's store, announces itself on the channel, and every tab joins with what it
 * holds. It says the union in its `hello` and as tabs change it (sync/hub.ts), applies each `sync` frame to the store
 * (cursor, badges, notifications, lists' new entries), and passes every frame on to the tabs as it came, which read
 * it as their own socket's (app/realtime.ts).
 *
 * The store also keeps what the pages read from the API (docs/web-offline.md, "What the store keeps"): the home
 * feed's first page, the notifications and the inbox as they come, and the documents a page is drawn from without
 * the network (who is signed in, the navigation, the catalog, the home's layout), which a page opened offline
 * reads back (`read`). A worker whose socket started a cursor of its own (a first start says none, so the pages
 * aren't answered a catch-up) catches the store up from its kept cursor with `POST /sync` once the socket's first
 * frame is in, and keeps the socket's cursor only after that, so the kept lists never have a hole.
 *
 * After 4401 or 4403 it closes the store and stays closed: who the cookie is now is the page's to find out, and a
 * store is one account's. scripts/build-sync-core.sh builds this file into dist/sync-worker.js, with the core's
 * glue and wasm named by their hashed paths; una-web sends it a CSP of its own that allows compiling WebAssembly.
 *
 * The store is the one seam between the browser and the desktop app (docs/desktop.md): here it is the wasm core on
 * OPFS, whose calls answer at once; in the desktop app (`Start.native`) it is the app's native core on a file, whose
 * calls the page relays and which answer later. Every call is awaited, so this file and sync/pump.ts are the one
 * copy of the worker's logic for both.
 */
import { keepSocket, type Socket } from '../app/socket';
import { Hub } from './hub';
import { CHANNEL, tabLock, whoKey, type Called, type Close, type Keep, type Start, type Status, type ToPage, type ToTabs, type ToWorker } from './protocol';
import { Pump, type Maybe, type OutboxStore } from './pump';

/** The core's glue and wasm, by the paths the build gave them (scripts/build-sync-core.sh). */
declare const __UNA_SYNC_GLUE__: string;
declare const __UNA_SYNC_WASM__: string;

/** The core's calls, answered at once by the wasm store and later by the native one (crates/una-sync-host lists them too). */
type Store = OutboxStore & {
    cursor(): Maybe<string | undefined>;
    applyFrameWith(frame: string, told: string, writeCursor: boolean): Maybe<string | undefined>;
    applyWith(answer: string, told: string, writeCursor: boolean): Maybe<string>;
    requestFrom(cursor?: string | null): Maybe<string>;
    setCursor(cursor?: string | null): Maybe<void>;
    keep(list: string | undefined, entities: string, fresh: boolean): Maybe<number>;
    keepView(kind: string, id: string, version: string, data: string): Maybe<void>;
    view(kind: string, id: string): Maybe<string | undefined>;
    putDoc(name: string, json: string): Maybe<void>;
    doc(name: string): Maybe<string | undefined>;
    badges(): Maybe<string>;
    list(name: string, limit: number): Maybe<string>;
    prune(): Maybe<number>;
    info(): Maybe<string>;
    free(): Maybe<void>;
};
type Glue = {
    default: (options: { module_or_path: string }) => Promise<unknown>;
    SyncStore: { open(name: string, owner: string, directory?: string, maxList?: number): Promise<Store> };
};

/** The database, in the account's own pool (`.una-sync-<account>`). */
const DATABASE = 'una-sync.db';
/** How long a store held by the worker of a tab that just closed is tried for: its access handles go a moment after the tab. */
const OPEN_FOR_MS = 3000;
/** The most a kept list holds (the core's `max_list`), and so what a page opened offline is drawn with. */
const LIST = 60;
/** How often, at most, the store notes when it was last brought up to date (`saved`, which an offline page shows). */
const SAVED_EVERY_MS = 30_000;
/** Rounds of `POST /sync` a catch-up takes at most; the next start goes on from where it stopped. */
const CATCH_UP_ROUNDS = 10;

const at = () => performance.now();
const toPage = (message: ToPage) => postMessage(message);

let store: Store | null = null;
let channel: BroadcastChannel | null = null;
let socket: Socket | null = null;
let k = '';
/** This worker's id, from the page that started it. */
let id = '';
let status: Status = 'off';
let cursor: string | null = null;
let badges: Record<string, number> = {};
/** The socket said hello and its first frame came: a tab joining now gets a stand-in for that frame. */
let live = false;
let say: ((message: unknown) => void) | null = null;
let failures = 0;
/** The cursor the store kept when this worker's socket started one of its own: what it catches up from, until it has. */
let behind: string | null = null;
let catching = false;
/** Socket openings (each says `hello`), and the one a catch-up was last tried for: once an opening, not once a frame. */
let openings = 0;
let triedFor = -1;
let pumpedFor = -1;
let savedAt = 0;
let syncUrl = '';
let csrf: string | null = null;
/** The core's linear memory, in bytes. */
let memory = () => 0;
/** The outbox's sender (sync/pump.ts), once the store is open. */
let pump: Pump | null = null;
const hub = new Hub();
/** What the account may do, as the socket last said it (`Me.rights`): empty once something may have changed it. */
let rights: string | undefined;
const watched = new Set<string>();

// What this worker's own policy refuses (the page's listener never sees it): passed on, for the page to count.
self.addEventListener('securitypolicyviolation', (e) => {
    const v = e as SecurityPolicyViolationEvent;
    toPage({ t: 'refused', what: `${v.violatedDirective} ${v.blockedURI}` });
});

onmessage = (e: MessageEvent<Start | Close | Called>) => {
    if (e.data.t === 'called') return called(e.data);
    if (e.data.t === 'start') void start(e.data);
    // The session ended (signed out, or a 401 the page heard): the write out is let settle first, so its answer (a
    // 401 says it didn't run) is kept, then the store closes and the page ends this worker.
    else if (e.data.t === 'close') {
        // The page told the tabs already.
        if (socket) end(4401, false);
        void closing.then(() => toPage({ t: 'closed' }));
    }
};
/** Done once the store is closed. */
let closing: Promise<void> = Promise.resolve();

async function start({ w, who, resume, url, me, sync, csrf: token, api, native }: Start) {
    const times: Record<string, number> = {};
    const t0 = at();
    let s: Store;
    let info: string;
    let kept: string | null;
    try {
        if (!/^[0-9A-Za-z_-]{1,64}$/.test(who.account)) throw new Error('not an account id');
        const opening = at();
        if (native) s = await nativeStore(who);
        else {
            const glue: Glue = await import(/* @vite-ignore */ __UNA_SYNC_GLUE__);
            times.glue_ms = at() - t0;
            const wasm = (await glue.default({ module_or_path: __UNA_SYNC_WASM__ })) as { memory?: WebAssembly.Memory };
            memory = () => wasm.memory?.buffer.byteLength ?? 0;
            times.wasm_ms = at() - t0 - times.glue_ms;
            s = await open(glue, who, times);
        }
        times.open_ms = at() - opening;
        // Once a session: the lists at their bounds, and the entities none of them shows forgotten.
        try {
            times.pruned = await s.prune();
        } catch {
            // Kept as it was; the next start tries again.
        }
        kept = (await s.cursor()) ?? null;
        info = await s.info();
    } catch (e) {
        toPage({ t: 'failed', error: String((e as Error)?.message ?? e) });
        return;
    }
    store = s;
    k = whoKey(who);
    syncUrl = sync;
    csrf = token;
    cursor = resume ? kept : null;
    behind = resume ? null : kept;
    let fresh = !resume;
    channel = new BroadcastChannel(CHANNEL);
    channel.onmessage = (m: MessageEvent<ToWorker>) => fromTab(m.data);
    pump = new Pump(s, who, api, me, broadcast, k);
    socket = keepSocket({
        url,
        hello: () => {
            live = false;
            openings++;
            const { holds, heads } = hub.hello();
            return JSON.stringify({ type: 'hello', protocol: 1, cursor, holds, heads });
        },
        opened: (send) => (say = send),
        closed: () => {
            say = null;
            live = false;
        },
        frame,
        status: tell,
        // Who the cookie is can change while no socket is open (a sign-in or a profile switch in another
        // tab): the store is only written for whom it was opened. A first start's first opening goes at once,
        // as the page that started it knows who the session is (the shell said); every later one, and a
        // takeover's, asks.
        admit: async () => {
            if (fresh) {
                fresh = false;
                return true;
            }
            const answer = await fetch(me, { credentials: 'same-origin', headers: { accept: 'application/json' } });
            if (answer.status === 401) return end(4401);
            if (!answer.ok) throw new Error(`/me: ${answer.status}`);
            const now = (await answer.json()) as { account?: { id?: string }; active_profile_id?: string | null };
            return now.account?.id === who.account && now.active_profile_id === who.profile ? true : end(4403);
        },
        ended: (code) => void end(code),
    });
    id = w;
    broadcast({ t: 'leader', k, w: id });
    // What waited in the outbox goes as soon as it can, and every tab hears what is queued.
    pump.publish();
    pump.kick();
    toPage({ t: 'ready', info: { ...JSON.parse(info), memory: memory() }, times: { ...times, total_ms: at() - t0 } });
    // A moment for the tabs' joins, so the first `hello` holds what they show; later ones go as `hold`.
    setTimeout(() => socket?.connect(), 30);
}

/** Opens the account's store, trying again while the last leader's worker still holds the pool's access handles. */
async function open(glue: Glue, who: Start['who'], times: Record<string, number>): Promise<Store> {
    const until = at() + OPEN_FOR_MS;
    for (let tries = 1; ; tries++) {
        try {
            const opened = await glue.SyncStore.open(DATABASE, who.profile, `.una-sync-${who.account}`, LIST);
            times.open_tries = tries;
            return opened;
        } catch (e) {
            if (at() > until) throw e;
            await new Promise((r) => setTimeout(r, 50));
        }
    }
}

/** Calls of the native store waiting for the page's answer, by id. */
const calls = new Map<number, { resolve: (value: unknown) => void; reject: (error: Error) => void }>();
let callId = 0;

function called(m: Called) {
    const waiting = calls.get(m.id);
    calls.delete(m.id);
    // `null` is the native core's nothing, which wasm-bindgen answers as `undefined`.
    if (m.ok) waiting?.resolve(m.value ?? undefined);
    else waiting?.reject(new Error(m.error ?? 'the native store failed'));
}

/**
 * The desktop app's store (docs/desktop.md): each call goes to the page, which hands it to the app's native core in
 * the order made (crates/una-sync-host answers the same names as the wasm `SyncStore`), and comes back as `called`.
 */
async function nativeStore(who: Start['who']): Promise<Store> {
    const call =
        (name: string) =>
        (...args: unknown[]) =>
            new Promise<unknown>((resolve, reject) => {
                const id = ++callId;
                calls.set(id, { resolve, reject });
                toPage({ t: 'call', id, name, args });
            });
    await call('open')(who.account, who.profile, LIST);
    // Every name is a call, but `then`: the store is awaited as it is handed back, and isn't a promise.
    return new Proxy({} as Store, { get: (_, name) => (name === 'then' || typeof name !== 'string' ? undefined : call(name)) });
}

/** Runs a call of the store whose failure is only logged (once a worker): the stream goes on all the same. */
async function quietly(what: string, run: () => Maybe<unknown>) {
    try {
        await run();
    } catch (e) {
        if (failures++ === 0) console.warn(`sync: ${what}`, e);
    }
}

function frame(text: string) {
    // The heads the server was told before this frame: its list entries are above them (read before `listed` moves them).
    const told = JSON.stringify(hub.told());
    let parsed: { type?: string; rights?: string; data?: { rights?: string; cursor?: string; badges?: Record<string, number>; changes?: { type: string; id: string; version?: string | null; gone?: boolean }[]; lists?: Record<string, { entries?: { id: string }[] }> } };
    try {
        parsed = JSON.parse(text);
    } catch {
        return;
    }
    const data = parsed.type === 'sync' ? parsed.data : undefined;
    if (data) rights = parsed.rights ?? rights;
    else if (parsed.type === 'me') rights = parsed.data?.rights;
    // What it changed isn't said: a tab that joins from here on asks.
    else if (parsed.type === 'config.changed') rights = '';
    if (data) {
        if (data.badges) badges = { ...badges, ...data.badges };
        hub.changed(data.changes ?? []);
        hub.listed(data.lists ?? {});
        live = true;
        tell('live');
    }
    // The tabs first, then the store: a worker ended between the two (its tab closed) leaves the stored cursor
    // behind what the tabs heard, and the next worker's `hello` answers that frame again, which a tab takes as it
    // took it the first time. The other way round, the cursor would be past a frame no tab heard.
    broadcast({ t: 'frame', k, text });
    if (data) {
        // A store that fails keeps the tabs streaming all the same. While it catches up, the socket's cursor isn't
        // kept: what lies between the store's and the socket's first isn't in yet.
        const s = store;
        const writeCursor = behind === null;
        void quietly('a frame was not kept', async () => {
            voided(await s?.applyFrameWith(text, told, writeCursor));
            saved();
        });
        if (data.cursor) cursor = data.cursor;
        // A socket that opened: the network is there, so writes waiting for time alone go now (once an opening).
        if (pumpedFor !== openings) {
            pumpedFor = openings;
            pump?.online();
        }
        if (behind !== null && triedFor !== openings) {
            triedFor = openings;
            void catchUp();
        }
    }
}

/**
 * Brings the store up from the cursor it kept to the socket's, with `POST /sync` (the store's own holds and heads,
 * a round at a time), applied as the socket's frames are and seen by no tab: the pages read the API and the
 * socket, as before. Then the socket's cursor is kept. A catch-up that fails leaves the kept cursor where it was,
 * and the socket's next first frame, or the next start, tries again from it.
 */
async function catchUp() {
    if (catching || behind === null || !store) return;
    catching = true;
    const t0 = at();
    try {
        let from: string | null = behind;
        for (let round = 0; round < CATCH_UP_ROUNDS; round++) {
            const body = await store.requestFrom(from);
            const heads = JSON.stringify((JSON.parse(body) as { heads?: Record<string, string> }).heads ?? {});
            const headers: Record<string, string> = { 'content-type': 'application/json', accept: 'application/json' };
            if (csrf) headers['x-csrf-token'] = csrf;
            const answer = await fetch(syncUrl, { method: 'POST', credentials: 'same-origin', headers, body });
            if (!answer.ok) throw new Error(`/sync: ${answer.status}`);
            const text = await answer.text();
            if (!store) return;
            const answered = await store.applyWith(text, heads, false);
            voided(answered);
            const applied = JSON.parse(answered) as { cursor?: string | null; more?: boolean };
            from = applied.cursor ?? from;
            if (!applied.more) break;
        }
        if (!store) return;
        // The catch-up's answer is past the socket's first frame (it was asked after it), so all is in up to the socket's cursor.
        await store.setCursor(cursor ?? from);
        behind = null;
        saved();
        toPage({ t: 'caught', ms: at() - t0 });
    } catch (e) {
        if (failures++ === 0) console.warn('sync: the store did not catch up', e);
        toPage({ t: 'caught', ms: -1, error: String((e as Error)?.message ?? e) });
    } finally {
        catching = false;
    }
}

/** Notes, now and then, when the store was last brought up to date: a page opened offline says so. */
function saved() {
    const now = Date.now();
    if (!store || now - savedAt < SAVED_EVERY_MS) return;
    savedAt = now;
    const s = store;
    // Only shown.
    void Promise.resolve()
        .then(() => s.putDoc('saved', `{"at":${now}}`))
        .catch(() => {});
}

/**
 * Writes a tombstone made void (what they were about is gone, docs/web-offline.md, "Writes to what is gone"): every
 * tab hears the outbox as it is now, so each shows them where they were made, with Discard.
 */
function voided(applied: string | undefined) {
    if (!applied || !applied.includes('"void":[') || applied.includes('"void":[]')) return;
    pump?.publish();
}

/** What a page hands the store: a list's page, a document whole, or a view. */
function keep(what: Keep) {
    const s = store;
    if (!s) return;
    void quietly('a page was not kept', async () => {
        if ('doc' in what) await s.putDoc(what.doc, what.json);
        else if ('view' in what) await s.keepView(what.view, what.id, what.version, what.json);
        else await s.keep(what.list, JSON.stringify(what.entities), what.fresh);
        saved();
    });
}

/**
 * What a page opened offline is drawn from, as one JSON object of what the store kept, joined as text (nothing
 * here is parsed): the documents, the badges, and the three lists, newest first.
 */
async function kit(s: Store): Promise<string> {
    // Asked all at once, answered in order: the native store's calls go one after another anyway.
    const [me, navigation, branding, languages, catalog, page, savedDoc, badgesKept, home, notifications, inbox] = await Promise.all([
        ...['me', 'navigation', 'branding', 'languages', 'catalog', 'page:/', 'saved'].map(async (name) => (await s.doc(name)) ?? 'null'),
        s.badges(),
        s.list('home', LIST),
        s.list('notifications', LIST),
        s.list('inbox', LIST),
    ]);
    return (
        `{"me":${me},"navigation":${navigation},"branding":${branding},"languages":${languages},` +
        `"catalog":${catalog},"page":${page},"saved":${savedDoc},"badges":${badgesKept},` +
        `"home":${home},"notifications":${notifications},"inbox":${inbox}}`
    );
}

function fromTab(m: ToWorker) {
    if (m.k !== k) return;
    if (m.t === 'read') {
        const s = store;
        const p = pump;
        const what = m.what;
        void (async () => {
            let data: string | null = null;
            try {
                if (s && what === 'kit') data = await kit(s);
                if (p && what === 'outbox') data = JSON.stringify(await p.snapshot());
                if (s && typeof what === 'object') data = (await s.view(what.view, what.id)) ?? null;
            } catch (e) {
                console.warn('sync: the store could not be read', e);
            }
            broadcast({ t: 'answer', k, to: m.tab, id: m.id, data });
        })();
        return;
    }
    if (m.t === 'write') {
        void (pump ? pump.enqueue(m.write) : Promise.resolve({ ok: false, error: 'no store' })).then((kept) => broadcast({ t: 'queued', k, to: m.tab, id: m.id, ...kept }));
        return;
    }
    if (m.t === 'outbox') {
        pump?.act(m.seq, m.act);
        return;
    }
    if (m.t === 'hold') {
        const tab = m.tab;
        void (pump ? pump.hold(!!m.release) : Promise.resolve(true)).then((clear) => !m.release && broadcast({ t: 'held', k, to: tab, clear }));
        return;
    }
    if (!socket) return;
    switch (m.t) {
        case 'join': {
            send(hub.join(m.tab, m.holds, m.heads));
            watch(m.tab);
            // Joined a socket that is live: what its first frame would have said, so the tab reads again what it read before.
            const stand = live ? JSON.stringify({ type: 'sync', protocol: 1, rights, data: { badges } }) : undefined;
            broadcast({ t: 'joined', k, w: id, to: m.tab, frame: stand });
            broadcast({ t: 'status', k, status });
            return;
        }
        case 'holds':
            send(hub.change(m.tab, m.hold, m.release, m.heads));
            return;
        case 'leave':
            send(hub.leave(m.tab));
            return;
        case 'sync':
            socket.now();
            pump?.kick();
            return;
        case 'keep':
            keep(m.keep);
            return;
    }
}

/** Learns when a tab is gone, however it went: its lock comes free. */
function watch(tab: string) {
    if (watched.has(tab)) return;
    watched.add(tab);
    void navigator.locks.request(tabLock(tab), () => {
        watched.delete(tab);
        send(hub.leave(tab));
    });
}

/** What the union's change says to the socket; while it is closed nothing is, and its next `hello` says it all. */
function send(told: ReturnType<Hub['join']>) {
    if (told.release.length) say?.({ type: 'release', holds: told.release });
    if (told.hold.length || told.heads) say?.({ type: 'hold', holds: told.hold, ...(told.heads ? { heads: told.heads } : {}) });
}

function tell(now: Status) {
    if (now === status) return;
    status = now;
    broadcast({ t: 'status', k, status });
}

function broadcast(message: ToTabs) {
    channel?.postMessage(message);
}

/** Whoever the cookie is now, this store isn't theirs to write: closed until the page starts another worker. */
function end(code: number, tell = true): false {
    if (tell) broadcast({ t: 'ended', k, code });
    socket?.stop();
    socket = null;
    say = null;
    // A write out settles first (at most two seconds): its answer says whether it ran, which a resend in another
    // session needs (sync/pump.ts). Nothing new is taken meanwhile.
    const out = pump;
    const kept = store;
    pump = null;
    store = null;
    closing = (out ? out.drain(2000) : Promise.resolve()).then(async () => {
        out?.stop();
        // Closed already, or it went.
        await Promise.resolve()
            .then(() => kept?.free())
            .catch(() => {});
        channel?.close();
        channel = null;
    });
    return false;
}

addEventListener('online', () => socket?.now());
