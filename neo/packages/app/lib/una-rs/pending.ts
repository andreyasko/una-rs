/**
 * Writes that survive a lost connection (una-rs `docs/sync-design.md`,
 * section 3). Every change NEO makes to una-rs goes out with an
 * `Idempotency-Key` and is kept on the device until una-rs answers, so a
 * write sent twice (a retry after a dropped answer, a restart mid-request)
 * still happens once.
 *
 * When una-rs can't be reached the write waits and is sent, in order, when
 * the connection is back: the caller's change stays on screen meanwhile.
 * una-rs refusing it rolls it back. Writes to the same `slot` (one item's
 * reaction) replace each other while they wait, so only the last is sent.
 */
import { useSyncExternalStore } from 'react';
import { base, csrfToken } from './http';
import { authHeaders } from './session';
import * as store from './store';

export type Problem = { code?: string; status?: number; detail?: string; [key: string]: unknown };

export type Write = {
    method: 'POST' | 'PUT' | 'PATCH' | 'DELETE';
    path: string;
    body?: unknown;
    /** Writes to one slot replace each other while waiting (`reaction:<id>`). */
    slot?: string;
    /** What it is, for the waiting list: `post`, `comment`, `reaction` … */
    kind: string;
    /** What the waiting list shows: the post's or comment's text. */
    label?: string;
    /** Where it goes: the item commented on, the group posted to. */
    target?: string;
};

export type Waiting = Write & {
    key: string;
    created: number;
    tries: number;
    sending: boolean;
    /** The caller was told it waits, so a refusal stays listed to say why. */
    queued?: boolean;
    refused?: Problem;
};

export type Result<T> =
    | { status: 'sent'; data: T }
    | { status: 'refused'; error: Problem }
    /** Replaced by a later write to its slot before it was sent. */
    | { status: 'replaced' };

/** What `send` answers: done, or waiting with what it will settle to. */
export type Sent<T> = Result<T> | { status: 'queued'; key: string; settled: Promise<Result<T>> };

/** A write still waiting after this long is dropped: what it changes may have moved on. */
const MAX_AGE_MS = 7 * 24 * 3600_000;
const MAX_TRIES = 50;

let queue: Waiting[] = [];
let loaded: Promise<void> | null = null;
let draining: Promise<void> | null = null;
let timer: ReturnType<typeof setTimeout> | null = null;
let offline = false;
const settle = new Map<string, (result: Result<any>) => void>();
const listeners = new Set<() => void>();
let snapshot: Waiting[] = [];

function changed() {
    snapshot = [...queue];
    for (const listener of listeners) listener();
}

store.onWipe(() => {
    for (const waiting of queue) settle.get(waiting.key)?.({ status: 'refused', error: { code: 'signed_out' } });
    settle.clear();
    queue = [];
    changed();
});

function newKey(): string {
    const random = Array.from({ length: 4 }, () => Math.floor(Math.random() * 0x100000000).toString(36)).join('');
    return `neo-${Date.now().toString(36)}-${random}`;
}

/** Writes left from before a restart, sent before new ones. */
function load(): Promise<void> {
    loaded ??= store.pendingRows<Waiting>().then((rows) => {
        const known = new Set(queue.map((w) => w.key));
        const old = rows.map(([, w]) => ({ ...w, sending: false })).filter((w) => !known.has(w.key));
        queue = [...old, ...queue].sort((a, b) => a.created - b.created);
        changed();
    });
    return loaded;
}

type Answer = { network: true } | { network: false; status: number; body: any; retryAfter: number | null };

async function attempt(waiting: Waiting): Promise<Answer> {
    const headers: Record<string, string> = {
        accept: 'application/json',
        'idempotency-key': waiting.key,
        ...(await authHeaders()),
    };
    if (waiting.body !== undefined) headers['content-type'] = 'application/json';
    const csrf = csrfToken();
    if (csrf) headers['x-csrf-token'] = csrf;
    let response: Response;
    try {
        response = await fetch(base() + waiting.path, {
            method: waiting.method,
            headers,
            body: waiting.body === undefined ? undefined : JSON.stringify(waiting.body),
            credentials: 'include',
            cache: 'no-store',
        });
    } catch {
        return { network: true };
    }
    let body: any = null;
    try {
        body = await response.json();
    } catch {
        body = null;
    }
    const after = Number(response.headers.get('retry-after'));
    return { network: false, status: response.status, body, retryAfter: Number.isFinite(after) && after > 0 ? after : null };
}

/** una-rs didn't decide: try again later. */
function retryable(status: number): boolean {
    return status >= 500 || status === 408 || status === 409 || status === 425 || status === 429;
}

/** Kinds whose refusal stays in the waiting list until dismissed: the text would be lost otherwise. */
const KEEP_REFUSED = new Set(['post', 'comment']);

function finish(waiting: Waiting, result: Result<any>) {
    const code = result.status === 'refused' ? result.error.code : undefined;
    const keep = result.status === 'refused' && waiting.queued && KEEP_REFUSED.has(waiting.kind) && code !== 'discarded' && code !== 'signed_out';
    queue = keep
        ? queue.map((w) => (w.key === waiting.key ? { ...w, sending: false, refused: (result as { error: Problem }).error } : w))
        : queue.filter((w) => w.key !== waiting.key);
    void store.removePending([waiting.key]);
    settle.get(waiting.key)?.(result);
    settle.delete(waiting.key);
    changed();
}

/** Tries `waiting` once. Returns false when una-rs couldn't be reached or asked to wait. */
async function deliver(waiting: Waiting): Promise<boolean> {
    waiting.sending = true;
    changed();
    const answer = await attempt(waiting);
    waiting.sending = false;
    if (!queue.includes(waiting)) return true; // wiped meanwhile
    if (answer.network) {
        offline = true;
        changed();
        return false;
    }
    offline = false;
    if (answer.status < 300) {
        finish(waiting, { status: 'sent', data: answer.body });
        return true;
    }
    if (answer.status === 401) {
        // The session ended: nothing more goes out as this viewer.
        finish(waiting, { status: 'refused', error: answer.body ?? { code: 'unauthorized' } });
        void store.wipe();
        return true;
    }
    if (retryable(answer.status) && waiting.tries < MAX_TRIES) {
        waiting.tries++;
        void store.putPending(waiting.key, { ...waiting, sending: false });
        changed();
        schedule((answer.retryAfter ?? Math.min(60, 2 ** Math.min(waiting.tries, 6))) * 1000);
        return false;
    }
    finish(waiting, { status: 'refused', error: answer.body ?? { status: answer.status } });
    return true;
}

function schedule(ms: number) {
    if (timer) clearTimeout(timer);
    timer = setTimeout(() => {
        timer = null;
        void drain();
    }, ms);
}

/** Sends what's waiting, oldest first; stops at the first that can't go yet. */
export function drain(): Promise<void> {
    draining ??= (async () => {
        try {
            await load();
            const now = Date.now();
            for (const old of queue.filter((w) => now - w.created > MAX_AGE_MS)) {
                finish(old, { status: 'refused', error: { code: 'expired' } });
            }
            // The live queue, so writes made meanwhile go out in this pass too.
            for (;;) {
                const next = queue.find((w) => !w.sending && !w.refused);
                if (!next) return;
                if (!(await deliver(next))) {
                    if (offline) schedule(15_000);
                    return;
                }
            }
        } finally {
            draining = null;
        }
    })();
    return draining;
}

/**
 * Sends a write to una-rs. Answers at once when una-rs answers; when it
 * can't be reached, answers `queued` and settles once the write goes
 * through or is refused, however much later.
 */
export async function send<T>(write: Write): Promise<Sent<T>> {
    await load();
    if (write.slot) {
        for (const earlier of queue.filter((w) => w.slot === write.slot && !w.sending)) {
            finish(earlier, { status: 'replaced' });
        }
    }
    const waiting: Waiting = { ...write, key: newKey(), created: Date.now(), tries: 0, sending: false };
    const settled = new Promise<Result<T>>((resolve) => settle.set(waiting.key, resolve));
    queue = [...queue, waiting];
    changed();
    // Kept before it's sent, so a restart mid-request sends it again with the same key.
    await store.putPending(waiting.key, waiting);
    // One at a time, in the order they were made: writes still waiting go first.
    await drain();
    // A pass that was ending as this one was added didn't take it.
    if (queue.includes(waiting) && !waiting.sending && !offline && !timer) await drain();
    if (!queue.includes(waiting)) return settled;
    waiting.queued = true;
    return { status: 'queued', key: waiting.key, settled };
}

/** What a write came to, waiting for it if it was queued. */
export async function settled<T>(sent: Promise<Sent<T>>): Promise<Result<T>> {
    const answer = await sent;
    return answer.status === 'queued' ? answer.settled : answer;
}

/** Drops a waiting write the viewer gave up on. */
export function discard(key: string) {
    const waiting = queue.find((w) => w.key === key);
    if (!waiting || waiting.sending) return;
    if (waiting.refused) {
        queue = queue.filter((w) => w.key !== key);
        changed();
    } else finish(waiting, { status: 'refused', error: { code: 'discarded' } });
}

/** Whether the last attempt couldn't reach una-rs. */
export function isOffline(): boolean {
    return offline;
}

/** Hears the connection coming back (the socket opening, the device online). */
export function connectionBack() {
    offline = false;
    changed();
    void drain();
}

function subscribe(listener: () => void) {
    listeners.add(listener);
    return () => listeners.delete(listener);
}

/** The writes waiting, for the waiting list under a composer. */
export function useWaiting(): Waiting[] {
    return useSyncExternalStore(subscribe, () => snapshot, () => snapshot);
}

/** Whether una-rs couldn't be reached on the last try, for an offline notice. */
export function useOffline(): boolean {
    return useSyncExternalStore(subscribe, () => offline, () => false);
}
