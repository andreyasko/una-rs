/**
 * Who is signed in: `me()` is `undefined` until known (or when `GET /me`
 * failed for another reason than a 401: a restart, the network), `null` for
 * a guest and `GET /me` for a member. A browser without the `una_csrf` cookie has no
 * session, so a guest's first visit makes no `/me` request (and no 401).
 * Signing in and out is `auth.ts`'s, which the pages that do it load.
 */
import { createSignal } from 'solid-js';
import { csrfCookie, get, onCsrfFailed, onSessionLost, Problem, setCsrf, type Me } from './api';
import { takeMe } from './embedded';

const [me, setMe] = createSignal<Me | null | undefined>(undefined);
export { me };

onSessionLost(() => {
    if (me()) signedOut();
});
// Another tab signed out and in: show who this browser's session is now. Asking /me takes its token too.
onCsrfFailed(() => void loadMe().catch(() => {}));

export function signedOut() {
    setCsrf(null);
    setMe(null);
}

/** Who was signed in, as the browser kept it, for a page opened offline (app/offline.tsx). */
export function adoptMe(m: Me) {
    setCsrf(csrfCookie());
    setMe(m);
}

/** Asks who is signed in; a guest without asking when no session cookie is there. */
export async function loadMe(signal?: AbortSignal): Promise<Me | null> {
    if (!csrfCookie()) {
        signedOut();
        return null;
    }
    try {
        // The shell for a signed-in browser carries it (`una-first`): no request.
        const m = takeMe() ?? (await get<Me>('/me', signal));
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

/** The profile this session acts as. */
export function activeProfile(m: Me | null | undefined = me()) {
    if (!m) return null;
    return m.profiles.find((p) => p.id === m.active_profile_id) ?? null;
}
