/**
 * How a page's answers are kept in the store and drawn back from it (docs/web-offline.md, "What the store keeps"):
 * the home's layout page is kept without its feed's items, which go on the store's `home` list (the stream keeps
 * that one current), and a page drawn from the store gets the list back in its feed's place. What is drawn from the
 * store is held at no version (`''`), so the first round once the network is back sends every one of them as the
 * server has it now, with links that work.
 *
 * Pure, with type imports only: scripts/test-sync.mjs runs it in Node.
 */
import type { ResolvedPage } from './api';

/** An entity as the store keeps it and answers it: `[{type, id, version, data}]`. */
export type Entity = { type: string; id: string; version: string; data: unknown };

/** The feeds the stream's `home` list is (member/model.ts's `streamList`). */
const HOME = new Set(['timeline.home', 'timeline.for_you']);

type Block = { kind: string; data?: unknown };
type Feed = { items: { id: string; version: string }[]; next_cursor?: string | null };

const isHome = (b: Block): b is Block & { data: Feed } => HOME.has(b.kind) && Array.isArray((b.data as Feed | null | undefined)?.items);

/** The home's page without its feed's items, and the items as the store keeps them; null for a page with no home feed. */
export function splitHome(page: ResolvedPage): { page: ResolvedPage; items: Entity[] } | null {
    let items: Entity[] | null = null;
    const cells = page.cells.map((cell) => ({
        ...cell,
        blocks: (cell.blocks as Block[]).map((b) => {
            if (items !== null || !isHome(b)) return b;
            items = b.data.items.map((a) => ({ type: 'activity', id: a.id, version: a.version, data: a }));
            return { ...b, data: { ...b.data, items: [] } };
        }),
    }));
    return items === null ? null : { page: { ...page, cells } as ResolvedPage, items };
}

/** What the store kept, as a page draws it: each entity's data, held at no version. */
export function unversioned<T>(entities: Entity[] | null | undefined): T[] {
    return (entities ?? []).filter((e) => e.data && typeof e.data === 'object').map((e) => ({ ...(e.data as object), version: '' }) as T);
}

/** The home's kept page with the store's `home` list in its feed's place. */
export function joinHome(page: ResolvedPage, home: Entity[] | null | undefined): ResolvedPage {
    let done = false;
    const cells = page.cells.map((cell) => ({
        ...cell,
        blocks: (cell.blocks as Block[]).map((b) => {
            if (done || !isHome(b)) return b;
            done = true;
            return { ...b, data: { ...b.data, items: unversioned(home) } };
        }),
    }));
    return { ...page, cells } as ResolvedPage;
}

/** How old a kept store may be and still be drawn: past it, a page opened offline says the site isn't answering. */
export const MAX_AGE_MS = 30 * 24 * 60 * 60 * 1000;

/** What the worker answers a page opened offline (sync/worker.ts's `kit`). */
export type Kit = {
    me: { account: { id: string; locale: string }; active_profile_id: string | null } | null;
    navigation: unknown;
    branding: unknown;
    languages: unknown;
    catalog: unknown;
    page: ResolvedPage | null;
    saved: { at: number } | null;
    badges: Record<string, number>;
    home: Entity[];
    notifications: Entity[];
    inbox: Entity[];
};

/** Whether a kit may be drawn for `who` now: theirs, with what the frame needs, and not too old. */
export function drawable(kit: Kit | null, who: { account: string; profile: string }, now: number): kit is Kit {
    if (!kit?.me || kit.me.account?.id !== who.account || kit.me.active_profile_id !== who.profile) return false;
    if (!kit.catalog || !kit.navigation || !kit.languages) return false;
    return kit.saved !== null && typeof kit.saved?.at === 'number' && now - kit.saved.at <= MAX_AGE_MS;
}
