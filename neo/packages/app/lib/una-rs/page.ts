/**
 * una-rs pages as UNA page JSON. `/api/v1/layout/resolve` returns the page with each
 * block's first page of data; this turns it into `PageData` NEO's layouts already
 * render: blocks keyed by cell, each with content items of a registered element type.
 */
import { Platform } from 'react-native';
import type { Schema } from 'una-rs-client';
import type { PageData, PageElement } from 'app/lib/util/page-data';
import { unaRsRequest } from './http';
import { saveSession } from './session';
import { imageUrl } from './client';

type ResolvedPage = Schema<'ResolvedPage'>;
type ResolvedBlock = Schema<'ResolvedBlock'>;

/** una-rs layout cells to the cells NEO renders for parsed layouts. */
const CELLS: Record<string, Record<string, string>> = {
    single: { main: 'cell_center' },
    sidebar_right: { main: 'cell_center', side: 'cell_right' },
    sidebar_left: { side: 'cell_left', main: 'cell_center' },
    three_columns: { left: 'cell_left', main: 'cell_center', right: 'cell_right' },
};

const LAYOUTS: Record<string, string> = {
    single: 'layout_bar_right',
    sidebar_right: 'layout_bar_right',
    sidebar_left: 'layout_bar_left',
    three_columns: 'layout_3_columns',
};

/** Views of one item: a 404 there is the page's 404. */
const ITEM_VIEWS = ['posts.view', 'discussions.view', 'groups.view', 'identity.profile'];

/** A page URI of its own, so NEO's special layouts for UNA's `home`, `login`, ... stay out. */
function pageUri(pattern: string): string {
    const slug = pattern.replace(/[{}]/g, '').replace(/\//g, '-').replace(/^-|-$/g, '');
    return 'rs-' + (slug || 'home');
}

/** `house` → `House`: Lucide names. */
function lucide(icon?: string | null): string {
    return (icon || 'circle')
        .split('-')
        .map((part) => part.charAt(0).toUpperCase() + part.slice(1))
        .join('');
}

function linkOf(target: any): string {
    if (target?.type === 'route') return target.path;
    if (target?.type === 'url') return target.href;
    return '';
}

/**
 * A menu item's name as NEO matches it: the last part of its translation key
 * (`menu.home` → `home`), which is how NEO's navbar spots the Home it adds itself.
 */
function itemName(item: { label: string; label_key?: string | null }): string {
    return (item.label_key || item.label).split('.').pop() || item.label;
}

/** A una-rs menu as the `menu` element's content. */
export function menuContent(items: Schema<'MenuItem'>[]) {
    return {
        items: items.map((item: any) => ({
            id: item.id,
            name: itemName(item),
            title: item.label,
            link: linkOf(item.target),
            icon: lucide(item.icon),
            subitems: (item.children ?? []).map((child: any) => ({
                id: child.id,
                name: itemName(child),
                title: child.label,
                link: linkOf(child.target),
                icon: lucide(child.icon),
            })),
        })),
    };
}

/** Block kinds that list items: they draw their own title and cards. */
function isList(block: ResolvedBlock): boolean {
    return block.paged || block.kind === 'notify.list';
}

/**
 * One block as a page element: a single `una_rs_block` item carrying the
 * resolved block, drawn by the component for its kind (`components/una-rs`).
 */
function toElement(block: ResolvedBlock): PageElement | null {
    if (block.error) return null;
    const list = isList(block);
    return {
        id: 'rs' + block.id,
        source: 'una-rs:' + block.kind,
        module: 'una_rs',
        title: block.title,
        // Lists skip the block surface; views get one, titled when the block has a title.
        designbox_id: list ? 0 : block.title ? 11 : 13,
        config_api: '',
        menu: '',
        hidden_on: '',
        content_empty: '',
        content: [{ id: 1, type: 'una_rs_block', data: block }],
    };
}

/** UNA's module for the item a page shows; NEO names the page after it ("X's post"). */
function pageModule(page: ResolvedPage): string {
    const views: Record<string, string> = {
        'posts.view': 'bx_posts',
        'discussions.view': 'bx_forum',
        'groups.view': 'bx_groups',
        'identity.profile': 'bx_persons',
    };
    for (const cell of page.cells) {
        for (const block of cell.blocks) {
            const module = views[block.kind];
            if (module) return module;
        }
    }
    return 'una_rs';
}

function onlyForms(page: ResolvedPage): boolean {
    const blocks = page.cells.flatMap((cell) => cell.blocks);
    return blocks.length > 0 && blocks.every((b) => b.kind === 'layout.form');
}

/** Whether the page shows one item (a post, a profile …), which draws its own heading. */
function showsItem(page: ResolvedPage): boolean {
    return page.cells.some((cell) => cell.blocks.some((b) => ITEM_VIEWS.includes(b.kind)));
}

/**
 * The title of the page: its own, else the item it shows, else one made from
 * its translation key (`page.posts` → "Posts") until NEO has una-rs's
 * translations.
 */
function pageTitle(page: ResolvedPage): string {
    if (page.title) return page.title;
    for (const cell of page.cells) {
        for (const block of cell.blocks) {
            const data: any = block.data;
            if (ITEM_VIEWS.includes(block.kind) && data) return data.title ?? data.display_name ?? '';
        }
    }
    const key = page.title_key?.split('.').pop() ?? '';
    return key ? key.charAt(0).toUpperCase() + key.slice(1).replace(/_/g, ' ') : '';
}

/** The signed-in viewer as UNA's `user`, or undefined for guests. */
export function toUser(me: Schema<'Me'> | null) {
    if (!me) return undefined;
    const profile: any = me.profiles?.find((p: any) => p.id === me.active_profile_id) ?? me.profiles?.[0];
    if (!profile) return undefined;
    return {
        id: profile.id,
        account_id: (me.account as any)?.id,
        display_name: profile.display_name,
        url: `/profiles/${profile.id}`,
        // NEO reads both names.
        avatar: imageUrl(profile.avatar, 'thumb'),
        url_avatar: imageUrl(profile.avatar, 'thumb'),
        email: (me.account as any)?.email ?? '',
        // A site that requires confirmed emails gives the account only `unconfirmed` until then.
        confirmed: !(me.roles ?? []).includes('unconfirmed'),
        confirm_pending: false,
        profile_required: false,
        informer: [] as any[],
        // No member toolbar list: the header shows its tools.
        toolbar: undefined,
    };
}

/** The login form block NEO's login layout and dialogs render. */
export function loginFormItem(error?: string, email = '') {
    const input = (name: string, type: string, caption: string) => ({
        type,
        name,
        caption,
        value: '',
        required: type !== 'hidden' && type !== 'submit',
        attrs: [],
        tr_attrs: { id: `bx-form-element-${name}` },
        ...(name === 'ID' ? { value: email, ...(error ? { error } : {}) } : {}),
    });
    return {
        id: 1,
        type: 'form',
        request: { url: LOGIN_FORM_URL, immutable: true },
        data: {
            attrs: { name: 'sys_login', id: 'sys-form-login', method: 'post' },
            params: { module: 'system', object: 'sys_login', display: 'sys_login', db: { submit_name: ['login'] } },
            inputs: {
                ID: input('ID', 'text', 'Email'),
                Password: input('Password', 'password', 'Password'),
                login: { ...input('login', 'submit', ''), value: 'Log in' },
            },
        },
    };
}

export const LOGIN_FORM_URL = '/api.php?r=system/login_form/TemplServiceLogin';

/** Pages NEO needs that una-rs doesn't describe: sign-out. */
async function builtInPage(path: string, cookie: string | undefined, user: any) {
    const page = (uri: string, source: string, item: any) => ({
        status: 200,
        data: {
            title: '',
            uri,
            url: uri,
            module: 'system',
            layout: 'layout_1_column_half',
            layout_parsed: true,
            elements: { cell_center: [{ id: 'rs-' + uri, source, title: '', designbox_id: 0, content: [item] }] },
            user,
        } as PageData,
    });
    if (path === 'logout') {
        // Ends the session at una-rs; NEO's logout element then clears the client.
        await unaRsRequest('/api/v1/auth/logout', { method: 'POST', body: {}, cookie });
        await saveSession(null);
        const signedOut = page('logout', 'system:logout', { id: 1, type: 'logout', data: { uri: '/' } });
        signedOut.data.user = undefined;
        return signedOut;
    }
    return null;
}

/** The UNA page envelope for `path`, built from una-rs. */
export async function unaRsPage(path: string, cookie?: string): Promise<{ status: number; code?: number; data: PageData }> {
    const normalized = '/' + path.replace(/^\/+/, '').replace(/^home$/, '');
    const query = new URLSearchParams({ path: normalized, platform: Platform.OS === 'web' ? 'web' : 'native' });
    const [resolved, me] = await Promise.all([
        unaRsRequest<ResolvedPage>(`/api/v1/layout/resolve?${query}`, { cookie }),
        unaRsRequest<Schema<'Me'>>('/api/v1/me', { cookie }),
    ]);
    const user = me.status === 200 ? toUser(me.body) : undefined;
    const builtIn = await builtInPage(normalized.replace(/^\//, ''), cookie, user);
    if (builtIn) return builtIn;
    const page = resolved.body;
    if (resolved.status !== 200 || !page) {
        const status = resolved.status === 404 ? 404 : 503;
        return { status, code: status, data: { title: '', page_status: status, user, elements: {} } };
    }
    const missing = page.cells.some((cell) =>
        cell.blocks.some((b) => ITEM_VIEWS.includes(b.kind) && b.error?.status === 404),
    );
    if (missing) {
        return { status: 404, code: 404, data: { title: '', page_status: 404, user, elements: {} } };
    }
    const cells = CELLS[page.layout] ?? {};
    const isHome = normalized === '/';
    const title = pageTitle(page);
    const elements: Record<string, any> = {};
    for (const cell of page.cells) {
        const key = cells[cell.name] ?? 'cell_center';
        const blocks = cell.blocks.map(toElement).filter((b): b is PageElement => b !== null);
        elements[key] = [...(elements[key] ?? []), ...blocks];
    }
    return {
        status: 200,
        data: {
            id: page.id,
            title,
            name: title,
            description: '',
            // URIs of their own keep una-rs pages away from NEO's UNA-specific
            // layouts and settings (`home` has both); `home` says which page is Home.
            uri: pageUri(page.uri),
            home: isHome,
            url: normalized.replace(/^\//, '') || 'home',
            module: pageModule(page),
            type: 1,
            // A page that is only a form (sign-in, an editor) takes a narrower column.
            layout: onlyForms(page) ? 'layout_1_column_half' : (LAYOUTS[page.layout] ?? 'layout_bar_right'),
            layout_parsed: true,
            cover_block: '',
            // The cover shows the page's title on phones (and above the blocks on
            // desktop); pages of one item have their own heading, Home its logo.
            cover: !isHome && !showsItem(page) && title ? 1 : 0,
            menu_top: '',
            menu: '',
            menu_bottom: '',
            menu_add: '',
            config: '',
            elements,
            user,
        },
    };
}
