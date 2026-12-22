/**
 * Which member pages the store keeps as views, and how a newer copy of one is put in place (docs/web-offline.md,
 * "Pages from the store"): pure, so scripts/test-sync.mjs runs it in Node.
 */
import { ITEM_BLOCKS } from './model';

/** The parts of a resolved page these rules read. */
export type PageLike = {
    uri: string;
    params: Record<string, string>;
    layout?: unknown;
    cells: { name: string; blocks: unknown[] }[];
};
type Block = { id?: unknown; kind: string; error?: unknown; data?: unknown };

/**
 * What a page is about, when it is one the store keeps as a view: an item's page (its item block), a profile's (its
 * own header) or a group's, named by the one `{id}` of its pattern, its block answered. Null for any other page.
 */
export function subjectOf(page: PageLike | undefined): string | null {
    const id = page?.params.id;
    if (!page || !id || Object.keys(page.params).length !== 1) return null;
    for (const cell of page.cells) {
        for (const b of cell.blocks as Block[]) {
            // A page whose own block refused the viewer (or failed) isn't kept: there is nothing of it to keep, and
            // its view would only say it is gone, which isn't so for what never was the viewer's.
            if (b.error || b.data == null) continue;
            if (b.kind in ITEM_BLOCKS || b.kind === 'groups.view') return id;
            if (b.kind === 'identity.profile' && (b.data as { id?: string } | null)?.id === id) return id;
        }
    }
    return null;
}

/** What a page's address names when it can be one the store keeps: `/posts/12`, `/people/7`, `/groups/3`. */
export const storedAt = (path: string): string | null => /^\/[a-z][a-z-]*\/(\d{1,20})$/.exec(path)?.[1] ?? null;

/** Whether a kept page is the one at `path`: its pattern with its one id is the path. */
export const pageIs = (page: PageLike, path: string): boolean =>
    !!page.params.id && Object.keys(page.params).length === 1 && page.uri.replace('{id}', page.params.id) === path;

const isFeed = (b: Block) => b.kind.startsWith('timeline.') && Array.isArray((b.data as { items?: unknown } | null)?.items);

/**
 * Blocks whose newer answer a page shows in its place without being drawn anew: its feeds (what is new waits behind
 * "N new posts"), its item (the view updates as it does when the stream changes its activity), its comments
 * (new ones come in as the thread's own reading brings them: below the reader, or behind "Show n new comments") and
 * who replied, which every reply changes: drawn anew for it, the page would take a reply being written with it.
 */
export const inPlace = (b: Block): boolean => isFeed(b) || b.kind in ITEM_BLOCKS || b.kind === 'social.comments' || b.kind === 'discussions.participants';

/**
 * What a page is made of: its blocks, which of them answered, and what every one not put in place answered. The same
 * in two answers means the second is put in place in the first; otherwise it is drawn anew.
 */
export const shape = (p: PageLike): string =>
    JSON.stringify([p.layout, p.cells.map((c) => [c.name, (c.blocks as Block[]).map((b) => [b.id, b.kind, b.error ?? null, inPlace(b) ? null : b.data])])]);

/**
 * The soonest a signed file link in `data` stops working, in seconds since the epoch, or null when it has none. A
 * view's version leaves the links' expiry out, so a kept copy's links can be dead while the server says it is current:
 * online, such a copy is asked for anew (app/views.ts).
 */
export function linksExpire(data: unknown): number | null {
    let soonest: number | null = null;
    for (const m of JSON.stringify(data).matchAll(/[?&]expires=(\d{9,11})/g)) {
        const at = Number(m[1]);
        if (soonest === null || at < soonest) soonest = at;
    }
    return soonest;
}
