/** Query values only analytics read: the server's `TRACKING` (una-web's public pages), and every `utm_` one. */
const TRACKING = ['fbclid', 'gclid', 'yclid', 'mc_cid', 'mc_eid', 'ref'];
/**
 * Query values the app reads itself, which no block takes: the item open beside a list (`?pane=`, desktop/pane.tsx) and
 * which of the member's saved views the list is (`?v=`, lists/views.tsx; what the view shows is in the rest of the
 * query). Sent, each change would ask for the same page again.
 */
const OWN = ['pane', 'v'];
/** Whether the page at `path` reads `?q=` itself: the groups list's box, which asks its own endpoint. Elsewhere it searches the page's list. */
const ownWords = (path: string) => /^\/groups(\/|$)/.test(path);

/** Whether the addresses `a` and `b` are the same but for their `?q=`: the same page, where no list of it is searched by it. */
export function sameButWords(a: string, b: string): boolean {
    const bare = (at: string) => {
        const [path, query = ''] = at.split('?');
        const values = new URLSearchParams(query);
        values.delete('q');
        return `${path}?${values}`;
    };
    return bare(a) === bare(b);
}

/**
 * The address `/layout/resolve` is asked for: the path with its query's values, which go to the blocks that take
 * them (a tab's order, a category, the words its list is searched for), less those only analytics or the app itself read.
 */
export function resolveAt(path: string, search: string): string {
    const query = new URLSearchParams(search);
    for (const name of [...query.keys()]) if (name.startsWith('utm_') || TRACKING.includes(name) || OWN.includes(name) || (name === 'q' && ownWords(path))) query.delete(name);
    const rest = query.toString();
    return rest ? `${path}?${rest}` : path;
}
