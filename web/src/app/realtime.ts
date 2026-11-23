/**
 * The realtime socket, `GET /api/v1/realtime` (docs/sync-design.md,
 * section 2). It opens once a session acts as a profile, says `hello` with
 * the cursor of the last round, and keeps `badges` and the cursor from each
 * `sync` frame. The browser sends the session cookie with the handshake;
 * una-rs checks its `Origin`.
 *
 * Closed, it opens again after a wait that doubles from one second to thirty,
 * with jitter, and starts over once a connection lived ten seconds:
 *
 * - 4401: the session ended. Ask who is signed in; open again only if
 *   someone still is.
 * - 4403: the session acts as another profile now. Open again at once, with
 *   no cursor (the old one is the other profile's).
 * - 4400: the server doesn't speak this protocol. Stay closed.
 * - 1013: this profile has as many sockets as it may. Wait the longest.
 * - anything else (1006 for a server that is down, 1012 for one stopping):
 *   the doubling wait. Going online or coming back to the tab opens it now,
 *   and on a tab that comes back with the socket open asks for a round
 *   (`{"type": "sync"}`).
 *
 * The frame loads this module once someone is signed in, so a guest's first
 * load doesn't carry it; what it learns is in `live.ts`, which pages read.
 *
 * What a module keeps in step with comes from here, one way for all of them
 * (docs/sync-design.md, sections 2 and 4):
 *
 * - `hold(entity)` says a page shows an entity (an `activity`) at a version,
 *   and returns how to let go. Held by two (a feed's card and a comment
 *   thread), it is released when both have. Holds made in the same moment go
 *   out as one message, and everything held is said again in every `hello`,
 *   so a socket that opens again catches up.
 * - `keepList(name, head)` says a list is shown (`home`) and how to read its
 *   newest entry: the server answers what arrived above it.
 * - `onChange(listener)` hears each change to a held entity, as it is now or
 *   `gone`.
 * - `onFrame(listener)` hears every frame whole, after the socket took its
 *   cursor and badges and the held entities' listeners heard their changes:
 *   a `sync` frame's `lists` and `reset`, changes to what nobody holds
 *   (notifications), and hints such as `notifications_read`.
 *
 * The socket itself keeps only the cursor, the badges and what is held.
 */
import { PREFIX } from './api';
import { badges, setBadges, setStatus } from './live';
import { loadMe, me } from './session';

type Options = {
    /** The profile it acts as: a new one starts a new cursor. */
    profile: string;
    /** The session ended (4401): resolves whether someone is still signed in. */
    sessionEnded: () => Promise<boolean>;
};

const MIN_WAIT = 1000;
const MAX_WAIT = 30_000;
const STABLE = 10_000;

let current: { stop: () => void } | null = null;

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
/** A frame as the socket read it: `sync` (with `protocol` on the first after a `hello`) or a hint. */
export type Frame = { type?: string; protocol?: number; data?: SyncData & { [key: string]: unknown } };

type Holding = Held & { holders: number };
const held = new Map<string, Holding>();
const lists = new Map<string, () => string | null>();
const watchers = new Set<(change: Change) => void>();
const listeners = new Set<(frame: Frame) => void>();
/** Sends a message on the open socket, once it has said `hello`. */
let say: ((message: unknown) => void) | null = null;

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
/** While the socket is closed nothing is sent: its next `hello` says it all. */
function tell() {
    telling = undefined;
    if (toRelease.size) say?.({ type: 'release', holds: [...toRelease.values()] });
    if (toHold.size || headsMoved) say?.({ type: 'hold', holds: [...toHold.values()], ...(headsMoved ? { heads: heads() } : {}) });
    toRelease.clear();
    toHold.clear();
    headsMoved = false;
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

/** Hears every frame the server sends, after the socket took its cursor and badges; returns how to stop. */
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

/** Opens the socket for `options.profile`, closing any other first. */
export function startRealtime(options: Options): () => void {
    current?.stop();
    let socket: WebSocket | null = null;
    let cursor: string | null = null;
    let attempt = 0;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let openedAt = 0;
    let stopped = false;

    const url = () => `${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}${PREFIX}/realtime`;

    function connect() {
        clearTimeout(timer);
        if (stopped || socket) return;
        setStatus('connecting');
        const ws = new WebSocket(url());
        socket = ws;
        const send = (message: unknown) => void (ws.readyState === WebSocket.OPEN && ws.send(JSON.stringify(message)));
        ws.onopen = () => {
            openedAt = Date.now();
            // What the pages hold and the lists they show: the answer says what changed in them since.
            clearTimeout(telling);
            telling = undefined;
            toHold.clear();
            toRelease.clear();
            headsMoved = false;
            ws.send(JSON.stringify({ type: 'hello', protocol: 1, cursor, holds: holds(), heads: heads() }));
            say = send;
        };
        ws.onmessage = (m) => {
            let frame: Frame;
            try {
                frame = JSON.parse(String(m.data));
            } catch {
                return;
            }
            if (frame.type === 'sync' && frame.data) {
                setStatus('live');
                if (frame.data.cursor) cursor = frame.data.cursor;
                if (frame.data.badges) setBadges({ ...badges(), ...frame.data.badges });
                if (frame.data.changes?.length) changed(frame.data.changes);
            }
            each(listeners, frame);
        };
        ws.onclose = (e) => {
            socket = null;
            if (say === send) say = null;
            if (stopped) return;
            if (openedAt && Date.now() - openedAt > STABLE) attempt = 0;
            openedAt = 0;
            if (e.code === 4400) {
                setStatus('off');
                return;
            }
            if (e.code === 4401) {
                setStatus('waiting');
                void options.sessionEnded().then((still) => (still ? later(MIN_WAIT) : stop()));
                return;
            }
            if (e.code === 4403) {
                cursor = null;
                connect();
                return;
            }
            later(e.code === 1013 ? MAX_WAIT : Math.min(MAX_WAIT, MIN_WAIT * 2 ** attempt++));
        };
    }

    function later(ms: number) {
        setStatus('waiting');
        clearTimeout(timer);
        // Jitter, so a server that restarts isn't met by every client at once.
        timer = setTimeout(connect, ms * (0.75 + Math.random() * 0.5));
    }

    const now = () => {
        if (socket?.readyState === WebSocket.OPEN) socket.send(JSON.stringify({ type: 'sync' }));
        else if (!socket) connect();
    };
    const visible = () => {
        if (document.visibilityState === 'visible') now();
    };
    window.addEventListener('online', now);
    document.addEventListener('visibilitychange', visible);

    function stop() {
        stopped = true;
        clearTimeout(timer);
        window.removeEventListener('online', now);
        document.removeEventListener('visibilitychange', visible);
        socket?.close(1000);
        socket = null;
        setStatus('off');
        setBadges({});
        if (current === handle) current = null;
    }
    const handle = { stop };
    current = handle;
    connect();
    return stop;
}

export function stopRealtime() {
    current?.stop();
}

/** What the frame calls as the profile the session acts as changes: the socket for it, or none. */
export function follow(profile: string | null) {
    if (!profile) stopRealtime();
    else if (me()?.active_profile_id === profile) startRealtime({ profile, sessionEnded: async () => !!(await loadMe().catch(() => null)) });
}
