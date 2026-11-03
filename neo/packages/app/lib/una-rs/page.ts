/**
 * una-rs pages as UNA page JSON. `/api/v1/layout/resolve` returns the page with each
 * block's first page of data; this turns it into `PageData` NEO's layouts already
 * render: blocks keyed by cell, each with content items of a registered element type.
 */
import type { Schema } from 'una-rs-client';
import type { PageData, PageElement } from 'app/lib/util/page-data';
import { unaRsRequest } from './http';
import { entityAuthor, entityText, moduleOf, unix } from './units';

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

/** Block types whose list NEO fetches page by page (see `fetchUnaRsList`). */
const LIST_UNITS: Record<string, string> = {
    'posts.list': 'general-content-list',
    'discussions.list': 'general-content-list',
    'groups.list': 'general-content-list',
    'timeline.home': 'general-content-list',
    'timeline.public': 'general-content-list',
    'timeline.hot': 'general-content-list',
    'timeline.for_you': 'general-content-list',
    'timeline.profile': 'general-content-list',
    'social.comments': 'general-content-list',
    'notify.list': 'general-content-list',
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

/** A una-rs menu as the `menu` element's content. */
export function menuContent(items: Schema<'MenuItem'>[]) {
    return {
        items: items.map((item: any) => ({
            id: item.id,
            name: item.label_key || item.label,
            title: item.label,
            link: linkOf(item.target),
            icon: lucide(item.icon),
            subitems: (item.children ?? []).map((child: any) => ({
                id: child.id,
                name: child.label_key || child.label,
                title: child.label,
                link: linkOf(child.target),
                icon: lucide(child.icon),
            })),
        })),
    };
}

/** The content items of one block, or null when it shows nothing. */
function contentOf(block: ResolvedBlock): any[] | null {
    const data: any = block.data;
    if (block.error || data == null) return null;
    const unitType = LIST_UNITS[block.kind];
    if (unitType && block.endpoint) {
        const limit = Number(new URLSearchParams(block.endpoint.split('?')[1] || '').get('limit')) || 20;
        return [{
            id: 1,
            type: 'browse',
            data: {
                module: moduleOf(block.kind.split('.')[0] === 'discussions' ? 'discussion' : 'post'),
                unit: unitType,
                request_url: 'una-rs:' + block.endpoint,
                params: { start: '', per_page: limit },
                data: [],
                hide_empty_msg: false,
            },
        }];
    }
    switch (block.kind) {
        case 'posts.view':
        case 'discussions.view': {
            const added = unix(data.published_at ?? data.created_at);
            return [
                { id: 1, type: 'entity_author', data: entityAuthor(data.author, added) },
                { id: 2, type: 'entity_text', data: entityText({ id: data.id, title: data.title, html: data.body_html ?? '', added, author: data.author }) },
            ];
        }
        case 'groups.view':
        case 'identity.profile':
            return [{ id: 1, type: 'entity_text', data: entityText({ id: data.id, title: data.display_name, html: escapeHtml(data.about ?? ''), added: unix(data.created_at) }) }];
        case 'layout.text':
            return [{ id: 1, type: 'entity_text', data: entityText({ id: String(block.id), title: '', html: data.body_html ?? '', added: 0 }) }];
        case 'layout.menu':
            return [{ id: 1, type: 'menu', data: { content: menuContent(data) } }];
        case 'discussions.categories':
            return [{
                id: 1,
                type: 'menu',
                data: {
                    content: {
                        items: (data as any[]).map((c) => ({ id: c.id, name: c.slug, title: c.name, link: `/discussions?category=${c.id}`, icon: 'Folder' })),
                    },
                },
            }];
        case 'discussions.participants':
            return [{
                id: 1,
                type: 'menu',
                data: {
                    content: {
                        items: (data as any[]).map((p) => ({ id: p.profile.id, name: p.profile.handle || p.profile.id, title: `${p.profile.display_name} (${p.replies})`, link: `/profiles/${p.profile.id}`, icon: 'User' })),
                    },
                },
            }];
        default:
            return null;
    }
}

function escapeHtml(text: string): string {
    return text
        .replace(/&/g, '&amp;')
        .replace(/</g, '&lt;')
        .replace(/>/g, '&gt;')
        .split(/\n{2,}/)
        .map((p) => `<p>${p.replace(/\n/g, '<br>')}</p>`)
        .join('');
}

function toElement(block: ResolvedBlock): PageElement | null {
    const content = contentOf(block);
    if (!content) return null;
    return {
        id: 'rs' + block.id,
        source: 'una-rs:' + block.kind,
        module: moduleOf(block.kind.split('.')[0] ?? ''),
        title: block.title,
        designbox_id: block.title ? 13 : 0,
        config_api: '',
        menu: '',
        hidden_on: '',
        content_empty: '',
        content,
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

/** The title of the page: its own, else the item it shows. */
function pageTitle(page: ResolvedPage): string {
    if (page.title) return page.title;
    for (const cell of page.cells) {
        for (const block of cell.blocks) {
            const data: any = block.data;
            if (ITEM_VIEWS.includes(block.kind) && data) return data.title ?? data.display_name ?? '';
        }
    }
    return '';
}

/** The signed-in viewer as UNA's `user`, or undefined for guests. */
function toUser(me: Schema<'Me'> | null) {
    if (!me) return undefined;
    const profile: any = me.profiles?.find((p: any) => p.id === me.active_profile_id) ?? me.profiles?.[0];
    if (!profile) return undefined;
    return {
        id: profile.id,
        account_id: (me.account as any)?.id,
        display_name: profile.display_name,
        url: `/profiles/${profile.id}`,
        url_avatar: '',
        confirmed: true,
        confirm_pending: false,
        profile_required: false,
        informer: '',
        menu: '',
        toolbar: '',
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

/** Pages NEO needs that una-rs doesn't describe: sign-in and sign-out. */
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
    if (path === 'login') {
        return page('login', 'system:login_form', loginFormItem());
    }
    if (path === 'logout') {
        // Ends the session at una-rs; NEO's logout element then clears the client.
        await unaRsRequest('/api/v1/auth/logout', { method: 'POST', body: {}, cookie });
        const signedOut = page('logout', 'system:logout', { id: 1, type: 'logout', data: { uri: '/' } });
        signedOut.data.user = undefined;
        return signedOut;
    }
    return null;
}

/** The UNA page envelope for `path`, built from una-rs. */
export async function unaRsPage(path: string, cookie?: string): Promise<{ status: number; code?: number; data: PageData }> {
    const normalized = '/' + path.replace(/^\/+/, '').replace(/^home$/, '');
    const query = new URLSearchParams({ path: normalized, platform: 'web' });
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
            title: pageTitle(page),
            name: pageTitle(page),
            description: '',
            uri: pageUri(page.uri),
            url: normalized.replace(/^\//, '') || 'home',
            module: pageModule(page),
            type: 1,
            layout: LAYOUTS[page.layout] ?? 'layout_bar_right',
            layout_parsed: true,
            cover_block: '',
            cover: 0,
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
