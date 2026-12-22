/**
 * The app's router: the address as a signal, links on this site followed in
 * the page, and the routes main.tsx names, each a component.
 *
 * It stands in for @solidjs/router, which with what it used of Solid was
 * 10.3 KB compressed of the first load and of a rendered page's takeover
 * (docs/web-public.md, "Budgets and measurements"): the app reads the path,
 * navigates, and reads `?next=`, and nothing else of it. What it does as that router did: a click on an
 * `<a>` of this origin without a modifier, `target`, `download` or
 * `rel="external"` is followed in the page (`replace` replaces the entry,
 * `noscroll` keeps the scroll); a new entry scrolls to the top, or to its
 * `#hash`; back and forward read the address again, and the browser restores
 * the scroll; a link hovered, focused or touched loads its route's lazy
 * component. The server's own paths are left to the browser: `/api`,
 * `/docs`, the health checks, its files for search engines and link
 * previews (`/robots.txt`, `/sitemap.xml`, `/sitemaps/`, `/og/`), UNA's
 * `.php` addresses, and a profile's old address (`/profiles/12`, which it
 * redirects to the page of the profile's type). Every other address una-rs answers itself (UNA's
 * friendly links it redirects, a module's home) is handed to it by
 * `fromServer`: a path the layout doesn't know, reached in the page, is
 * loaded from the server once, which answers its `301`, its file or the
 * app.
 *
 * A move to another page by a link, or by Back and Forward (not a `replace`,
 * not only a `#hash`, not `navigate` from the app's own code) runs through
 * `moves.go`: at once until app/transition.ts has come, which the router asks
 * for once the page is up, and as a view transition after it
 * (docs/web-transitions.md).
 */
import { createMemo, createSignal, onCleanup, untrack, type Component } from 'solid-js';
import type { JSX } from '@solidjs/web';

export type Where = { pathname: string; search: string; hash: string };
/** A route: `/sign-in` (exactly, or with a trailing `/`), `/studio/*area` (anything under it), or `*path` (anything). */
export type Route = { path: string; component: Component };

const read = (): Where =>
    typeof location === 'undefined' ? { pathname: '/', search: '', hash: '' } : { pathname: location.pathname, search: location.search, hash: location.hash };
const [where, setWhere] = createSignal<Where>(read(), {
    equals: (a, b) => a.pathname === b.pathname && a.search === b.search && a.hash === b.hash,
});

/** Where the page is, read reactively. */
export function useLocation(): Where {
    return {
        get pathname() {
            return where().pathname;
        },
        get search() {
            return where().search;
        },
        get hash() {
            return where().hash;
        },
    };
}

/** Whether the page has moved since it loaded: a first load is the server's answer already. */
let moved = false;
/** How the page got where it is: `back` after Back or Forward, when a page puts its scroll back (member/scroll.ts). */
export const arrival = { back: false };

/**
 * Asked before the page leaves an address in the page, by a link, `navigate`, Back or Forward (Studio's unsaved
 * changes, studio/unsaved.ts): it answers whether to go now, and is given how to go later if it held the move.
 */
export const leave: { guard?: (go: () => void) => boolean } = {};
/** Where this entry is in the tab's history, kept in each entry's state: Back held by the guard is undone by it. */
const index = (): number => (typeof history === 'undefined' ? 0 : ((history.state as { i?: number } | null)?.i ?? 0));
let at = index();
let undoing = false;

/**
 * Loads the address from the server when the page moved to it in the page,
 * and says whether it did. A path the layout doesn't know may be one the
 * server answers itself (an old UNA link in an imported post, which una-rs
 * redirects). The load is a first load, which never does this again, so a
 * path the server answers with the app can't loop. It is a reload of the
 * entry the page made: `location.replace` to the same address loads nothing
 * when the address has a `#fragment` (the browser takes it for a move within
 * the document), which left such a link on an empty page.
 */
export function fromServer(): boolean {
    if (!moved) return false;
    location.reload();
    return true;
}

export type NavigateOptions = { replace?: boolean; scroll?: boolean };

/** Goes to `to` in the page: a path on this site, or, for another origin, a page load. */
export function navigate(to: string, options: NavigateOptions = {}, link?: Element): void {
    const url = new URL(to, location.href);
    if (url.origin !== location.origin) {
        location.assign(url.href);
        return;
    }
    if (leave.guard && !leave.guard(() => navigate(to, options, link))) return;
    const from = at;
    if (!options.replace) at++;
    arrival.back = false;
    // A replacement (a redirect, a filter, a search box), a move within the page, and a move the app's own code makes
    // swap in place: that code may have changed what the view shows with it (signed out, closed a dialog), which must
    // land in the same draw as the address, not a frame before it.
    const still = !link || options.replace || !away(url);
    // `e`, the entry where this page (path and query) was entered, stays across `#fragment` moves (app/back.ts).
    history[options.replace ? 'replaceState' : 'pushState']({ i: at, e: away(url) ? at : (history.state?.e ?? index()) }, '', url.pathname + url.search + url.hash);
    moved = true;
    // The new view and its scroll belong to one draw: in a view transition the old view's picture is taken first, and a
    // page drawn later scrolls when it is drawn, not the page being left (app/transition.ts).
    const go = () => void setWhere(read());
    const scroll = () => {
        if (!(options.scroll ?? true)) return;
        const target = url.hash && document.getElementById(decodeURIComponent(url.hash.slice(1)));
        if (target) target.scrollIntoView();
        else window.scrollTo(0, 0);
    };
    if (still) {
        go();
        scroll();
    } else moves(go, from, link, scroll, where().pathname);
}

/** Whether `to` is another page than the one shown: not only its `#hash`. */
const away = (to: Where | URL) => to.pathname + to.search !== where().pathname + where().search;
/**
 * How a move to another page changes the view, from the history entry `from` (to the one now in `history.state`):
 * at once, until app/transition.ts has come (once the page is up) and runs it as a view transition. `scroll` puts a
 * new entry at its top or its `#fragment`; `leaving` is the path the page is left at.
 */
let moves = (update: () => void, _from: number, _link: Element | undefined, scroll: (() => void) | undefined, _leaving: string) => {
    update();
    scroll?.();
};

export const useNavigate = (): typeof navigate => navigate;

/** The query's values by name, read reactively: `params.next`. */
export function useSearchParams(): [Record<string, string | undefined>] {
    const params = new Proxy({} as Record<string, string | undefined>, {
        get: (_, key) => (typeof key === 'string' ? (new URLSearchParams(where().search).get(key) ?? undefined) : undefined),
    });
    return [params];
}

function matches(pattern: string, path: string): boolean {
    if (pattern.startsWith('*')) return true;
    const star = pattern.indexOf('/*');
    if (star >= 0) return path.startsWith(pattern.slice(0, star + 1));
    return path === pattern || path === `${pattern}/`;
}

const SERVER = /^\/(?:(?:api|docs|sitemaps|og)(?:\/|$)|(?:healthz|readyz|robots\.txt|sitemap\.xml)$|[^/]*\.php$|profiles\/\d+(?:\/[a-z]+)?\/?$)/;

/** The link an event happened on, with where it goes, when the router follows it. */
function link(e: Event): [HTMLAnchorElement, URL] | undefined {
    const a = e.composedPath().find((el): el is HTMLAnchorElement => el instanceof HTMLAnchorElement);
    if (!a || !a.href || a.target || a.hasAttribute('download') || (a.getAttribute('rel') ?? '').split(/\s+/).includes('external')) return;
    const url = new URL(a.href, document.baseURI);
    if ((url.protocol !== 'https:' && url.protocol !== 'http:') || url.origin !== location.origin || SERVER.test(url.pathname)) return;
    return [a, url];
}

/** Shows the first of `routes` that matches the path, inside `root`. Mount it once. */
export function Router(props: { routes: Route[]; root: (props: { children: JSX.Element }) => JSX.Element }): JSX.Element {
    const find = (path: string) => props.routes.find((r) => matches(r.path, path));
    const click = (e: MouseEvent) => {
        if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.altKey || e.ctrlKey || e.shiftKey) return;
        const hit = link(e);
        if (!hit) return;
        const [a, url] = hit;
        e.preventDefault();
        navigate(url.pathname + url.search + url.hash, { replace: a.hasAttribute('replace'), scroll: !a.hasAttribute('noscroll') }, a);
    };
    const intent = (e: Event) => {
        const hit = link(e);
        const route = hit && find(hit[1].pathname);
        (route?.component as { preload?: () => unknown } | undefined)?.preload?.();
    };
    const back = () => {
        if (undoing) {
            undoing = false;
            return;
        }
        const delta = index() - at;
        if (delta && leave.guard && !leave.guard(() => history.go(delta))) {
            undoing = true;
            history.go(-delta);
            return;
        }
        const from = at;
        at += delta;
        moved = true;
        arrival.back = true;
        const next = read();
        if (delta && away(next)) moves(() => setWhere(read()), from, undefined, undefined, where().pathname);
        else setWhere(next);
    };
    document.addEventListener('click', click);
    window.addEventListener('popstate', back);
    // View transitions, once the page is up: a chunk of their own, which the member app's imports too.
    (self.requestIdleCallback ?? setTimeout)(() => void import('./transition').then((m) => void (moves = m.go), () => {}));
    for (const kind of ['mouseover', 'focusin', 'touchstart'] as const) document.addEventListener(kind, intent, { passive: true });
    onCleanup(() => {
        document.removeEventListener('click', click);
        window.removeEventListener('popstate', back);
        for (const kind of ['mouseover', 'focusin', 'touchstart'] as const) document.removeEventListener(kind, intent);
    });
    const route = createMemo(() => find(where().pathname));
    const view = createMemo(() => {
        const Shown = route()?.component;
        return Shown ? untrack(() => <Shown />) : null;
    });
    return props.root({
        get children() {
            return view();
        },
    });
}
