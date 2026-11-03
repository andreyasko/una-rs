/**
 * Pilot: NEO on a una-rs server instead of UNA's api.php (`NEO_BACKEND=una-rs`).
 *
 * Pages come from una-rs's `/api/v1/layout/resolve` and lists page through its
 * cursor-paginated endpoints, both shaped as the UNA data NEO's elements and units
 * render (see `page.ts`, `units.ts`). Other api.php calls aren't available in this mode
 * and come back empty, which NEO shows as missing data.
 *
 * Covered: pages, menus, lists of posts, discussions, groups, feeds, comments and
 * notifications, post and discussion views, and the signed-in viewer. Not yet: forms,
 * actions (reacting, commenting, posting), messaging, uploads, and native sign-in.
 */
import { NEO_BACKEND } from 'app/config';
import type { Schema } from 'una-rs-client';
import { unaRsRequest } from './http';
import { LOGIN_FORM_URL, loginFormItem, unaRsPage } from './page';
import {
    activityUnit,
    commentUnit,
    discussionUnit,
    groupUnit,
    notificationUnit,
    postUnit,
    type ContentUnit,
} from './units';

export { unaRsPage } from './page';

export const USES_UNA_RS = NEO_BACKEND === 'una-rs';

/** Marks a `request_url` that pages through a una-rs endpoint. */
const LIST_PREFIX = 'una-rs:';

type Page<T> = { items: T[]; next_cursor?: string | null };

/** The unit mapper for a list endpoint. */
function unitsFor(endpoint: string): ((item: any) => ContentUnit) | null {
    const path = endpoint.split('?')[0] ?? '';
    if (/^\/api\/v1\/feeds\//.test(path) || /\/timeline$/.test(path)) return activityUnit;
    if (/\/comments$/.test(path)) return commentUnit;
    if (path === '/api/v1/posts') return postUnit;
    if (path === '/api/v1/discussions') return discussionUnit;
    if (path === '/api/v1/groups') return groupUnit;
    if (path === '/api/v1/notifications') return notificationUnit;
    return null;
}

/**
 * One page of a una-rs list in the envelope `fetchUniListData` reads. NEO appends
 * `{"params": …}` to the `request_url`; its `start` carries una-rs's cursor.
 */
async function fetchUnaRsList(url: string) {
    const rest = url.slice(LIST_PREFIX.length);
    const split = rest.indexOf('{"params"');
    const endpoint = split >= 0 ? rest.slice(0, split) : rest;
    let params: Record<string, any> = {};
    try {
        params = split >= 0 ? JSON.parse(decodeURIComponent(rest.slice(split))).params ?? {} : {};
    } catch {
        params = {};
    }
    const mapper = unitsFor(endpoint);
    const cursor = typeof params.start === 'string' ? params.start : '';
    const target = cursor
        ? endpoint + (endpoint.includes('?') ? '&' : '?') + 'cursor=' + encodeURIComponent(cursor)
        : endpoint;
    const response = await unaRsRequest<Page<unknown>>(target);
    const page = response.body;
    if (!mapper || response.status !== 200 || !page) return { status: response.status, data: [] };
    const next = page.next_cursor ?? null;
    return {
        status: 200,
        data: [{
            id: 1,
            type: 'browse',
            data: {
                data: page.items.map(mapper),
                params: { ...params, start: next ?? '' },
                cursor: next,
                unit: 'general-content-list',
                module: 'una_rs',
                request_url: url,
            },
        }],
    };
}

/** The page path a `get_page_by_request` / `get_page_content_by_request` call asks for. */
function requestedPage(url: string): string | null {
    if (!/[?&]r=system\/get_page(_content)?_by_request\//.test(url)) return null;
    const query = url.slice(url.indexOf('?') + 1);
    const first = new URLSearchParams(query).getAll('params[]')[0];
    return first ?? 'home';
}

/**
 * Answers a fetcher request from una-rs in pilot mode, or returns undefined when the
 * request isn't one una-rs handles (the caller then goes on as usual).
 */
export async function unaRsFetch(request: unknown): Promise<any | undefined> {
    if (!USES_UNA_RS) return undefined;
    const url = Array.isArray(request) ? request[0] : request;
    if (typeof url !== 'string') return undefined;
    if (url.startsWith(LIST_PREFIX)) return fetchUnaRsList(url);
    if (url.startsWith(LOGIN_FORM_URL)) {
        const body = Array.isArray(request) ? request[2] : null;
        return body ? signIn(body) : { status: 200, data: [loginFormItem()] };
    }
    const page = requestedPage(url);
    if (page !== null) {
        const result = await unaRsPage(decodeURIComponent(page));
        return { status: result.status, data: result.data };
    }
    // Everything else is api.php, which this mode has none of.
    return {};
}

/** The login form's submit: a redirect home when una-rs signs the viewer in, else the form with an error. */
async function signIn(body: unknown) {
    const form = body instanceof FormData ? body : null;
    const email = String(form?.get('ID') ?? '');
    const password = String(form?.get('Password') ?? '');
    const result = await unaRsSignIn(email, password);
    const status = (result.body as any)?.status;
    if (result.status === 200 && status === 'signed_in') {
        return { status: 200, data: [{ id: 1, type: 'redirect', data: { uri: '/' } }] };
    }
    const message = status === 'two_factor_required'
        ? 'Two-factor sign-in isn\'t in this preview yet.'
        : result.status === 429
            ? 'Too many attempts. Try again later.'
            : 'The email or password is wrong.';
    return { status: 200, data: [loginFormItem(message, email)] };
}

/** The signed-in viewer's una-rs session, for sign-in and sign-out in pilot mode. */
export async function unaRsSignIn(email: string, password: string) {
    return unaRsRequest<Schema<'LoginResult'>>('/api/v1/auth/login', {
        method: 'POST',
        body: { email, password, client: 'web' },
    });
}

export async function unaRsSignOut() {
    return unaRsRequest('/api/v1/auth/logout', { method: 'POST', body: {} });
}
