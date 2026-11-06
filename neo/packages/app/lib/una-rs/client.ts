/**
 * The data layer for NEO on una-rs: a typed client over the generated
 * `una-rs-client`, and the few conversions every screen needs (where an item
 * lives in NEO, image URLs, the viewer).
 */
import { Platform } from 'react-native';
import { unaRsClient, type Schema, type UnaRsClient } from 'una-rs-client';
import { UNA_RS_URL } from 'app/config';
import { authHeaders } from './session';

export type { BlockData, BlockKind, Schema, TypedBlock } from 'una-rs-client';

/** One page of a una-rs list. */
export type Page<T> = { items: T[]; next_cursor?: string | null };

/**
 * Where requests go. The browser uses its own origin (`proxy.js` forwards
 * `/api/v1/*` to una-rs with the viewer's cookies); the web server and native
 * call una-rs directly.
 */
export function apiOrigin(): string {
    if (Platform.OS === 'web' && typeof window !== 'undefined') return window.location.origin;
    return UNA_RS_URL;
}

/** una-rs's CSRF cookie, sent back on changes made with a cookie session. */
function csrfToken(cookie?: string): string {
    const jar = cookie ?? (Platform.OS === 'web' && typeof document !== 'undefined' ? document.cookie : '');
    const match = jar.match(/(?:^|;\s*)una_csrf=([^;]*)/);
    return match?.[1] ? decodeURIComponent(match[1]) : '';
}

/**
 * A typed client. On the web server pass the viewer's Cookie header so
 * una-rs answers as them.
 */
export function rsClient(cookie?: string): UnaRsClient {
    const client = unaRsClient(apiOrigin(), { cache: 'no-store' });
    client.use({
        async onRequest({ request }) {
            for (const [name, value] of Object.entries(await authHeaders())) request.headers.set(name, value);
            if (cookie) request.headers.set('cookie', cookie);
            if (request.method !== 'GET') {
                const token = csrfToken(cookie);
                if (token) request.headers.set('x-csrf-token', token);
            }
            return request;
        },
    });
    return client;
}

let shared: UnaRsClient | null = null;

/** The client for this browser or app. */
export function rs(): UnaRsClient {
    shared ??= rsClient();
    return shared;
}

/**
 * GETs a una-rs path that's already concrete (a block's `endpoint`, with its
 * query), for lists the typed client can't address by template.
 */
export async function getPath<T>(path: string, signal?: AbortSignal): Promise<T> {
    const response = await fetch(apiOrigin() + path, {
        headers: { accept: 'application/json', ...(await authHeaders()) },
        credentials: 'include',
        cache: 'no-store',
        signal,
    });
    if (!response.ok) throw new Error(`una-rs ${response.status} for ${path}`);
    return (await response.json()) as T;
}

/** `endpoint` with `cursor` set, for the next page of a list. */
export function withCursor(endpoint: string, cursor: string): string {
    return endpoint + (endpoint.includes('?') ? '&' : '?') + 'cursor=' + encodeURIComponent(cursor);
}

export type ImageSize = 'thumb' | 'medium' | 'large';

/** An image path from una-rs (`/api/v1/images/…`) as a URL this platform can load. */
export function imageUrl(path: string | null | undefined, size?: ImageSize): string {
    if (!path) return '';
    const url = size ? `${path}${path.includes('?') ? '&' : '?'}size=${size}` : path;
    return Platform.OS === 'web' ? url : UNA_RS_URL + url;
}

/** Where things live in NEO: the una-rs page paths the layout module seeds. */
export const paths = {
    profile: (id: string) => `/profiles/${id}`,
    post: (id: string) => `/posts/${id}`,
    discussion: (id: string) => `/discussions/${id}`,
    group: (id: string) => `/groups/${id}`,
    /** An item's edit page. */
    edit: (itemPath: string) => `${itemPath}/edit`,
    feedPost: (id: string) => `/feed-posts/${id}`,
    photo: (id: string) => `/photos/${id}`,
    video: (id: string) => `/videos/${id}`,
    file: (id: string) => `/files/${id}`,
    album: (id: string) => `/albums/${id}`,
    event: (id: string) => `/events/${id}`,
    /** The page of an item in a feed, by its kind. */
    item: (kind: string, id: string) => (ITEM_PAGES[kind] ? `${ITEM_PAGES[kind]}/${id}` : ''),
};

/** Where each kind of item has its page. */
const ITEM_PAGES: Record<string, string> = {
    post: '/posts',
    discussion: '/discussions',
    feed_post: '/feed-posts',
    photo: '/photos',
    video: '/videos',
    file: '/files',
    album: '/albums',
    event: '/events',
};

type Profile = Schema<'Profile'>;

/** The props NEO's `Profile` molecule takes (avatar, name, link). */
export function profileProps(profile: Profile | null | undefined) {
    if (!profile) return { id: '', display_name: '', url: '', url_avatar: '' };
    return {
        id: profile.id,
        display_name: profile.display_name,
        url: paths.profile(profile.id),
        url_avatar: imageUrl(profile.avatar, 'thumb'),
    };
}

/** Seconds since 1970, which NEO's time atom takes. */
export function unix(iso: string | null | undefined): number {
    const ms = iso ? Date.parse(iso) : NaN;
    return Number.isNaN(ms) ? 0 : Math.floor(ms / 1000);
}
