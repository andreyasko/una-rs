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
 * Held entities (docs/sync-design.md, "Entities the client holds"): a page
 * that shows an activity says so with `hold`, and hears with `onChange` when
 * it looks different to this viewer (a count, a new comment's count, an edit)
 * or is gone. What is held is said again in every `hello`, so a socket that
 * opens again catches up; `release` is the function `hold` returns.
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
/** A held entity as it is now, or `gone` when the viewer may no longer see it. */
export type Change = { type: string; id: string; version?: string | null; data?: unknown; gone?: boolean };

const held = new Map<string, Held & { holders: number }>();
const watchers = new Set<(change: Change) => void>();
/** Sends a frame on the open socket, once it has said `hello`. */
let say: ((frame: unknown) => void) | null = null;
const holds = () => [...held.values()].map(({ type, id, version }) => ({ type, id, version }));

/** Holds an entity until the returned function is called; held twice, it is released when both have. */
export function hold(entity: Held): () => void {
    const key = `${entity.type}:${entity.id}`;
    const now = held.get(key);
    if (now) now.holders++;
    else {
        held.set(key, { ...entity, holders: 1 });
        say?.({ type: 'hold', holds: [entity], heads: {} });
    }
    let released = false;
    return () => {
        const mine = held.get(key);
        if (released || !mine) return;
        released = true;
        if (--mine.holders > 0) return;
        held.delete(key);
        say?.({ type: 'release', holds: [{ type: mine.type, id: mine.id, version: mine.version }] });
    };
}

/** Hears every change to a held entity; returns how to stop. */
export function onChange(watcher: (change: Change) => void): () => void {
    watchers.add(watcher);
    return () => void watchers.delete(watcher);
}

function changed(changes: Change[]) {
    for (const change of changes) {
        const mine = held.get(`${change.type}:${change.id}`);
        if (!mine) continue;
        if (change.gone) held.delete(`${change.type}:${change.id}`);
        else if (change.version) mine.version = change.version;
        for (const watcher of [...watchers]) watcher(change);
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
        ws.onopen = () => {
            openedAt = Date.now();
            ws.send(JSON.stringify({ type: 'hello', protocol: 1, cursor, holds: holds(), heads: {} }));
            say = (frame) => ws.readyState === WebSocket.OPEN && ws.send(JSON.stringify(frame));
        };
        ws.onmessage = (m) => {
            let frame: { type?: string; data?: { cursor?: string; badges?: Record<string, number>; more?: boolean; changes?: Change[] } };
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
        };
        ws.onclose = (e) => {
            socket = null;
            say = null;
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
