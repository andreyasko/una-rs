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
import { loadMe, me, signedOut } from './session';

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

/**
 * Creates an account with a password and signs it in here (`POST /auth/register`, a session for this browser). A
 * mail with a link to confirm the address goes out (`/verify-email`).
 */
export async function register(body: Record<string, unknown>): Promise<SignIn> {
    const r = await send<Schemas['Registered']>('POST', '/auth/register', body);
    return started(r.session);
}

/** Mails a code to sign in with; the secret it works with (`POST /auth/email-code`). */
export const sendCode = (email: string, invite?: string): Promise<Schemas['EmailCodeSent']> =>
    send('POST', '/auth/email-code', { email, ...(invite ? { invite } : {}), ...(document.documentElement.lang ? { locale: document.documentElement.lang } : {}) });

/** Signs in with a mailed code; `made` when the account is new, which took the invitation with it. */
export async function signInWithCode(body: { flow: string; code: string; display_name?: string; invite?: string }): Promise<{ status: 'signed_in'; made: boolean } | { status: 'two_factor_required'; challenge: string }> {
    const r = await send<Schemas['EmailCodeResult']>('POST', '/auth/email-code/verify', {
        ...body,
        client: 'web',
        ...(document.documentElement.lang ? { locale: document.documentElement.lang } : {}),
    });
    if (r.status === 'two_factor_required') return { status: 'two_factor_required', challenge: r.challenge };
    await started(r.session);
    return { status: 'signed_in', made: r.new_account };
}

/** An invitation to a workspace (`/sign-up?invite=ws_…`), told from one to the site by how its code starts. */
export const toWorkspace = (invite: string | undefined): invite is string => !!invite?.startsWith('ws_');
export const checkInvitation = (code: string): Promise<Schemas['WorkspaceInvitationCheck']> => send('POST', '/workspaces/invitations/check', { code });
export const joinWorkspace = (code: string, name: string): Promise<Schemas['Workspace']> => send('POST', '/workspaces/invitations/accept', { code, display_name: name });
/** Acts in the workspace called `name` the account is in already, when it is in one. */
export async function backToWorkspace(name: string): Promise<void> {
    const there = (await get<Schemas['Workspace'][]>('/workspaces')).find((w) => w.name === name && !w.left);
    if (there) await switchProfile(there.profile_id);
}

/** Where somebody signed in without an address to go back to lands: a workspace's guest in the group they are in, anybody else at home. */
export async function landing(): Promise<string> {
    if (!me()?.roles.includes('workspace_guest')) return '/';
    const groups = await get<Schemas['Group'][]>('/me/groups').catch(() => []);
    return groups.length === 1 ? `/groups/${groups[0].id}/threads` : '/groups';
}

/** How people sign in to this site (`sign_in` of `GET /system/discovery`): with a password, through which providers. */
export type Ways = Schemas['SignIn'];
export type Provider = Schemas['SignInProvider'];

/** What the page shows when discovery doesn't answer: the password form, as before there were providers. */
const PASSWORD_ONLY: Ways = { password: true, registration: true, email_code: false, providers: [] };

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

/**
 * Starts a confirmation (the confirm dialog) or a link (Sign-in and security) at `provider` for the account signed
 * in here, and answers the provider's page to send a browser to, its state and the flow's secret. A link asks
 * for a recent confirmation (`send` opens the dialog); a confirmation with two-factor on takes its `code`.
 */
export async function startFor(purpose: 'confirm' | 'link', provider: string, code?: string | null): Promise<{ to: string; state: string; flow: string }> {
    const r = await send<Schemas['ExternalStart']>('POST', `/auth/external/${encodeURIComponent(provider)}/start`, {
        purpose,
        client: 'web',
        return_to: location.origin,
        ...(code ? { code } : {}),
    });
    const to = providerPage(r.authorize_url);
    const state = to && stateOf(to);
    if (!to || !state) throw new Problem(0, 'provider_unavailable');
    return { to, state, flow: r.flow };
}

/** The same, in this tab: kept for the callback page, which comes back to `next`. Settles only when it failed. */
export async function leaveFor(purpose: 'confirm' | 'link', provider: { id: string; name: string }, next: string, code?: string | null): Promise<never> {
    const s = await startFor(purpose, provider.id, code);
    keep({ provider: provider.id, name: provider.name, flow: s.flow, state: s.state, next, purpose });
    location.assign(s.to);
    return new Promise<never>(() => {});
}

/** How a link made from Sign-in and security ended at the callback page: made (`code` null), or refused with `code`. */
export type Linked = { provider: string; name: string; code: string | null };
const LINKED = 'una.linked';

/** Kept for Sign-in and security, which the callback page goes back to and which says it once. */
export function keepLinked(l: Linked): void {
    try {
        sessionStorage.setItem(LINKED, JSON.stringify(l));
    } catch {
        // Not kept: the page shows the list as it now is, without saying what changed.
    }
}

/** What the callback page left for Sign-in and security, once. */
export function takeLinked(): Linked | null {
    try {
        const raw = sessionStorage.getItem(LINKED);
        sessionStorage.removeItem(LINKED);
        const v = raw ? (JSON.parse(raw) as Record<string, unknown>) : null;
        return v && typeof v.provider === 'string' && typeof v.name === 'string' ? { provider: v.provider, name: v.name, code: typeof v.code === 'string' ? v.code : null } : null;
    } catch {
        return null;
    }
}

/** What a provider's sign-in came to: signed in, or a step this tab keeps until it is done; a confirmation or a link. */
export type External =
    | SignIn
    | { status: 'signup_required'; step: Extract<Step, { kind: 'signup' }> }
    | { status: 'confirmed'; until: string }
    | { status: 'linked'; identity: Schemas['ExternalIdentityLink'] };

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
    // A confirmation, or a link made from settings (O4), changes nobody's session: whoever was signed in still is,
    // and `/me` says until when it may make changes.
    if (r.status === 'confirmed' || r.status === 'linked') {
        await loadMe().catch(() => null);
        return r.status === 'confirmed' ? { status: 'confirmed', until: r.until } : { status: 'linked', identity: r.identity };
    }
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

/**
 * Sets a new password from the mailed link. Every session of the account ends, this browser's too if it was the
 * account's, so `me()` is asked again: the person signs in with the new password.
 */
export async function resetPassword(token: string, password: string): Promise<void> {
    await send('POST', '/auth/password/reset', { token, password });
    await loadMe().catch(() => null);
}

/** Confirms an address from the mailed link. It signs nobody in; a member signed in here sees their account change. */
export async function verifyEmail(token: string): Promise<void> {
    await send('POST', '/auth/email/verify', { token });
    if (me()) await loadMe().catch(() => null);
}

/** A new link to confirm the signed-in account's address. */
export const resendVerification = (): Promise<void> => send('POST', '/auth/email/resend');

/** Recovers an account from the mailed link where passwords are off: signs its holder in, or asks the second factor. */
export async function recover(token: string): Promise<SignIn> {
    const r = await send<LoginResult | undefined>('POST', '/auth/password/reset', { token, client: 'web' });
    // Where passwords are on the route sets one and answers nothing; without a password it refuses (422) instead.
    if (!r) return { status: 'signed_in', me: await loadMe() };
    if (r.status === 'two_factor_required') return { status: 'two_factor_required', challenge: r.challenge };
    return started(r.session);
}

/**
 * Asks first while the outbox holds writes this browser hasn't sent (frame/unsent.tsx): signing out deletes the
 * account's store, and another profile's store is another owner's, so either loses them. A "stay" throws a problem
 * that says nothing (`dismissed`), so the caller's error toast stays quiet.
 */
async function mayLeave(what: 'sign_out' | 'switch'): Promise<void> {
    const { current, unsent } = await import('./outbox');
    const count = unsent(current()).length;
    if (count === 0) return;
    const { askUnsent } = await import('../frame/unsent');
    if (!(await askUnsent(count, what))) throw new Problem(0, 'cancelled', [], true);
}

export async function signOut(): Promise<void> {
    await mayLeave('sign_out');
    const account = me()?.account.id ?? null;
    try {
        await send('POST', '/auth/logout');
    } finally {
        // What was being written stays on no shared computer (compose/draft.ts).
        forgetDrafts();
        signedOut();
        // Nor anything of the account: its store, the service worker and what a page opened offline starts from
        // (app/local.ts). The stream stops as `me()` goes, which ends the worker holding the store.
        void import('./local').then((local) => local.wipeOffline(account)).catch(() => {});
    }
}

/** Acts as another of the account's profiles, in this session only. */
export async function switchProfile(id: string): Promise<void> {
    await mayLeave('switch');
    // The session's token stays the same as it acts as another profile: the outbox holds its writes first (one out
    // settles), so none goes as the new one. Switched, the new profile's store is another owner's, and the core
    // wipes it; not switched, the writes go on.
    const outbox = await import('./outbox');
    const link = outbox.worker();
    // One still out (unanswered) could reach the server after the switch: not switched until it has an answer.
    if (link && !(await link.hold())) {
        void link.hold(true);
        throw new Problem(0, 'outbox_busy');
    }
    try {
        await send('PUT', '/me/active-profile', { profile_id: id });
    } catch (e) {
        void link?.hold(true);
        throw e;
    }
    await loadMe();
}
