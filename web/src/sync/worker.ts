/**
 * The sync worker (docs/web-offline.md, "The worker"): the Rust core with SQLite on OPFS, and the one realtime
 * socket for every tab of the browser. The tab holding the leader's lock starts it (app/shared.ts) with who the
 * session is; it opens that account's store, announces itself on the channel, and every tab joins with what it
 * holds. It says the union in its `hello` and as tabs change it (sync/hub.ts), applies each `sync` frame to the store
 * (cursor, badges, notifications, lists' new entries), and passes every frame on to the tabs as it came, which read
 * it as their own socket's (app/realtime.ts).
 *
 * After 4401 or 4403 it closes the store and stays closed: who the cookie is now is the page's to find out, and a
 * store is one account's. scripts/build-sync-core.sh builds this file into dist/sync-worker.js, with the core's
 * glue and wasm named by their hashed paths; una-web sends it a CSP of its own that allows compiling WebAssembly.
 */
import { keepSocket, type Socket } from '../app/socket';
import { Hub } from './hub';
import { CHANNEL, tabLock, whoKey, type Start, type Status, type ToPage, type ToTabs, type ToWorker } from './protocol';

/** The core's glue and wasm, by the paths the build gave them (scripts/build-sync-core.sh). */
declare const __UNA_SYNC_GLUE__: string;
declare const __UNA_SYNC_WASM__: string;

type Store = {
    cursor(): string | undefined;
    applyFrame(frame: string): string | undefined;
    info(): string;
    free(): void;
};
type Glue = {
    default: (options: { module_or_path: string }) => Promise<unknown>;
    SyncStore: { open(name: string, owner: string, directory?: string): Promise<Store> };
};

/** The database, in the account's own pool (`.una-sync-<account>`). */
const DATABASE = 'una-sync.db';
/** How long a store held by the worker of a tab that just closed is tried for: its access handles go a moment after the tab. */
const OPEN_FOR_MS = 3000;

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
/** The core's linear memory, in bytes. */
let memory = () => 0;
const hub = new Hub();
const watched = new Set<string>();

// What this worker's own policy refuses (the page's listener never sees it): passed on, for the page to count.
self.addEventListener('securitypolicyviolation', (e) => {
    const v = e as SecurityPolicyViolationEvent;
    toPage({ t: 'refused', what: `${v.violatedDirective} ${v.blockedURI}` });
});

onmessage = (e: MessageEvent<Start>) => {
    if (e.data.t === 'start') void start(e.data);
};

async function start({ w, who, resume, url, me }: Start) {
    const times: Record<string, number> = {};
    const t0 = at();
    try {
        if (!/^[0-9A-Za-z_-]{1,64}$/.test(who.account)) throw new Error('not an account id');
        const glue: Glue = await import(/* @vite-ignore */ __UNA_SYNC_GLUE__);
        times.glue_ms = at() - t0;
        const wasm = (await glue.default({ module_or_path: __UNA_SYNC_WASM__ })) as { memory?: WebAssembly.Memory };
        memory = () => wasm.memory?.buffer.byteLength ?? 0;
        times.wasm_ms = at() - t0 - times.glue_ms;
        const opening = at();
        store = await open(glue, who, times);
        times.open_ms = at() - opening;
    } catch (e) {
        toPage({ t: 'failed', error: String((e as Error)?.message ?? e) });
        return;
    }
    k = whoKey(who);
    cursor = resume ? (store.cursor() ?? null) : null;
    let fresh = !resume;
    channel = new BroadcastChannel(CHANNEL);
    channel.onmessage = (m: MessageEvent<ToWorker>) => fromTab(m.data);
    socket = keepSocket({
        url,
        hello: () => {
            live = false;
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
    toPage({ t: 'ready', info: { ...JSON.parse(store.info()), memory: memory() }, times: { ...times, total_ms: at() - t0 } });
    // A moment for the tabs' joins, so the first `hello` holds what they show; later ones go as `hold`.
    setTimeout(() => socket?.connect(), 30);
}

/** Opens the account's store, trying again while the last leader's worker still holds the pool's access handles. */
async function open(glue: Glue, who: Start['who'], times: Record<string, number>): Promise<Store> {
    const until = at() + OPEN_FOR_MS;
    for (let tries = 1; ; tries++) {
        try {
            const opened = await glue.SyncStore.open(DATABASE, who.profile, `.una-sync-${who.account}`);
            times.open_tries = tries;
            return opened;
        } catch (e) {
            if (at() > until) throw e;
            await new Promise((r) => setTimeout(r, 50));
        }
    }
}

function frame(text: string) {
    let parsed: { type?: string; data?: { cursor?: string; badges?: Record<string, number>; changes?: { type: string; id: string; version?: string | null; gone?: boolean }[]; lists?: Record<string, { entries?: { id: string }[] }> } };
    try {
        parsed = JSON.parse(text);
    } catch {
        return;
    }
    const data = parsed.type === 'sync' ? parsed.data : undefined;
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
        // A store that fails keeps the tabs streaming all the same.
        try {
            store?.applyFrame(text);
        } catch (e) {
            if (failures++ === 0) console.warn('sync: a frame was not kept', e);
        }
        if (data.cursor) cursor = data.cursor;
    }
}

function fromTab(m: ToWorker) {
    if (!socket || m.k !== k) return;
    switch (m.t) {
        case 'join': {
            send(hub.join(m.tab, m.holds, m.heads));
            watch(m.tab);
            // Joined a socket that is live: what its first frame would have said, so the tab reads again what it read before.
            const stand = live ? JSON.stringify({ type: 'sync', protocol: 1, data: { badges } }) : undefined;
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
function end(code: number): false {
    broadcast({ t: 'ended', k, code });
    socket?.stop();
    socket = null;
    say = null;
    try {
        store?.free();
    } catch {
        // Closed already.
    }
    store = null;
    channel?.close();
    channel = null;
    return false;
}

addEventListener('online', () => socket?.now());
