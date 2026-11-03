import { NextResponse, type NextRequest } from 'next/server';

/**
 * Studio's Content Security Policy: scripts only from this origin with a per-request
 * nonce (Next adds it to its own scripts), no framing, no plugins, connections only to
 * this origin (the API is proxied here).
 */
export function proxy(request: NextRequest) {
    const nonce = btoa(crypto.randomUUID());
    const dev = process.env.NODE_ENV !== 'production';
    const csp = [
        "default-src 'self'",
        `script-src 'self' 'nonce-${nonce}' 'strict-dynamic'${dev ? " 'unsafe-eval'" : ''}`,
        "style-src 'self' 'unsafe-inline'",
        "img-src 'self' data: blob:",
        "font-src 'self'",
        `connect-src 'self'${dev ? ' ws: wss:' : ''}`,
        "frame-ancestors 'none'",
        "base-uri 'none'",
        "form-action 'self'",
        "object-src 'none'",
    ].join('; ');
    const headers = new Headers(request.headers);
    headers.set('x-nonce', nonce);
    headers.set('content-security-policy', csp);
    const response = NextResponse.next({ request: { headers } });
    response.headers.set('content-security-policy', csp);
    response.headers.set('x-frame-options', 'DENY');
    response.headers.set('x-content-type-options', 'nosniff');
    response.headers.set('referrer-policy', 'no-referrer');
    return response;
}

export const config = {
    // Pages only: API calls are rewritten to una-rs, which sets its own headers.
    matcher: ['/((?!api/|_next/static|_next/image|favicon.ico).*)'],
};
