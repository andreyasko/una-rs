/**
 * NEO on a una-rs server instead of UNA's api.php (`NEO_BACKEND=una-rs`).
 *
 * Pages come from una-rs's `/api/v1/layout/resolve`. NEO keeps its own chrome
 * (header, tabs, columns), and each block is one `una_rs_block` element drawn
 * by the component for its kind from typed data (`components/una-rs`); lists
 * page through una-rs cursors (`use-list.ts`). The data layer is `client.ts`.
 *
 * This module answers the few UNA calls NEO's chrome still makes: the page,
 * the site menus and the messenger's (`messenger.ts`). Other api.php calls
 * come back empty. Forms, sign-in,
 * uploads and realtime talk to una-rs directly (`components/una-rs`).
 */
import { NEO_BACKEND } from 'app/config';
import { requestedPage } from './page-request';
import type { Schema } from 'una-rs-client';
import { Platform } from 'react-native';
import { unaRsRequest } from './http';
import i18n from 'i18next';
import { catalog, plainCatalog, seedCatalog } from './i18n';
import { seededForms } from './seed';
import { askViewer, menuContent, noteViewer, storedViewer, toUser, unaRsPage, unreachable, type PageSeed } from './page';
import * as store from './store';
import { CONVO_MENU, loadMessenger } from './messenger-loader';

export { unaRsPage } from './page';
export { catalogWithPlurals, pluralLanguage, translate, type Catalog } from './i18n';

export const USES_UNA_RS = NEO_BACKEND === 'una-rs';

/** una-rs menus for the UNA menus NEO's chrome asks for. */
const MENUS: Record<string, string> = {
    sys_site: 'main',
    // The apps' tab bar has a menu of its own, as UNA's `sys_tabbar`.
    sys_tabbar: 'tabbar',
    sys_account_popup: 'account',
    // NEO's account menu (`menu_items.objects.account`), under the avatar.
    sys_account_notifications: 'account',
    sys_profile_stats: 'account',
    sys_footer: 'footer',
    // The header's Plus menu (`menu_items.objects.add`).
    sys_add_content: 'add',
};

/** The menu a `get_menu` call asks for, as NEO's menu data. */
async function fetchMenu(url: string) {
    let object = '';
    let params: any;
    try {
        const raw = new URLSearchParams(url.slice(url.indexOf('?') + 1)).getAll('params[]')[0] ?? '{}';
        const parsed = JSON.parse(raw);
        object = parsed.object ?? '';
        params = parsed.params;
    } catch {
        object = '';
    }
    // The messenger's per-conversation actions.
    if (object === CONVO_MENU) return { status: 200, data: await (await loadMessenger()).convoMenu(params) };
    // UNA's member toolbar tells NEO which header tools guests get: una-rs has search.
    if (object === 'sys_toolbar_member') return { status: 200, data: { items: [{ name: 'search' }] } };
    const name = MENUS[object];
    if (!name) return { status: 200, data: { items: [] } };
    const [items, messages] = await Promise.all([menuItems(name), catalog(i18n.language || 'en')]);
    // Labels are read straight from the catalog, so from the one where `{{` is already a brace.
    const content = menuContent(items, plainCatalog(messages));
    // UNA's account menu starts with the profile switcher, which NEO draws from this item.
    if (object === 'sys_account_notifications') {
        content.items.unshift({ id: 'switch-profile', name: 'switch-profile', title: '', link: '{switch_profile}', icon: '', subitems: [] } as (typeof content.items)[number]);
    }
    return { status: 200, data: content };
}

/** Several of NEO's menus are one una-rs menu: ask for it once a minute at most. */
const menuCache = new Map<string, { at: number; items: Promise<Schema<'MenuItem'>[]> }>();
const MENU_TTL_MS = 60_000;

/**
 * Starts the browser's caches from what a server-rendered page came with
 * (`PageSeed` in `./page`), so the header, footer and splash don't ask
 * una-rs again for what the server just asked. Only the first page counts:
 * later pages are fetched by the browser itself.
 */
let seeded = false;
export function seedFromPage(seed: PageSeed | undefined) {
    if (seeded || !seed || typeof window === 'undefined') return;
    seeded = true;
    seedCatalog(seed.locale, seed.messages);
    for (const [name, items] of Object.entries(seed.menus)) {
        if (!menuCache.has(name)) menuCache.set(name, { at: Date.now(), items: Promise.resolve(items) });
    }
    for (const [name, doc] of Object.entries(seed.forms)) seededForms.set(name, doc);
}


/** A una-rs menu's items for the viewer, cached as the header's are. */
export function rsMenu(name: string): Promise<Schema<'MenuItem'>[]> {
    return menuItems(name);
}

const askMenu = (name: string) =>
    unaRsRequest<Schema<'Menu'>>(`/api/v1/layout/menus/${name}?platform=${Platform.OS === 'web' ? 'web' : 'native'}`);

/**
 * Asks again for the menus asked for so far, whatever their age, and answers whether
 * all came. One that doesn't come stays as it was.
 */
export async function refreshMenus(): Promise<boolean> {
    const came = await Promise.all(
        [...menuCache.keys()].map(async (name) => {
            const response = await askMenu(name);
            if (response.status !== 200) return false;
            const items = response.body?.items ?? [];
            void store.setMeta('menu:' + name, items);
            menuCache.set(name, { at: Date.now(), items: Promise.resolve(items) });
            return true;
        }),
    );
    return came.every(Boolean);
}

function menuItems(name: string): Promise<Schema<'MenuItem'>[]> {
    const cached = menuCache.get(name);
    if (cached && Date.now() - cached.at < MENU_TTL_MS) return cached.items;
    const items = askMenu(name).then(async (response) => {
        if (response.status === 200) {
            const found = response.body?.items ?? [];
            void store.setMeta('menu:' + name, found);
            return found;
        }
        // Offline: the menu as last seen, and asked again next time.
        menuCache.delete(name);
        if (unreachable(response)) return (await store.getMeta<Schema<'MenuItem'>[]>('menu:' + name)) ?? [];
        return [];
    });
    menuCache.set(name, { at: Date.now(), items });
    return items;
}

/**
 * The viewer for `profile_info`, which native tabs and the counter checker ask for:
 * `data: null` for guests, as UNA answers. Anything but a 200 or 401 is an error.
 */
async function fetchViewer() {
    const [me, unread] = await askViewer();
    if (unreachable(me)) {
        // Offline: whoever used the app last, so it shows what they saw.
        const stored = await storedViewer();
        const user = toUser(stored);
        return user ? { status: 200, data: { ...user, notifications: 0 } } : {};
    }
    await noteViewer(me);
    if (me.status === 401) return { status: 200, data: null };
    if (me.status !== 200) return {};
    const user = toUser(me.body);
    if (!user) return { status: 200, data: null };
    return { status: 200, data: { ...user, notifications: unread.status === 200 ? (unread.body?.unread ?? 0) : 0 } };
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
    if (/[?&]r=system\/profile_info\//.test(url)) return fetchViewer();
    const page = requestedPage(url);
    if (page !== null) {
        const result = await unaRsPage(page);
        return { status: result.status, data: result.data };
    }
    // The messenger (`lib/una-rs/messenger.ts`), loaded for its first call.
    if (/[?&]r=bx_messenger\//.test(url)) {
        const messenger = await (await loadMessenger()).messengerFetch(url, Array.isArray(request) ? request[2] : undefined);
        if (messenger) return messenger;
    }
    // Everything else is api.php, which this mode has none of.
    return {};
}
