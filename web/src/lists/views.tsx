/**
 * A list's views (docs/list-navigation.md, "Views"): the section's tabs are the views, and the Display menu at the
 * end of their row changes the one shown: its order and its filters. What a view shows beyond its own is counted on the
 * menu's button and chosen in the menu, with Reset and the ways to keep it at its foot; nothing is drawn under the tabs.
 * A "+" after the tabs saves what the list shows as a new view. The address holds every change, so a link, Back and a reload show the same list.
 *
 * What a list offers is its kind's (`FACETS`); what the address may set is the block's (`address`), what the page's
 * own view sets is `preset`, and the section's views are `views`. A change that lands on one of them is that view, at
 * its path. This file is what the first load carries: the menus' own code loads on intent (`view-menus.tsx`).
 */
import { createEffect, createMemo, createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, type Schemas } from '../app/api';
import { t } from '../app/i18n';
import { navigate } from '../app/router';
import { me } from '../app/session';
import { holds } from '../app/studio-access';
import { OnIntent } from '../frame/intent';
import { ORDERS } from './controls';

export type ListView = { path: string; params: Record<string, unknown> };
/** What the views need of a list block. */
export type ViewsBlock = { kind: string; endpoint?: string | null; address?: string[]; preset?: Record<string, unknown>; views?: ListView[]; searchable?: boolean; data?: unknown };

export type Choice = { value: string; label: string; members?: boolean };
/** Something a list can be filtered or shown by: one param of its endpoint, and its choices. */
export type Facet = {
    name: string;
    label: string;
    where: 'filter' | 'display';
    /** What no value means, for a filter ("Any category"); a display param always has a value. */
    any?: string;
    /** A flag the list takes as true or false: on is `true`, and off is no value, however either is written. */
    flag?: boolean;
    choices: () => Choice[] | undefined;
};

const words = (prefix: string, values: readonly string[], members = false): Choice[] => values.map((value) => ({ value, label: t(`${prefix}.${value}`), members }));

type Category = { id: string; name: string; parent_id?: string | null };
/** A module's categories, read once a page asks: what Display offers. */
const categories = new Map<string, () => Choice[] | undefined>();
function categoriesOf(module: string): () => Choice[] | undefined {
    let read = categories.get(module);
    if (!read) {
        const [list, setList] = createSignal<Choice[] | undefined>(undefined);
        let asked = false;
        read = () => {
            if (!asked) {
                asked = true;
                get<Category[]>(`/${module}/categories`)
                    .then((all) => setList(all.map((c) => ({ value: c.id, label: c.name }))))
                    // Asked again when the menu is next drawn: until then it offers any category alone.
                    .catch(() => (asked = false));
            }
            return list();
        };
        categories.set(module, read);
    }
    return read;
}

const category = (module: string): Facet => ({ name: 'category', where: 'filter', label: t('web.lists.filter.category'), any: t('web.lists.filter.category.any'), choices: categoriesOf(module) });
const featured = (): Facet => ({
    name: 'featured',
    where: 'filter',
    label: t('web.lists.filter.show'),
    any: t('web.lists.filter.show.any'),
    flag: true,
    choices: () => [{ value: 'true', label: t('web.lists.filter.value.featured') }],
});
const posted = (): Facet => ({ name: 'period', where: 'filter', label: t('web.lists.filter.posted'), any: t('web.lists.filter.posted.any'), choices: () => words('web.lists.period', ['day', 'week', 'month', 'year']) });
const order = (kind: string): Facet => ({ name: 'sort', where: 'display', label: t('web.lists.order'), choices: () => words('web.lists.sort', ORDERS[kind] ?? []) });

/** What each kind of list may be filtered and shown by, in the order the menu offers them: the order first, in the same place for every kind. */
const FACETS: Record<string, () => Facet[]> = {
    'discussions.list': () => [
        order('discussions.list'),
        category('discussions'),
        {
            name: 'filter',
            where: 'filter',
            label: t('web.lists.filter.show'),
            any: t('web.lists.filter.show.any'),
            choices: () => [...words('web.lists.filter.value', ['unreplied', 'unresolved', 'resolved']), ...words('web.lists.filter.value', ['subscribed', 'partaken', 'unread'], true)],
        },
        posted(),
    ],
    'posts.list': () => [order('posts.list'), category('posts'), featured(), posted()],
    'photos.list': () => [order('photos.list'), featured(), posted()],
    'videos.list': () => [order('videos.list'), featured(), posted()],
    'files.list': () => [order('files.list'), featured(), posted()],
    'albums.list': () => [order('albums.list'), featured(), posted()],
};

/** What a list of `kind` may be shown by, for what offers them elsewhere (profiles/tab-menus.tsx). */
export const facetsOf = (kind: string): Facet[] => FACETS[kind]?.() ?? [];

/** Whether a block's list shows as views: its kind has facets and the page's address may change it. */
export const hasViews = (block: ViewsBlock | null | undefined): boolean => !!block && !!FACETS[block.kind] && (block.address?.length ?? 0) > 0;

type Hostable = Pick<ViewsBlock, 'kind' | 'address' | 'searchable'>;

/** Whether a header's Search for `scope` narrows this list where it is: its section's own, which the address may search. */
export const searchedBy = (block: Hostable | null | undefined, scope?: string | null): boolean => !!scope && !!block?.searchable && block.kind === (scope === 'people' ? 'identity.people' : `${scope}.list`);

/** The list a page's header is about, of its main column's: the one its Search narrows, else the first with views. As the server picks it (`hosted_list`). */
export const hostedList = <T extends Hostable>(blocks: T[], scope?: string | null): T | undefined => blocks.find((b) => searchedBy(b, scope)) ?? blocks.find((b) => hasViews(b as unknown as ViewsBlock));

/**
 * What a page is called while the address narrows its list to a category: by both ("General · Discussions"), so a
 * browser's tab, a bookmark and history say which. The name is the one the page's categories have.
 */
export function withCategory(blocks: { endpoint?: string | null; address?: string[]; preset?: Record<string, unknown>; target?: string | null; data?: unknown }[], page: string): string {
    for (const b of blocks) {
        const category = b.address?.includes('category') && new URLSearchParams(b.endpoint?.split('?')[1] ?? '').get('category');
        if (!category || category === b.preset?.category) continue;
        for (const facet of blocks) {
            const name = facet.target && Array.isArray(facet.data) && (facet.data as { id?: string; name?: string }[]).find((c) => c.id === category)?.name;
            if (name) return page ? `${name} · ${page}` : name;
        }
    }
    return page;
}

const trim = (path: string) => path.replace(/\/+$/, '') || '/';
const queryOf = (params: Record<string, string>) => new URLSearchParams(Object.entries(params)).toString();

export type SavedView = Schemas['SavedView'];
/** The signed-in profile's saved views (`/me/saved-views`), read once a list with views asks. */
const [savedFor, setSavedFor] = createSignal<{ profile: string; items: SavedView[] } | null>(null);
let asking: string | null = null;
/** The profile whose saved views couldn't be read: what a page shows no longer waits for them. */
const [savedFailed, setSavedFailed] = createSignal<string | null>(null);
/** Whether the profile's saved views are still being read. */
const savedPending = () => {
    const profile = me()?.active_profile_id;
    return !!profile && savedFor()?.profile !== profile && savedFailed() !== profile;
};
export function savedViews(): SavedView[] {
    const profile = me()?.active_profile_id;
    if (!profile) return [];
    const held = savedFor();
    if (held?.profile === profile) return held.items;
    if (asking !== profile) {
        asking = profile;
        get<Schemas['SavedViews']>('/me/saved-views').then(
            (r) => setSavedFor({ profile, items: r.items }),
            () => {
                asking = null;
                setSavedFailed(profile);
            },
        );
    }
    return [];
}
/** Changes the profile's saved views as a write the server took changed them. */
export function changeSaved(change: (items: SavedView[]) => SavedView[]) {
    const profile = me()?.active_profile_id;
    if (profile) setSavedFor({ profile, items: change(savedFor()?.profile === profile ? savedFor()!.items : []) });
}

/**
 * A view of the list: a section's tab, or one of the member's own (`id`). A member's own is what the list shows in
 * it, opened at the tab nearest to that with what differs in the query, and named in its address too (`v`, which no
 * list reads), so it stays the page's view while it is changed; `link` is its address without that, for others.
 */
export type View = { path: string; params: Record<string, string>; href: string; link: string; id?: string; name?: string };

/** What a page tells its list's views beyond the list: the address's query, the tabs it shows, and how to read it again. */
export type ViewsPage = {
    search?: () => string;
    /** The tabs the page shows (`ResolvedPage.submenu`), among which the member's own views show. */
    submenu?: () => string | null | undefined;
    /** Reads the page again, after a change to its tabs; `then` once it is drawn. */
    refresh?: (then?: () => void) => void;
};

/** The state of a list's views, as one place reads it: what it shows, what its view is, and how to show another. */
export function useViews(block: () => ViewsBlock, basePath: () => string, page: ViewsPage = {}) {
    const search = page.search ?? (() => '');
    const submenu = page.submenu ?? (() => null);
    const refresh = (then?: () => void) => (page.refresh ? page.refresh(then) : then?.());
    const facets = createMemo(() => (FACETS[block().kind]?.() ?? []).filter((f) => block().address?.includes(f.name)));
    const signedIn = () => !!me();
    /** A value as the list reads it: a display param without one is the list's own first (`activity`), a flag is `true` or nothing. */
    const read = (params: Record<string, unknown>) => {
        const out: Record<string, string> = {};
        for (const f of facets()) {
            const given = params[f.name];
            const value = f.flag ? (given === true || given === 'true' || given === 1 || given === '1' ? 'true' : '') : given;
            out[f.name] = value === undefined || value === null || value === '' ? (f.where === 'display' ? (f.choices()?.[0]?.value ?? '') : '') : String(value);
        }
        return out;
    };
    /** What the section page at `path` shows: its tab's, or this page's own. */
    const presetOf = (path: string) =>
        read((block().views ?? []).find((v) => trim(v.path) === trim(path))?.params ?? (trim(path) === trim(basePath()) ? (block().preset ?? {}) : {}));
    /**
     * What the list shows, as its address says: the page's own and what the query changes (`at` writes every
     * difference into it). Not the drawn list's endpoint: on another tab's first visit that is the last tab's list
     * until the new one comes, and every way the two tabs differ would show for that moment as a change.
     */
    const now = createMemo(() => {
        const query = new URLSearchParams(search());
        const base = presetOf(basePath());
        return read(Object.fromEntries(facets().map((f) => [f.name, query.has(f.name) ? query.get(f.name) : base[f.name]])));
    });
    const itself = (): View => ({ path: trim(basePath()), params: read(block().preset ?? {}), href: trim(basePath()), link: trim(basePath()) });
    const views = createMemo<View[]>(() => (block().views ?? []).map((v) => ({ path: trim(v.path), params: read(v.params), href: trim(v.path), link: trim(v.path) })));
    const differences = (a: Record<string, string>, b: Record<string, string>) => facets().filter((f) => a[f.name] !== b[f.name]).length;
    /** The tab a list in `state` differs least from (the first of those that tie), or the page when it has none. */
    const nearest = (state: Record<string, string>, from: View = views()[0] ?? itself()) => {
        let view = from;
        for (const v of views()) if (differences(v.params, state) < differences(view.params, state)) view = v;
        return view;
    };
    /** `view`'s address showing `state`: its path, the member's own view's name, and what differs from the path's. */
    const at = (view: View, state: Record<string, string>, named = true) => {
        const base = view.id ? presetOf(view.path) : view.params;
        const q: Record<string, string> = view.id && named ? { v: view.id } : {};
        for (const f of facets()) if (state[f.name] !== base[f.name]) q[f.name] = state[f.name] ?? '';
        const query = queryOf(q);
        return query ? `${view.path}?${query}` : view.path;
    };
    /** One of the member's own views as this list shows it. */
    const mine = (s: SavedView): View => {
        const params = read(s.params);
        const view: View = { id: s.id, name: s.name, path: nearest(params).path, params, href: '', link: '' };
        return { ...view, href: at(view, params), link: at(view, params, false) };
    };
    /** The member's own views among the page's tabs (those saved on one of this page's tabs when they name none), in the order they were saved. */
    const personal = createMemo<View[]>(() => {
        // A page with no list to filter has none, and asks for none: an item's page has a header too.
        if (!facets().length) return [];
        const paths = new Set([...views().map((v) => v.path), trim(basePath())]);
        return savedViews()
            .filter((s) => (s.submenu && submenu() ? s.submenu === submenu() : paths.has(trim(s.path))))
            .map(mine);
    });
    /** The view the page is: the member's own the address names (`v`), else the tab at this path, else the page itself. */
    const here = createMemo<View>(() => {
        const named = new URLSearchParams(search()).get('v');
        return (named ? personal().find((p) => p.id === named) : undefined) ?? views().find((v) => v.path === trim(basePath())) ?? itself();
    });
    /**
     * What the list shows beyond its view. While the address names one of the member's own views and those are still
     * being read, nothing: `here` is the tab under it until then, and all that sets the two apart would show as changes.
     */
    const changed = createMemo(() => {
        const view = here();
        if (!view.id && savedPending() && new URLSearchParams(search()).has('v')) return [];
        return facets().filter((f) => now()[f.name] !== view.params[f.name]);
    });

    /**
     * Where a list in `state` is. On one of the member's own views it stays that view, so Update view can save the
     * change. Elsewhere, one of the member's own when it is exactly that, else the view it differs least from (this
     * one when no other differs less), at that view's path with what differs. So one state has one address, whichever
     * way it was reached: All with Top and Past month is Popular, and Popular with Any time is Popular's, not All's.
     */
    const href = (state: Record<string, string>) => {
        if (here().id) return at(here(), state);
        const exact = personal().find((p) => differences(p.params, state) === 0);
        return exact ? exact.href : at(nearest(state, here()), state);
    };
    /** `to`, a place in this section, with the words the list is searched for (search.tsx): they stay as its view, tab and options change. */
    const keep = (to: string) => {
        const q = block().searchable && new URLSearchParams(search()).get('q');
        return q ? `${to}${to.includes('?') ? '&' : '?'}${new URLSearchParams({ q })}` : to;
    };
    /** Shows the list with `patch` changed. The entry is replaced, so Back leaves the list rather than stepping through its changes. */
    const show = (patch: Record<string, string>) => navigate(keep(href({ ...now(), ...patch })), { replace: true, scroll: false });
    const reset = () => navigate(keep(here().href), { replace: true, scroll: false });
    /** What a view of what the list shows now saves: the page it is saved on, and all the list shows. */
    const toSave = () => ({ path: here().path, params: now() });
    /** Where one of the member's own views opens. */
    const hrefOf = (s: SavedView) => mine(s).href;
    /** Whether `path` is one of the section's tabs. */
    const isTab = (path: string) => views().some((v) => v.path === trim(path));
    /** Whether the viewer may change the section's tabs for everyone (Studio's Structure), on a page that shows them. */
    const admin = () => !!submenu() && holds(me(), ['studio.structure']);
    const offered = (f: Facet) => (f.choices() ?? []).filter((c) => !c.members || signedIn());
    /** Whether the viewer may keep views of their own (`layout.save_views`). */
    const mayKeep = () => signedIn() && holds(me(), ['layout.save_views']);
    /** Whether the viewer may save a view at all: one of their own, or a tab for everyone. */
    const maySave = () => mayKeep() || admin();
    return { facets, now, here, personal, changed, keep, show, reset, toSave, hrefOf, isTab, admin, refresh, offered, signedIn, mayKeep, maySave };
}
export type Views = ReturnType<typeof useViews>;
/** What Display needs of a list: all of it that one with no views to keep has (threads/all.tsx). */
export type Shown = {
    facets: () => Facet[];
    now: () => Record<string, string>;
    changed: () => Facet[];
    show: (patch: Record<string, string>) => void;
    reset: () => void;
    offered: (f: Facet) => Choice[];
    /** Which end of its row the button is at, where the menu opens from: its end, unless this says. */
    align?: 'start';
};

export const FilterIcon = () => (
    <svg class="icon" viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M3 6h18M7 12h10M10 18h4" />
    </svg>
);
const PlusIcon = () => (
    <svg class="icon" viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
        <path d="M12 5v14M5 12h14" />
    </svg>
);
const DisplayIcon = () => (
    <svg class="icon" viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M20 7h-9M14 17H5" />
        <circle cx="17" cy="17" r="3" />
        <circle cx="7" cy="7" r="3" />
    </svg>
);
export const SearchIcon = () => (
    <svg class="icon" viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <circle cx="11" cy="11" r="8" />
        <path d="m21 21-4.3-4.3" />
    </svg>
);
export const XIcon = () => (
    <svg class="icon" viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" aria-hidden="true">
        <path d="M18 6 6 18M6 6l12 12" />
    </svg>
);

/**
 * Display, at the end of the views' row: the one menu of what the list shows (its order and its filters). An icon
 * button filled as a resting tab; open, or while the list shows more than its view's own, as the chosen one, with how many of the options differ on its corner.
 */
export function ViewTools(props: { views: Views | Shown; size?: 'small' | 'mini' }): JSX.Element {
    const size = () => props.size ?? 'small';
    const count = () => props.views.changed().length;
    const name = () => t('web.lists.display');
    /** The button's name takes its content's place, so it says the count. */
    const label = () => (count() ? t('web.lists.display.changed', { count: count() }) : name());
    const face = () => (
        <>
            <DisplayIcon />
            <Show when={count()}>
                <span class="u-corner-count" aria-hidden="true" data-ui="list-display-count">
                    {count()}
                </span>
            </Show>
        </>
    );
    return (
        <div class="list-views-tools" data-ui="list-views-tools" data-changed={count() ? '' : undefined}>
            <OnIntent
                load={() => import('./view-menus')}
                button={(on) => (
                    <button type="button" class={`button ${size()} icon list-views-menu`} aria-label={label()} title={name()} data-ui="list-display-trigger" aria-haspopup="dialog" {...on}>
                        {face()}
                    </button>
                )}
            >
                {(m) => <m.ViewMenu views={props.views} title={name()} label={label()} face={face()} size={size()} />}
            </OnIntent>
        </div>
    );
}

type Menus = typeof import('./view-menus');
const [menusIn, setMenusIn] = createSignal<Menus | null>(null);
let menusAsked = false;
/**
 * The tabs' menus' code, loaded once the page is idle after `want` first holds (the member has views of their own,
 * or may change the section's tabs): until then the tabs are links alone.
 */
export function menusWhen(want: () => boolean): () => Menus | null {
    createEffect(want, (wanted) => {
        if (!wanted || menusAsked) return;
        menusAsked = true;
        const load = () => void import('./view-menus').then(setMenusIn, () => (menusAsked = false));
        if (typeof requestIdleCallback === 'function') requestIdleCallback(load, { timeout: 3000 });
        else setTimeout(load, 500);
    });
    return menusIn;
}

/**
 * The member's own views as tabs, after the section's: links, until their menus' code is in (loaded once the page is
 * idle), which gives each its menu.
 */
export function PersonalTabs(props: { views: Views }): JSX.Element {
    const menus = menusWhen(() => props.views.personal().length > 0);
    return (
        <Show
            when={menus()}
            fallback={
                <For each={props.views.personal()} keyed={(v) => v.id}>
                    {(v) => (
                        <a href={props.views.keep(v().href)} class="u-tab" aria-current={props.views.here().id === v().id ? 'page' : undefined} data-ui="page-tab" data-saved-view={v().id}>
                            <span>{v().name}</span>
                        </a>
                    )}
                </For>
            }
        >
            {(m) => {
                const Tabs = m().PersonalTabs;
                return <Tabs views={props.views} />;
            }}
        </Show>
    );
}

/**
 * The last of the tabs, for a viewer who may save views: "+", which saves what the list shows as a new view, asking
 * for its name (and, for an admin, whether it is a tab for everyone) in a dialog of the menus' code.
 */
export function AddViewTab(props: { views: Views; size: 'small' | 'mini' }): JSX.Element {
    const name = () => t('web.lists.view.add');
    return (
        <Show when={props.views.maySave()}>
            <OnIntent
                load={() => import('./view-menus')}
                button={(on) => (
                    <button type="button" class={`button ${props.size} ghost icon list-views-add`} aria-label={name()} title={name()} data-ui="list-views-add" aria-haspopup="dialog" {...on}>
                        <PlusIcon />
                    </button>
                )}
            >
                {(m) => <m.AddView views={props.views} label={name()} size={props.size} icon={<PlusIcon />} />}
            </OnIntent>
        </Show>
    );
}
