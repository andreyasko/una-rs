/**
 * una-rs's push channel (`GET /api/v1/realtime`, a WebSocket): hints for the
 * signed-in profile, such as `notification` with the unread count, and the
 * change stream once the app says `hello` (`live.ts`). One connection per
 * app, opened while someone listens and reconnecting with backoff. Each time
 * it opens, listeners get `{ type: 'open' }`, so they can say hello again,
 * and each time it closes `{ type: 'close', data: { code } }`. The server
 * sends neither type: both are made here.
 *
 * The server's close codes decide what happens next: 4400 (this build's
 * frames are too old) stops the reconnecting, 4403 (the session acts as
 * another profile) reconnects at once, and 4401 (the session ended) slows it
 * to once in half a minute or more: whoever listens asks who is signed in and
 * unsubscribes if nobody is, which ends it.
 * 1013 (the profile has too many connections) slows it the same way. Any
 * other close, 1012 (the server is stopping) among them, and a refused
 * handshake (503 from a full server) reconnect with the usual backoff.
 */
import { Platform } from 'react-native';
import { UNA_RS_URL } from 'app/config';
import { authHeaders } from './session';

/** `protocol` is on the first `sync` frame after `hello`: the frames' version in use. */
export type RealtimeMessage = { type: string; data: any; protocol?: number };

/** The server's close codes (`RealtimeCloseCode` in docs/realtime.asyncapi.yaml). */
export const CLOSE_UNSUPPORTED_PROTOCOL = 4400;
export const CLOSE_SESSION_ENDED = 4401;
export const CLOSE_PROFILE_CHANGED = 4403;
/** The profile has as many connections on that server as one profile may. */
export const CLOSE_TRY_LATER = 1013;
type Listener = (message: RealtimeMessage) => void;

const listeners = new Set<Listener>();
let socket: WebSocket | null = null;
let retry: ReturnType<typeof setTimeout> | null = null;
let attempts = 0;
/** `attempts` after a 4401: the next tries wait 32 s, then a minute. */
const ENDED_ATTEMPTS = 5;

function url(): string {
    const origin = Platform.OS === 'web' && typeof window !== 'undefined' ? window.location.origin : UNA_RS_URL;
    return origin.replace(/^http/, 'ws') + '/api/v1/realtime';
}

async function open() {
    if (socket || !listeners.size) return;
    const headers = await authHeaders();
    // React Native's WebSocket takes headers (the bearer token); browsers send the session cookie.
    const ws: WebSocket = Platform.OS === 'web'
        ? new WebSocket(url())
        : new (WebSocket as any)(url(), undefined, { headers });
    socket = ws;
    ws.onopen = () => {
        attempts = 0;
        for (const listener of listeners) listener({ type: 'open', data: null });
    };
    ws.onmessage = (event) => {
        let message: RealtimeMessage | null = null;
        try {
            message = JSON.parse(String(event.data));
        } catch {
            message = null;
        }
        if (message?.type) for (const listener of listeners) listener(message);
    };
    ws.onclose = (event) => {
        if (socket === ws) socket = null;
        if (!listeners.size) return;
        const code: number | undefined = event?.code;
        for (const listener of listeners) listener({ type: 'close', data: { code } });
        // Coming back wouldn't help: the same hello would be refused again.
        if (code === CLOSE_UNSUPPORTED_PROTOCOL) return;
        // The session ended, so the handshake is refused until someone signs in again. Stopping
        // for good would leave the app without the stream if nothing here notices the new
        // sign-in (another tab's, say), so it keeps trying, slowly.
        if (code === CLOSE_SESSION_ENDED) attempts = Math.max(attempts, ENDED_ATTEMPTS);
        // The handshake succeeded and reset the backoff, yet the next one would be closed the same
        // way until another of this profile's connections (a tab, a device) goes: slowly too.
        if (code === CLOSE_TRY_LATER) attempts = Math.max(attempts, ENDED_ATTEMPTS);
        // After a switch of profile at once; otherwise 1 s, 2 s, 4 s … up to a minute.
        const delay = code === CLOSE_PROFILE_CHANGED ? 0 : Math.min(60_000, 1000 * 2 ** attempts++);
        retry = setTimeout(() => {
            retry = null;
            void open();
        }, delay);
    };
}

/** Sends a message if the connection is open; returns whether it was sent. */
export function sendRealtime(message: unknown): boolean {
    if (!socket || socket.readyState !== 1) return false;
    socket.send(JSON.stringify(message));
    return true;
}

/** Calls `listener` with every message while subscribed; returns the unsubscribe. */
export function subscribeRealtime(listener: Listener): () => void {
    listeners.add(listener);
    void open();
    return () => {
        listeners.delete(listener);
        if (listeners.size) return;
        if (retry) clearTimeout(retry);
        retry = null;
        socket?.close();
        socket = null;
    };
}
