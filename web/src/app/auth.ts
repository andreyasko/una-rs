/**
 * Signing in and out, and switching profiles: the writes that change who
 * `me()` is (session.ts). Only the pages and menus that make them import
 * this, so the first load doesn't carry it.
 *
 * Sign-in is `POST /auth/login` with `client: "web"`: una-rs sets the
 * HttpOnly session cookie and its readable CSRF twin, and answers the CSRF
 * token, or a challenge for the authenticator code (`/auth/2fa/verify`).
 * Sign-out is `POST /auth/logout`, which clears both cookies.
 *
 * Sign-in through a provider (docs/sign-in-providers.md): `startExternal`
 * asks for the provider's page and keeps the answer's `flow` secret in
 * `sessionStorage`, with where to go afterwards; the provider sends the
 * browser back to `/auth/callback/{id}` (pages/external.tsx), which posts
 * the code and state with that secret (`finishExternal`). The decisions are
 * in external.ts.
 */
import { get, Problem, setCsrf, type LoginResult, type Me, type Schemas, type SessionInfo } from './api';
import { forgetDrafts } from '../compose/draft';
import { parsePending, providerPage, stateOf, type Pending, type Step } from './external';
import { send } from './send';
import { loadMe, signedOut } from './session';

export type SignIn = { status: 'signed_in'; me: Me | null } | { status: 'two_factor_required'; challenge: string };

async function started(session: SessionInfo): Promise<SignIn> {
    setCsrf(session.csrf_token);
    return { status: 'signed_in', me: await loadMe() };
}

export async function signIn(email: string, password: string): Promise<SignIn> {
    const r = await send<LoginResult>('POST', '/auth/login', { email, password, client: 'web' });
    if (r.status === 'two_factor_required') return { status: 'two_factor_required', challenge: r.challenge };
    return started(r.session);
}

export async function verifyTwoFactor(challenge: string, code: string): Promise<SignIn> {
    const r = await send<LoginResult>('POST', '/auth/2fa/verify', { challenge, code });
    if (r.status === 'two_factor_required') return { status: 'two_factor_required', challenge: r.challenge };
    return started(r.session);
}

/** How people sign in to this site (`sign_in` of `GET /system/discovery`): with a password, through which providers. */
export type Ways = Schemas['SignIn'];
export type Provider = Schemas['SignInProvider'];

/** What the page shows when discovery doesn't answer: the password form, as before there were providers. */
const PASSWORD_ONLY: Ways = { password: true, registration: true, providers: [] };

export const ways = (signal?: AbortSignal): Promise<Ways> =>
    get<Schemas['Discovery']>('/system/discovery', signal).then(
        (d) => d.sign_in ?? PASSWORD_ONLY,
        () => PASSWORD_ONLY,
    );

const KEPT = 'una.external';

/** The sign-in this tab started at a provider, if it did. Storage may be missing or throw; then there is none. */
export function pending(): Pending | null {
    try {
        return parsePending(sessionStorage.getItem(KEPT));
    } catch {
        return null;
    }
}

export function keep(p: Pending | null): void {
    try {
        if (p) sessionStorage.setItem(KEPT, JSON.stringify(p));
        else sessionStorage.removeItem(KEPT);
    } catch {
        // Not kept: the callback then finds no sign-in of this tab, and offers to start again.
    }
}

/**
 * Starts a sign-in through `provider` and leaves for its page; the provider sends the browser back to
 * `/auth/callback/{id}` on this origin. Settles only when it failed: on success the page is leaving.
 */
export async function startExternal(provider: Provider, next: string, invite?: string): Promise<never> {
    const r = await send<Schemas['ExternalStart']>('POST', `/auth/external/${encodeURIComponent(provider.id)}/start`, {
        client: 'web',
        return_to: location.origin,
        ...(invite ? { invite } : {}),
    });
    const to = providerPage(r.authorize_url);
    const state = to && stateOf(to);
    if (!to || !state) throw new Problem(0, 'provider_unavailable');
    keep({ provider: provider.id, name: provider.name, flow: r.flow, state, next });
    location.assign(to);
    return new Promise<never>(() => {});
}

/** What a provider's sign-in came to: signed in, or a step this tab keeps until it is done. */
export type External = SignIn | { status: 'signup_required'; step: Extract<Step, { kind: 'signup' }> };

async function external(r: Schemas['ExternalResult'], kept: Pending | null): Promise<External> {
    if (r.status === 'two_factor_required') {
        if (kept) keep({ ...kept, step: { kind: 'code', challenge: r.challenge } });
        return { status: 'two_factor_required', challenge: r.challenge };
    }
    if (r.status === 'signup_required') {
        const step = { kind: 'signup' as const, token: r.token, expires_at: r.expires_at, suggested: r.suggested, email_required: r.email_required };
        if (kept) keep({ ...kept, step });
        return { status: 'signup_required', step };
    }
    keep(null);
    // A confirmation, or a link made from settings (O4), changes nobody's session: whoever was signed in still is.
    if (r.status === 'confirmed' || r.status === 'linked') return { status: 'signed_in', me: await loadMe() };
    return started(r.session);
}

/** Posts what the provider sent back, with this tab's secret. The state is spent by it, whatever the answer. */
export async function finishExternal(provider: string, code: string, state: string, flow: string): Promise<External> {
    const r = await send<Schemas['ExternalResult']>('POST', `/auth/external/${encodeURIComponent(provider)}/callback`, { code, state, flow });
    return external(r, pending());
}

/** The sign-up form of a sign-in whose provider gave too little. Its token works until this succeeds. */
export async function completeSignup(body: Record<string, unknown>): Promise<External> {
    const r = await send<Schemas['ExternalResult']>('POST', '/auth/external/complete', body);
    return external(r, pending());
}

/** The second step of a sign-in through a provider: the same route as a password's. */
export async function verifyExternal(challenge: string, code: string): Promise<SignIn> {
    const step = await verifyTwoFactor(challenge, code);
    if (step.status === 'signed_in') keep(null);
    return step;
}

/** Asks for the mail that gets someone back in: a reset link, or where passwords are off a recovery. Always answers the same. */
export const forgot = (email: string): Promise<void> => send('POST', '/auth/password/forgot', { email });

/** Recovers an account from the mailed link where passwords are off: signs its holder in, or asks the second factor. */
export async function recover(token: string): Promise<SignIn> {
    const r = await send<LoginResult | undefined>('POST', '/auth/password/reset', { token, client: 'web' });
    // Where passwords are on the route sets one and answers nothing; without a password it refuses (422) instead.
    if (!r) return { status: 'signed_in', me: await loadMe() };
    if (r.status === 'two_factor_required') return { status: 'two_factor_required', challenge: r.challenge };
    return started(r.session);
}

export async function signOut(): Promise<void> {
    try {
        await send('POST', '/auth/logout');
    } finally {
        // What was being written stays on no shared computer (compose/draft.ts).
        forgetDrafts();
        signedOut();
    }
}

/** Acts as another of the account's profiles, in this session only. */
export async function switchProfile(id: string): Promise<void> {
    await send('PUT', '/me/active-profile', { profile_id: id });
    await loadMe();
}
