/**
 * The desktop layer's rules, apart from the page so scripts/test-desktop.mjs can run them in Node: which addresses
 * the detail pane shows and how its address is written (pane.tsx), which open in a window of their own in the app
 * (the same rule as desktop/src-tauri/src/windows.rs, which checks again), and how a key is read against the
 * command table (commands.ts).
 */

/** The query parameter that names the item the pane shows. */
export const PARAM = 'pane';

const ITEM_BASES: Record<string, string> = {
    posts: 'post',
    discussions: 'discussion',
    'feed-posts': 'feed_post',
    photos: 'photo',
    videos: 'video',
    files: 'file',
    albums: 'album',
    events: 'event',
};

/** The item a pane may show: an item's page (`/posts/12`), with a comment's `#fragment` or none. */
export function paneTarget(path: string): { kind: string; id: string } | null {
    const m = /^\/([a-z-]+)\/(\d{1,20})\/?(#[A-Za-z0-9_-]{1,80})?$/.exec(path);
    const kind = m && ITEM_BASES[m[1]!];
    return m && kind ? { kind, id: m[2]! } : null;
}

/** The address `at` with the pane showing `path`, or with no pane. Every other part of the query is kept. */
export function withPane(at: { pathname: string; search: string; hash: string }, path: string | null): string {
    const query = new URLSearchParams(at.search);
    if (path) query.set(PARAM, path);
    else query.delete(PARAM);
    const search = query.toString();
    return `${at.pathname}${search ? `?${search}` : ''}${at.hash}`;
}

/** Screens of the app's own that never open in a window of their own (windows.rs refuses them too). */
const NOT_ITEMS = new Set(['settings', 'search', 'studio', 'sign-in', 'auth', 'recover-account', 'api', 'ui']);

/**
 * The address a link opens in a window of its own, in the app: an item's page, a conversation (`/messages/7`), a
 * profile (`/people/8`, with a section), a group (`/groups/3`); with a `#fragment`, no query, on this origin.
 */
export function windowPath(href: string, origin: string): string | null {
    let url: URL;
    try {
        url = new URL(href, origin);
    } catch {
        return null;
    }
    if (url.origin !== origin || url.search) return null;
    const m = /^\/([a-z-]+)\/(\d{1,20})(\/[a-z-]+)?\/?$/.exec(url.pathname);
    if (!m || NOT_ITEMS.has(m[1]!)) return null;
    if (url.hash && !/^#[A-Za-z0-9_-]{1,80}$/.test(url.hash)) return null;
    const path = url.pathname.replace(/\/$/, '') + url.hash;
    return path.length <= 200 ? path : null;
}

/** A key as the table writes it (`CmdOrCtrl+Enter`, `Escape`, `CmdOrCtrl+[`), read against a key press. */
export function keyMatches(spec: string, e: Pick<KeyboardEvent, 'key' | 'code' | 'metaKey' | 'ctrlKey' | 'altKey' | 'shiftKey'>, mac: boolean): boolean {
    const parts = spec.split('+');
    const key = parts.pop()!;
    const want = { cmd: false, shift: false, alt: false };
    for (const p of parts) {
        if (p === 'CmdOrCtrl') want.cmd = true;
        else if (p === 'Shift') want.shift = true;
        else if (p === 'Alt') want.alt = true;
        else return false;
    }
    const cmd = mac ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey;
    const none = !e.metaKey && !e.ctrlKey;
    if (want.cmd ? !cmd : !none) return false;
    if (want.shift !== e.shiftKey || want.alt !== e.altKey) return false;
    if (key.length === 1) {
        // A letter or a digit by its place too, on a layout whose letter there isn't Latin (Russian's).
        const code = /^[A-Z]$/i.test(key) ? `Key${key.toUpperCase()}` : /^\d$/.test(key) ? `Digit${key}` : key === '[' ? 'BracketLeft' : key === ']' ? 'BracketRight' : key === ',' ? 'Comma' : null;
        return e.key.toLowerCase() === key.toLowerCase() || (code !== null && e.code === code);
    }
    return e.key === key;
}
