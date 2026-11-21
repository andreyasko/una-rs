/**
 * Who is signed in: `me()` is `undefined` until known (or when `GET /me`
 * failed for another reason than a 401: a restart, the network), `null` for
 * a guest and `GET /me` for a member. A browser without the `una_csrf` cookie has no
 * session, so a guest's first visit makes no `/me` request (and no 401).
 *
 * Sign-in is `POST /auth/login` with `client: "web"`: una-rs sets the
 * HttpOnly session cookie and its readable CSRF twin, and answers the CSRF
 * token, or a challenge for the authenticator code (`/auth/2fa/verify`).
 * Sign-out is `POST /auth/logout`, which clears both cookies.
 */
import { createSignal } from 'solid-js';
import { csrfCookie, get, onCsrfFailed, onSessionLost, Problem, send, setCsrf, type LoginResult, type Me, type SessionInfo } from './api';
import { takeMe } from './embedded';

const [me, setMe] = createSignal<Me | null | undefined>(undefined);
export { me };

onSessionLost(() => {
    if (me()) signedOut();
});
// Another tab signed out and in: show who this browser's session is now. Asking /me takes its token too.
onCsrfFailed(() => void loadMe().catch(() => {}));

function signedOut() {
    setCsrf(null);
    setMe(null);
}

/** Asks who is signed in; a guest without asking when no session cookie is there. */
export async function loadMe(): Promise<Me | null> {
    if (!csrfCookie()) {
        signedOut();
        return null;
    }
    try {
        // The shell for a signed-in browser carries it (`una-first`): no request.
        const m = takeMe() ?? (await get<Me>('/me'));
        // The shell's copy leaves the token out: it is the `una_csrf` cookie's value.
        setCsrf(m.csrf_token || csrfCookie());
        setMe(m);
        return m;
    } catch (e) {
        if (e instanceof Problem && e.status === 401) {
            signedOut();
            return null;
        }
        throw e;
    }
}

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

/** The profile this session acts as. */
export function activeProfile(m: Me | null | undefined = me()) {
    if (!m) return null;
    return m.profiles.find((p) => p.id === m.active_profile_id) ?? null;
}
