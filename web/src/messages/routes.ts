/**
 * Which of the messenger's addresses is which (docs/web-member-messenger.md,
 * "Addresses"): everything under `/messages`, the content type's name, as a
 * folder. The member's page reads it on every address to know when to hand
 * the page to the messenger's chunk, so it is apart from the rest and tiny.
 * Pure, with no imports: scripts/test-messages.mjs runs it in Node.
 */

/** The inbox's filters: the API's `filter`, but `saved`, which is its own page here. */
export type Filter = 'all' | 'unread' | 'starred' | 'mentions';
export const FILTERS: readonly Filter[] = ['all', 'unread', 'starred', 'mentions'];

/** A conversation's details: about it (members, its switches), its search, its saved messages. */
export type DetailsTab = 'about' | 'search' | 'saved';
export const DETAILS_TABS: readonly DetailsTab[] = ['about', 'search', 'saved'];

export type Screen =
    /** `/messages`, `?filter=`; `/messages/search?q=` finds conversations by name. */
    | { kind: 'inbox'; filter: Filter; q: string }
    /** `/messages/new`, `?to={profile}` (repeatable) with people chosen. */
    | { kind: 'new'; to: string[] }
    | { kind: 'conversation'; id: string }
    /** `/messages/{id}/details`, `?tab=search&q=` its search, `?tab=saved` its saved messages. */
    | { kind: 'details'; id: string; tab: DetailsTab; q: string }
    | { kind: 'saved' };

const isId = (s: string | undefined): s is string => !!s && /^\d{1,19}$/.test(s);

/** The messenger's screen at `path` (with `search`, the query), or null for any other address. */
export function messagesAt(path: string, search = ''): Screen | null {
    const parts = path.replace(/\/+$/, '').split('/');
    if (parts[0] !== '' || parts[1] !== 'messages') return null;
    const query = new URLSearchParams(search);
    const rest = parts.slice(2);
    if (rest.length === 0) {
        const f = query.get('filter');
        return { kind: 'inbox', filter: (FILTERS as readonly string[]).includes(f ?? '') ? (f as Filter) : 'all', q: '' };
    }
    if (rest.length === 1) {
        if (rest[0] === 'new') return { kind: 'new', to: query.getAll('to').filter(isId).slice(0, 49) };
        if (rest[0] === 'saved') return { kind: 'saved' };
        if (rest[0] === 'search') return { kind: 'inbox', filter: 'all', q: (query.get('q') ?? '').trim().slice(0, 100) };
        if (isId(rest[0])) return { kind: 'conversation', id: rest[0] };
        return null;
    }
    if (rest.length === 2 && isId(rest[0]) && rest[1] === 'details') {
        const tab = query.get('tab');
        return {
            kind: 'details',
            id: rest[0],
            tab: (DETAILS_TABS as readonly string[]).includes(tab ?? '') ? (tab as DetailsTab) : 'about',
            q: tab === 'search' ? (query.get('q') ?? '').trim().slice(0, 100) : '',
        };
    }
    return null;
}

/** Where a conversation is; `at` opens it at one of its messages. */
export const conversationPath = (id: string, at?: string | null): string => `/messages/${id}${at ? `#message-${at}` : ''}`;

/** A conversation's details, at a tab; `q` is the search's words, `at` a message to open history at beside it. */
export function detailsPath(id: string, tab: DetailsTab = 'about', q = '', at?: string | null): string {
    const query = tab === 'about' ? '' : tab === 'search' && q ? `?tab=search&q=${encodeURIComponent(q)}` : `?tab=${tab}`;
    return `/messages/${id}/details${query}${at ? `#message-${at}` : ''}`;
}

/** The inbox with a filter, or conversations found by name. */
export const inboxPath = (filter: Filter = 'all', q = ''): string =>
    q ? `/messages/search?q=${encodeURIComponent(q)}` : filter === 'all' ? '/messages' : `/messages?filter=${filter}`;

/** A new conversation, with these people chosen. */
export const newPath = (to: string[] = []): string => (to.length ? `/messages/new?${to.map((p) => `to=${encodeURIComponent(p)}`).join('&')}` : '/messages/new');

/** The message an address's fragment names (`#message-12`), or null. */
export function messageIn(hash: string): string | null {
    const m = /^#message-(\d{1,19})$/.exec(hash);
    return m ? m[1]! : null;
}
