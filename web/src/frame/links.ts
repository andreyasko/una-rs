/**
 * What the rail, the phone bar, the account menu and the palette share
 * about a menu's link: its words (the catalog's `label_key`, else the label
 * Studio stored), where it leads in this app, whether it is the page shown,
 * whether the screen hides it, and its count, read where the item's
 * `count` says (`GET /layout/navigation`): the sync stream's badges, or
 * `GET /admin/studio/notices` for Studio (`refreshNotices`), asked only for
 * those who may open Studio: when the navigation shows for them, again
 * when the window comes back to the front and each minute while it is
 * shown, never per item or render. Lazy: only the navigation's chunks
 * import it.
 */
import { createSignal } from 'solid-js';
import { get, Problem } from '../app/api';
import { has, t } from '../app/i18n';
import { profilePath } from '../app/embedded';
import { badges } from '../app/live';
import type { NavLink } from '../app/navigation';
import { me } from '../app/session';
import { canOpenStudio } from '../app/studio-access';

export const labelOf = (link: NavLink) => (link.label_key && has(link.label_key) ? t(link.label_key) : link.label);

/** Where an action leads in this app; the rest are run, not followed (sign-out, the profile switch, the language). */
const ACTIONS: Record<string, string> = { sign_in: '/sign-in', sign_up: '/register', studio: '/studio', compose: '/posts/new' };

/** The link's address here, or null for what isn't a link (an action run in place, words, the copyright line). */
export function hrefOf(link: NavLink): string | null {
    const target = link.target as { type: string; path?: string; href?: string; action?: string };
    if (target.type === 'route') return target.path ?? null;
    if (target.type === 'url') return target.href ?? null;
    if (target.type !== 'action') return null;
    if (target.action === 'profile') {
        const active = me()?.profiles.find((p) => p.id === me()!.active_profile_id);
        return active ? profilePath(active) : null;
    }
    // Studio only for those who may open it: una-rs would refuse the rest.
    if (target.action === 'studio' && !canOpenStudio(me())) return null;
    return ACTIONS[target.action ?? ''] ?? null;
}

export const isExternal = (link: NavLink) => link.target.type === 'url';

/** Whether `href` is the page shown at `path`, or a section it is in. */
export const isCurrent = (path: string, href: string | null) =>
    !!href && !href.includes('://') && (href === '/' ? path === '/' : path === href || path.startsWith(href.replace(/\/$/, '') + '/'));

/** The screen UNA's "Hidden on" names: phones below 640 px, tablets below 1024 px, desktops past it. */
const phone = matchMedia('(max-width: 640px)');
const tablet = matchMedia('(max-width: 1023px)');
const [screen, setScreen] = createSignal(phone.matches ? 'phone' : tablet.matches ? 'tablet' : 'desktop');
const measure = () => setScreen(phone.matches ? 'phone' : tablet.matches ? 'tablet' : 'desktop');
phone.addEventListener('change', measure);
tablet.addEventListener('change', measure);
export { screen };
export const shownHere = (link: NavLink) => !(link.hidden_on as string[] | undefined)?.includes(screen());

/** Shown somewhere at all: something this app can open, and not hidden on this screen. */
export const usable = (link: NavLink) => shownHere(link) && hrefOf(link) !== null;

/** The same place twice (Home in the bar and in the rail): by where it leads. */
export const sameAs = (a: NavLink, b: NavLink) => hrefOf(a) !== null && hrefOf(a) === hrefOf(b);

type Notices = Record<string, number>;
const [notices, setNotices] = createSignal<Notices | null>(null);
/** The account the notices are for; another one signing in starts with none. */
let owner: string | null = null;
/** An account una-rs refused them to (a 4xx, such as a Studio role whose two-factor isn't on): not asked again. */
let refused: string | null = null;
let askedAt = 0;
let asking = false;

/**
 * Asks for Studio's notices, for the account signed in if it may open
 * Studio: at once for an account they weren't asked for, else when the
 * last answer is older than `maxAge` ms.
 */
export function refreshNotices(maxAge = 0): void {
    const m = me();
    const id = m && canOpenStudio(m) ? m.account.id : null;
    if (id !== owner) {
        owner = id;
        askedAt = 0;
        setNotices(null);
    }
    if (!id || refused === id || asking || Date.now() - askedAt < maxAge) return;
    asking = true;
    askedAt = Date.now();
    get<Notices>('/admin/studio/notices')
        .then(
            (n) => owner === id && setNotices(n),
            (e) => {
                if (e instanceof Problem && e.status >= 400 && e.status < 500) refused = id;
            },
        )
        .finally(() => (asking = false));
}
addEventListener('focus', () => refreshNotices(15_000));
setInterval(() => document.visibilityState === 'visible' && refreshNotices(55_000), 60_000);

/** The item's count, 0 when it has none or isn't known yet. Reads only: `refreshNotices` asks. */
export function countOf(link: NavLink): number {
    const count = link.count;
    if (!count) return 0;
    if (count.source === 'badge') return badges()[count.badge] ?? 0;
    const n = notices();
    return n && owner === me()?.account.id ? count.fields.reduce((sum, f) => sum + (n[f] ?? 0), 0) : 0;
}

/** A count as a badge shows it. */
export const shortCount = (n: number) => (n > 99 ? '99+' : String(n));
