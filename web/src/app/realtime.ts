/**
 * The realtime socket, `GET /api/v1/realtime` (docs/sync-design.md, section 2). It opens once a session acts as a
 * profile, says `hello` with what the pages hold, and passes on `badges` and each frame. The browser sends the
 * session cookie with the handshake; una-rs checks its `Origin`.
 *
 * One socket serves every tab of the browser where it can (docs/web-offline.md, "The worker"): the sync worker
 * keeps it, in the tab that leads, with the Rust core's store on OPFS, and every tab reads its frames and tells it
 * what it holds (shared.ts). Where the worker can't run (no Web Locks or OPFS, the worker didn't load or open its
 * store), each tab keeps a socket of its own, as before; nothing below changes with which.
 *
 * Closed, the socket opens again after a wait that doubles from one second to thirty (socket.ts). 4401 (the
 * session ended) asks who is signed in, and opens again only if someone still is; 4403 (the session acts as
 * another profile now) opens again at once with no cursor, or, through the worker, asks who the session is and
 * starts a worker for them. Going online or coming back to the tab opens it now, or asks an open one for a round.
 *
 * The frame loads this module once someone is signed in, so a guest's first load doesn't carry it and a guest never
 * starts the worker; what it learns is in `live.ts`, which pages read.
 *
 * What a module keeps in step with comes from here, one way for all of them (docs/sync-design.md, sections 2 and 4):
 *
 * - `hold(entity)` says a page shows an entity (an `activity`) at a version, and returns how to let go. Held by two
 *   (a feed's card and a comment thread), it is released when both have. Holds made in the same moment go out as
 *   one message, and everything held is said again in every `hello` (or join), so a socket that opens again catches
 *   up.
 * - `keepList(name, head)` says a list is shown (`home`) and how to read its newest entry: the server answers what
 *   arrived above it.
 * - `onChange(listener)` hears each change to a held entity, as it is now or `gone`.
 * - `onFrame(listener)` hears every frame whole, after the badges were taken and the held entities' listeners heard
 *   their changes: a `sync` frame's `lists` and `reset`, changes to what nobody holds (notifications), and hints
 *   such as `notifications_read`. The first `sync` frame after a `hello` has `protocol`; a tab that joins the
 *   worker's socket while it is open gets one too, so it reads again what it read before.
 *
 * This module keeps only the badges and what is held; the cursor is the socket's.
 *
 * Where the worker runs, it also keeps what pages read for a page opened offline (docs/web-offline.md, "What the
 * store keeps"): `storeList` and `storeDoc` hand it a list's page or a document, and the stream's start hands it
 * who is signed in, the navigation, the branding and the catalog. The same start notes who it is for this session
 * (app/local.ts's pointer) and registers the service worker after the first paint; a session that ends drops both.
 */
import { csrf, PREFIX, type Me } from './api';
import { patiently } from './boot';
import { catalog, languages } from './i18n';
import { badges, setBadges, setStatus } from './live';
import { desktop, registerServiceWorker, sessionGone, writePointer } from './local';
import * as outbox from './outbox';
import { navigation, reloadNavigation } from './navigation';
import { freshMe, loadMe, me, standingOf } from './session';
import { afterPaint, capable, joinShared, type Shared } from './shared';
import { branding, loadBranding } from './site';
import { keepSocket, MIN_WAIT, type Socket } from './socket';
import type { Keep, KeptList, ViewType, Who } from '../sync/protocol';

/** Whether the worker can run here (shared.ts), for a page that would be drawn from its store (app/offline.tsx). */
export { capable };

type Options = {
    /** Whom it streams for: a new profile starts a new cursor, and a new account another store. */
    who: Who;
    /** The session ended (4401, or 4403 through the worker): resolves whether someone is still signed in. */
    sessionEnded: () => Promise<boolean>;
    /** The page was drawn from the store (app/offline.ts): the worker starts at once and says the stored cursor. */
    fromStore?: boolean;
};

let current: { stop: (signedOut?: boolean) => void; key: string; shared: () => Shared | null; now: () => void } | null = null;

let layered = false;
/**
 * The desktop layer (desktop/boot.tsx, docs/desktop.md): the detail pane in a wide window, and the desktop app's
 * windows, menus and keys. A chunk of its own, after the first paint, where it does something: in the app, or in a
 * window wide enough for the pane (or once one grows that wide).
 */
function desktopLayer() {
    if (layered || typeof matchMedia !== 'function') return;
    layered = true;
    const load = () => afterPaint(() => void import('../desktop/boot').then((m) => m.start(), () => {}));
    const wide = matchMedia('(min-width: 1360px)'); // desktop/pane.tsx's WIDE
    if (desktop() || wide.matches) return load();
    const grew = () => {
        if (!wide.matches) return;
        wide.removeEventListener('change', grew);
        load();
    };
    wide.addEventListener('change', grew);
}

/**
 * A page the browser keeps to come back to (the back-forward cache) streams nothing meanwhile: kept with the worker
 * running, its socket would stay open and its tab the leader, with no page to show what came. Shown again, it asks
 * who is signed in first (someone else may be, since), and streams for them: only a page that just loaded knows.
 */
let kept = false;
addEventListener('pagehide', (e) => {
    if (!e.persisted || !current) return;
    kept = true;
    current.stop();
});
addEventListener('pageshow', (e) => {
    if (!e.persisted || !kept) return;
    kept = false;
    void loadMe().then(
        (m) => follow(m?.active_profile_id ?? null),
        () => follow(me()?.active_profile_id ?? null),
    );
});

/** An entity a page shows: its type (`activity`), its id and the `version` it came with. */
export type Held = { type: string; id: string; version: string };
/** An entity as it is now, or `gone` when the viewer may no longer see it. */
export type Change = { type: string; id: string; version?: string | null; data?: unknown; gone?: boolean };
/** What one round of the change stream answered (`POST /sync`'s shape). */
export type SyncData = {
    cursor?: string;
    badges?: Record<string, number>;
    more?: boolean;
    reset?: boolean;
    changes?: Change[];
    lists?: Record<string, { entries: Change[]; gap: boolean }>;
};
/** A frame as the socket read it: `sync` (with `protocol` and `rights` on the first after a `hello`, and `rights` again once it is another) or a hint. */
export type Frame = { type?: string; protocol?: number; rights?: string; data?: SyncData & { [key: string]: unknown } };

type Holding = Held & { holders: number };
const held = new Map<string, Holding>();
const lists = new Map<string, () => string | null>();
const watchers = new Set<(change: Change) => void>();
const listeners = new Set<(frame: Frame) => void>();
/** Tells the socket what the pages took and let go, once it can (it said `hello`, or the tab joined the worker). */
let teller: ((release: Held[], hold: Held[], heads?: Record<string, string>) => void) | null = null;

const bare = ({ type, id, version }: Held): Held => ({ type, id, version });
const holds = () => [...held.values()].map(bare);
function heads(): Record<string, string> {
    const now: Record<string, string> = {};
    for (const [name, head] of lists) {
        const at = head();
        if (at !== null) now[name] = at;
    }
    return now;
}

/** What waits to be said: one `hold` and one `release` for everything a page brought or dropped, not one for each. */
const toHold = new Map<string, Held>();
const toRelease = new Map<string, Held>();
let headsMoved = false;
let telling: ReturnType<typeof setTimeout> | undefined;
const soon = () => (telling ??= setTimeout(tell, 50));
/** While nothing can be told, nothing is: the next `hello` or join says it all. */
function tell() {
    telling = undefined;
    const release = [...toRelease.values()];
    const hold = [...toHold.values()];
    const moved = headsMoved ? heads() : undefined;
    toRelease.clear();
    toHold.clear();
    headsMoved = false;
    if (release.length || hold.length || moved) teller?.(release, hold, moved);
}
/** Everything held and shown, said whole (a `hello`, a join): what waited to be told is in it. */
function whole() {
    clearTimeout(telling);
    telling = undefined;
    toHold.clear();
    toRelease.clear();
    headsMoved = false;
    return { holds: holds(), heads: heads() };
}

/**
 * Holds an entity until the returned function is called; held twice, it is released when both have. Held again
 * at another version (the API answered it anew), the server is told that one.
 */
export function hold(entity: Held): () => void {
    const key = `${entity.type}:${entity.id}`;
    let mine = held.get(key);
    if (mine) {
        mine.holders++;
        if (mine.version !== entity.version) {
            mine.version = entity.version;
            toHold.set(key, bare(entity));
            soon();
        }
    } else {
        mine = { ...bare(entity), holders: 1 };
        held.set(key, mine);
        // Let go and taken again in one moment at the same version: the server still has it.
        const dropped = toRelease.get(key);
        toRelease.delete(key);
        if (dropped?.version !== entity.version) toHold.set(key, bare(entity));
        soon();
    }
    const record = mine;
    let released = false;
    return () => {
        // One the stream took away (`gone`) is no longer held, and whoever holds it next isn't this holder.
        if (released || held.get(key) !== record) return;
        released = true;
        if (--record.holders > 0) return;
        held.delete(key);
        if (!toHold.delete(key)) toRelease.set(key, bare(record));
        soon();
    };
}

/**
 * A list the caller shows (`home`): `head` answers its newest entry, or null while it shows none, read at every
 * `hello` and when `moved()` says it changed otherwise than by the stream (a feed opened, or started over).
 */
export function keepList(name: string, head: () => string | null): { moved: () => void } {
    lists.set(name, head);
    return {
        moved: () => {
            headsMoved = true;
            soon();
        },
    };
}

/** Hears every change to a held entity; returns how to stop. */
export function onChange(watcher: (change: Change) => void): () => void {
    watchers.add(watcher);
    return () => void watchers.delete(watcher);
}

/** Hears every frame the server sends, after the badges were taken; returns how to stop. */
export function onFrame(listener: (frame: Frame) => void): () => void {
    listeners.add(listener);
    return () => void listeners.delete(listener);
}

/** A listener's failure is its own: the socket goes on, and so do the others. */
function each<T>(all: Set<(value: T) => void>, value: T) {
    for (const one of [...all]) {
        try {
            one(value);
        } catch {
            // Nothing to do for it here.
        }
    }
}

function changed(changes: Change[]) {
    for (const change of changes) {
        const key = `${change.type}:${change.id}`;
        const mine = held.get(key);
        if (!mine) continue;
        if (change.gone) {
            held.delete(key);
            toHold.delete(key);
        } else if (change.version) mine.version = change.version;
        each(watchers, change);
    }
}

/**
 * Every open page hears `config.changed` at once, and each asks three things for it: they ask at a moment of their
 * own within this time, once for all that was changed before it.
 */
const RECONFIGURE_MS = 2000;
let reconfiguring = 0;
/** Not at once: the hint can come before the server has read again what was saved. */
const RECONFIGURE_AFTER_MS = 250;
const reconfigureSoon = () => void (reconfiguring ||= window.setTimeout(reconfigure, RECONFIGURE_AFTER_MS + Math.random() * RECONFIGURE_MS));
/** A `config.changed` came since the last reload, not only a stream that opened again, whose `hello` asks for what is held. */
let hinted = false;
/** The page's socket has said hello before. */
let opened = false;

function keepMe() {
    const m = me();
    if (m) current?.shared()?.keep({ doc: 'me', json: JSON.stringify({ ...m, csrf_token: undefined }) });
}

/** Reloads branding and navigation live, and what the account may do, which a feature switch changes. */
function reconfigure() {
    reconfiguring = 0;
    const ask = hinted;
    hinted = false;
    if (me())
        void patiently((signal) => loadMe(signal))
            .then(() => {
                keepMe();
                // What the page holds may have been answered while less was allowed, whether or not `/me` was: asked
                // again, for what they may do now.
                if (ask) current?.now();
            })
            .catch(() => {});
    void loadBranding()
        .then(() => {
            const b = branding();
            if (b) current?.shared()?.keep({ doc: 'branding', json: JSON.stringify(b) });
        })
        .catch(() => {});
    void reloadNavigation()
        .then(() => {
            const n = navigation();
            if (n) current?.shared()?.keep({ doc: 'navigation', json: JSON.stringify(n) });
        })
        .catch(() => {});
}

/** Whether `frame` says something was published (a revision, a type, an app pack), not only that a setting was saved. */
export const publishes = (frame: Frame): boolean => frame.type === 'config.changed' && Object.keys(frame.data ?? {}).length > 0;

/** A frame as the socket sent it, the page's own or the worker's: badges, held entities' changes, then the listeners. */
function deliver(text: string): Frame | null {
    let frame: Frame;
    try {
        frame = JSON.parse(text);
    } catch {
        return null;
    }
    if (frame.type === 'sync' && frame.data) {
        setStatus('live');
        if (frame.data.badges) setBadges({ ...badges(), ...frame.data.badges });
        if (frame.data.changes?.length) changed(frame.data.changes);
        // The socket opened again while the standing limits the account: a `me` frame sent meanwhile was missed.
        if (frame.protocol && standingOf(me())) void loadMe().catch(() => {});
        // And so was a `config.changed`, whoever it is.
        if (frame.protocol && opened) reconfigureSoon();
        if (frame.protocol) opened = true;
        // What the account may do changed and nothing else said so: after the page asked `/me` and before this socket
        // could tell, or with no `config.changed`.
        const held = me();
        if (held && frame.rights !== undefined && held.rights !== frame.rights) {
            hinted = true;
            reconfigureSoon();
        }
    }
    // What the account may do changed (docs/web-frame.md, "Standing"): the frame's notice follows it, and so does
    // what the store keeps for a page opened offline.
    if (frame.type === 'me' && frame.data) {
        freshMe(frame.data as unknown as Me);
        keepMe();
    }
    // Hot Mode: a site configuration revision published or rolled back, or settings, a module or a role's grants saved
    // outside one.
    if (frame.type === 'config.changed') {
        hinted = true;
        reconfigureSoon();
    }
    each(listeners, frame);
    return frame;
}

/** Says, once a page, when the first `sync` frame came (`una-realtime-live`): what the browser check measures. */
let heard = false;
function first(frame: Frame | null) {
    if (heard || frame?.type !== 'sync') return;
    heard = true;
    try {
        performance.mark('una-realtime-live');
    } catch {
        // Only measured.
    }
}

/** Hears whom each stream starts for (`account/profile`): what a module kept for another isn't theirs (app/views.ts). */
const whoListeners = new Set<(key: string) => void>();
export function onWho(listener: (key: string) => void): () => void {
    whoListeners.add(listener);
    return () => void whoListeners.delete(listener);
}

/** Opens the stream for `options.who`, closing any other first: through the worker where it can run, else the page's own socket. */
export function startRealtime(options: Options): (signedOut?: boolean) => void {
    current?.stop();
    const { who } = options;
    const before = [...early.values()];
    early.clear();
    opened = false;
    each(whoListeners, `${who.account}/${who.profile}`);
    const url = `${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}${PREFIX}/realtime`;
    let stopped = false;
    let own: Socket | null = null;
    /** The tab's link to the worker, kept until it stops (a tab without a worker still answers others that join it). */
    let shared: Shared | null = null;
    let viaWorker = false;

    /** The page's own socket, for this tab alone. */
    function ownSocket() {
        viaWorker = false;
        teller = null;
        let cursor: string | null = null;
        const socket = keepSocket({
            url,
            hello: () => JSON.stringify({ type: 'hello', protocol: 1, cursor, ...whole() }),
            opened: (send) => {
                teller = (release, hold, moved) => {
                    if (release.length) send({ type: 'release', holds: release });
                    if (hold.length || moved) send({ type: 'hold', holds: hold, ...(moved ? { heads: moved } : {}) });
                };
            },
            closed: () => (teller = null),
            frame: (text) => {
                const frame = deliver(text);
                first(frame);
                if (frame?.type === 'sync' && frame.data?.cursor) cursor = frame.data.cursor;
            },
            status: setStatus,
            ended: (code) => {
                if (code === 4403) {
                    // Another profile's cursor is no use to this one.
                    cursor = null;
                    socket.connect();
                } else void options.sessionEnded().then((still) => (still ? socket.later(MIN_WAIT) : stop()));
            },
        });
        own = socket;
        socket.connect();
    }

    const now = () => (viaWorker ? shared?.now() : own?.now());
    const visible = () => {
        if (document.visibilityState === 'visible') now();
    };
    window.addEventListener('online', now);
    document.addEventListener('visibilitychange', visible);

    function stop(signedOut = false) {
        if (stopped) return;
        stopped = true;
        window.removeEventListener('online', now);
        document.removeEventListener('visibilitychange', visible);
        own?.stop();
        shared?.stop(signedOut);
        own = shared = null;
        outbox.setLink(null);
        teller = null;
        setStatus('off');
        setBadges({});
        if (current === handle) current = null;
    }
    const handle = { stop, key: `${who.account}/${who.profile}`, shared: () => (viaWorker ? shared : null), now: () => void now() };
    current = handle;
    desktopLayer();

    if (capable()) {
        setStatus('connecting');
        const joined = joinShared({
            who,
            url,
            me: `${PREFIX}/me`,
            sync: `${PREFIX}/sync`,
            api: PREFIX,
            writes: outbox.fromWorkerMessage,
            csrf: csrf(),
            fromStore: options.fromStore,
            joining: whole,
            frame: (text) => first(deliver(text)),
            status: setStatus,
            ended: () =>
                void options.sessionEnded().then(
                    (still) => {
                        if (stopped) return;
                        if (!still) return stop();
                        // Still the same: the worker closed its store for nothing, and starts again. Someone else: the
                        // frame follows them, which starts the stream for them.
                        const m = me();
                        if (m?.account.id === who.account && m.active_profile_id === who.profile) joined.revive();
                        else follow(m?.active_profile_id ?? null);
                    },
                    () => joined.revive(),
                ),
            fallback: () => {
                outbox.setLink(null);
                if (!stopped) ownSocket();
            },
            doubt: () => void loadMe().catch(() => {}),
        });
        shared = joined;
        viaWorker = true;
        teller = joined.tell;
        outbox.setLink(joined);
        if (!options.fromStore) {
            keepDocs(joined);
            for (const { profile, keep } of before) if (profile === who.profile) joined.keep(keep);
            void writePointer(who);
        }
        afterPaint(() => !stopped && registerServiceWorker());
    } else ownSocket();
    return stop;
}

/**
 * What a page opened offline needs before anything else, as this one has it: who is signed in (without the CSRF
 * token, which is the cookie's), the navigation, the branding, the site's languages and the catalog of their
 * language. Kept once a stream starts: a profile switch starts another, whose store is wiped for it.
 */
function keepDocs(joined: Shared) {
    const m = me();
    const docs: Record<string, unknown> = {
        me: m ? { ...m, csrf_token: undefined } : null,
        navigation: navigation(),
        branding: branding(),
        languages: languages(),
        catalog: catalog(),
    };
    for (const [doc, value] of Object.entries(docs)) if (value) joined.keep({ doc, json: JSON.stringify(value) });
}

/** A page drawn from the store whose session answered again: what it has now is kept, and noted as this session's. */
export function keepNow() {
    // The stream, which waited for the network, opens now rather than at its next try.
    current?.now();
    const shared = current?.shared();
    const m = me();
    if (!shared || !m?.active_profile_id) return;
    keepDocs(shared);
    void writePointer({ account: m.account.id, profile: m.active_profile_id });
}

/** An entity as the store keeps it: its type, id, version and what the API answered. */
export type Kept = { type: string; id: string; version: string; data: unknown };

/**
 * What a page handed the store before any stream started (one drawn in the boot's own task, before the first paint
 * starts the stream), the newest of each with the profile it was drawn for: the stream started for that profile,
 * not from the store, keeps it, so a page's lists reach the store once its tab has joined (docs/web-offline.md).
 */
const early = new Map<string, { profile: string | null | undefined; keep: Keep }>();

function toStore(key: string, keep: Keep) {
    if (current) current.shared()?.keep(keep);
    else early.set(key, { profile: me()?.active_profile_id, keep });
}

/** Hands the store a list's page the API answered: its first (`fresh`), which starts it over, or an older one. */
export function storeList(list: KeptList, entities: Kept[], fresh: boolean) {
    toStore(`list:${list}`, { list, entities, fresh });
}

/** Hands the store a document whole (`page:/`, the home's layout page as the API answered it). */
export function storeDoc(doc: string, value: unknown) {
    toStore(`doc:${doc}`, { doc, json: JSON.stringify(value) });
}

/** Whether this tab streams through the worker, whose store keeps views (app/views.ts). */
export const viaWorker = (): boolean => !!current?.shared();

/** Hands the store a view a page read (app/views.ts), at the version its answer carried, or `''`. */
export function storeView(view: ViewType, id: string, version: string, value: unknown) {
    const shared = current?.shared();
    if (!shared) return;
    let json: string;
    try {
        json = JSON.stringify(value);
    } catch {
        return;
    }
    shared.keep({ view, id, version, json });
}

/** A view the store kept, as `{"version", "data"}` JSON text; null without a worker, when not kept, or after `ms`. */
export function readStored(view: ViewType, id: string, ms: number): Promise<string | null> {
    return current?.shared()?.read({ view, id }, ms) ?? Promise.resolve(null);
}


/** What the store kept, for a page opened offline, as JSON text; null without a worker, or when it can't say. */
export function readKit(): Promise<string | null> {
    return current?.shared()?.read('kit') ?? Promise.resolve(null);
}

/** Ends the stream; `signedOut` tells the browser's other tabs to ask who is signed in. */
export function stopRealtime(signedOut = false) {
    current?.stop(signedOut);
}

/** What the frame calls as the profile the session acts as changes: the stream for it, or none. */
export function follow(profile: string | null) {
    const m = me();
    if (!profile) {
        stopRealtime(true);
        // Nobody is signed in now: nothing is drawn offline, and a guest's pages have no service worker.
        void sessionGone();
    } else if (m?.active_profile_id === profile) {
        const who = { account: m.account.id, profile };
        // Already streaming for them: the frame and the stream's own `ended` may both ask.
        if (current?.key === `${who.account}/${who.profile}`) return;
        startRealtime({ who, sessionEnded: async () => !!(await loadMe().catch(() => null)) });
    }
}
