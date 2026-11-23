/**
 * Which search an address is (docs/web-member-search.md, "Addresses"): one
 * page, `/search`, the words in `q` and a kind in `kind`, named as the
 * kind's own addresses are (`/search?q=kayak&kind=posts`, as `/posts/{id}`;
 * `people`, `groups`, `feed-posts`). No `kind` is everything at once.
 * The member's page and the guests' read it on every address, so it is
 * apart from the rest and tiny. Pure, with no imports:
 * scripts/test-search.mjs runs it in Node.
 */

/** Each kind's tab, in the order shown: everything, people and groups, then content by its address's name. */
export const TABS = ['all', 'people', 'groups', 'feed-posts', 'posts', 'discussions', 'events', 'photos', 'videos', 'files', 'albums'] as const;
export type Tab = (typeof TABS)[number];

/** What una-rs searches for: 2 to 200 characters, counted as it counts them (one emoji is one). */
export const MIN_LENGTH = 2;
export const MAX_LENGTH = 200;

export type Search = { q: string; tab: Tab };

/** The words, trimmed and cut to what una-rs takes. */
export const clean = (q: string): string => [...q.trim()].slice(0, MAX_LENGTH).join('').trim();

/** Whether `q` is long enough to search. */
export const searchable = (q: string): boolean => [...q.trim()].length >= MIN_LENGTH;

/** The search at `path` with `search` (the query), or null for any other address. */
export function searchAt(path: string, search = ''): Search | null {
    if (path !== '/search' && path !== '/search/') return null;
    const query = new URLSearchParams(search);
    const kind = query.get('kind') ?? '';
    return { q: clean(query.get('q') ?? ''), tab: (TABS as readonly string[]).includes(kind) ? (kind as Tab) : 'all' };
}

/** Where a search is: its words, and its kind unless it is everything. */
export function searchPath(q: string, tab: Tab = 'all'): string {
    const p = new URLSearchParams();
    const words = clean(q);
    if (words) p.set('q', words);
    if (tab !== 'all') p.set('kind', tab);
    const s = p.toString();
    return s ? `/search?${s}` : '/search';
}
