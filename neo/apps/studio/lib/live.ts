'use client';

/**
 * una-rs topics over its WebSocket (`/api/v1/realtime`, through Studio's
 * own origin like every API call): the dashboard and the queues tell Studio
 * when they change, so screens stay current without a Refresh button.
 * una-rs checks the viewer may see each topic when it's subscribed and
 * every half minute after. One connection, opened while a screen listens,
 * reconnecting with backoff; after a reconnect, listeners get `null`, as
 * something may have changed while it was down.
 */
import { useEffect, useRef } from 'react';

type Listener = (data: unknown) => void;

const listeners = new Map<string, Set<Listener>>();
let socket: WebSocket | null = null;
let retry: ReturnType<typeof setTimeout> | null = null;
let attempts = 0;
let opened = false;

function send(message: unknown) {
    if (socket?.readyState === WebSocket.OPEN) socket.send(JSON.stringify(message));
}

function open() {
    if (socket || !listeners.size || typeof window === 'undefined') return;
    const ws = new WebSocket(window.location.origin.replace(/^http/, 'ws') + '/api/v1/realtime');
    socket = ws;
    ws.onopen = () => {
        attempts = 0;
        send({ type: 'subscribe', topics: [...listeners.keys()] });
        if (opened) for (const set of listeners.values()) for (const listener of set) listener(null);
        opened = true;
    };
    ws.onmessage = (event) => {
        let message: { type?: string; data?: unknown } | null = null;
        try {
            message = JSON.parse(String(event.data));
        } catch {
            message = null;
        }
        if (!message?.type) return;
        for (const listener of listeners.get(message.type) ?? []) listener(message.data ?? null);
    };
    ws.onclose = (event) => {
        if (socket === ws) socket = null;
        if (!listeners.size) return;
        // 4400: this build's frames are too old, so coming back wouldn't help. 4401: the session
        // ended; the next request answers 401 and sign-in takes over, and until a screen stops
        // listening the tries are slow (32 s, then a minute), so a session that is back is found.
        // 4403: the session acts as another profile, so come back at once.
        if (event.code === 4400) return;
        if (event.code === 4401) attempts = Math.max(attempts, 5);
        // 1013: the profile has as many sockets as it may, and the handshake that just succeeded
        // reset the backoff; the next is closed the same way until another tab goes, so slowly too.
        if (event.code === 1013) attempts = Math.max(attempts, 5);
        const delay = event.code === 4403 ? 0 : Math.min(60_000, 1000 * 2 ** attempts++);
        retry = setTimeout(() => {
            retry = null;
            open();
        }, delay);
    };
}

/** Calls `listener` with each message on `topic`; returns the unsubscribe. */
export function subscribeTopic(topic: string, listener: Listener): () => void {
    const fresh = !listeners.has(topic);
    const set = listeners.get(topic) ?? new Set<Listener>();
    set.add(listener);
    listeners.set(topic, set);
    if (fresh) send({ type: 'subscribe', topics: [topic] });
    open();
    return () => {
        set.delete(listener);
        if (set.size) return;
        listeners.delete(topic);
        send({ type: 'unsubscribe', topics: [topic] });
        if (listeners.size) return;
        if (retry) clearTimeout(retry);
        retry = null;
        socket?.close();
        socket = null;
        opened = false;
    };
}

/**
 * Calls `onMessage` while mounted, a moment after messages on `topic`
 * arrive (a burst counts once, with its last message's data).
 */
export function useTopic(topic: string, onMessage: (data: unknown) => void) {
    const handler = useRef(onMessage);
    useEffect(() => {
        handler.current = onMessage;
    });
    useEffect(() => {
        let timer: ReturnType<typeof setTimeout> | null = null;
        let last: unknown = null;
        const stop = subscribeTopic(topic, (data) => {
            last = data;
            if (timer) return;
            timer = setTimeout(() => {
                timer = null;
                handler.current(last);
            }, 250);
        });
        return () => {
            stop();
            if (timer) clearTimeout(timer);
        };
    }, [topic]);
}
