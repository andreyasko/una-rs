/**
 * The una-rs API on the same origin, typed from its OpenAPI document through
 * the generated client's schema (openapi-typescript), read by path and for
 * types only: the app shares no code with neo/ and a build doesn't need the
 * file.
 *
 * How a browser talks to una-rs (crates/una-identity/src/viewer.rs,
 * crates/una-api/src/layers.rs, crates/una-kernel/src/idempotency.rs):
 *
 * - The session is an HttpOnly cookie (`una_session`), sent because every
 *   request is same-origin. Its CSRF token is readable twice over: in the
 *   `una_csrf` cookie and as `csrf_token` in `GET /me` and the sign-in
 *   answer. Every unsafe request carries it as `X-CSRF-Token`, or a signed-in
 *   one is refused `403 csrf_failed`.
 * - The browser adds `Origin` to unsafe requests; una-rs refuses one that
 *   isn't `http.public_url`, `http.app_url` or a `cors_origins` entry
 *   (`403 origin_not_allowed`). Nothing here sets it.
 * - Every write carries an `Idempotency-Key` made once per intent, so
 *   sending it again after a dropped connection answers as the first time
 *   did. Network failures, `409 idempotency_in_progress` and `503` with
 *   `Retry-After` are sent again with the same key. Two kinds get no key
 *   (`UNKEYED`): `/auth/…`, which una-rs doesn't record, and writes whose
 *   body is a secret (a password, a one-time code), since una-rs keeps a
 *   SHA-256 of a keyed request's body for a day, and a fast hash of a
 *   password is what its slow one is there to prevent. Without a key a
 *   second send isn't safe (a one-time code is spent by the first), so
 *   these are never sent again by themselves: the person presses again.
 * - A write an admin makes may answer `403 confirmation_required`: the
 *   session must confirm it's them (`POST /me/confirm`). The frame installs
 *   `onConfirmationRequired`, which asks (the confirm dialog) and resolves
 *   whether it was done; the write is then sent again with a new key,
 *   because una-rs keeps the 403 under the first one. Writes refused while
 *   the dialog is open wait for the same answer: one dialog, every write
 *   sent again.
 * - `403 csrf_failed` means the session cookie changed under this tab
 *   (another tab signed out and in): `onCsrfFailed` asks `/me` again, so the
 *   page shows who is signed in now. The write isn't sent again: the token
 *   held here is the old session's, which keeps this tab from writing as
 *   someone else.
 * - Problems are RFC 9457 documents with a stable `code`; the app words them
 *   from the catalog (`problems.ts`), never from `title` or `detail`.
 */
import type { components } from '../../../neo/packages/una-rs-client/src/schema';

export type Schemas = components['schemas'];
export type Me = Schemas['Me'];
export type Profile = Schemas['Profile'];
export type Branding = Schemas['Branding'];
export type MessageCatalog = Schemas['MessageCatalog'];
export type SiteLanguages = Schemas['SiteLanguages'];
export type LoginResult = Schemas['LoginResult'];
export type SessionInfo = Schemas['SessionInfo'];
export type FieldError = Schemas['FieldError'];
export type ProblemCode = Schemas['ProblemCode'];
export type ResolvedPage = Schemas['ResolvedPage'];
export type SettingsGroupInfo = Schemas['SettingsGroupInfo'];

export const PREFIX = '/api/v1';

/** What the API refused, by its stable `code`. `network` when nothing answered. */
export class Problem extends Error {
    status: number;
    code: string;
    errors: FieldError[];
    /** Set when the person closed the confirm dialog: nothing to show. */
    dismissed: boolean;
    // Fields written out, not as parameter properties: Node's type stripping runs this file in scripts/test-api.mjs.
    constructor(status: number, code: string, errors: FieldError[] = [], dismissed = false) {
        super(code);
        this.status = status;
        this.code = code;
        this.errors = errors;
        this.dismissed = dismissed;
    }
}

let csrfToken: string | null = null;

/** The session's CSRF token, from `/me` or the sign-in answer; null signs the client out. */
export function setCsrf(token: string | null | undefined) {
    csrfToken = token ?? null;
}

/** Whether the browser holds a session cookie's CSRF twin: no session, no `/me` request. */
export function csrfCookie(): string | null {
    const found = document.cookie.split('; ').find((c) => c.startsWith('una_csrf='));
    const value = found?.slice('una_csrf='.length);
    return value ? decodeURIComponent(value) : null;
}

/** A new Idempotency-Key. `randomUUID` needs a secure context; plain http on a LAN address has none. */
export function newKey(): string {
    if (typeof crypto.randomUUID === 'function') return crypto.randomUUID();
    return Array.from(crypto.getRandomValues(new Uint8Array(16)), (b) => b.toString(16).padStart(2, '0')).join('');
}

/** Asks; `opener` is what had focus when the write was made, where focus goes back after. */
type ConfirmHook = (opener: HTMLElement | null) => Promise<boolean>;
let confirmHook: ConfirmHook | null = null;
/** The frame's way of asking the person to confirm it's them. */
export function onConfirmationRequired(hook: ConfirmHook) {
    confirmHook = hook;
}

type Hook = () => void;
let lostHook: Hook | null = null;
let csrfHook: Hook | null = null;
/** Called when a request says the session is gone (401). */
export function onSessionLost(hook: Hook) {
    lostHook = hook;
}
/** Called when a write's CSRF token isn't the session cookie's (403 csrf_failed). */
export function onCsrfFailed(hook: Hook) {
    csrfHook = hook;
}

async function problemOf(res: Response): Promise<Problem> {
    const body = (await res.json().catch(() => ({}))) as { code?: string; errors?: FieldError[] };
    // A wrong password or code is a 401 too; only these say the session is gone.
    if (res.status === 401 && (body.code === 'unauthenticated' || body.code === 'invalid_token')) lostHook?.();
    if (body.code === 'csrf_failed') csrfHook?.();
    return new Problem(res.status, body.code ?? 'internal', body.errors ?? []);
}

/** A GET; `If-None-Match` is the browser cache's job (answers are `no-cache` with an `ETag`). */
export async function get<T>(path: string, signal?: AbortSignal): Promise<T> {
    let res: Response;
    try {
        res = await fetch(PREFIX + path, { credentials: 'same-origin', headers: { accept: 'application/json' }, signal });
    } catch (e) {
        if ((e as Error).name === 'AbortError') throw e;
        throw new Problem(0, 'network');
    }
    if (!res.ok) throw await problemOf(res);
    return (await res.json()) as T;
}

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

/** Writes sent with no Idempotency-Key, and so never sent again by themselves: see the top of this file. */
export const UNKEYED = /^\/(auth\/|me\/(confirm|password|email|delete|2fa\/))/;

/** The confirmation being asked for: writes refused meanwhile wait for its answer. */
let confirming: Promise<boolean> | null = null;

/**
 * A write. A keyed one is sent again with the same key when nothing
 * answered, or the server said to come back (409 in progress, 503 with
 * Retry-After), at most twice.
 */
export async function send<T = void>(method: 'POST' | 'PUT' | 'PATCH' | 'DELETE', path: string, body?: unknown): Promise<T> {
    let confirmed = false;
    // Before the request: by the time it answers, a button that sent it may be busy or gone.
    const opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    for (;;) {
        try {
            return await attempt<T>(method, path, body);
        } catch (e) {
            if (!(e instanceof Problem) || e.code !== 'confirmation_required' || confirmed || !confirmHook) throw e;
            confirming ??= confirmHook(opener).finally(() => (confirming = null));
            if (!(await confirming)) throw new Problem(e.status, e.code, [], true);
            // The 403 is kept under the first key: a new one asks again.
            confirmed = true;
        }
    }
}

async function attempt<T>(method: string, path: string, body: unknown): Promise<T> {
    const headers: Record<string, string> = { accept: 'application/json' };
    const token = csrfToken ?? csrfCookie();
    if (token) headers['x-csrf-token'] = token;
    const keyed = !UNKEYED.test(path);
    if (keyed) headers['idempotency-key'] = newKey();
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
        const later = problem.code === 'idempotency_in_progress' || res.status === 503;
        if (tries < 2 && later && Number.isFinite(wait) && wait > 0 && wait <= 10) {
            await sleep(wait * 1000);
            continue;
        }
        throw problem;
    }
}
