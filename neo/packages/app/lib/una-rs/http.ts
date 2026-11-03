import { Platform } from 'react-native';
import { UNA_RS_URL } from 'app/config';
import { authHeaders } from './session';

export type UnaRsResponse<T> = { status: number; body: T | null };

/**
 * Where una-rs requests go. The browser uses its own origin (proxy.js forwards
 * `/api/v1/*` to una-rs with the viewer's cookies); the web server and native call
 * una-rs directly.
 */
export function base(): string {
    if (Platform.OS === 'web' && typeof window !== 'undefined') return window.location.origin;
    return UNA_RS_URL;
}

/**
 * una-rs's CSRF cookie, sent back as a header on changes made with a cookie session:
 * from the viewer's Cookie header on the web server, from `document.cookie` in the browser.
 */
export function csrfToken(cookie?: string): string {
    const jar = cookie ?? (Platform.OS === 'web' && typeof document !== 'undefined' ? document.cookie : '');
    const match = jar.match(/(?:^|;\s*)una_csrf=([^;]*)/);
    return match?.[1] ? decodeURIComponent(match[1]) : '';
}

export type UnaRsRequestOptions = {
    method?: 'GET' | 'POST' | 'PUT' | 'PATCH' | 'DELETE';
    body?: unknown;
    /** The viewer's Cookie header, when the web server calls on their behalf. */
    cookie?: string;
    signal?: AbortSignal;
};

/** A request to una-rs; `path` starts with `/api/v1`. Never throws for HTTP errors. */
export async function unaRsRequest<T>(path: string, options: UnaRsRequestOptions = {}): Promise<UnaRsResponse<T>> {
    const { method = 'GET', body, cookie, signal } = options;
    const headers: Record<string, string> = { accept: 'application/json', ...(await authHeaders()) };
    if (body !== undefined) headers['content-type'] = 'application/json';
    if (cookie) headers.cookie = cookie;
    if (method !== 'GET') {
        const token = csrfToken(cookie);
        if (token) headers['x-csrf-token'] = token;
    }
    try {
        const response = await fetch(base() + path, {
            method,
            headers,
            body: body === undefined ? undefined : JSON.stringify(body),
            credentials: 'include',
            cache: 'no-store',
            signal,
        });
        let parsed: T | null = null;
        try {
            parsed = (await response.json()) as T;
        } catch {
            parsed = null;
        }
        return { status: response.status, body: parsed };
    } catch {
        return { status: 503, body: null };
    }
}
