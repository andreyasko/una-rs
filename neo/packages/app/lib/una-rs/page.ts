/**
 * una-rs pages as UNA page JSON. `/api/v1/layout/resolve` returns the page with each
 * block's first page of data; this turns it into `PageData` NEO's layouts already
 * render: blocks keyed by cell, each with content items of a registered element type.
 */
import { Platform } from 'react-native';
import type { Schema } from 'una-rs-client';
import type { NoticePart, PageData, PageElement } from 'app/lib/util/page-data';
import { unaRsRequest, type UnaRsResponse } from './http';
import { LOGIN_FORM_REQUEST, SEEDED_MENUS, menuRequest, normalizePagePath, resolveRequest } from './page-requests';
import { mayHaveSession, saveSession } from './session';
import { catalog, format, type Messages } from './i18n';
import { lucide } from './icons';
import { appSetting } from 'app/lib/util/settings';
import { imageUrl } from './client';
import { queryClient } from 'app/lib/platform/query-client';
import { seedLists } from './keep';
import * as store from './store';
import { UNA_LOGO_SVG } from './una-logo';
import { copyrightArgs } from './copyright';
import { INTRO_KIND, holdsIntro } from './intro';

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

/**
 * Views of one item, one per kind that has item pages: the page takes the item's title,
 * shows no cover title over the item's own heading, and a 404 there is the page's 404.
 */
const ITEM_VIEWS = [
    'posts.view',
    'discussions.view',
    'events.view',
    'photos.view',
    'videos.view',
    'albums.view',
    'files.view',
    'groups.view',
    'identity.profile',
];

/** una-rs pages that take UNA's URI, for NEO's layout of that page. */
const UNA_URIS: Record<string, string> = { '/login': 'login', '/register': 'create-account' };

/** A page URI of its own, so NEO's special layouts for UNA's `home`, `login`, ... stay out. */
function pageUri(pattern: string): string {
    const slug = pattern.replace(/[{}]/g, '').replace(/\//g, '-').replace(/^-|-$/g, '');
    return 'rs-' + (slug || 'home');
}

export { lucide };

const ACCOUNT_ACTIONS: Record<string, string> = { sign_in: '/login', sign_up: '/register', sign_out: '/logout' };

function linkOf(target: any): string {
    if (target?.type === 'route') return target.path;
    if (target?.type === 'url') return target.href;
    // Studio runs at an address of its own (`NEXT_PUBLIC_STUDIO_URL`).
    if (target?.type === 'action' && target.action === 'studio') return process.env.NEXT_PUBLIC_STUDIO_URL || '';
    // The account actions are NEO's own pages; `/logout` ends the session (`builtInPage`).
    const account = target?.type === 'action' ? ACCOUNT_ACTIONS[target.action] : undefined;
    if (account) return account;
    return '';
}

/**
 * A menu item's name as NEO matches it: the last part of its translation key
 * (`menu.home` → `home`), which is how NEO's navbar spots the Home it adds itself.
 */
function itemName(item: { label: string; label_key?: string | null }): string {
    return (item.label_key || item.label).split('.').pop() || item.label;
}

/** Where the footer's UNA logo leads. */
const UNA_SITE = 'https://unacms.com';

/**
 * What NEO's footer draws for una-rs's items that aren't links (`menu-footer.tsx`, as UNA sends
 * them): the copyright line as text, the language switcher with the site's languages, and the
 * UNA logo as a badge, from NEO's own asset (no SVG comes from una-rs).
 */
function footerItem(item: any, label: (item: any) => string, messages: Messages) {
    const type = item.target?.type;
    if (type === 'text') return { display_type: 'text', text: label(item) };
    if (type === 'copyright') {
        const year = new Date().getFullYear();
        const owner = item.owner ?? '';
        const full = item.label_key && messages[item.label_key] ? format(messages[item.label_key]!, copyrightArgs(owner, year)) : item.label;
        const short = messages[(item.label_key ?? '') + '_short'];
        return { display_type: 'text', text: full, text_short: short ? format(short, copyrightArgs(owner, year, true)) : full };
    }
    if (type === 'powered_by') return { name: 'powered_by', title: '', title_attr: label(item), link: UNA_SITE, icon: UNA_LOGO_SVG };
    if (type === 'action' && item.target.action === 'switch_language') return { name: 'switch_language', languages: item.locales ?? [] };
    return null;
}

/** A una-rs menu as the `menu` element's content. */
export function menuContent(items: Schema<'MenuItem'>[], messages: Messages = {}) {
    const label = (item: any) => (item.label_key && messages[item.label_key]) || item.label;
    return {
        items: items
            // Studio with nowhere to go: left out.
            .filter((item: any) => !(item.target?.type === 'action' && item.target.action === 'studio' && !linkOf(item.target)))
            .map((item: any) => ({
                id: item.id,
                name: itemName(item),
                title: label(item),
                link: linkOf(item.target),
                icon: lucide(item.icon),
                // Studio's "Hidden on", in UNA's names (`phone`, `tablet` …), as NEO's menus read it.
                hidden_on: item.hidden_on?.length ? item.hidden_on : false,
                ...footerItem(item, label, messages),
                subitems: (item.children ?? []).map((child: any) => ({
                    id: child.id,
                    name: itemName(child),
                    title: label(child),
                    link: linkOf(child.target),
                    icon: lucide(child.icon),
                    hidden_on: child.hidden_on?.length ? child.hidden_on : false,
                })),
            })),
    };
}

/**
 * A page's submenu (`submenu` on the resolved page) as NEO's page menu: the
 * tabs NEO's navigator layout draws. An item's `name` is the page URI it
 * leads to, which is how the layout marks the current tab.
 */
async function pageSubmenu(name: string, cookie: string | undefined, messages: Messages) {
    const query = `platform=${Platform.OS === 'web' ? 'web' : 'native'}`;
    const r = await unaRsRequest<Schema<'Menu'>>(`/api/v1/layout/menus/${encodeURIComponent(name)}?${query}`, { cookie });
    if (r.status !== 200 || !r.body?.items.length) return null;
    const content = menuContent(r.body.items, messages);
    return {
        title: messages['menu.' + name] ?? '',
        items: content.items.map((item) => ({
            ...item,
            name: item.link.startsWith('/') ? pageUri(item.link) : item.name,
            link: item.link.replace(/^\//, ''),
        })),
    };
}

/** NEO's screen tiers for UNA's page config, and una-rs's screens they stand for. */
const TIERS: [string, string][] = [
    ['mobile', 'phone'],
    ['tablet', 'tablet'],
    ['desktop', 'desktop'],
];

/**
 * The page's `design` as UNA's page App config, which NEO's layouts read:
 * `padding` and `gap` list the tiers that keep them. Absent parts take NEO's
 * default, as a UNA page without the key does.
 */
function pageConfig(page: ResolvedPage): Record<string, string[]> | '' {
    const design = (page as { design?: { padding_hidden_on?: string[]; gap_hidden_on?: string[] } }).design;
    if (!design) return '';
    const config: Record<string, string[]> = {};
    const keep = (hidden: string[] | undefined) => TIERS.filter(([, screen]) => !hidden?.includes(screen)).map(([tier]) => tier);
    if (design.padding_hidden_on?.length) config.padding = keep(design.padding_hidden_on);
    if (design.gap_hidden_on?.length) config.gap = keep(design.gap_hidden_on);
    return Object.keys(config).length ? config : '';
}

/** Block kinds that list items: they draw their own title and cards. */
function isList(block: ResolvedBlock): boolean {
    return block.paged || block.kind === 'notify.list';
}

/**
 * UNA's design box for a frame's parts (title, background, padding): the ids
 * NEO's block wrapper draws (`components/block-wrapper.js`).
 */
const DESIGN_BOX: Record<string, number> = {
    '111': 11,
    '011': 13,
    '101': 14,
    '110': 1,
    '100': 4,
    '010': 3,
    '001': 10,
    '000': 0,
};

function designBox(block: ResolvedBlock, list: boolean): number {
    const frame = block.design?.frame;
    // Chosen by kind: lists draw their own cards, a landing's intro sits on the page as una-rs's
    // web draws it; views get a surface, titled when they have a title.
    if (!frame) return list || block.kind === INTRO_KIND ? 0 : block.title ? 11 : 13;
    return DESIGN_BOX[`${+frame.title}${+frame.bg}${+frame.padding}`] ?? 11;
}

/** Screens as NEO's block wrapper reads them (UNA's names), or `false` for none. */
function screens(list: string[] | undefined): string[] | false {
    return list?.length ? list : false;
}

/**
 * The block's App config as UNA sends it (`config_api`): the corners per tier
 * (`{"designbox": {"rounded": [...]}}`), read by NEO's block wrapper.
 */
function blockConfig(block: ResolvedBlock): Record<string, any> | '' {
    const rounded = block.design?.rounded_on;
    if (!rounded) return '';
    // NEO's tier for each una-rs screen (`mobile-app` is no breakpoint).
    return { designbox: { rounded: TIERS.filter(([, screen]) => rounded.includes(screen as never)).map(([tier]) => tier) } };
}

/** A una-rs line with links (`FormNotice`: a notice, or the line to the other form) as text and links, in order. */
export function lineParts(line: Schema<'FormNotice'> | null | undefined, messages: Messages): NoticePart[] {
    const message = line ? messages[line.key] : undefined;
    if (!line || !message) return [];
    const parts: NoticePart[] = [];
    let last = 0;
    for (const match of message.matchAll(/\{(\w+)\}/g)) {
        const link = line.links.find((l) => l.name === match[1]);
        if (!link) continue;
        if (match.index > last) parts.push({ text: message.slice(last, match.index) });
        parts.push({ text: messages[link.label_key] ?? link.name, href: link.path });
        last = match.index + match[0].length;
    }
    if (last < message.length) parts.push({ text: message.slice(last) });
    return parts.filter((part) => part.text !== '');
}

/**
 * The parts of a form's block around the form, as UNA sends them with its sign-in and join forms
 * (`blockAuthPart`): the line to the other form (`auth.switch`, drawn under the form) and the notice
 * for the block's footer (`notice`, as text and links).
 */
function formParts(block: ResolvedBlock, messages: Messages) {
    if (block.kind !== 'layout.form') return {};
    const form = block.data as Schema<'Form'> | null | undefined;
    const notice = lineParts(form?.notice, messages);
    const line = lineParts(form?.switch, messages);
    const at = line.findIndex((part) => part.href);
    const link = line[at];
    const parts: { notice?: NoticePart[]; auth?: { switch: { text: string; action: string; url: string } } } = {};
    if (notice.length) parts.notice = notice;
    if (link?.href) {
        parts.auth = { switch: { text: line.slice(0, at).map((p) => p.text).join('').trim(), action: link.text, url: link.href } };
    }
    return parts;
}

/** The home page's sign-in form, which the guest splash shows. */
function isSignInForm(element: PageElement): boolean {
    const block = element.content?.[0]?.data as ResolvedBlock | undefined;
    return block?.kind === 'layout.form' && (block.data as any)?.name === 'identity.login';
}

/**
 * One block as a page element: a single `una_rs_block` item carrying the
 * resolved block, drawn by the component for its kind (`components/una-rs`).
 * Its design per screen (Studio's Pages builder) goes as UNA sends it.
 */
function toElement(block: ResolvedBlock, messages: Messages = {}): PageElement | null {
    if (block.error) return null;
    // An empty showcase is left out, as UNA leaves it out of the page: a page of empty showcases
    // (Explore with nothing featured) then says it has nothing to show, as UNA's does.
    const page = block.data as { items?: unknown[] } | null | undefined;
    if (block.design?.view === 'row' && Array.isArray(page?.items) && !page.items.length) return null;
    const list = isList(block);
    const design = block.design ?? {};
    return {
        id: 'rs' + block.id,
        source: 'una-rs:' + block.kind,
        module: 'una_rs',
        title: block.title,
        // UNA's block header: the line under the title, the title icon and the header icon (Lucide names).
        description: block.description || (block.description_key && messages[block.description_key]) || '',
        icon: block.icon ? lucide(block.icon) : '',
        header_icon: block.header_icon ? lucide(block.header_icon) : '',
        designbox_id: designBox(block, list),
        config_api: blockConfig(block),
        menu: '',
        hidden_on: screens(design.hidden_on),
        title_hidden_on: screens(design.title_hidden_on),
        bg_hidden_on: screens(design.bg_hidden_on),
        padding_hidden_on: screens(design.padding_hidden_on),
        content_empty: '',
        content: [{ id: 1, type: 'una_rs_block', data: block, ...formParts(block, messages) }],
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

/** Forms of sign-in, which UNA shows in a thin column with no page title above. */
const SIGN_IN_FORMS = ['identity.login', 'identity.two_factor'];
/** Forms about the account, which UNA shows in a thin column under the page title. */
const ACCOUNT_FORMS = ['identity.register', 'identity.forgot_password', 'identity.reset_password', 'identity.verify_email', 'identity.unsubscribe', 'invites.request'];

/**
 * What kind of form page this is, as UNA lays its form pages out: creating
 * and editing things full width under the page's title, the account's forms
 * in a thin column under it, sign-in in a thin column alone.
 */
function formKind(page: ResolvedPage): 'content' | 'account' | 'sign_in' | null {
    if (!onlyForms(page)) return null;
    const name = (page.cells.flatMap((cell) => cell.blocks)[0]?.data as { name?: string } | null)?.name ?? '';
    if (SIGN_IN_FORMS.includes(name)) return 'sign_in';
    if (ACCOUNT_FORMS.includes(name)) return 'account';
    return 'content';
}

/** Whether the page shows one item (a post, a profile …), which draws its own heading. */
function showsItem(page: ResolvedPage): boolean {
    return page.cells.some((cell) => cell.blocks.some((b) => ITEM_VIEWS.includes(b.kind)));
}

/**
 * The title of the page: its own, else the item it shows, else its key's text
 * in una-rs's catalog, else one made from the key (`page.posts` → "Posts").
 */
function pageTitle(page: ResolvedPage, messages: Messages): string {
    if (page.title) return page.title;
    for (const cell of page.cells) {
        for (const block of cell.blocks) {
            const data: any = block.data;
            if (ITEM_VIEWS.includes(block.kind) && data) return data.title ?? data.display_name ?? '';
        }
    }
    if (page.title_key && messages[page.title_key]) return messages[page.title_key]!;
    const key = page.title_key?.split('.').pop() ?? '';
    return key ? key.charAt(0).toUpperCase() + key.slice(1).replace(/_/g, ' ') : '';
}

/** Search engines show about this much of a description. */
const DESCRIPTION_MAX = 160;

/** Rich text as one line of plain text. */
function plainText(html: unknown): string {
    if (typeof html !== 'string') return '';
    return html
        .replace(/<[^>]*>/g, ' ')
        .replace(/&nbsp;/g, ' ')
        .replace(/&amp;/g, '&')
        .replace(/&lt;/g, '<')
        .replace(/&gt;/g, '>')
        .replace(/&quot;/g, '"')
        .replace(/&#0?39;/g, "'")
        .replace(/\s+/g, ' ')
        .trim();
}

/**
 * The page's meta description, as UNA's: the item's own words on a page of
 * one item (a post's summary or first lines, a profile's about text), else
 * the site's sentence (`page.description`, UNA's `_sys_page_meta_description_default`).
 */
function pageDescription(page: ResolvedPage, messages: Messages): string {
    let text = '';
    for (const cell of page.cells) {
        for (const block of cell.blocks) {
            const data: any = block.data;
            if (text || !(block.kind.endsWith('.view') || ITEM_VIEWS.includes(block.kind)) || !data) continue;
            text = plainText(data.summary) || plainText(data.body_html) || plainText(data.text_html) || plainText(data.about) || plainText(data.description);
        }
    }
    const site = String(appSetting('config', 'title') ?? '');
    // A profile or group without words of its own: "<name> on <site>", as UNA titles them.
    if (!text) {
        for (const cell of page.cells) {
            for (const block of cell.blocks) {
                const data: any = block.data;
                if (!text && ['identity.profile', 'groups.view'].includes(block.kind) && data?.display_name) {
                    text = format(messages['page.description_profile'] ?? '{name} on {site_title}', { name: data.display_name, site_title: site });
                }
            }
        }
    }
    if (!text) text = format(messages['page.description'] ?? '', { site_title: site });
    if (text.length <= DESCRIPTION_MAX) return text;
    const cut = text.slice(0, DESCRIPTION_MAX - 1);
    return cut.slice(0, Math.max(cut.lastIndexOf(' '), DESCRIPTION_MAX / 2)).trimEnd() + '…';
}

/** una-rs's roles as UNA names its levels, highest first. */
const MEMBERSHIPS: [string, string][] = [
    ['admin', 'Administrator'],
    ['moderator', 'Moderator'],
    ['premium', 'Premium'],
    ['member', 'Standard'],
    ['unconfirmed', 'Unconfirmed'],
];

/** The signed-in viewer as UNA's `user`, or undefined for guests. */
export function toUser(me: Schema<'Me'> | null) {
    if (!me) return undefined;
    const profile: any = me.profiles?.find((p: any) => p.id === me.active_profile_id) ?? me.profiles?.[0];
    if (!profile) return undefined;
    const acting = (me.profiles ?? []).filter((p: any) => p.kind !== 'group');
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
        // UNA's membership level, which the dashboard shows under the name: the highest role.
        membership_name: MEMBERSHIPS.find(([role]) => (me.roles ?? []).includes(role))?.[1] ?? '',
        // Moderators and administrators: what only they may do (stick, promote) shows for them.
        staff: (me.roles ?? []).some((role: string) => role === 'admin' || role === 'moderator'),
        // Comments may be switched off, or the account's standing not allow them.
        can_comment: (me.permissions ?? []).includes('social.comment'),
        confirm_pending: false,
        profile_required: false,
        informer: [] as any[],
        // The header tools una-rs has: search, notifications and the messenger.
        toolbar: ['search', 'notifications-preview', 'notifications-messenger'],
        // For the profile switcher: how many profiles the account acts as, and the
        // "add profile" items (UNA's `sys_add_profile`) when it may add one. una-rs
        // checks the limit when one is added, so none is given here.
        profiles_count: acting.length,
        profiles_limit: 0,
        menu: { items: (me.permissions ?? []).includes('identity.profiles.create') ? [{ name: 'profiles/new', title: 'Profile' }] : [] },
    };
}


/** A copy to keep, before the page is turned into NEO's page data in place. */
function structuredCloneOf<T>(value: T): T {
    return JSON.parse(JSON.stringify(value)) as T;
}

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
    // An app asking to sign in (OAuth 2): its Allow / Deny page.
    const [route = '', query] = path.split('?');
    // The messenger: NEO's own, on una-rs's conversations (`messenger.ts`).
    if (user && (route === 'messenger' || route.startsWith('messenger/'))) return messengerPage(route, user);
    if (route === 'oauth/authorize') {
        const ask = Object.fromEntries(new URLSearchParams(query ?? ''));
        return page('oauth/authorize', 'una-rs:oauth', { id: 1, type: 'una_rs_oauth', data: { ask, path: '/' + path } });
    }
    if (path === 'logout') {
        // Ends the session at una-rs; NEO's logout element then clears the client.
        await unaRsRequest('/api/v1/auth/logout', { method: 'POST', body: {}, cookie });
        await saveSession(null);
        if (onDevice(cookie)) await store.wipe();
        const signedOut = page('logout', 'system:logout', { id: 1, type: 'logout', data: { uri: '/' } });
        signedOut.data.user = undefined;
        return signedOut;
    }
    return null;
}

/**
 * The messenger page as UNA describes it: the `chat` layout with the messenger
 * block (`bx_messenger:get_main_messenger_page`), its Inbox, one-to-one,
 * starred and saved lists, and a send form NEO's una-rs composer stands in for.
 */
function messengerPage(route: string, user: any) {
    const item = {
        id: 1,
        type: 'messenger',
        data: {
            menu: {
                items: [
                    { name: 'inbox', title: 'Inbox' },
                    { name: 'direct', title: 'Direct' },
                    { name: 'favorites', title: 'Starred' },
                ],
            },
            config: { permissions: { create_talk: 1 } },
            form: { data: { inputs: { message: { name: 'message', value: '' } } } },
        },
    };
    return {
        status: 200,
        data: {
            title: 'Messages',
            uri: 'messenger',
            url: route,
            module: 'bx_messenger',
            layout: 'chat',
            layout_parsed: true,
            config: { layout: 'chat' },
            elements: { cell_center: [{ id: 'rs-messenger', source: 'bx_messenger:get_main_messenger_page', title: '', designbox_id: 0, content: [item] }] },
            user,
        } as PageData,
    };
}

/**
 * UNA's paths that NEO's own chrome links to (Sign up, Log in), as una-rs's
 * pages for the same thing.
 */
/** A page as kept on the device, for when una-rs can't be reached. */
type StoredPage = { page: ResolvedPage; unread: number };

/** Whether this runs on the viewer's device (the app, the browser), which has a store. */
function onDevice(cookie?: string): boolean {
    return !cookie && (Platform.OS !== 'web' || typeof window !== 'undefined');
}

/** unaRsRequest answers a request that never reached una-rs as 503 with no body. */
export function unreachable(response: { status: number; body: unknown }): boolean {
    return response.status === 503 && response.body === null;
}

/**
 * Notes who una-rs says is signed in: the store keeps their data and wipes
 * another's, and a guest's device keeps nothing.
 */
export async function noteViewer(me: { status: number; body: Schema<'Me'> | null }) {
    if (me.status === 401) await store.wipe();
    else if (me.status === 200 && me.body?.active_profile_id) {
        await store.openFor(String(me.body.active_profile_id));
        await store.setMeta('me', me.body);
    }
}

/** The viewer kept on the device, when una-rs can't be reached. */
export async function storedViewer(): Promise<Schema<'Me'> | null> {
    if (!(await store.adoptStored())) return null;
    return (await store.getMeta<Schema<'Me'>>('me')) ?? null;
}

/**
 * The page as it was last seen, with its lists as the device keeps them
 * (the stream has kept those current since), or null.
 */
async function storedPage(normalized: string) {
    const me = await storedViewer();
    const viewer = toUser(me);
    if (!viewer) return null;
    const stored = await store.loadPage<StoredPage>(normalized);
    if (!stored) return null;
    const page = stored.page;
    const blocks = page.cells.flatMap((cell) => cell.blocks);
    await seedLists(queryClient, blocks.flatMap((b) => (b.endpoint ? [b.endpoint] : [])));
    for (const block of blocks) {
        const seeded = block.endpoint ? queryClient.getQueryData<{ pages: unknown[] }>(['una-rs', 'list', block.endpoint]) : undefined;
        if (seeded?.pages[0]) (block as { data: unknown }).data = seeded.pages[0];
    }
    const messages = await catalog(me?.account?.locale ?? 'en');
    return { status: 200, data: pageData(page, normalized, messages, { ...viewer, notifications: stored.unread }) };
}

/** What una-rs answers a guest's `/me`, without asking. */
const GUEST = { status: 401, body: null };

/**
 * `/me` and the unread count, or a guest's 401 for both without a request
 * when there is no session (`mayHaveSession`).
 */
export async function askViewer(cookie?: string): Promise<[UnaRsResponse<Schema<'Me'>>, UnaRsResponse<Schema<'UnreadCount'>>]> {
    if (!(await mayHaveSession(cookie))) return [GUEST, GUEST];
    return Promise.all([
        unaRsRequest<Schema<'Me'>>('/api/v1/me', { cookie }),
        unaRsRequest<Schema<'UnreadCount'>>('/api/v1/notifications/unread-count', { cookie }),
    ]);
}

/**
 * What the browser would ask una-rs for right after a server-rendered page
 * arrives (the catalog, the header's and footer's menus, a guest's sign-in
 * form on the splash): the web server sends it with the page, and the browser
 * starts its caches from it (`seedFromPage` in `./index`).
 */
export type PageSeed = {
    locale: string;
    messages: Messages;
    menus: Record<string, Schema<'MenuItem'>[]>;
    forms: Record<string, unknown>;
};

/** Starts the seed's requests for a page the web server renders; null anywhere else. */
function startSeed(normalized: string, cookie: string | undefined, signedIn: boolean) {
    if (Platform.OS !== 'web' || typeof window !== 'undefined') return null;
    const names = signedIn ? SEEDED_MENUS.member : SEEDED_MENUS.guest;
    const menus = Promise.all(
        names.map(async (name) => {
            const r = await unaRsRequest<Schema<'Menu'>>(menuRequest(name), { cookie });
            return [name, r.status === 200 ? (r.body?.items ?? null) : null] as const;
        }),
    );
    // The guest splash on Home draws the sign-in form.
    const login = !signedIn && normalized === '/' ? unaRsRequest<unknown>(LOGIN_FORM_REQUEST, { cookie }) : null;
    return async (locale: string, messages: Messages): Promise<PageSeed> => {
        const seed: PageSeed = { locale, messages, menus: {}, forms: {} };
        for (const [name, items] of await menus) if (items) seed.menus[name] = items;
        const form = login ? await login : null;
        if (form?.status === 200 && form.body) seed.forms['identity.login'] = form.body;
        return seed;
    };
}

/** The UNA page envelope for `path`, built from una-rs. */
export async function unaRsPage(path: string, cookie?: string): Promise<{ status: number; code?: number; data: PageData }> {
    const normalized = normalizePagePath(path);
    const finishSeed = startSeed(normalized, cookie, await mayHaveSession(cookie));
    const [resolved, [me, unread]] = await Promise.all([
        unaRsRequest<ResolvedPage>(resolveRequest(normalized, Platform.OS === 'web' ? 'web' : 'native'), { cookie }),
        askViewer(cookie),
    ]);
    const device = onDevice(cookie);
    if (device && unreachable(resolved) && normalized !== '/logout') {
        const offline = await storedPage(normalized);
        if (offline) return offline;
    }
    if (device) await noteViewer(me);
    if (device && resolved.status === 200 && resolved.body && me.status === 200) {
        void store.savePage<StoredPage>(normalized, {
            page: structuredCloneOf(resolved.body),
            unread: unread.status === 200 ? (unread.body?.unread ?? 0) : 0,
        });
    }
    const viewer = me.status === 200 ? toUser(me.body) : undefined;
    const locale = me.body?.account?.locale ?? 'en';
    const messages = await catalog(locale);
    const seed = finishSeed ? await finishSeed(locale, messages) : undefined;
    // The header's badge; realtime keeps it current (components/una-rs/realtime.tsx).
    const user = viewer && { ...viewer, notifications: unread.status === 200 ? (unread.body?.unread ?? 0) : 0 };
    const builtIn = await builtInPage(normalized.replace(/^\//, ''), cookie, user);
    // The page's submenu, as tabs above its blocks (NEO's navigator layout, as UNA's settings).
    const submenu = resolved.status === 200 && resolved.body?.submenu ? await pageSubmenu(resolved.body.submenu, cookie, messages) : null;
    if (builtIn) return seed ? { ...builtIn, data: { ...builtIn.data, una_rs: seed } } : builtIn;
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
    const data = pageData(page, normalized, messages, user);
    if (submenu) data.menu = submenu;
    return { status: 200, data: { ...data, ...(seed ? { una_rs: seed } : {}) } };
}

/**
 * NEO's page data for a resolved una-rs page at `normalized` (`/` for home):
 * its cells as UNA elements, its title from the catalog. The page shell and
 * Studio's live preview both use it.
 */
export function pageData(page: ResolvedPage, normalized: string, messages: Messages, user: PageData['user']): PageData {
    // Block titles from una-rs's catalog where a block has none of its own.
    for (const cell of page.cells) {
        for (const block of cell.blocks) block.title ||= (block.title_key && messages[block.title_key]) || '';
    }
    const cells = CELLS[page.layout] ?? {};
    const isHome = normalized === '/';
    const title = pageTitle(page, messages);
    // A page that is only a form (sign-in, an editor) titles its form's block, as UNA's
    // form pages do, rather than the page above it.
    const formPage = formKind(page);
    if (formPage) {
        const first = page.cells.flatMap((cell) => cell.blocks)[0];
        if (first && !first.title) first.title = title;
    }
    const elements: Record<string, any> = {};
    for (const cell of page.cells) {
        const key = cells[cell.name] ?? 'cell_center';
        const blocks = cell.blocks.map((block) => toElement(block, messages)).filter((b): b is PageElement => b !== null);
        elements[key] = [...(elements[key] ?? []), ...blocks];
    }
    // An item's way back, above it (components/una-rs/up-bar.tsx), its places named in the catalog's words.
    if (page.up?.length) {
        const up = page.up.map((c) => ({ ...c, label: c.label || (c.label_key ? (messages[c.label_key] ?? '') : '') }));
        elements.cell_center = [
            { id: 'rs-up', source: 'una-rs:up', module: 'una_rs', title: '', designbox_id: 0, config_api: '', menu: '', hidden_on: '', content_empty: '', content: [{ id: 1, type: 'una_rs_up', data: { up } }] },
            ...(elements.cell_center ?? []),
        ];
    }
    // A guest on the home page gets the splash instead (settings in Studio's Designer). It shows
    // the home page's sign-in form block, as UNA's splash shows its Log in block.
    if (page.splash) {
        const all = Object.values(elements).flat() as PageElement[];
        const signIn = all.find(isSignInForm);
        for (const key of Object.keys(elements)) elements[key] = elements[key].filter((b: PageElement) => !isSignInForm(b));
        elements.cell_center = [
            {
                id: 'rs-splash',
                source: 'una-rs:splash',
                module: 'una_rs',
                title: '',
                designbox_id: 0,
                config_api: '',
                menu: '',
                hidden_on: '',
                content_empty: '',
                content: [{ id: 1, type: 'una_rs_splash', data: { ...page.splash, sign_in_block: signIn ?? null } }],
            },
            ...(elements.cell_center ?? []),
        ];
    }
    return {
            id: page.id,
            title,
            name: title,
            description: pageDescription(page, messages),
            // URIs of their own keep una-rs pages away from NEO's UNA-specific
            // layouts and settings (`home` has both); `home` says which page is Home.
            // The sign-in and sign-up pages take UNA's `login` and `create-account`, for NEO's
            // layouts of them as on UNA.
            uri: UNA_URIS[page.uri] ?? pageUri(page.uri),
            home: isHome,
            url: normalized.replace(/^\//, '') || 'home',
            module: pageModule(page),
            type: 1,
            // A page that is only a form (sign-in, an editor) takes a narrower column.
            // The splash takes the page's height, to sit in the middle of it as UNA's does.
            layout: page.splash
                ? 'una_rs_splash'
                : formPage === 'content'
                  ? 'layout_1_column'
                  : formPage
                    ? 'layout_1_column_thin'
                    : (LAYOUTS[page.layout] ?? 'layout_bar_right'),
            layout_parsed: true,
            cover_block: '',
            // The cover shows the page's title on phones (and above the blocks on
            // desktop); pages of one item have their own heading, Home its logo, a landing
            // (`/home`) its intro.
            cover: !isHome && !showsItem(page) && !holdsIntro(page.cells) && formPage !== 'sign_in' && title ? 1 : 0,
            menu_top: '',
            menu: '',
            menu_bottom: '',
            menu_add: '',
            config: pageConfig(page),
            elements,
            user,
    };
}
