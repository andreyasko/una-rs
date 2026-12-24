/**
 * What the page came with, so the first view needs no request
 * (docs/web-public.md): `una-page`, a page una-rs rendered for guests, with
 * what `GET /layout/resolve` answered a guest and the branding; `una-first`,
 * the shell for a signed-in browser, with `GET /me` and the page as they see
 * it. Each answers once, for the path it was made for; later navigations ask. And `una-web`, in every page: the
 * pages the app answers for members and where the others go (gate.ts), and where each type of profile has its
 * pages (`profilePath`).
 */
import type { Branding, Me, ResolvedPage } from './api';
import type { NavArrangement, Navigation } from './navigation';

type Embedded = { path: string; me?: Me | null; page?: ResolvedPage | null; branding?: Branding | null; navigation?: Navigation | null };

function read(id: string): Embedded | null {
    try {
        const element = document.getElementById(id);
        return element ? (JSON.parse(element.textContent ?? '') as Embedded) : null;
    } catch {
        return null;
    }
}

const guest = typeof document === 'undefined' ? null : read('una-page');
let first = typeof document === 'undefined' ? null : read('una-first');

/** `GET /me` as the shell carried it, once. */
export function takeMe(): Me | undefined {
    const me = first?.me ?? undefined;
    if (first) first.me = undefined;
    return me;
}

/** The page at `path` as the viewer sees it, once: the member's own, or the guests' for a guest. */
export function takePage(path: string, signedIn: boolean): ResolvedPage | undefined {
    for (const e of signedIn ? [first] : [first, guest]) {
        if (e?.page && e.path === path) {
            const page = e.page;
            e.page = null;
            return page;
        }
    }
    return undefined;
}

/** The member's own page at `path`, asked for while guests' HTML is still shown: what `takePage` answers them. */
export function holdPage(path: string, page: ResolvedPage) {
    first = { path, page };
}

/** What a member's page needs loaded for its first view (member/page.tsx), once that chunk is in. */
export const firstView: { ready?: (page: ResolvedPage, path: string) => Promise<unknown> } = {};

/** Settles once the page held for the first view can be drawn at once, so the one una-rs rendered goes straight to it. */
export const heldReady = () => first?.page && firstView.ready?.(first.page, first.path);

/** The branding the rendered page carried, once. */
export function takeBranding(): Branding | undefined {
    const b = guest?.branding ?? undefined;
    if (guest) guest.branding = undefined;
    return b;
}

/** The navigation's arrangement carried by the page, for a first frame laid out as the app will be (no shift on takeover). */
export function embeddedArrangement(): NavArrangement | undefined {
    const n = first?.navigation ?? guest?.navigation;
    if (n?.arrangement) return n.arrangement;
    if (n?.layout === 'top') return { desktop: 'horizontal', tablet: 'horizontal', phone: 'horizontal', phone_bar: false };
    return n?.layout === 'rail' ? { desktop: 'vertical', tablet: 'vertical', phone: 'vertical', phone_bar: true } : undefined;
}

/** The navigation the page carried, matching whether the viewer is signed in (`una-first` for members, `una-page` for guests), once. */
export function takeNavigation(signedIn: boolean): Navigation | undefined {
    for (const e of signedIn ? [first] : [first, guest]) {
        if (e?.navigation) {
            const nav = e.navigation;
            e.navigation = undefined;
            return nav;
        }
    }
    return undefined;
}

const renderedPath = guest?.page ? guest.path : null;

/** The path una-rs rendered for guests, if it did. */
export const renderedAt = () => renderedPath;

/** Whether una-rs rendered this page for guests when the app started: the app then shows it as the layout does, there and on later visits. */
export const rendered = (path: string) => renderedPath === path;

export type Gate = { member_routes: string[]; neo_url: string; profile_paths?: Record<string, string> };
let gateRead: Gate | null | undefined;
/**
 * The pages this app answers for a signed-in member, and the other client's address (`[web] member_routes` and
 * `neo_url`), as the page carried them. Null when it carried none (the dev server, a shell with no place for
 * data): nothing is gated then.
 */
export function gate(): Gate | null {
    if (gateRead === undefined) {
        const g = read('una-web') as Partial<Gate> | null;
        gateRead =
            g && Array.isArray(g.member_routes)
                ? {
                      member_routes: g.member_routes.filter((r) => typeof r === 'string'),
                      neo_url: typeof g.neo_url === 'string' ? g.neo_url : '',
                      profile_paths: g.profile_paths && typeof g.profile_paths === 'object' ? g.profile_paths : undefined,
                  }
                : null;
    }
    return gateRead;
}

/** The platform's types of profile and the first segment of their pages, for a page that carried none. */
const PROFILE_PATHS: Record<string, string> = { person: 'people', organization: 'organizations', group: 'groups' };

/** The first segment of each type of profile's pages, by kind (`person`: `people`), as una-rs says (`profile_paths`). */
export const profilePaths = (): Record<string, string> => (typeof document === 'undefined' ? null : gate()?.profile_paths) ?? PROFILE_PATHS;

/** A profile's page, by its type: `/people/12`, `/groups/3`; `/profiles/12`, which una-rs redirects, for a kind it doesn't know. */
export const profilePath = (p: { id: string; kind?: string | null }): string => {
    const segment = p.kind ? profilePaths()[p.kind] : undefined;
    return `/${typeof segment === 'string' && /^[a-z0-9-]+$/.test(segment) ? segment : 'profiles'}/${p.id}`;
};
