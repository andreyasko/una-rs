/**
 * The rules of threads, apart from the screens (docs/web-member-threads.md):
 * how pages of messages and of threads join the ones shown, what stays of a
 * deleted message, the list's filters in its address, and a new channel's
 * name in the API. Pure, with type imports only:
 * scripts/test-threads.mjs runs it in Node.
 */
import type { Schemas } from '../app/api';

export type Channel = Schemas['ThreadChannel'];
export type Message = Schemas['ThreadMessage'];
export type Said = Schemas['ThreadMessageContent'];
export type InPlace = Schemas['ThreadMessageInPlace'];
export type MessagePage = Schemas['Page_ThreadMessage'];
export type Summary = Schemas['ThreadSummary'];
export type SummaryPage = Schemas['Page_ThreadSummary'];

/** Ids are 64-bit numbers sent as strings, in the order things were made: compared as numbers, without losing any. */
const byId = (a: string, b: string): number => a.length - b.length || (a < b ? -1 : a > b ? 1 : 0);

/** The messages shown, oldest first, and the ones that came, each once. */
export const joined = (shown: readonly string[], came: readonly string[]): string[] => [...new Set([...shown, ...came])].sort(byId);

/**
 * A channel's threads after its newest page was read again. What the page
 * covers is as the page has it, so a thread deleted meanwhile goes; what is
 * older stays as it was read. When more came than a page holds, the page
 * stands alone, and the ones between are read as older ones are.
 */
export function newest(shown: { ids: readonly string[]; next: string | null }, page: { items: readonly Pick<Message, 'id'>[]; next_cursor: string | null }): { ids: string[]; next: string | null } {
    const came = page.items.map((m) => m.id).sort(byId);
    const oldest = came[0];
    if (page.next_cursor === null || oldest === undefined || !shown.ids.includes(oldest)) return { ids: came, next: page.next_cursor };
    return { ids: joined(shown.ids.filter((id) => byId(id, oldest) < 0), came), next: shown.next };
}

/** Replies after their last page was read again, from `came`'s first on: what is before it stays. */
export function latest(shown: readonly string[], came: readonly string[]): string[] {
    const from = [...came].sort(byId)[0];
    return from === undefined ? [...shown] : joined(shown.filter((id) => byId(id, from) < 0), came);
}

/** Which of two times is the later, compared as the text the API sent, which is finer than a `Date`; without its `Z`, a shorter fraction is the earlier one. */
const later = (a: string, b: string): number => {
    const [x, y] = [a.slice(0, -1), b.slice(0, -1)];
    return x === y ? 0 : x < y ? -1 : 1;
};

/** Which of two threads of the list stands first: the one last replied to, then the newer. */
const newerFirst = (a: Summary, b: Summary): number => later(b.active_at, a.active_at) || byId(b.id, a.id);

/** Whether `t` is called unread though it was read to `readTo` here: the server hadn't heard of that. */
export const readAhead = (t: Pick<Summary, 'unread' | 'active_at'>, readTo: string | undefined): boolean => t.unread && readTo !== undefined && later(readTo, t.active_at) >= 0;

export type Rows = { items: readonly Summary[]; next: string | null };

/**
 * The list of threads after its first page was read again, or came by the stream. What the page covers is as the page
 * has it; what is older stays as it was read. When everything on the page is newer than what was shown, some may be
 * missing between them: the page stands alone, and the ones between are read as older ones are. `keep` are threads
 * opened here since the list was, which stay in Unread though they have been read.
 */
export function renewed(shown: Rows, page: SummaryPage, keep: ReadonlySet<string> = new Set()): Rows {
    const came = new Set(page.items.map((t) => t.id));
    const opened = shown.items.filter((t) => keep.has(t.id) && !came.has(t.id)).map((t) => ({ ...t, unread: false }));
    const last = page.items.at(-1);
    const first = shown.items[0];
    const joins = page.next_cursor !== null && last && first && newerFirst(first, last) <= 0;
    const older = joins ? shown.items.filter((t) => !came.has(t.id) && !keep.has(t.id) && newerFirst(last, t) < 0) : [];
    return { items: [...page.items, ...older, ...opened].sort(newerFirst), next: joins ? shown.next : page.next_cursor };
}

/** The list and its next page, each thread once: one that moved meanwhile stays where it is. */
export function further(shown: Rows, page: SummaryPage): Rows {
    const have = new Set(shown.items.map((t) => t.id));
    return { items: [...shown.items, ...page.items.filter((t) => !have.has(t.id))], next: page.next_cursor };
}

export type Filter = 'all' | 'unread' | 'following';
export const FILTERS: readonly Filter[] = ['all', 'unread', 'following'];
/** What the list shows: a filter, one group's threads or every group's, and those with `words` in them, or any. */
export type Query = { filter: Filter; group: string | null; words: string };
export const sameQuery = (a: Query, b: Query): boolean => a.filter === b.filter && a.group === b.group && a.words === b.words;

/** What `/threads` and `/threads/{id}` list, from the address's query. */
export function queryOf(search: string): Query {
    const query = new URLSearchParams(search);
    const group = query.get('group') ?? '';
    // What una-rs searches for: 2 to 200 characters (search/routes.ts).
    const words = [...(query.get('q') ?? '').trim()].slice(0, 200);
    return { filter: FILTERS.find((f) => f === query.get('filter')) ?? 'all', group: /^\d{1,19}$/.test(group) ? group : null, words: words.length < 2 ? '' : words.join('').trim() };
}

/** The list, with `message`'s thread open beside it when there is one, or a new one being started (`new`). */
export function allPath({ filter, group, words }: Query, message?: string): string {
    const query = new URLSearchParams({ ...(filter !== 'all' && { filter }), ...(group !== null && { group }), ...(words && { q: words }) }).toString();
    return `/threads${message === undefined ? '' : `/${message}`}${query && `?${query}`}`;
}

/** What stays of a message that was deleted: its place, while there are replies under it. */
export const emptied = (m: Message): Message | null => (m.replies > 0 ? { ...m, message: null } : null);

/**
 * A new channel's name in the API, from the one people see: lowercase Latin
 * letters, digits and dashes. A name with none of them (in Cyrillic, say) is
 * `channel`. `nth` tells it from the ones already there.
 */
export function slugOf(name: string, nth = 1): string {
    const plain = name
        .normalize('NFKD')
        .toLowerCase()
        .replace(/[\u0300-\u036f]/g, '')
        .replace(/[^a-z0-9]+/g, '-')
        .slice(0, 50)
        .replace(/^-+|-+$/g, '');
    const slug = plain || 'channel';
    return nth > 1 ? `${slug}-${nth}` : slug;
}
