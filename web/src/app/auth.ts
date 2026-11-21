/**
 * Signing in and out, and switching profiles: the writes that change who
 * `me()` is (session.ts). Only the pages and menus that make them import
 * this, so the first load doesn't carry it.
 *
 * Sign-in is `POST /auth/login` with `client: "web"`: una-rs sets the
 * HttpOnly session cookie and its readable CSRF twin, and answers the CSRF
 * token, or a challenge for the authenticator code (`/auth/2fa/verify`).
 * Sign-out is `POST /auth/logout`, which clears both cookies.
 */
import { setCsrf, type LoginResult, type Me, type SessionInfo } from './api';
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

export async function signOut(): Promise<void> {
    try {
        await send('POST', '/auth/logout');
    } finally {
        signedOut();
    }
}

/** Acts as another of the account's profiles, in this session only. */
export async function switchProfile(id: string): Promise<void> {
    await send('PUT', '/me/active-profile', { profile_id: id });
    await loadMe();
}
