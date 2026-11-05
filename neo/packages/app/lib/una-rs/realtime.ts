/**
 * una-rs's push channel (`GET /api/v1/realtime`, a WebSocket): hints for the
 * signed-in profile, such as `notification` with the unread count, and the
 * change stream once the app says `hello` (`live.ts`). One connection per
 * app, opened while someone listens and reconnecting with backoff. Each time
 * it opens, listeners get `{ type: 'open' }`, so they can say hello again.
 */
import { Platform } from 'react-native';
import { UNA_RS_URL } from 'app/config';
import { authHeaders } from './session';

export type RealtimeMessage = { type: string; data: any };
type Listener = (message: RealtimeMessage) => void;

const listeners = new Set<Listener>();
let socket: WebSocket | null = null;
let retry: ReturnType<typeof setTimeout> | null = null;
let attempts = 0;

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
    ws.onclose = () => {
        if (socket === ws) socket = null;
        if (!listeners.size) return;
        // 1 s, 2 s, 4 s … up to a minute.
        const delay = Math.min(60_000, 1000 * 2 ** attempts++);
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
