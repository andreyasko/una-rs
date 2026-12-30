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
 *   (`UNKEYED`): `/auth/…`, and the routes the API document marks
 *   `x-una-secret` (a password, a one-time code or an API key in the body,
 *   or a new secret in the answer). una-rs records nothing of either, so a
 *   key would buy nothing, and a second send runs again: a one-time code is
 *   spent by the first, an API key's provider made twice. So these are
 *   never sent again by themselves: the person presses again.
 *   scripts/studio-permissions.mjs fails when `UNKEYED` and the document's
 *   marks disagree.
 * - A write an admin makes may answer `403 confirmation_required`: the
 *   session must confirm it's them (`POST /me/confirm`). The frame installs
 *   `onConfirmationRequired`, which asks (the confirm dialog) and resolves
 *   whether it was done; the write is then sent again with the same key:
 *   una-rs keeps no refusal that asks for a step first
 *   (`confirmation_required`, `two_factor_required`), so the key runs the
 *   write once confirmed, and still answers once if that answer is lost.
 *   Writes refused while the dialog is open wait for the same answer: one
 *   dialog, every write sent again.
 * - `403 csrf_failed` means the session cookie changed under this tab
 *   (another tab signed out and in): `onCsrfFailed` asks `/me` again, so the
 *   page shows who is signed in now. The write isn't sent again: the token
 *   held here is the old session's, which keeps this tab from writing as
 *   someone else.
 * - Problems are RFC 9457 documents with a stable `code`; the app words them
 *   from the catalog (`problems.ts`), never from `title` or `detail`.
 *
 * Writes (`send`, `UNKEYED`) are in send.ts, which the first load doesn't
 * need: a guest's first page only reads.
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
    /** Seconds the answer's `Retry-After` said to wait (a `429 rate_limited`), when it said. */
    retryAfter: number | null = null;
    // Fields written out, not as parameter properties: Node's type stripping runs this file in scripts/test-api.mjs.
    constructor(status: number, code: string, errors: FieldError[] = [], dismissed = false) {
        super(code);
        this.status = status;
        this.code = code;
        // The one conflict about a field that names none: every form with a handle says it there.
        this.errors = code === 'handle_taken' && !errors.length ? [{ field: 'handle', code, message: '' }] : errors;
        this.dismissed = dismissed;
    }
}

let csrfToken: string | null = null;

/** The session's CSRF token, from `/me` or the sign-in answer; null signs the client out. */
export function setCsrf(token: string | null | undefined) {
    csrfToken = token ?? null;
}

/** The token a write carries: the one held, else the cookie's. */
export const csrf = () => csrfToken ?? csrfCookie();

/** Whether the browser holds a session cookie's CSRF twin: no session, no `/me` request. */
export function csrfCookie(): string | null {
    const found = document.cookie.split('; ').find((c) => c.startsWith('una_csrf='));
    const value = found?.slice('una_csrf='.length);
    return value ? decodeURIComponent(value) : null;
}

/** Asks; `opener` is what had focus when the write was made, where focus goes back after. */
type ConfirmHook = (opener: HTMLElement | null) => Promise<boolean>;
let confirmHook: ConfirmHook | null = null;
/** The frame's way of asking the person to confirm it's them. */
export function onConfirmationRequired(hook: ConfirmHook) {
    confirmHook = hook;
}
/** The hook writes ask with (send.ts). */
export const confirmation = () => confirmHook;

/** The problem codes of a write refused for the account's standing (`Me.standing`): what the frame shows for it. */
export const STANDING_CODES: readonly string[] = ['email_unverified', 'profile_pending', 'account_suspended'];
let standingHook: ((code: string) => void) | null = null;
/** The frame's way of saying why a write was refused for the account's standing: its notice, shown and focused. */
export function onStandingRefused(hook: (code: string) => void) {
    standingHook = hook;
}
/** The hook writes call (send.ts). */
export const standingRefused = () => standingHook;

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

export async function problemOf(res: Response): Promise<Problem> {
    const body = (await res.json().catch(() => ({}))) as { code?: string; errors?: FieldError[] };
    // A wrong password, code or mailed link is a 401 too; only this says the session is gone (`invalid_token` is
    // a bearer token's, which this app never sends, and a mailed link's).
    if (res.status === 401 && body.code === 'unauthenticated') lostHook?.();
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
