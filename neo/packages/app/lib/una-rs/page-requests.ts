/**
 * Which una-rs path a NEO page is, and what the web server asks una-rs for when it renders
 * that page for a guest. The page loader (`./page`) uses them, and so does the web server's
 * guest page cache (`apps/next/lib/guest-page-cache.ts`), which checks those answers before
 * it serves a page it kept. Nothing here imports React Native, so the proxy can load it.
 */

const ALIASES: Record<string, string> = {
    '/create-account': '/register',
};

/** NEO's path for a page (`/create-account`, `/search-keyword?keyword=`) as una-rs's. */
export function alias(path: string): string {
    // UNA's search results page, which NEO's search box opens, is una-rs's `/search`.
    const keyword = path.match(/^\/search-keyword(?:\?(.*))?$/);
    if (keyword) {
        const q = new URLSearchParams(keyword[1] ?? '').get('keyword') ?? '';
        return q ? `/search?${new URLSearchParams({ q })}` : '/search';
    }
    return ALIASES[path] ?? path;
}

/** The una-rs path for NEO's `path` (`home`, `explore?x=1`), `/` for home. */
export function normalizePagePath(path: string): string {
    return alias('/' + path.replace(/^\/+/, '').replace(/^home$/, ''));
}

/** The page's `/api/v1/layout/resolve` request. */
export function resolveRequest(normalized: string, platform: 'web' | 'native'): string {
    const query = new URLSearchParams({ path: normalized, platform });
    return `/api/v1/layout/resolve?${query}`;
}

/** The menus a page's header and footer draw: everyone's, and a member's own. */
export const SEEDED_MENUS = { guest: ['main', 'footer'], member: ['main', 'footer', 'account', 'add'] };

/** A menu's request, as the page loader makes it on the web server. */
export function menuRequest(name: string): string {
    return `/api/v1/layout/menus/${encodeURIComponent(name)}?platform=web`;
}

/** The sign-in form, which the guest splash on Home draws. */
export const LOGIN_FORM_REQUEST = '/api/v1/forms/identity.login';

/**
 * What the web server asks una-rs for when it renders `normalized` for a guest, apart from
 * the page's submenu (named by the resolved page) and the catalog.
 */
export function guestPageRequests(normalized: string): string[] {
    return [
        resolveRequest(normalized, 'web'),
        ...SEEDED_MENUS.guest.map(menuRequest),
        ...(normalized === '/' ? [LOGIN_FORM_REQUEST] : []),
    ];
}
