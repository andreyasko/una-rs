/**
 * Writes to una-rs: `send`, with its Idempotency-Key, CSRF token, retries
 * and the confirmation an admin's write may ask for, as the top of api.ts
 * describes. Its own module so the first load, which only reads, doesn't
 * carry it.
 */
import { confirmation, csrf, PREFIX, Problem, problemOf } from './api';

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
export const UNKEYED = /^\/(auth\/|me\/((confirm|password|email|delete)$|2fa\/)|admin\/agents\/(providers(\/[^/]+)?|[^/]+\/webhook-key)$|groups\/[^/]+\/invite-links$)/;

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
    let confirmed = false;
    // Before the request: by the time it answers, a button that sent it may be busy or gone.
    const opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    // One key for the intent, kept across the confirmation: una-rs doesn't keep the refusal under it.
    const keyed = UNKEYED.test(path) ? null : (key ?? newKey());
    for (;;) {
        try {
            return await attempt<T>(method, path, body, keyed);
        } catch (e) {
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
        const later = problem.code === 'idempotency_in_progress' || (res.status === 503 && problem.code !== 'provider_unavailable');
        if (tries < 2 && later && Number.isFinite(wait) && wait > 0 && wait <= 10) {
            await sleep(wait * 1000);
            continue;
        }
        throw problem;
    }
}
