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

/**
 * What `/me` said, but the token, which `api.ts` holds. Every open page asks again when anything of the site's settings
 * is saved: an answer that says the same is no change, and nothing that reads `me()` is drawn or asked for again.
 */
const said = (m: Me | null | undefined) => JSON.stringify(m, (key, value) => (key === 'csrf_token' ? undefined : value));
const [me, setMeNow] = createSignal<Me | null | undefined>(undefined, { equals: (a, b) => said(a) === said(b) });
export { me };

/**
 * How a change of standing is drawn (frame/standing.tsx): the notice leaves, or comes, as a view transition. Set by
 * the frame; until then, and for a first `/me` or a guest, the change is drawn at once.
 */
let standingSwap: ((update: () => void) => void) | null = null;
export function onStandingSwap(swap: (update: () => void) => void) {
    standingSwap = swap;
}
/** A stored `me` from before `standing` was sent has none: good standing, as far as it knows. */
export const standingOf = (m: Me | null | undefined) => m?.standing?.state ?? null;

/** Whether the viewer is suspended: they show nothing new of themselves, and join and answer nothing; they may leave, and clear what is there. */
export const suspended = (): boolean => standingOf(me()) === 'suspended';

/**
 * Whether the viewer is offered to follow and befriend: one who may, and one who will once their address is confirmed or
 * their profile approved, whom the refusal tells so (frame/standing.tsx).
 */
export const offeredTies = (): boolean => !denied('graph.connect') || ['unconfirmed', 'pending'].includes(standingOf(me()) ?? '');

/** Whether a profile's page may say or show anything new: not while it or who acts is suspended, but by staff. */
export const mayShow = (of: { status?: string }): boolean => !suspended() && (of.status !== 'suspended' || can('identity.profiles.edit_any'));

/**
 * Whether the viewer may use `permission` now, as `/me` says: a role of theirs holds it and the site hasn't switched
 * off what it allows (Studio's feature switches). Otherwise what it does isn't offered; una-rs refuses it anyway.
 */
export const can = (permission: string): boolean => me()?.permissions.includes(permission) ?? false;

/**
 * Whether `/me` says the viewer may not. What an item says of them (`viewer.can_react`) was true when it was read;
 * `/me` is asked again as soon as the site's switches change, so an open page closes with it.
 */
export const denied = (permission: string): boolean => !!me() && !can(permission);

function setMe(m: Me | null) {
    const was = me();
    if (was && m && standingSwap && standingOf(was) !== standingOf(m)) standingSwap(() => setMeNow(m));
    else setMeNow(m);
}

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

/**
 * `/me` as the realtime socket sent it (a `me` frame): what the account may do changed, its email confirmed in
 * another tab, a moderator's decision. Taken only for the account signed in here; its token stays the cookie's.
 */
export function freshMe(m: Me) {
    const was = me();
    if (!was || was.account.id !== m.account.id) return;
    setMe({ ...m, csrf_token: was.csrf_token });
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
