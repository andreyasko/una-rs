/**
 * The realtime socket's comings and goings, `GET /api/v1/realtime` (docs/sync-design.md, section 2), for whoever
 * keeps it: the page's own (realtime.ts) or the sync worker's (sync/worker.ts), which keeps one for every tab. It
 * imports nothing of the app, so the worker can carry it.
 *
 * Closed, it opens again after a wait that doubles from one second to thirty, with jitter, and starts over once a
 * connection lived ten seconds:
 *
 * - 4401: the session ended; 4403: the session acts as another profile now. `ended` says which, and the socket
 *   stays closed until `connect()`: what comes next is the keeper's.
 * - 4400: the server doesn't speak this protocol. Stay closed.
 * - 1013: this profile has as many sockets as it may. Wait the longest.
 * - anything else (1006 for a server that is down, 1012 for one stopping): the doubling wait. `now()` (the browser
 *   went online, the tab came back) opens it at once, or asks an open one for a round (`{"type": "sync"}`).
 *
 * A keeper with `admit` is asked before each opening: false keeps the socket closed (the keeper saw why), and a
 * failure to answer counts as a failed opening.
 */
import type { Status } from '../sync/protocol';

export const MIN_WAIT = 1000;
export const MAX_WAIT = 30_000;
const STABLE = 10_000;

export type Keeper = {
    url: string;
    /** Whether to open it now. */
    admit?: () => Promise<boolean>;
    /** The `hello` the socket says as it opens, as text. */
    hello: () => string;
    /** It opened and said hello: how to send on it, until `closed`. */
    opened: (send: (message: unknown) => void) => void;
    closed: () => void;
    frame: (text: string) => void;
    status: (status: Status) => void;
    /** It closed with 4401 or 4403. */
    ended: (code: number) => void;
};

export type Socket = {
    connect: () => void;
    /** Opens it after `ms`, give or take a quarter. */
    later: (ms: number) => void;
    now: () => void;
    stop: () => void;
};

export function keepSocket(keeper: Keeper): Socket {
    let socket: WebSocket | null = null;
    let attempt = 0;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let openedAt = 0;
    let stopped = false;
    let admitting = false;

    const failed = () => later(Math.min(MAX_WAIT, MIN_WAIT * 2 ** attempt++));

    async function connect() {
        clearTimeout(timer);
        if (stopped || socket || admitting) return;
        keeper.status('connecting');
        if (keeper.admit) {
            admitting = true;
            let admitted: boolean | null;
            try {
                admitted = await keeper.admit();
            } catch {
                admitted = null;
            }
            admitting = false;
            if (stopped || socket || admitted === false) return;
            if (admitted === null) return failed();
        }
        const ws = new WebSocket(keeper.url);
        socket = ws;
        const send = (message: unknown) => void (ws.readyState === WebSocket.OPEN && ws.send(JSON.stringify(message)));
        ws.onopen = () => {
            openedAt = Date.now();
            ws.send(keeper.hello());
            keeper.opened(send);
        };
        ws.onmessage = (m) => keeper.frame(String(m.data));
        ws.onclose = (e) => {
            socket = null;
            keeper.closed();
            if (stopped) return;
            if (openedAt && Date.now() - openedAt > STABLE) attempt = 0;
            openedAt = 0;
            if (e.code === 4400) {
                keeper.status('off');
                return;
            }
            if (e.code === 4401 || e.code === 4403) {
                keeper.status('waiting');
                keeper.ended(e.code);
                return;
            }
            if (e.code === 1013) later(MAX_WAIT);
            else failed();
        };
    }

    function later(ms: number) {
        keeper.status('waiting');
        clearTimeout(timer);
        // Jitter, so a server that restarts isn't met by every client at once.
        timer = setTimeout(() => void connect(), ms * (0.75 + Math.random() * 0.5));
    }

    return {
        connect: () => void connect(),
        later,
        now: () => {
            if (socket?.readyState === WebSocket.OPEN) socket.send(JSON.stringify({ type: 'sync' }));
            else if (!socket) void connect();
        },
        stop: () => {
            stopped = true;
            clearTimeout(timer);
            socket?.close(1000);
            socket = null;
        },
    };
}
