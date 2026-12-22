/**
 * What opening an item tells una-rs: that it was viewed (`POST
 * /content/{id}/view`, counted once a day for each viewer) and, for a
 * discussion with something new in it, that it was read (`PUT
 * /discussions/{id}/read`), so it leaves the Unread filter. Sent once the page
 * has been in view a second, never for a page only asked for (ahead.ts) or
 * left at once, and once per visit. Not a write the member made: it is sent
 * quietly, and a refusal or a lost connection says nothing.
 */
import { csrf, PREFIX, type Schemas } from '../app/api';
import { newKey } from '../app/send';

const SEEN_MS = 1000;

/** The visit told last, by its place in the history: a page drawn anew on it isn't another. */
let told = '';

async function quietly(method: 'POST' | 'PUT', path: string, body?: unknown): Promise<void> {
    const headers: Record<string, string> = { accept: 'application/json', 'idempotency-key': newKey() };
    const token = csrf();
    if (token) headers['x-csrf-token'] = token;
    if (body !== undefined) headers['content-type'] = 'application/json';
    try {
        await fetch(PREFIX + path, { method, credentials: 'same-origin', headers, body: body === undefined ? undefined : JSON.stringify(body), keepalive: true });
    } catch {
        // Counted or read on another visit.
    }
}

/** Watches the page of item `id` until it has been seen; `unread` says whether it is a discussion with something new. Returns how to stop. */
export function watchSeen(id: string, unread: () => boolean): () => void {
    const visit = `${(history.state as { i?: number } | null)?.i ?? 0}:${id}`;
    if (told === visit) return () => {};
    let timer: ReturnType<typeof setTimeout> | undefined;
    const seen = () => {
        stop();
        told = visit;
        void quietly('POST', `/content/${encodeURIComponent(id)}/view`);
        if (unread()) void quietly('PUT', `/discussions/${encodeURIComponent(id)}/read`, {});
    };
    const look = () => {
        clearTimeout(timer);
        if (document.visibilityState === 'visible') timer = setTimeout(seen, SEEN_MS);
    };
    const stop = () => {
        clearTimeout(timer);
        document.removeEventListener('visibilitychange', look);
    };
    document.addEventListener('visibilitychange', look);
    look();
    return stop;
}

/** Whether a discussion, as its page answered it, has something the viewer hasn't read. */
export const hasNew = (kind: string, data: unknown): boolean => {
    const viewer = kind === 'discussions.view' ? (data as Schemas['Discussion'] | null)?.viewer : null;
    return !!viewer && (!viewer.seen || viewer.unread_replies > 0);
};
