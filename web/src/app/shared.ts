/**
 * The tab's side of the sync worker (docs/web-offline.md, "The worker"): one realtime socket for every tab of the
 * browser, kept by a worker that one tab, the leader, runs. realtime.ts uses this where it can, and its own socket
 * where it can't; pages see no difference.
 *
 * - Every tab asks for the leader's Web Lock and joins the channel. The one holding the lock starts the worker once
 *   the page is idle (at once when it takes over from a leader that went), with who the session is; the worker opens
 *   that account's store and announces itself, and every tab joins with what it holds and shows.
 * - The worker passes on every frame, and its socket's state; a tab reads them as its own socket's. A tab's holds go
 *   to the worker as they change.
 * - The leader's tab closing ends its worker: the next tab in line takes the lock, starts another, and every tab
 *   joins it. The tab that took over says the stored cursor in its `hello`, so nothing between is missed.
 * - Where no worker can run (no Web Locks, no `BroadcastChannel`, no OPFS; or the worker didn't load or open its
 *   store, or no leader answers), every tab says `fallback` and keeps a socket of its own. A guest never comes here:
 *   realtime.ts loads for members.
 *
 * The page marks what happened (`una-sync-*` performance marks), which the browser check and its measurements read.
 *
 * In the desktop app (docs/desktop.md) the leader's worker is started with the app's native core underneath
 * (`native`): it loads no wasm, and this page hands each of its store's calls to the app, one at a time, in the
 * order made. Everything else is as in a browser.
 */
import { CHANNEL, LEADER_LOCK, tabLock, whoKey, type Called, type Held, type Keep, type NewWrite, type Read, type ViewType, type Status, type ToPage, type ToTabs, type ToWorker, type Who } from '../sync/protocol';
import { desktop, invoke, sweep, wipePending } from './local';

/**
 * The worker's script, as the shell names it (`<meta name="una-sync-worker">`, which una-web adds when the build has
 * one; it answers the script with a policy that allows WebAssembly). A build without the core names none, and no
 * page asks for it.
 */
const workerScript = () => document.querySelector<HTMLMetaElement>('meta[name="una-sync-worker"]')?.content || null;
/** How long a tab waits for a leader to answer before keeping a socket of its own. */
const LEADER_WAIT_MS = 10_000;
/** How long a worker may take to load and open its store. */
const BOOT_MS = 15_000;
/** How long a read of the store waits for the worker's answer. */
const READ_MS = 10_000;
/** How long a write waits for the worker to say it is kept before the page sends it itself, with the same key. */
const QUEUE_MS = 3_000;

export type Tab = {
    who: Who;
    /** The socket's URL, `GET /me`'s and `POST /sync`'s, and the API's prefix the outbox's writes go under. */
    url: string;
    api: string;
    me: string;
    sync: string;
    /** The session's CSRF token, for the worker's `POST /sync`. */
    csrf: string | null;
    /**
     * The page is drawn from the store (opened offline): a worker this tab leads with starts at once, not after the
     * first paint, says the stored cursor, and asks who is signed in before its socket opens.
     */
    fromStore?: boolean;
    /** What the tab holds and shows, all of it: what it says when it joins. Whatever waited to be told is in it. */
    joining: () => { holds: Held[]; heads: Record<string, string> };
    frame: (text: string) => void;
    status: (status: Status) => void;
    /** The socket closed for the session (4401, 4403): ask who is signed in. */
    ended: (code: number) => void;
    /** No worker here: keep a socket of the tab's own from now on. */
    fallback: () => void;
    /** A tab of someone else joined: the session may be another's now. Ask who it is (the frame follows them). */
    doubt: () => void;
    /** The outbox as the worker has it now (app/outbox.ts). */
    writes: (m: Extract<ToTabs, { t: 'writes' }>) => void;
};

/** What the worker said of a tab's write: kept (and whether it is being sent now), or not (send it yourself). */
export type QueuedAnswer = { ok: boolean; seq?: number; sending?: boolean };

export type Shared = {
    tell: (release: Held[], hold: Held[], heads?: Record<string, string>) => void;
    now: () => void;
    /** Starts a worker again for the same `who` after it closed for the session; a follower waits for the next leader. */
    revive: () => void;
    /** `signedOut` tells the other tabs the session ended, so they ask who is signed in. */
    stop: (signedOut?: boolean) => void;
    /** Hands the store what the page read (sent once the tab joined a worker; null where none runs). */
    keep: (keep: Keep) => void;
    /** What the store kept, as JSON text: null where no worker runs, or it can't answer. */
    /** What the store kept: the kit, the outbox or a view; `ms` bounds the wait for the answer (else `READ_MS`). */
    read: (what: Read, ms?: number) => Promise<string | null>;
    /** Hands the outbox a write; answers once the worker kept it, or `ok: false` when no worker answered in time. */
    write: (write: NewWrite) => Promise<QueuedAnswer>;
    /** What the person asked of a queued write. */
    act: (seq: number, act: 'dismiss' | 'resend' | 'now') => void;
    /** Whether this tab has joined a worker: writes go to its outbox. */
    joined: () => boolean;
    /** Whether this tab streams through a worker (joined, or about to: one boots, or a leader hands over). */
    alive: () => boolean;
    /** Holds the outbox's writes (a profile switch on its way): resolves whether nothing is out (false: one still is, or no answer). `release` lets them go again. */
    hold: (release?: boolean) => Promise<boolean>;
};

/** Whether this build has the worker and this browser can run it, as far as a page can tell; the worker checks OPFS's sync handles itself. */
export function capable(): boolean {
    return (
        workerScript() !== null &&
        typeof Worker === 'function' &&
        typeof BroadcastChannel === 'function' &&
        typeof navigator.locks?.request === 'function' &&
        typeof navigator.storage?.getDirectory === 'function' &&
        typeof crypto.randomUUID === 'function'
    );
}

const mark = (name: string, detail?: unknown) => {
    try {
        performance.mark(name, detail === undefined ? undefined : { detail });
    } catch {
        // Marks are for measuring; nothing depends on them.
    }
};

const idle = (run: () => void) => {
    if (typeof requestIdleCallback === 'function') requestIdleCallback(run, { timeout: 2000 });
    else setTimeout(run, 200);
};

/**
 * Runs `run` once the page has painted its first content and is idle: an idle moment can come before the paint. A
 * tab that never paints (opened behind another) waits three seconds at most.
 */
export function afterPaint(run: () => void) {
    let done = false;
    const go = () => {
        if (done) return;
        done = true;
        observer?.disconnect();
        clearTimeout(timer);
        idle(run);
    };
    const painted = () => performance.getEntriesByName('first-contentful-paint').length > 0;
    let observer: PerformanceObserver | undefined;
    const timer = setTimeout(go, 3000);
    if (painted()) return go();
    try {
        observer = new PerformanceObserver(() => painted() && go());
        observer.observe({ type: 'paint', buffered: true });
    } catch {
        go();
    }
}

/**
 * Hands a worker's calls of its store to the desktop app's native core (docs/desktop.md), one at a time, so they run
 * in the order made, and its answers back (`answer`); a worker closing (after `close`) still gets them as it lets a
 * write settle. `close` closes the store, for a worker ended without saying so.
 */
export function nativeRelay(answer: (m: Called) => void, ask: typeof invoke = invoke) {
    let id: number | null = null;
    let calls = Promise.resolve();
    return {
        call(m: Extract<ToPage, { t: 'call' }>) {
            calls = calls.then(async () => {
                let reply: Called;
                try {
                    const value =
                        m.name === 'open'
                            ? (id = await ask<number>('sync_open', { account: m.args[0], profile: m.args[1], maxList: m.args[2] }))
                            : await ask('sync_call', { id, name: m.name, args: m.args });
                    if (m.name === 'free') id = null;
                    reply = { t: 'called', id: m.id, ok: true, value };
                } catch (e) {
                    reply = { t: 'called', id: m.id, ok: false, error: String((e as Error)?.message ?? e) };
                }
                answer(reply);
            });
        },
        close() {
            if (id !== null) void ask('sync_close', { id }).catch(() => {});
            id = null;
        },
    };
}

export function joinShared(tab: Tab): Shared {
    const id = crypto.randomUUID();
    const k = whoKey(tab.who);
    const channel = new BroadcastChannel(CHANNEL);
    const post = (message: ToWorker | ToTabs) => channel.postMessage(message);
    let stopped = false;
    let fellBack = false;
    let joined = false;
    let waiting: ReturnType<typeof setTimeout> | undefined;
    /** This tab heard of a leader: if it leads, it takes over, and says the stored cursor. */
    let sawLeader = false;
    let leading = false;
    let worker: Worker | null = null;
    /** The id of the worker this tab started, and of the one it heard from last. */
    let workerId = '';
    let leaderId = '';
    let workerReady = false;
    let letGo: (() => void) | null = null;
    let tabGo: (() => void) | null = null;
    /** Closes the native store this tab's worker has open in the desktop app (a worker ended never says so). */
    let closeNative = () => {};
    let doubted = 0;
    /** Reads waiting for the worker's answer, by id; and what to keep and read once this tab has joined one. */
    const reads = new Map<number, (data: string | null) => void>();
    let readId = 0;
    const unsent = new Map<string, Keep>();
    const unread = new Set<number>();
    const readsWhat = new Map<number, Read>();
    const askRead = (n: number) => post({ t: 'read', tab: id, k, id: n, what: readsWhat.get(n) ?? 'kit' });
    /** What waits for the worker's word that its writes are held. */
    const holds = new Set<(clear: boolean) => void>();
    /** Writes waiting for the worker's word that they are kept, by id. */
    const writes = new Map<number, (answer: QueuedAnswer) => void>();
    let writeId = 0;
    /** Writes made before this tab joined a worker: they go once it has (or are the page's, after a while). */
    const unjoined = new Set<() => void>();
    /** Joined: what waited goes to the worker. */
    const flush = () => {
        for (const go of [...unjoined]) go();
        unjoined.clear();
        for (const keep of unsent.values()) post({ t: 'keep', tab: id, k, keep });
        unsent.clear();
        for (const n of unread) askRead(n);
        unread.clear();
    };
    const answerAll = () => {
        for (const done of reads.values()) done(null);
        reads.clear();
        for (const done of writes.values()) done({ ok: false });
        writes.clear();
        unjoined.clear();
        unread.clear();
        unsent.clear();
    };

    // Held while the tab lives: the worker learns it went when this lock comes free.
    // Joined only once it is held: a worker that hears of this tab asks for the same lock to learn when the tab goes,
    // and a lock request and a channel's message travel apart, so a join sent at once can reach the worker first. Its
    // request then got the lock this tab hadn't taken yet, and the worker took the tab for gone as it joined: its
    // holds were ignored from then on (stage 5.4's browser check found it, in a follower that joined at its load).
    let lockHeld = () => {};
    const holding = new Promise<void>((r) => (lockHeld = r));
    void navigator.locks.request(tabLock(id), () => {
        lockHeld();
        return new Promise<void>((r) => (tabGo = r));
    });

    const wait = () => {
        clearTimeout(waiting);
        waiting = setTimeout(() => !joined && fallBack(), LEADER_WAIT_MS);
    };
    function join() {
        if (stopped || fellBack) return;
        joined = false;
        wait();
        void holding.then(() => {
            if (stopped || fellBack || joined) return;
            const { holds, heads } = tab.joining();
            post({ t: 'join', tab: id, k, holds, heads });
        });
    }

    channel.onmessage = ({ data: m }: MessageEvent<ToTabs | ToWorker>) => {
        if (stopped) return;
        if (fellBack) {
            // A tab joining a leader that has no worker learns it at once.
            if (leading && m.t === 'join') post({ t: 'unavailable' });
            return;
        }
        if (m.t === 'unavailable') return fallBack();
        if (m.k !== k) {
            // Signed in as someone else in another tab, or another profile there: this leader may stream for no one.
            if (m.t === 'join' && leading && Date.now() - doubted > 5000) {
                doubted = Date.now();
                tab.doubt();
            }
            return;
        }
        switch (m.t) {
            case 'leader':
                sawLeader = true;
                leaderId = m.w;
                join();
                return;
            case 'starting':
                sawLeader = true;
                wait();
                return;
            case 'joined':
                if (m.to !== id) return;
                // A leader that goes however it goes (a crash, a discarded tab, with no `gone`) is taken over from.
                sawLeader = true;
                leaderId = m.w;
                joined = true;
                clearTimeout(waiting);
                mark('una-sync-joined', { leader: leading });
                if (m.frame) tab.frame(m.frame);
                flush();
                return;
            case 'answer':
                if (m.to !== id) return;
                reads.get(m.id)?.(m.data);
                reads.delete(m.id);
                readsWhat.delete(m.id);
                return;
            case 'queued':
                if (m.to !== id) return;
                writes.get(m.id)?.({ ok: m.ok, seq: m.seq, sending: m.sending });
                writes.delete(m.id);
                return;
            case 'writes':
                tab.writes(m);
                return;
            case 'held':
                if (m.to !== id) return;
                for (const done of [...holds]) done(m.clear);
                holds.clear();
                return;
            case 'frame':
                tab.frame(m.text);
                return;
            case 'status':
                tab.status(m.status);
                return;
            case 'ended':
                joined = false;
                clearTimeout(waiting);
                for (const done of writes.values()) done({ ok: false });
                writes.clear();
                tab.ended(m.code);
                return;
            case 'gone':
                // The leader's tab went: the next in line starts a worker, and announces it. One gone before this
                // tab joined another is old news.
                if (m.w !== leaderId) return;
                sawLeader = true;
                joined = false;
                tab.status('connecting');
                wait();
                return;
            case 'join':
                // Another tab while this one's worker boots: wait for it.
                if (leading && !workerReady) post({ t: 'starting', k });
                return;
        }
    };

    function fallBack() {
        if (fellBack || stopped) return;
        fellBack = true;
        clearTimeout(waiting);
        mark('una-sync-page');
        if (joined) post({ t: 'leave', tab: id, k });
        stopWorker();
        answerAll();
        tab.fallback();
    }

    function startWorker() {
        if (stopped || fellBack || worker) return;
        workerReady = false;
        const script = workerScript();
        if (!script) return fallBack();
        const w = new Worker(script, { type: 'module', name: 'una-sync' });
        worker = w;
        const native = desktop();
        const relay = native ? nativeRelay((m) => w.postMessage(m)) : null;
        if (relay) closeNative = relay.close;
        const failed = (error: string) => {
            if (worker !== w) return;
            clearTimeout(boot);
            console.warn('sync: the worker is unavailable,', error);
            post({ t: 'unavailable' });
            fallBack();
        };
        const boot = setTimeout(() => failed('it took too long to start'), BOOT_MS);
        w.onerror = (e) => {
            e.preventDefault();
            failed(e.message || 'it did not load');
        };
        w.onmessage = ({ data: m }: MessageEvent<ToPage>) => {
            if (worker !== w) return;
            if (m.t === 'ready') {
                clearTimeout(boot);
                workerReady = true;
                mark('una-sync-ready', { info: m.info, times: m.times, resumed: sawLeader || !!tab.fromStore });
            } else if (m.t === 'failed') failed(m.error);
            else if (m.t === 'caught') mark(m.error ? 'una-sync-behind' : 'una-sync-caught', { ms: m.ms, error: m.error });
            else if (m.t === 'refused') console.error(`sync: Content Security Policy refused ${m.what}`);
            else if (m.t === 'call') relay?.call(m);
        };
        mark('una-sync-start');
        workerId = crypto.randomUUID();
        w.postMessage({ t: 'start', w: workerId, who: tab.who, resume: sawLeader || !!tab.fromStore, url: tab.url, me: tab.me, sync: tab.sync, csrf: tab.csrf, api: tab.api, ...(native ? { native } : {}) });
        // Another account's store left behind (a sign-out whose wipe didn't finish, another account signing in): gone.
        void sweep(tab.who.account);
    }

    /**
     * Ends the worker at once. Every commit of the store is flushed as it returns, so nothing kept is lost, and a
     * transaction cut short is rolled back at the next open. Not a message asking it to close: a page going into
     * the back-forward cache while its worker opens the store's access handles hung Chrome 158's renderer for two
     * minutes, unless the worker was ended in `pagehide` (docs/web-offline.md, "The handover").
     */
    function stopWorker() {
        const w = worker;
        worker = null;
        workerReady = false;
        w?.terminate();
        closeNative();
    }

    /** Asks the worker to close its store once a write out has settled, and ends it then, or after three seconds. */
    function closeWorker() {
        const w = worker;
        worker = null;
        workerReady = false;
        if (!w) return;
        const close = closeNative;
        const done = () => {
            clearTimeout(timer);
            removeEventListener('pagehide', done);
            w.terminate();
            close();
        };
        const timer = setTimeout(done, 3000);
        addEventListener('pagehide', done);
        w.onmessage = ({ data: m }: MessageEvent<ToPage>) => m.t === 'closed' && done();
        w.postMessage({ t: 'close' });
    }

    void navigator.locks
        .request(LEADER_LOCK, () => {
            if (stopped) return;
            leading = true;
            mark('una-sync-leader', { takeover: sawLeader });
            if (!fellBack) {
                post({ t: 'starting', k });
                // Taking over from a leader that went, or drawing the page from the store: at once. A first start
                // waits for the first paint, and for the page to be idle.
                // A store a sign-out left goes first, while no worker of this browser has one open.
                const go = () => (sawLeader || tab.fromStore ? startWorker() : afterPaint(startWorker));
                void wipePending().then(go, go);
            }
            return new Promise<void>((r) => (letGo = r));
        })
        .catch(() => fallBack());

    const gone = () => {
        if (leading && worker) post({ t: 'gone', k, w: workerId });
        else if (joined) post({ t: 'leave', tab: id, k });
        stopWorker();
    };
    addEventListener('pagehide', gone);

    join();

    return {
        tell: (release, hold, heads) => {
            if (fellBack || stopped) return;
            post({ t: 'holds', tab: id, k, hold, release, ...(heads ? { heads } : {}) });
        },
        now: () => {
            if (!fellBack && !stopped) post({ t: 'sync', tab: id, k });
        },
        revive: () => {
            if (stopped || fellBack) return;
            if (leading) {
                stopWorker();
                sawLeader = true;
                startWorker();
            } else wait();
        },
        stop: (signedOut = false) => {
            if (stopped) return;
            removeEventListener('pagehide', gone);
            clearTimeout(waiting);
            if (!fellBack) {
                // Signed out here: every tab asks who is signed in now, rather than when the server's next look at
                // the session closes the socket (up to half a minute), and the leader's closes the store. Else a
                // leader says its worker is `gone`, and a follower leaves.
                if (signedOut) post({ t: 'ended', k, code: 4401 });
                else if (leading && worker) post({ t: 'gone', k, w: workerId });
                else if (joined) post({ t: 'leave', tab: id, k });
            }
            stopped = true;
            // The session ended: the worker lets a write out settle (its 401 kept), then is ended. Every other stop ends
            // it at once.
            if (signedOut) closeWorker();
            else stopWorker();
            answerAll();
            letGo?.();
            tabGo?.();
            channel.close();
        },
        keep: (keep) => {
            if (fellBack || stopped) return;
            if (joined) post({ t: 'keep', tab: id, k, keep });
            // The latest of each list or document waits for the worker; an older one is no use to it.
            else unsent.set('doc' in keep ? `doc:${keep.doc}` : 'view' in keep ? `view:${keep.view}:${keep.id}` : `list:${keep.list}:${keep.fresh}`, keep);
        },
        read: (what, ms = READ_MS) => {
            if (fellBack || stopped) return Promise.resolve(null);
            const n = ++readId;
            readsWhat.set(n, what);
            return new Promise<string | null>((resolve) => {
                const timer = setTimeout(() => {
                    reads.delete(n);
                    unread.delete(n);
                    resolve(null);
                }, ms);
                reads.set(n, (data) => {
                    clearTimeout(timer);
                    resolve(data);
                });
                if (joined) post({ t: 'read', tab: id, k, id: n, what });
                else unread.add(n);
            });
        },
        write: (write) => {
            // No worker here: the page sends it, with the key it made.
            if (fellBack || stopped) return Promise.resolve({ ok: false });
            const n = ++writeId;
            return new Promise<QueuedAnswer>((resolve) => {
                // No answer in time (a worker of another build ignores it, or it went): sent by the page with the same
                // key, so a worker that kept it after all sends it again in the same session and the server answers
                // that one try.
                // Before this tab joined (its worker boots after the first paint): it goes once it has, unless the
                // page sent it itself meanwhile.
                const go = () => post({ t: 'write', tab: id, k, id: n, write });
                const timer = setTimeout(() => {
                    writes.delete(n);
                    unjoined.delete(go);
                    resolve({ ok: false });
                }, QUEUE_MS);
                writes.set(n, (answer) => {
                    clearTimeout(timer);
                    unjoined.delete(go);
                    resolve(answer);
                });
                if (joined) go();
                else unjoined.add(go);
            });
        },
        act: (seq, act) => {
            if (!fellBack && !stopped) post({ t: 'outbox', tab: id, k, seq, act });
        },
        joined: () => joined && !fellBack && !stopped,
        alive: () => !fellBack && !stopped,
        hold: (release = false) => {
            if (fellBack || stopped) return Promise.resolve(true);
            const ask = () => post({ t: 'hold', tab: id, k, ...(release ? { release: true } : {}) });
            // Not joined (a worker boots, as after another switch): it has sent nothing for this tab to wait for, and
            // gets the hold as it joins, before its first `/me` can let anything go.
            if (!joined) {
                unjoined.add(ask);
                return Promise.resolve(true);
            }
            ask();
            if (release) return Promise.resolve(true);
            return new Promise<boolean>((resolve) => {
                const done = (clear: boolean) => {
                    clearTimeout(timer);
                    holds.delete(done);
                    resolve(clear);
                };
                const timer = setTimeout(() => done(false), 4000);
                holds.add(done);
            });
        },
    };
}
