/**
 * NEO on a una-rs server instead of UNA's api.php (`NEO_BACKEND=una-rs`).
 *
 * Pages come from una-rs's `/api/v1/layout/resolve`. NEO keeps its own chrome
 * (header, tabs, columns), and each block is one `una_rs_block` element drawn
 * by the component for its kind from typed data (`components/una-rs`); lists
 * page through una-rs cursors (`use-list.ts`). The data layer is `client.ts`.
 *
 * This module answers the few UNA calls NEO's chrome still makes: the page,
 * site menus and sign-in. Other api.php calls come back empty. Not yet:
 * actions (reacting, commenting, posting), forms beyond sign-in, messaging,
 * uploads, realtime and native sign-in.
 */
import { NEO_BACKEND } from 'app/config';
import type { Schema } from 'una-rs-client';
import { Platform } from 'react-native';
import { unaRsRequest } from './http';
import { SESSION_CLIENT, saveSession } from './session';
import { LOGIN_FORM_URL, loginFormItem, menuContent, unaRsPage } from './page';

export { unaRsPage } from './page';

export const USES_UNA_RS = NEO_BACKEND === 'una-rs';

/** una-rs menus for the UNA menus NEO's chrome asks for. */
const MENUS: Record<string, string> = {
    sys_site: 'main',
    sys_tabbar: 'main',
    sys_account_popup: 'account',
    sys_profile_stats: 'account',
};

/** The menu a `get_menu` call asks for, as NEO's menu data. */
async function fetchMenu(url: string) {
    let object = '';
    try {
        const raw = new URLSearchParams(url.slice(url.indexOf('?') + 1)).getAll('params[]')[0] ?? '{}';
        object = JSON.parse(raw).object ?? '';
    } catch {
        object = '';
    }
    const name = MENUS[object];
    if (!name) return { status: 200, data: { items: [] } };
    return { status: 200, data: menuContent(await menuItems(name)) };
}

/** Several of NEO's menus are one una-rs menu: ask for it once a minute at most. */
const menuCache = new Map<string, { at: number; items: Promise<Schema<'MenuItem'>[]> }>();
const MENU_TTL_MS = 60_000;

function menuItems(name: string): Promise<Schema<'MenuItem'>[]> {
    const cached = menuCache.get(name);
    if (cached && Date.now() - cached.at < MENU_TTL_MS) return cached.items;
    const items = unaRsRequest<Schema<'Menu'>>(`/api/v1/layout/menus/${name}?platform=${Platform.OS === 'web' ? 'web' : 'native'}`).then((response) =>
        response.status === 200 ? (response.body?.items ?? []) : [],
    );
    menuCache.set(name, { at: Date.now(), items });
    return items;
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
    if (/[?&]r=system\/get_menu\//.test(url)) return fetchMenu(url);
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
    const result = await unaRsRequest<Schema<'LoginResult'>>('/api/v1/auth/login', {
        method: 'POST',
        body: { email, password, client: SESSION_CLIENT },
    });
    const session = result.body?.status === 'signed_in' ? result.body.session : undefined;
    if (session?.token) await saveSession(session.token);
    return result;
}

export async function unaRsSignOut() {
    const result = await unaRsRequest('/api/v1/auth/logout', { method: 'POST', body: {} });
    await saveSession(null);
    return result;
}
