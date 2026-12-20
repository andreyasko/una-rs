/**
 * A list's views (docs/list-navigation.md, "Views"): the section's tabs are the views, the Filter and Display menus at
 * the end of their row change the one shown, and a changed view shows what changed under the row, each change undone
 * on its own, with Reset. The address holds every change, so a link, Back and a reload show the same list.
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
export type ViewsBlock = { kind: string; endpoint?: string | null; address?: string[]; preset?: Record<string, unknown>; views?: ListView[] };

export type Choice = { value: string; label: string; members?: boolean };
/** Something a list can be filtered or shown by: one param of its endpoint, and its choices. */
export type Facet = {
    name: string;
    label: string;
    where: 'filter' | 'display';
    /** What no value means, for a filter ("Any category"); a display param always has a value. */
    any?: string;
    choices: () => Choice[] | undefined;
};

const words = (prefix: string, values: readonly string[], members = false): Choice[] => values.map((value) => ({ value, label: t(`${prefix}.${value}`), members }));

type Category = { id: string; name: string; parent_id?: string | null };
/** A module's categories, read once a page asks: what Filter offers and what a category's chip says. */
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
                    // Asked again next time: a chip says its facet alone until then.
                    .catch(() => (asked = false));
            }
            return list();
        };
        categories.set(module, read);
    }
    return read;
}

/** What each kind of list may be filtered and shown by, in the order the menus offer them. */
const FACETS: Record<string, () => Facet[]> = {
    'discussions.list': () => [
        { name: 'category', where: 'filter', label: t('web.lists.filter.category'), any: t('web.lists.filter.category.any'), choices: categoriesOf('discussions') },
        {
            name: 'filter',
            where: 'filter',
            label: t('web.lists.filter.show'),
            any: t('web.lists.filter.show.any'),
            choices: () => [...words('web.lists.filter.value', ['unreplied', 'unresolved', 'resolved']), ...words('web.lists.filter.value', ['subscribed', 'partaken', 'unread'], true)],
        },
        { name: 'period', where: 'filter', label: t('web.lists.filter.posted'), any: t('web.lists.filter.posted.any'), choices: () => words('web.lists.period', ['day', 'week', 'month', 'year']) },
        { name: 'sort', where: 'display', label: t('web.lists.order'), choices: () => words('web.lists.sort', ORDERS['discussions.list'] ?? []) },
    ],
};

/** Whether a block's list shows as views: its kind has facets and the page's address may change it. */
export const hasViews = (block: ViewsBlock | null | undefined): boolean => !!block && !!FACETS[block.kind] && (block.address?.length ?? 0) > 0;

const trim = (path: string) => path.replace(/\/+$/, '') || '/';
const queryOf = (params: Record<string, string>) => new URLSearchParams(Object.entries(params)).toString();

export type SavedView = Schemas['SavedView'];
/** The signed-in profile's saved views (`/me/saved-views`), read once a list with views asks. */
const [savedFor, setSavedFor] = createSignal<{ profile: string; items: SavedView[] } | null>(null);
let asking: string | null = null;
export function savedViews(): SavedView[] {
    const profile = me()?.active_profile_id;
    if (!profile) return [];
    const held = savedFor();
    if (held?.profile === profile) return held.items;
    if (asking !== profile) {
        asking = profile;
        get<Schemas['SavedViews']>('/me/saved-views').then(
            (r) => setSavedFor({ profile, items: r.items }),
            () => (asking = null),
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
    /** A value as the list reads it: a display param without one is the list's own first (`activity`). */
    const read = (params: Record<string, unknown>) => {
        const out: Record<string, string> = {};
        for (const f of facets()) {
            const value = params[f.name];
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
    const changed = createMemo(() => facets().filter((f) => now()[f.name] !== here().params[f.name]));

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
    /** Shows the list with `patch` changed. The entry is replaced, so Back leaves the list rather than stepping through its changes. */
    const show = (patch: Record<string, string>) => navigate(href({ ...now(), ...patch }), { replace: true, scroll: false });
    const reset = () => navigate(here().href, { replace: true, scroll: false });
    /** What a view of what the list shows now saves: the page it is saved on, and all the list shows. */
    const toSave = () => ({ path: here().path, params: now() });
    /** Where one of the member's own views opens. */
    const hrefOf = (s: SavedView) => mine(s).href;
    /** Whether `path` is one of the section's tabs. */
    const isTab = (path: string) => views().some((v) => v.path === trim(path));
    /** Whether the viewer may change the section's tabs for everyone (Studio's Structure), on a page that shows them. */
    const admin = () => !!submenu() && holds(me(), ['studio.structure']);
    const label = (f: Facet, value: string) => (value === '' ? (f.any ?? '') : (f.choices()?.find((c) => c.value === value)?.label ?? ''));
    const offered = (f: Facet) => (f.choices() ?? []).filter((c) => !c.members || signedIn());
    const filters = () => facets().filter((f) => f.where === 'filter');
    const displays = () => facets().filter((f) => f.where === 'display');
    /** Filters changed from the view's own, which the Filter button counts. */
    const filtered = () => changed().filter((f) => f.where === 'filter').length;
    return { facets, now, here, personal, changed, show, reset, toSave, hrefOf, isTab, admin, refresh, label, offered, filters, displays, filtered, signedIn };
}
export type Views = ReturnType<typeof useViews>;

export const FilterIcon = () => (
    <svg class="icon" viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M3 6h18M7 12h10M10 18h4" />
    </svg>
);
const DisplayIcon = () => (
    <svg class="icon" viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M20 7h-9M14 17H5" />
        <circle cx="17" cy="17" r="3" />
        <circle cx="7" cy="7" r="3" />
    </svg>
);
export const XIcon = () => (
    <svg class="icon" viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" aria-hidden="true">
        <path d="M18 6 6 18M6 6l12 12" />
    </svg>
);

/** A menu button: its icon alone, named on hover, until it is pressed and its menu's code is in. */
function MenuButton(props: { views: Views; which: 'filter' | 'display'; size: 'small' | 'mini' }): JSX.Element {
    const name = () => t(props.which === 'filter' ? 'web.lists.filter' : 'web.lists.display');
    const face = () => (
        <>
            {props.which === 'filter' ? <FilterIcon /> : <DisplayIcon />}
            <Show when={props.which === 'filter' && props.views.filtered()}>
                <span class="badge list-views-count" aria-hidden="true">
                    {props.views.filtered()}
                </span>
            </Show>
        </>
    );
    return (
        <OnIntent
            load={() => import('./view-menus')}
            button={(on) => (
                <button type="button" class={`button ${props.size} ghost icon list-views-menu`} aria-label={name()} title={name()} data-ui={`list-${props.which}-trigger`} aria-haspopup="dialog" {...on}>
                    {face()}
                </button>
            )}
        >
            {(m) => <m.ViewMenu views={props.views} which={props.which} label={name()} face={face()} size={props.size} />}
        </OnIntent>
    );
}

/** Filter and Display, at the end of the views' row. */
export function ViewTools(props: { views: Views; size?: 'small' | 'mini' }): JSX.Element {
    return (
        <div class="list-views-tools" data-ui="list-views-tools">
            <Show when={props.views.filters().length}>
                <MenuButton views={props.views} which="filter" size={props.size ?? 'small'} />
            </Show>
            <Show when={props.views.displays().length}>
                <MenuButton views={props.views} which="display" size={props.size ?? 'small'} />
            </Show>
        </div>
    );
}

/** Saves what the list shows as the member's own view it is: what it sets is what the list shows now. */
async function update(views: Views) {
    const id = views.here().id;
    if (!id) return;
    const [{ send }, { notify }, { problemText }] = await Promise.all([import('../app/send'), import('../app/notify'), import('../app/problems')]);
    try {
        const saved = await send<SavedView>('PATCH', `/me/saved-views/${id}`, { params: views.toSave().params });
        changeSaved((items) => items.map((i) => (i.id === saved.id ? saved : i)));
        navigate(views.hrefOf(saved), { replace: true, scroll: false });
        notify({ kind: 'success', title: t('web.lists.view.updated') });
    } catch (e) {
        notify({ kind: 'error', title: problemText(e) });
    }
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

/** Makes the section's tab show what the list shows now, for everyone. */
async function updateTab(views: Views) {
    const path = views.here().path;
    const [{ send }, { notify }, { problemText }] = await Promise.all([import('../app/send'), import('../app/notify'), import('../app/problems')]);
    try {
        await send('PATCH', '/admin/layout/tabs', { path, params: views.now() });
        // The page again, as its tab now shows it.
        navigate(path, { replace: true, scroll: false });
        setTimeout(() => views.refresh(), 0);
        notify({ kind: 'success', title: t('web.lists.tab.updated') });
    } catch (e) {
        notify({ kind: 'error', title: problemText(e) });
    }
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
                        <a href={v().href} class="u-tab" aria-current={props.views.here().id === v().id ? 'page' : undefined} data-ui="page-tab" data-saved-view={v().id}>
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

/** What the view shows beyond its own, each a chip that takes it back, and Reset; nothing when it is its view. */
export function ViewChanges(props: { views: Views }): JSX.Element {
    return (
        <Show when={props.views.changed().length}>
            <div class="list-views-changes" role="group" aria-label={t('web.lists.changes')} data-ui="list-views-changes" data-vt-skip="">
                <For each={props.views.changed()}>
                    {(f) => {
                        const what = () => `${f.label}: ${props.views.label(f, props.views.now()[f.name] ?? '')}`;
                        return (
                            <button
                                type="button"
                                class="button chip mini list-views-change"
                                aria-label={t('web.lists.change.remove', { what: what() })}
                                data-ui="list-views-change"
                                data-name={f.name}
                                onClick={() => props.views.show({ [f.name]: props.views.here().params[f.name] ?? '' })}
                            >
                                <span>{what()}</span>
                                <XIcon />
                            </button>
                        );
                    }}
                </For>
                <span class="list-views-end">
                    <button type="button" class="button ghost mini" data-ui="list-views-reset" onClick={() => props.views.reset()}>
                        {t('web.lists.reset')}
                    </button>
                    <Show when={props.views.signedIn()}>
                        <Show when={props.views.here().id}>
                            <button type="button" class="button ghost mini" data-ui="list-views-update" onClick={() => void update(props.views)}>
                                {t('web.lists.view.update')}
                            </button>
                        </Show>
                        <Show when={!props.views.here().id && props.views.admin() && props.views.isTab(props.views.here().path)}>
                            <button type="button" class="button ghost mini" data-ui="list-tab-update" data-agent-confirm="" onClick={() => void updateTab(props.views)}>
                                {t('web.lists.tab.update')}
                            </button>
                        </Show>
                        <OnIntent
                            load={() => import('./view-menus')}
                            button={(on) => (
                                <button type="button" class="button ghost mini" data-ui="list-views-save" aria-haspopup="dialog" {...on}>
                                    {t('web.lists.view.save')}
                                </button>
                            )}
                        >
                            {(m) => <m.SaveView views={props.views} label={t('web.lists.view.save')} />}
                        </OnIntent>
                    </Show>
                </span>
            </div>
        </Show>
    );
}
