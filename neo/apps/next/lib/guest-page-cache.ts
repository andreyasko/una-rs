/**
 * Pages for guests, kept as HTML (una-rs only). A guest's page is the same for every guest
 * with the same language, so the web server keeps the HTML it rendered and serves it again
 * instead of rendering it per request.
 *
 * A kept page is served only while una-rs still answers what it was built from: before each
 * serve, the page's una-rs requests (the resolved page with its blocks' first pages, the
 * header's and footer's menus, the splash's sign-in form, the page's submenu) are asked
 * again with `If-None-Match`, and any answer other than `304` drops the page. Changes una-rs
 * doesn't tag that way (the catalog, settings read from the build) show within `MAX_AGE_MS`.
 *
 * A miss renders as usual; the kept copy is made afterwards by asking this server for the
 * page again with `FILL_HEADER`, which the proxy passes straight through.
 */
// Nothing is imported, so `node --test` runs this file as it is; the proxy passes in what
// the page loader asks una-rs for (app/lib/una-rs/page-requests).

/** Longest a kept page is served, however una-rs answers. */
export const MAX_AGE_MS = 60_000;
/** A page checked this recently is served without asking una-rs again. */
export const CHECKED_FOR_MS = 1_000;
const MAX_PAGES = 300;
const MAX_PAGE_BYTES = 1024 * 1024;

/** Marks this server's own request for a page it is about to keep. */
export const FILL_HEADER = 'x-neo-guest-fill';

/** Query parameters that never change the page; the page shell leaves them out too. */
const TRACKING_PARAM = /^(utm_.*|fbclid|gclid|igshid|mc_cid|mc_eid|_rsc)$/i;

/** una-rs's session cookie and its script-readable CSRF copy. */
const SESSION_COOKIES = ['una_session', 'una_csrf'];

/** Pages that do something rather than show something. */
const NEVER = /^\/(logout|oauth|messenger)(\/|$)/;

type Dependency = { path: string; etag: string };

type KeptPage = {
    html: string;
    headers: Record<string, string>;
    dependencies: Dependency[];
    storedAt: number;
    checkedAt: number;
};

/** What a request needs to say for its page to be kept or served. */
export type GuestRequest = {
    method: string;
    pathname: string;
    search: string;
    /** The request's own headers (lower-case names). */
    header: (name: string) => string | null;
    /** The request's cookies by name. */
    cookieNames: string[];
    /** The page's language, as the layout picks it. */
    lang: string;
};

export type Fetcher = (url: string, init?: { headers?: Record<string, string> }) => Promise<{
    status: number;
    headers: { get(name: string): string | null; has(name: string): boolean };
    text(): Promise<string>;
    json(): Promise<unknown>;
}>;

/**
 * The page key for a guest's request for a page, or null when this request must render:
 * a signed-in viewer (una-rs's `una_session` or `una_csrf` cookie), a client-side navigation or prefetch
 * (React Server Components), a request for anything but HTML, a page that acts.
 */
export function guestPageKey(request: GuestRequest, fillToken: string): string | null {
    if (request.method !== 'GET') return null;
    if (request.header(FILL_HEADER) === fillToken) return null;
    // Either of una-rs's cookies is a session: the script-readable copy can go missing alone.
    if (request.cookieNames.some((name) => SESSION_COOKIES.includes(name))) return null;
    if (request.header('rsc') || request.header('next-router-prefetch') || request.header('next-action')) return null;
    const accept = request.header('accept') || '';
    if (!accept.includes('text/html')) return null;
    // Encoded paths are left alone: the page shell decodes them on its own terms.
    if (request.pathname.includes('%') || request.pathname.includes('.')) return null;
    const pathname = request.pathname === '/' ? '/home' : request.pathname;
    if (NEVER.test(pathname)) return null;
    return `${request.lang}|${pathname}${pageSearch(request.search)}`;
}

/** The query as the page shell passes it on: tracking parameters dropped. */
function pageSearch(search: string): string {
    const query = new URLSearchParams();
    for (const [key, value] of new URLSearchParams(search)) {
        if (!TRACKING_PARAM.test(key)) query.append(key, value);
    }
    const rest = query.toString();
    return rest ? '?' + rest : '';
}

/** A page key's page as the page shell names it (`home`, `explore?x=1`). */
function pageOf(key: string): string {
    return key.slice(key.indexOf('|') + 1).replace(/^\//, '');
}

export function createGuestPageCache(options: {
    unaRsUrl: string;
    fetcher: Fetcher;
    /** What the page loader asks una-rs for when it renders a page (`home`) for a guest, the resolved page first. */
    pageRequests: (page: string) => string[];
    /** The request for a page's submenu, named by its resolved page. */
    menuRequest: (name: string) => string;
    now?: () => number;
}) {
    const { unaRsUrl, fetcher, pageRequests, menuRequest } = options;
    const now = options.now ?? (() => Date.now());
    const pages = new Map<string, KeptPage>();
    const filling = new Map<string, Promise<void>>();

    const unaRs = (path: string, etag?: string) =>
        fetcher(unaRsUrl + path, { headers: { accept: 'application/json', ...(etag ? { 'if-none-match': etag } : {}) } });

    /** Whether una-rs still answers each of `dependencies` as it did. */
    async function unchanged(dependencies: Dependency[]): Promise<boolean> {
        try {
            const answers = await Promise.all(dependencies.map((d) => unaRs(d.path, d.etag)));
            return answers.every((r, i) => r.status === 304 || (r.status === 200 && r.headers.get('etag') === dependencies[i]!.etag));
        } catch {
            return false;
        }
    }

    /** The kept page for `key`, or null when there is none or una-rs has moved on. */
    async function get(key: string): Promise<{ html: string; headers: Record<string, string> } | null> {
        const page = pages.get(key);
        if (!page) return null;
        const at = now();
        if (at - page.storedAt > MAX_AGE_MS) {
            pages.delete(key);
            return null;
        }
        if (at - page.checkedAt > CHECKED_FOR_MS) {
            if (!(await unchanged(page.dependencies))) {
                if (pages.get(key) === page) pages.delete(key);
                return null;
            }
            page.checkedAt = now();
        }
        // Most recently used last, so the oldest goes first when the cache is full.
        pages.delete(key);
        pages.set(key, page);
        return { html: page.html, headers: page.headers };
    }

    /**
     * Keeps `key`'s page: asks una-rs what the page is built from (noting each answer's tag),
     * then asks `render` for the HTML. Tags are taken first, so a change in between drops the
     * page at its next check rather than keeping it stale. Once per key at a time.
     */
    function fill(key: string, render: () => ReturnType<Fetcher>): Promise<void> {
        const running = filling.get(key);
        if (running) return running;
        const job = (async () => {
            const dependencies: Dependency[] = [];
            for (const [index, path] of pageRequests(pageOf(key)).entries()) {
                const r = await unaRs(path);
                const etag = r.headers.get('etag');
                if (r.status !== 200 || !etag) return;
                dependencies.push({ path, etag });
                // The resolved page names its submenu, which the page loader asks for too.
                if (index === 0) {
                    const body = (await r.json()) as { submenu?: string | null } | null;
                    if (body?.submenu) {
                        const menu = await unaRs(menuRequest(body.submenu));
                        const menuTag = menu.headers.get('etag');
                        if (menu.status !== 200 || !menuTag) return;
                        dependencies.push({ path: menuRequest(body.submenu), etag: menuTag });
                    }
                }
            }
            const response = await render();
            const type = response.headers.get('content-type') || '';
            if (response.status !== 200 || !type.startsWith('text/html') || response.headers.has('set-cookie')) return;
            const html = await response.text();
            if (html.length > MAX_PAGE_BYTES) return;
            const headers: Record<string, string> = { 'content-type': type };
            const link = response.headers.get('link');
            if (link) headers.link = link;
            pages.delete(key);
            pages.set(key, { html, headers, dependencies, storedAt: now(), checkedAt: now() });
            while (pages.size > MAX_PAGES) pages.delete(pages.keys().next().value!);
        })()
            .catch(() => {})
            .finally(() => filling.delete(key));
        filling.set(key, job);
        return job;
    }

    return { get, fill, size: () => pages.size };
}
