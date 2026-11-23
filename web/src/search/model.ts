/**
 * What the search page decides without the page (docs/web-member-search.md),
 * which Node runs as it is (scripts/test-search.mjs): which kinds have a tab
 * on this site, what each kind's list asks una-rs, a found item as a row,
 * the words to mark in it, and the recent searches this browser keeps.
 */
import type { Tab } from './routes';

/** The longest words una-rs searches for (routes.ts's `MAX_LENGTH`; this file imports only types, so Node runs it). */
const LONGEST = 200;

/** A kind of content's tab: the kind una-rs's search names (`GET /search/content?kind=`) and the module that has it. */
export type ContentTab = Exclude<Tab, 'all' | 'people' | 'groups'>;
export const CONTENT: Record<ContentTab, { kind: string; module: string }> = {
    'feed-posts': { kind: 'feed_post', module: 'timeline' },
    posts: { kind: 'post', module: 'posts' },
    discussions: { kind: 'discussion', module: 'discussions' },
    events: { kind: 'event', module: 'events' },
    photos: { kind: 'photo', module: 'photos' },
    videos: { kind: 'video', module: 'videos' },
    files: { kind: 'file', module: 'files' },
    albums: { kind: 'album', module: 'albums' },
};

export const isContent = (tab: Tab): tab is ContentTab => Object.hasOwn(CONTENT, tab);

/**
 * The tabs this site has: everything and people always, groups and each kind of content when its module is on
 * (`GET /system/discovery`'s `modules`); every tab when that isn't known.
 */
export function tabsFor(tabs: readonly Tab[], modules: readonly string[] | null): Tab[] {
    if (!modules) return [...tabs];
    return tabs.filter((tab) => (tab === 'groups' ? modules.includes('groups') : isContent(tab) ? modules.includes(CONTENT[tab].module) : true));
}

/** How many rows of people and of groups "Everything" shows before "See all". */
export const PREVIEW = 3;
/** Rows a page of a list asks for. */
export const PAGE = 20;

const query = (q: string, cursor: string | null, limit: number, more: Record<string, string> = {}) => {
    const p = new URLSearchParams({ q, ...more, limit: String(limit) });
    if (cursor) p.set('cursor', cursor);
    return p.toString();
};

/** People and organizations by name, best match first (`GET /search/people`). */
export const peoplePath = (q: string, cursor: string | null, limit = PAGE) => `/search/people?${query(q, cursor, limit)}`;
/** Groups by name or handle (`GET /groups?q=`). */
export const groupsPath = (q: string, cursor: string | null, limit = PAGE) => `/groups?${query(q, cursor, limit)}`;
/** Content by its words, newest first, of one kind or of every kind (`GET /search/content`). */
export const contentPath = (q: string, tab: ContentTab | null, cursor: string | null, limit = PAGE) =>
    `/search/content?${query(q, cursor, limit, tab ? { kind: CONTENT[tab].kind } : {})}`;

/** A list read page by page: what is shown, and the cursor of the next page. Ids already shown aren't shown twice. */
export type Paged<T> = { items: T[]; next: string | null };

export function addPage<T extends { id: string }>(list: Paged<T> | null, page: { items: T[]; next_cursor: string | null }): Paged<T> {
    const items = list?.items ?? [];
    const seen = new Set(items.map((x) => x.id));
    return { items: [...items, ...page.items.filter((x) => !seen.has(x.id))], next: page.next_cursor };
}

/** A found item as `GET /search/content` answers it. */
export type Hit = {
    id: string;
    kind: string;
    author: { id: string; display_name: string; kind?: string | null; avatar?: string | null; handle?: string | null } | null;
    card: { title?: string | null; text: string; body_html?: string | null };
    published_at: string | null;
};

/** A found item as its row shows it: its title, if it has one, and the start of its text; its page. */
export type HitRow = { id: string; kind: string; title: string; text: string; href: string | null; author: Hit['author']; at: string | null };

const KIND_PATH: Record<string, ContentTab> = Object.fromEntries(Object.entries(CONTENT).map(([tab, c]) => [c.kind, tab as ContentTab]));

/** Where an item's page is, by its kind: `/feed-posts/12`; null for a kind with no page here. */
export const hitPath = (kind: string, id: string): string | null => (Object.hasOwn(KIND_PATH, kind) ? `/${KIND_PATH[kind]}/${encodeURIComponent(id)}` : null);

/** At most `max` characters, cut at a word, with an ellipsis. */
export function clip(text: string, max: number): string {
    const chars = Array.from(text.split(/\s+/).filter(Boolean).join(' '));
    if (chars.length <= max) return chars.join('');
    let cut = chars.slice(0, max - 1).join('');
    const space = cut.lastIndexOf(' ');
    if (space > max / 2) cut = cut.slice(0, space);
    return `${cut.trimEnd()}…`;
}

export function hitRow(hit: Hit): HitRow {
    return {
        id: hit.id,
        kind: hit.kind,
        title: (hit.card.title ?? '').trim(),
        text: clip(hit.card.text, 280),
        href: hitPath(hit.kind, hit.id),
        author: hit.author,
        at: hit.published_at,
    };
}

/**
 * The words a search looks for, to mark where a row has them: the search's own syntax left out (quotes, `or`,
 * `-word`), each word once, two characters at least, longest first so a longer word is marked whole.
 */
export function wordsOf(q: string): string[] {
    const words = q
        .replace(/["“”«»]/g, ' ')
        .split(/\s+/)
        .filter((w) => w && !w.startsWith('-') && w.toLowerCase() !== 'or' && [...w].length >= 2)
        .map((w) => w.toLocaleLowerCase());
    return [...new Set(words)].sort((a, b) => b.length - a.length);
}

/** `text` in parts, each marked where it is one of `words`, whatever its case. */
export function marked(text: string, words: string[]): { text: string; mark: boolean }[] {
    if (!words.length || !text) return text ? [{ text, mark: false }] : [];
    const escape = (w: string) => w.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    const parts = text.split(new RegExp(`(${words.map(escape).join('|')})`, 'iu'));
    return parts.filter((p) => p !== '').map((p) => ({ text: p, mark: words.includes(p.toLocaleLowerCase()) }));
}

// ---------- Recent searches ----------

/** Searches this browser keeps, most recent first. */
export const RECENT = 8;

/** Where they are kept: one list for each account signed in on this browser, and one for guests. */
export const recentKey = (account: string | null | undefined): string => (account ? `una.search.recent.${account}` : 'una.search.recent');

/** What was kept, as words: anything else (another version's, a hand's) is none. */
export function recalled(raw: string | null): string[] {
    try {
        const list: unknown = JSON.parse(raw ?? '[]');
        if (!Array.isArray(list)) return [];
        return list.filter((q): q is string => typeof q === 'string' && q.trim() !== '' && [...q].length <= LONGEST).slice(0, RECENT);
    } catch {
        return [];
    }
}

/** The list with `q` first, once, whatever its case, and no more than `RECENT`. */
export const withSearch = (list: string[], q: string): string[] =>
    [q, ...list.filter((x) => x.toLocaleLowerCase() !== q.toLocaleLowerCase())].slice(0, RECENT);

/** The list without `q`. */
export const withoutSearch = (list: string[], q: string): string[] => list.filter((x) => x !== q);
