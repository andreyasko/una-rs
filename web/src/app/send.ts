/**
 * Writes to una-rs: `send`, with its Idempotency-Key, CSRF token, retries
 * and the confirmation an admin's write may ask for, as the top of api.ts
 * describes. Its own module so the first load, which only reads, doesn't
 * carry it.
 */
import { confirmation, csrf, PREFIX, Problem, problemOf, STANDING_CODES, standingRefused } from './api';
import * as outbox from './outbox';
import { queueable } from '../sync/writes';

/** A new Idempotency-Key. `randomUUID` needs a secure context; plain http on a LAN address has none. */
export function newKey(): string {
    if (typeof crypto.randomUUID === 'function') return crypto.randomUUID();
    return Array.from(crypto.getRandomValues(new Uint8Array(16)), (b) => b.toString(16).padStart(2, '0')).join('');
}

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

/**
 * Writes sent with no Idempotency-Key, and so never sent again by themselves: `/auth/…` and the routes marked
 * `x-una-secret` (see the top of this file; scripts/studio-permissions.mjs checks the list against openapi.json).
 */
export const UNKEYED = /^\/(auth\/|me\/((confirm|password|email|delete)$|2fa\/)|admin\/agents\/(providers(\/[^/]+)?|[^/]+\/webhook-key)$|groups\/[^/]+\/invite-links$|workspaces\/(invitations\/(accept|check)|[^/]+\/invitations)$)/;

/** The confirmation being asked for: writes refused meanwhile wait for its answer. */
let confirming: Promise<boolean> | null = null;

/**
 * Asks the person to confirm it's them before a write that would spend what the confirmation asks too (turning
 * two-factor off with its code, on an account the dialog confirms with that same code). Shares the dialog a
 * write's refusal opens; settles whether it was done.
 */
export function askConfirmation(opener: HTMLElement | null = document.activeElement instanceof HTMLElement ? document.activeElement : null): Promise<boolean> {
    const ask = confirmation();
    if (!ask) return Promise.resolve(false);
    confirming ??= ask(opener).finally(() => (confirming = null));
    return confirming;
}

/**
 * A write. A keyed one is sent again with the same key when nothing
 * answered, or the server said to come back (409 in progress, 503 with
 * Retry-After), at most twice. `key` is the caller's when the intent
 * outlives one call (a message's Try again sends it with the key it was
 * written with); otherwise one is made here.
 */
export async function send<T = void>(method: 'POST' | 'PUT' | 'PATCH' | 'DELETE', path: string, body?: unknown, key?: string): Promise<T> {
    // The browser says it is offline: refused at once, in words that say so (`web.problem.offline`), rather than
    // after its tries. The writes that can wait go through `queue` (below), which keeps them.
    if (navigator.onLine === false) throw new Problem(0, 'offline');
    let confirmed = false;
    // Before the request: by the time it answers, a button that sent it may be busy or gone.
    const opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    // One key for the intent, kept across the confirmation: una-rs doesn't keep the refusal under it.
    const keyed = UNKEYED.test(path) ? null : (key ?? newKey());
    for (;;) {
        try {
            return await attempt<T>(method, path, body, keyed);
        } catch (e) {
            tellStanding(e);
            if (!(e instanceof Problem) || e.code !== 'confirmation_required' || confirmed || !confirmation()) throw e;
            confirming ??= confirmation()!(opener).finally(() => (confirming = null));
            if (!(await confirming)) throw new Problem(e.status, e.code, [], true);
            confirmed = true;
        }
    }
}

async function attempt<T>(method: string, path: string, body: unknown, key: string | null): Promise<T> {
    const headers: Record<string, string> = { accept: 'application/json' };
    const token = csrf();
    if (token) headers['x-csrf-token'] = token;
    const keyed = key !== null;
    if (keyed) headers['idempotency-key'] = key;
    if (body !== undefined) headers['content-type'] = 'application/json';
    const init: RequestInit = { method, credentials: 'same-origin', headers, body: body === undefined ? undefined : JSON.stringify(body) };
    for (let tries = 0; ; tries++) {
        let res: Response | null = null;
        try {
            res = await fetch(PREFIX + path, init);
        } catch {
            if (!keyed || tries >= 2) throw new Problem(0, 'network');
            await sleep(500 * 2 ** tries);
            continue;
        }
        if (res.ok) {
            if (res.status === 204 || res.headers.get('content-length') === '0') return undefined as T;
            const text = await res.text();
            return (text ? JSON.parse(text) : undefined) as T;
        }
        const wait = Number(res.headers.get('retry-after'));
        const problem = await problemOf(res);
        // Every 409 of a keyed write says Retry-After; only one still running is worth waiting for.
        // `provider_unavailable` is a handler's own 503 (a sign-in provider out of reach): the request was read,
        // and a callback's state spent by it, so it isn't sent again here.
        if (Number.isFinite(wait) && wait > 0) problem.retryAfter = wait;
        const later = problem.code === 'idempotency_in_progress' || (res.status === 503 && problem.code !== 'provider_unavailable');
        if (tries < 2 && later && Number.isFinite(wait) && wait > 0 && wait <= 10) {
            await sleep(wait * 1000);
            continue;
        }
        throw problem;
    }
}

// ---------- Writes that may wait: the outbox ----------

/** How a queued write's first try went: accepted with the server's answer, or kept to send later. A refusal throws. */
export type First<T> = { sent: T } | { queued: true };
export type Queued<T> = { key: string; first: Promise<First<T>> };

const lostCode = (code: string) => code === 'network' || code === 'offline' || code === 'internal' || code === 'unavailable';

/** A refusal's problem as the server wrote it, read again from its text: its code and its fields. */
function problemFrom(status: number, text: string): Problem {
    try {
        const body = JSON.parse(text) as { code?: string; errors?: Problem['errors'] };
        return new Problem(status, body.code ?? 'internal', body.errors ?? []);
    } catch {
        return new Problem(status, 'internal');
    }
}

/**
 * Refused for the account's standing: the frame's notice says why and what to do; the caller still says the refusal
 * where the write was made. A write the worker's outbox sent is told here too (`watch`).
 */
function tellStanding(e: unknown) {
    if (e instanceof Problem && STANDING_CODES.includes(e.code)) standingRefused()?.(e.code);
}

/**
 * A write that may be made offline (sync/writes.ts names which): kept in the sync worker's outbox, with the key
 * made here, and sent from there now or once the network and the session allow (docs/web-offline.md, "The
 * outbox"). It resolves once the outbox kept it; `first` says how its first try went: accepted (online, as `send`
 * answers), or kept for later (offline, or nothing answered), when it is drawn where it belongs from the outbox's
 * entries (app/outbox.ts). A refusal of its first try rejects `first` with the problem, as `send` would, and the
 * write stays in the outbox, refused, for the page to dismiss or show.
 *
 * Where no worker runs, or none answers in time, the page sends it itself with the same key (`send`'s retries), and
 * keeps it among the entries while it does; a write that got no answer stays there to try again.
 */
export async function queue<T = void>(method: 'POST' | 'PUT' | 'DELETE', path: string, body?: unknown, options: { key?: string; meta?: unknown } = {}): Promise<Queued<T>> {
    const key = options.key ?? newKey();
    const text = body === undefined ? undefined : JSON.stringify(body);
    const rule = queueable(method, path, text);
    if (!rule) return { key, first: send<T>(method, path, body, key).then((sent) => ({ sent })) };
    const kept = await outbox.worker()?.write({ method, path, body: text, key, meta: options.meta === undefined ? undefined : JSON.stringify(options.meta) });
    if (kept?.ok) return { key, first: watch<T>(key) };
    // No worker: the page sends it, drawn among the entries while it does.
    outbox.addLocal({ key, seq: null, method, path, kind: rule.kind, target: rule.target, body: body ?? null, meta: options.meta ?? null, state: 'sending', status: null, code: null, at: Date.now() });
    return { key, first: direct<T>(key, method, path, body) };
}

function direct<T>(key: string, method: 'POST' | 'PUT' | 'DELETE', path: string, body: unknown): Promise<First<T>> {
    return send<T>(method, path, body, key).then(
        (sent) => {
            outbox.hear({ key, status: 200, text: sent === undefined ? '' : JSON.stringify(sent) });
            outbox.removeLocal(key);
            return { sent };
        },
        (e: unknown) => {
            const code = e instanceof Problem ? e.code : 'internal';
            if (lostCode(code)) {
                outbox.updateLocal(key, { state: 'waiting', status: 0, code });
                return { queued: true } as const;
            }
            outbox.updateLocal(key, { state: 'refused', status: e instanceof Problem ? e.status : 0, code: e instanceof Problem ? (e.errors[0]?.code ?? e.code) : code });
            throw e;
        },
    );
}

outbox.onResendLocal((e) => {
    outbox.updateLocal(e.key, { state: 'sending' });
    void direct(e.key, e.method as 'POST' | 'PUT' | 'DELETE', e.path, e.body ?? undefined).catch(() => {});
});

/** Follows a write the worker kept until its first try says something: accepted, refused, or waiting. */
function watch<T>(key: string): Promise<First<T>> {
    return new Promise<First<T>>((resolve, reject) => {
        let done = false;
        let stop = () => {};
        let dispose = () => {};
        const finish = (run: () => void) => {
            if (done) return;
            done = true;
            stop();
            dispose();
            run();
        };
        const take = (status: number, text: string) => {
            if (status >= 200 && status < 300) finish(() => resolve({ sent: (text ? JSON.parse(text) : undefined) as T }));
            else
                finish(() => {
                    const problem = problemFrom(status, text);
                    tellStanding(problem);
                    reject(problem);
                });
        };
        const look = () => {
            const was = outbox.answered(key);
            if (was) return take(was.status, was.text);
            const e = outbox.current().find((x) => x.key === key);
            if (e && e.state !== 'sending' && e.state !== 'refused') finish(() => resolve({ queued: true }));
        };
        stop = outbox.onAnswer((a) => a.key === key && take(a.status, a.text));
        dispose = outbox.watchEntries(look);
        look();
    });
}
