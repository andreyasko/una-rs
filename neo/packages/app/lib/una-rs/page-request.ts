/**
 * The page a `get_page_by_request` / `get_page_content_by_request` call asks for, with its query: the
 * native screen sends the path first and the query as a JSON object third (`components/nav/expo-screen`),
 * and a list's order and category are in that query (`?sort=top&category=7`).
 */
export function requestedPage(url: string): string | null {
    if (!/[?&]r=system\/get_page(_content)?_by_request\//.test(url)) return null;
    const params = new URLSearchParams(url.slice(url.indexOf('?') + 1)).getAll('params[]');
    const path = params[0] ? decodeURIComponent(params[0]) : 'home';
    let query = '';
    try {
        const sent: unknown = params[2] ? JSON.parse(params[2]) : null;
        if (sent && typeof sent === 'object' && !Array.isArray(sent)) {
            query = new URLSearchParams(Object.entries(sent as Record<string, unknown>).filter(([, v]) => typeof v === 'string' || typeof v === 'number').map(([k, v]) => [k, String(v)])).toString();
        }
    } catch {
        // Not a query object: the path alone.
    }
    return query && !path.includes('?') ? `${path}?${query}` : path;
}
