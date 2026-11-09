import { NextResponse } from 'next/server'
import { APP_URL, UNA_URL, UNA_API_KEY, MULTITENANT, NEO_BACKEND, UNA_RS_URL, joinUnaUrl } from 'app/config';
import { dropForeignClientHeaders, resolveEdge } from './lib/client-headers';
import { resolveRequestTenant } from './lib/request-tenant';
import {
    SESSION_TOUCH_PATH, SESSION_TOUCH_TIMEOUT_MS,
    applySetCookies, hasStaleSessionMark, needsSessionTouch, sessionMarkAge, sessionMarkCookie,
} from './lib/session-touch';
import { dropTenantHeaders } from './lib/tenant';
import { FILL_HEADER, createGuestPageCache, guestPageKey } from './lib/guest-page-cache';
import { resolveLangCode } from './lib/resolve-lang';
import { guestPageRequests, menuRequest, normalizePagePath } from 'app/lib/una-rs/page-requests';

export const config = {
    // Skip public files: exact names, or folders ending in `/`. A prefix such as
    // `manifest.json` would skip any path that starts with it, page routes included.
    // Skip /.well-known/* so Digital Asset Links / AASA hit App Router routes
    // directly (no 404, no UNA rewrite).
    // Skip Next's own assets. A matched proxy marks the response dynamic, so
    // self-hosted `next start` drops `Cache-Control: public, max-age=31536000, immutable`
    // on hashed chunks. `_next/image` is the optimizer; `_next/webpack-hmr` is dev HMR.
    matcher: ["/((?!(?:sw\\.js|logo192\\.png|loader\\.svg|favicon\\.ico|favicon\\.svg|manifest\\.json)$|(?:_next/image|_next/webpack-hmr)(?:/|$)|(?:_next/static|static|lucide|_vercel|\\.well-known)/).*)"],
    //runtime: 'experimental-edge',
};

// Guests' pages kept as HTML (una-rs only; lib/guest-page-cache). On in production builds;
// NEO_GUEST_PAGE_CACHE=1 or 0 turns it on or off anywhere.
const GUEST_PAGE_CACHE = NEO_BACKEND === 'una-rs' && (process.env.NEO_GUEST_PAGE_CACHE
    ? process.env.NEO_GUEST_PAGE_CACHE === '1'
    : process.env.NODE_ENV === 'production');
const guestPages = GUEST_PAGE_CACHE ? createGuestPageCache({
    unaRsUrl: UNA_RS_URL,
    fetcher: (url, init) => fetch(url, { ...init, cache: 'no-store' }),
    pageRequests: (page) => guestPageRequests(normalizePagePath(page)),
    menuRequest,
}) : null;
// This server's own request for a page it keeps carries this; the proxy lets it render.
const FILL_TOKEN = crypto.randomUUID();

/** The kept guest page for this request, or null; starts keeping it when it isn't kept yet. */
async function guestPage(request, event) {
    if (!guestPages) return null;
    const lang = resolveLangCode(request.headers.get('cookie') || '', request.headers.get('accept-language') || '');
    const key = guestPageKey({
        method: request.method,
        pathname: request.nextUrl.pathname,
        search: request.nextUrl.search,
        header: (name) => request.headers.get(name),
        cookieNames: request.cookies.getAll().map((c) => c.name),
        lang,
    }, FILL_TOKEN);
    if (!key) return null;
    const kept = await guestPages.get(key);
    if (kept) return kept;
    // Rendered again on this server, not through the public address.
    const self = `http://127.0.0.1:${process.env.PORT || request.nextUrl.port || 3000}`;
    event.waitUntil(guestPages.fill(key, () => fetch(self + request.nextUrl.pathname + request.nextUrl.search, {
        headers: {
            accept: 'text/html',
            'accept-language': request.headers.get('accept-language') || '',
            // Only the page's language goes along: a kept page is built from nobody's cookies.
            cookie: 'neo_lang_code=' + encodeURIComponent(lang),
            [FILL_HEADER]: FILL_TOKEN,
        },
        cache: 'no-store',
    })));
    return null;
}

/** Cache headers for a page every guest sees the same way: the CDN may keep it too. */
function setGuestCacheHeaders(headers) {
    headers.set('Cache-Control', 'public, s-maxage=1')
    headers.set('CDN-Cache-Control', 'public, s-maxage=60')
    headers.set('Vercel-CDN-Cache-Control', 'public, s-maxage=3600')
}

// The CDN or proxy in front of NEO, whose address and location headers UNA may read.
const EDGE = resolveEdge(process.env);

/**
 * Request headers for a Next route (page, icon and image APIs): the client's, without any
 * `x-tenant-*`. The tenant isn't passed on in headers; the page resolves it from the Host
 * header itself (lib/tenant.ts).
 */
function routeRequestHeaders(request) {
    return dropTenantHeaders(new Headers(request.headers));
}

// The app's own host (APP_URL), lower-cased with its port; empty when APP_URL is unset.
const APP_HOST = (() => {
    try {
        return new URL(APP_URL).host.toLowerCase();
    } catch {
        return '';
    }
})();

/**
 * `www.<APP_HOST>` gets a permanent redirect to the same path on APP_URL, so the site has
 * one address (unacms.app serves both hosts). Null for every other host, and when APP_URL
 * is itself a www host.
 */
function wwwRedirect(request) {
    if (!APP_HOST || APP_HOST.startsWith('www.')) return null;
    const host = String(request.headers.get('host') || '').toLowerCase();
    if (host !== `www.${APP_HOST}`) return null;
    return NextResponse.redirect(new URL(request.nextUrl.pathname + request.nextUrl.search, APP_URL), 308);
}

function cookieHeaderFromRequest(request) {
    let cookieString = '';
    request.cookies.getAll().forEach((item) => {
        cookieString += item.name + '=' + encodeURIComponent(item.value) + '; ';
    });
    return cookieString;
}

/**
 * Asks UNA to repeat the session cookie before a page (see lib/session-touch). Returns the
 * `Set-Cookie` lines UNA sent and whether it answered.
 */
async function touchUnaSession(request, tenant) {
    try {
        const res = await fetch(joinUnaUrl(SESSION_TOUCH_PATH, tenant ? tenant.unaUrl : UNA_URL), {
            headers: {
                authorization: `Bearer ${tenant ? tenant.unaApiKey : UNA_API_KEY}`,
                cookie: request.headers.get('cookie') || '',
            },
            cache: 'no-store',
            redirect: 'manual',
            signal: AbortSignal.timeout(SESSION_TOUCH_TIMEOUT_MS),
        });
        res.body?.cancel().catch(() => {});
        const setCookies = res.headers.getSetCookie();
        // An error page without cookies (502 from a proxy) is a failed touch, retried sooner.
        return { ok: res.ok || setCookies.length > 0, setCookies };
    } catch {
        return { ok: false, setCookies: [] };
    }
}

/**
 * Page request headers and the response cookies for the session touch: UNA's `Set-Cookie`
 * goes to the browser and into the forwarded `Cookie` header, so the page sees it too.
 */
async function withSessionTouch(request, tenant, headers) {
    const secure = (request.headers.get('x-forwarded-proto') || request.nextUrl.protocol).startsWith('https');
    if (!needsSessionTouch(request.cookies)) {
        return { headers, setCookies: hasStaleSessionMark(request.cookies) ? [sessionMarkCookie(0, secure)] : [] };
    }

    const { ok, setCookies } = await touchUnaSession(request, tenant);
    if (setCookies.length) {
        headers.set('cookie', applySetCookies(headers.get('cookie') || '', setCookies));
    }
    const mark = sessionMarkCookie(sessionMarkAge(ok, setCookies), secure);
    return { headers, setCookies: [...setCookies, mark] };
}

function sysAiChatPath(pathname) {
    const match = String(pathname || '').match(/^\/sys-ai-chat\/([^/]+)\/?$/);
    if (!match?.[1]) return null;
    return `/sys-ai-chat/${match[1]}`;
}

/** Same-origin proxy to UNA (PHP APIs and sys-ai-chat SSE), forwarding session cookies. */
function rewriteToUna(request, tenant, unaPath) {
    let unaUrl = UNA_URL;
    let unaApiKey = UNA_API_KEY;
    if (MULTITENANT && tenant == null) {
        return new NextResponse('Tenant not found', { status: 404 });
    }
    if (tenant) {
        unaUrl = tenant.unaUrl;
        unaApiKey = tenant.unaApiKey;
    }

    // UNA trusts the visitor's address and location headers on requests with the API key:
    // pass only those the edge set, not ones the browser added.
    const tmpHeaders = dropTenantHeaders(dropForeignClientHeaders(new Headers(request.headers), EDGE));
    tmpHeaders.set('authorization', `Bearer ${unaApiKey}`);
    tmpHeaders.set('cookie', cookieHeaderFromRequest(request));

    const unaTarget = joinUnaUrl(unaPath, unaUrl) + new URL(request.url).search;
    return NextResponse.rewrite(unaTarget, {
        request: {
            headers: tmpHeaders,
        },
    });
}

export async function proxy(request, event) {    
    // Main middleware entry: decide how to rewrite incoming requests.
    const pathname = request.nextUrl.pathname;

    const redirect = wwwRedirect(request);
    if (redirect) return redirect;

    // Early return for static files and source maps - return 404 immediately without rendering
    const staticExtensions = ['.map'];
    const isSourceMap = staticExtensions.some(ext => pathname.endsWith(ext));
    const isWellKnown = pathname.startsWith('/.well-known/');
    // Android App Links + iOS Universal Links verification files must be publicly
    // reachable (no redirects, application/json). Do not 404 these paths.
    const isDigitalAssetLinks =
        pathname === '/.well-known/assetlinks.json' ||
        pathname === '/.well-known/apple-app-site-association' ||
        pathname === '/apple-app-site-association';

    if (isDigitalAssetLinks) {
        const res = NextResponse.next({ request: { headers: routeRequestHeaders(request) } });
        res.headers.set('Content-Type', 'application/json');
        return res;
    }

    if (isSourceMap || isWellKnown) {
        // Return 404 directly without any processing or rendering
        return new NextResponse(null, { status: 404 });
    }

    // serve images proxy as it is
    if (pathname.includes('/api/image')) {
        return NextResponse.next({ request: { headers: routeRequestHeaders(request) } });
    }

    // Pilot (NEO_BACKEND=una-rs): the browser's una-rs calls, with the viewer's cookies.
    // una-rs needs no API key; its own session and CSRF cookies are on this origin.
    if (NEO_BACKEND === 'una-rs' && pathname.startsWith('/api/v1/')) {
        const rsHeaders = dropForeignClientHeaders(new Headers(request.headers), EDGE);
        rsHeaders.delete('authorization');
        rsHeaders.set('cookie', cookieHeaderFromRequest(request));
        return NextResponse.rewrite(UNA_RS_URL + pathname + request.nextUrl.search, {
            request: { headers: rsHeaders },
        });
    }

    const tenant = await resolveRequestTenant(request.headers.get("host"));

    // Nothing goes to UNA on una-rs: not its agents' chat, not its .php endpoints.
    if (NEO_BACKEND === 'una-rs' && (sysAiChatPath(pathname) || pathname.includes('.php'))) {
        return new NextResponse(null, { status: 404 });
    }

    // Pretty URL for UNA Agents chat (GET hydrate JSON + POST AG-UI SSE).
    // Not a .php path, so it would otherwise hit the Next catch-all page.
    const aiChatPath = sysAiChatPath(pathname);
    if (aiChatPath) {
        return rewriteToUna(request, tenant, aiChatPath);
    }

    // If the request is NOT targeting a PHP endpoint, handle it as a regular
    // page or an internal asset (icons) served by this Next.js app.
    if (!request.nextUrl.pathname.includes('.php')) {

        if (tenant == null && MULTITENANT && !request.nextUrl.pathname.includes('static')) {
            // rewrite to specific page where new tenant can be created
            // return NextResponse.rewrite(new URL(`/new-tenant`, request.url));
            return NextResponse.redirect(new URL('http://localhost:4000'), 307); // temporary redirect
        }        

        // A normal page. The page reads the viewer's cookies from its own request
        // (`headers()`), so they are never copied into the URL.
        if (!request.nextUrl.pathname.includes('.icon')) {
            const kept = await guestPage(request, event);
            if (kept) {
                const response = new NextResponse(kept.html, { status: 200, headers: kept.headers });
                setGuestCacheHeaders(response.headers);
                response.headers.set('x-neo-guest-page', 'kept');
                return response;
            }
            // Map root URL `/` to `/home` for downstream routing.
            const pathname = request.nextUrl.pathname == '/' ? '/home' : request.nextUrl.pathname;
            const url = request.nextUrl.origin + pathname + request.nextUrl.search;

            // una-rs sessions slide on their own; UNA's touch_session isn't there to call.
            const { headers, setCookies } = NEO_BACKEND === 'una-rs'
                ? { headers: routeRequestHeaders(request), setCookies: [] }
                : await withSessionTouch(request, tenant, routeRequestHeaders(request));
            const response = NextResponse.rewrite(new URL(url), {
                request: { headers },
            });
            for (const cookie of setCookies) response.headers.append('set-cookie', cookie);
            if (request.cookies.getAll().length === 0) {
                // Guests see the same page: let the CDN cache it.
                setGuestCacheHeaders(response.headers)
            }
            return response
        }
        else{
            // Path contains `.icon` — rewrite to internal `/api/icon` route,
            // preserving the original query string.
            const url = new URL(request.url);
            const iconApiUrl = new URL('/api/icon', request.url);
            iconApiUrl.search = url.search;
            return NextResponse.rewrite(iconApiUrl, {
                request: { headers: routeRequestHeaders(request) },
            });
        }
    }
    else {
        const url = new URL(request.url);

        // Join without creating `//api.php` — UNA nginx 308s double-slash URLs,
        // and that relative Location breaks browser fetch through the proxy.
        // Use joinUnaUrl so tenant unaUrl and default UNA_URL share the same rules.
        const unaPath = request.nextUrl.pathname.replace('/api/', '/');

        // Stripe Embedded Checkout return_url: browser lands on this API URL and
        // would otherwise see raw JSON. Serve a tiny HTML bridge that re-fetches
        // the same URL as XHR (rewrite below) and redirects to data.url.
        const apiMethod = url.searchParams.get('r') || '';
        const isCheckoutReturn =
            apiMethod.includes('initialize_checkout_api') &&
            url.searchParams.has('session_id');
        const fetchMode = request.headers.get('sec-fetch-mode') || '';
        const isXhr =
            request.headers.get('x-neo-checkout-return') === '1' ||
            fetchMode === 'cors' ||
            fetchMode === 'same-origin';

        if (isCheckoutReturn && !isXhr) {
            const html = `<!DOCTYPE html><html><head><meta charset="utf-8"><title>Redirecting…</title></head><body>
<script>
(async function () {
  try {
    var res = await fetch(location.pathname + location.search, {
      credentials: 'same-origin',
      headers: {
        'Accept': 'application/json',
        'X-Neo-Checkout-Return': '1'
      },
      cache: 'no-store'
    });
    var payload = await res.json();
    var next = payload && payload.data && payload.data.url;
    if (typeof next === 'string' && next.length) {
      location.replace(next);
      return;
    }
    document.body.textContent = JSON.stringify(payload);
  } catch (e) {
    document.body.textContent = String(e && e.message ? e.message : e);
  }
})();
</script>
<noscript>JavaScript is required to complete checkout.</noscript>
</body></html>`;
            return new NextResponse(html, {
                status: 200,
                headers: {
                    'content-type': 'text/html; charset=utf-8',
                    'cache-control': 'no-store',
                },
            });
        }

        // Rewrite the request to the UNA backend URL, replacing a local
        // `/api/` prefix with the UNA path and forwarding the modified headers.
        return rewriteToUna(request, tenant, unaPath);
    }
}
