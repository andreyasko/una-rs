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
 */
import { CHANNEL, LEADER_LOCK, tabLock, whoKey, type Status, type ToPage, type ToTabs, type ToWorker, type Who, type Held } from '../sync/protocol';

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

export type Tab = {
    who: Who;
    /** The socket's URL and `GET /me`'s. */
    url: string;
    me: string;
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
};

export type Shared = {
    tell: (release: Held[], hold: Held[], heads?: Record<string, string>) => void;
    now: () => void;
    /** Starts a worker again for the same `who` after it closed for the session; a follower waits for the next leader. */
    revive: () => void;
    /** `signedOut` tells the other tabs the session ended, so they ask who is signed in. */
    stop: (signedOut?: boolean) => void;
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
function afterPaint(run: () => void) {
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
    let doubted = 0;

    // Held while the tab lives: the worker learns it went when this lock comes free.
    void navigator.locks.request(tabLock(id), () => new Promise<void>((r) => (tabGo = r)));

    const wait = () => {
        clearTimeout(waiting);
        waiting = setTimeout(() => !joined && fallBack(), LEADER_WAIT_MS);
    };
    function join() {
        if (stopped || fellBack) return;
        joined = false;
        const { holds, heads } = tab.joining();
        post({ t: 'join', tab: id, k, holds, heads });
        wait();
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
        tab.fallback();
    }

    function startWorker() {
        if (stopped || fellBack || worker) return;
        workerReady = false;
        const script = workerScript();
        if (!script) return fallBack();
        const w = new Worker(script, { type: 'module', name: 'una-sync' });
        worker = w;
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
                mark('una-sync-ready', { info: m.info, times: m.times, resumed: sawLeader });
            } else if (m.t === 'failed') failed(m.error);
            else if (m.t === 'refused') console.error(`sync: Content Security Policy refused ${m.what}`);
        };
        mark('una-sync-start');
        workerId = crypto.randomUUID();
        w.postMessage({ t: 'start', w: workerId, who: tab.who, resume: sawLeader, url: tab.url, me: tab.me });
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
    }

    void navigator.locks
        .request(LEADER_LOCK, () => {
            if (stopped) return;
            leading = true;
            mark('una-sync-leader', { takeover: sawLeader });
            if (!fellBack) {
                post({ t: 'starting', k });
                // Taking over from a leader that went: at once. A first start waits for the first paint, and for the
                // page to be idle.
                if (sawLeader) startWorker();
                else afterPaint(startWorker);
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
            stopWorker();
            letGo?.();
            tabGo?.();
            channel.close();
        },
    };
}
