/**
 * What the rail, the phone bar, the account menu and the palette share
 * about a menu's link: its words (the catalog's `label_key`, else the label
 * Studio stored), where it leads in this app, whether it is the page shown,
 * whether the screen hides it, and its count, read where the item's
 * `count` says (`GET /layout/navigation`): the sync stream's badges, or
 * `GET /admin/studio/notices` for Studio, asked once and only by those who
 * may open Studio. Lazy: only the navigation's chunks import it.
 */
import { createSignal } from 'solid-js';
import { get } from '../app/api';
import { has, t } from '../app/i18n';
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
    if (target.action === 'profile') return me()?.active_profile_id ? `/profiles/${me()!.active_profile_id}` : null;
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
let asked = false;

/** The item's count, 0 when it has none or isn't known yet. */
export function countOf(link: NavLink): number {
    const count = link.count;
    if (!count) return 0;
    if (count.source === 'badge') return badges()[count.badge] ?? 0;
    if (!canOpenStudio(me())) return 0;
    if (!asked) {
        asked = true;
        get<Notices>('/admin/studio/notices').then(setNotices, () => (asked = false));
    }
    const n = notices();
    return n ? count.fields.reduce((sum, f) => sum + (n[f] ?? 0), 0) : 0;
}

/** A count as a badge shows it. */
export const shortCount = (n: number) => (n > 99 ? '99+' : String(n));
