/**
 * What the page came with, so the first view needs no request
 * (docs/web-public.md): `una-page`, a page una-rs rendered for guests, with
 * what `GET /layout/resolve` answered a guest; `una-first`, the shell for a
 * signed-in browser, with `GET /me` and the page as they see it. Each
 * answers once, for the path it was made for; later navigations ask.
 */
import type { Me, ResolvedPage } from './api';

type Embedded = { path: string; me?: Me | null; page?: ResolvedPage | null };

function read(id: string): Embedded | null {
    try {
        const element = document.getElementById(id);
        return element ? (JSON.parse(element.textContent ?? '') as Embedded) : null;
    } catch {
        return null;
    }
}

const guest = typeof document === 'undefined' ? null : read('una-page');
const first = typeof document === 'undefined' ? null : read('una-first');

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

const renderedPath = guest?.page ? guest.path : null;

/** Whether una-rs rendered this page for guests when the app started: the app then shows it as the layout does, there and on later visits. */
export const rendered = (path: string) => renderedPath === path;
