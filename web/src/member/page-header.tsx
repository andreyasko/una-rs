/**
 * Consolidated Page Header: optional cover band, Line 1 (icon + title or
 * breadcrumb + prioritized actions with deterministic More overflow), and
 * Line 2 (submenu tabs in `underline` or `capsule` variant and `md` or `sm`
 * size). Driven by `ResolvedPage.header` in one round trip and shared by
 * member and guest pages. An item's page, which has no header of its own,
 * has the same band with its way back in it (`up`, blocks/parts.tsx's
 * UpBar): Back and the places it is in, where a list has its title.
 */
import { createMemo, createSignal, flush, For, merge, onCleanup, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { has, t } from '../app/i18n';
import { navigate, useLocation, type Where } from '../app/router';
import { branding } from '../app/site';
import { OnIntent } from '../frame/intent';
import { hrefOf, isExternal, labelOf } from '../frame/links';
import { Icon } from '../frame/icon';
import { UpBar } from '../blocks/parts';
import { headCompact, stickHead } from './head-stick';
import type { MenuEntry } from '../ui/menu';
import { ListSearch } from '../lists/search';
import { AddViewTab, hasViews, menusWhen, PersonalTabs, SearchIcon, useViews, ViewTools, type ViewsBlock } from '../lists/views';

type Header = Schemas['ResolvedPageHeader'];
type MenuItem = Schemas['MenuItem'];
type Emphasis = Schemas['MenuItemEmphasis'];
type Crumb = Schemas['HeaderBreadcrumb'];

/** The header of a page that has only its way back: an item's. */
const BARE: Header = {
    section: null,
    title: '',
    title_key: null,
    title_visible: false,
    icon: null,
    cover_visible: false,
    cover_image: null,
    tabs_variant: 'capsule',
    tabs_size: 'md',
    actions_max_visible: 3,
    search_scope: null,
};

export type HeaderAction = {
    id: string;
    label: string;
    icon: string | null;
    href: string;
    external: boolean;
    emphasis: Emphasis;
    ui?: string;
};

const labelFor = (text: string, key?: string | null) => text || (key && has(key) ? t(key) : key) || '';

/**
 * Which of a section's tabs is the page: a tab's path is the address's, and its query (Groups' `?show=mine`) is in
 * the address's too. When two tabs match, the one naming more of the address wins, so All (`/groups`) isn't current
 * beside Yours (`/groups?show=mine`).
 */
function currentTab(pathname: string, search: string, hrefs: string[]): string | null {
    const clean = (p: string) => (p.length > 1 && p.endsWith('/') ? p.slice(0, -1) : p);
    const here = new URLSearchParams(search);
    let best: string | null = null;
    let named = -1;
    for (const href of hrefs) {
        const [path = href, query = ''] = href.split('?');
        if (clean(path) !== clean(pathname)) continue;
        const wants = [...new URLSearchParams(query)];
        if (!wants.every(([k, v]) => here.get(k) === v)) continue;
        if (wants.length > named) [best, named] = [href, wants.length];
    }
    return best;
}

/**
 * Deterministic O(n) partition for page header actions:
 * - Items marked `overflow` always live in the More menu.
 * - Items marked `primary` take priority to remain visible outside More (up to `maxVisible`).
 * - Remaining slots up to `maxVisible` are filled by non-primary items in menu order; extras spill into More.
 * - Visible render order: non-primary/icon actions first, primary CTA(s) trailing, then More (`...`) if any.
 */
export function partitionHeaderActions(items: HeaderAction[], maxVisible: number): { visible: HeaderAction[]; overflow: HeaderAction[] } {
    const cap = Math.max(0, maxVisible);
    const explicitOverflow: HeaderAction[] = [];
    const primaries: HeaderAction[] = [];
    const regular: HeaderAction[] = [];
    for (const item of items) {
        if (item.emphasis === 'overflow') explicitOverflow.push(item);
        else if (item.emphasis === 'primary') primaries.push(item);
        else regular.push(item);
    }
    const keptPrimary = primaries.slice(0, cap);
    const spilledPrimary = primaries.slice(cap);
    const regularSlots = Math.max(0, cap - keptPrimary.length);
    const keptRegular = regular.slice(0, regularSlots);
    const spilledRegular = regular.slice(regularSlots);
    return {
        visible: [...keptRegular, ...keptPrimary],
        overflow: [...spilledRegular, ...spilledPrimary, ...explicitOverflow],
    };
}

function toHeaderActions(header: Header): HeaderAction[] {
    const out: HeaderAction[] = [];
    if (header.search_scope) {
        out.push({
            id: '__search',
            label: t('web.search.submit'),
            icon: '__search',
            href: `/search?kind=${encodeURIComponent(header.search_scope)}`,
            external: false,
            emphasis: 'icon',
            ui: 'page-header-search',
        });
    }
    for (const item of header.actions ?? []) {
        const href = hrefOf(item);
        if (!href) continue;
        out.push({
            id: item.id,
            label: labelOf(item),
            icon: item.icon ?? null,
            href,
            external: isExternal(item),
            emphasis: item.emphasis ?? 'default',
            ui: href === '/groups/new' ? 'group-create' : undefined,
        });
    }
    return out;
}

/**
 * `list`, the page's list that shows as views: its Display menu ends the tabs' row. `up`, an item's way back,
 * stands in the title's place: the item's own title is its page's heading. `at`, the address the page is shown at,
 * where that isn't yet the browser's (member/page.tsx).
 */
export function PageHeader(props: { header: Header | null; up?: Crumb[] | null; list?: ViewsBlock | null; submenu?: string | null; refresh?: (then?: () => void) => void; at?: () => Where }): JSX.Element {
    const address = useLocation();
    const location = { get pathname() { return (props.at?.() ?? address).pathname; }, get search() { return (props.at?.() ?? address).search; } };
    const head = () => props.header ?? BARE;
    const up = () => (props.up?.length ? props.up : null);
    const listed = () => hasViews(props.list);
    const views = useViews(
        () => props.list ?? { kind: '' },
        () => location.pathname,
        { search: () => location.search, submenu: () => props.submenu, refresh: (then?: () => void) => (props.refresh ? props.refresh(then) : then?.()) },
    );
    /**
     * Whether Search narrows the page's own list (lists/search.tsx): the list may be searched, and is of the kind the
     * header searches. Elsewhere it is a link to the search page.
     */
    const inPlace = () => listed() && !!props.list?.searchable && props.list.kind === `${head().search_scope}.list`;
    const words = () => (inPlace() ? (new URLSearchParams(location.search).get('q') ?? '') : '');
    /** Whether the reader opened the field; with words in the address it is open anyway. */
    const [opened, setOpened] = createSignal(false);
    const searching = () => inPlace() && (opened() || !!words());
    let actionsRow: HTMLDivElement | undefined;
    const closeSearch = (refocus: boolean) => {
        setOpened(false);
        flush();
        if (refocus) actionsRow?.querySelector<HTMLElement>('[data-ui="page-header-search"], [data-ui="page-header-more"]')?.focus();
    };
    const title = () => labelFor(head().title, head().title_key);
    const coverSrc = () => head().cover_image ?? branding()?.images?.cover ?? null;
    const coverHidden = () => head().cover_hidden_on?.join(' ') || undefined;
    const titleHidden = () => head().title_hidden_on?.join(' ') || undefined;
    const crumbs = () => head().breadcrumbs ?? [];
    const tabs = () => head().tabs ?? [];
    const menus = menusWhen(() => listed() && views.admin());
    // On one of the member's own views, that tab is the page and none of the section's is.
    const current = () => (listed() && views.here().id ? null : currentTab(location.pathname, location.search, tabs().map((item) => hrefOf(item) ?? '/')));
    const partitioned = createMemo(() => partitionHeaderActions(toHeaderActions(head()), head().actions_max_visible ?? 3));

    /** Search: a button that opens the field in its place, or a link to the search page. */
    const SearchAction = () => (
        <Show
            when={inPlace()}
            fallback={
                <a href={`/search?kind=${encodeURIComponent(head().search_scope ?? '')}`} class={`button ${control()} icon`} aria-label={t('web.search.submit')} data-ui="page-header-search" data-emphasis="icon">
                    <SearchIcon />
                </a>
            }
        >
            <button type="button" class={`button ${control()} icon`} aria-label={t('web.lists.search')} title={t('web.lists.search')} data-ui="page-header-search" data-emphasis="icon" onClick={() => setOpened(true)}>
                <SearchIcon />
            </button>
        </Show>
    );

    const overflowEntries = (): MenuEntry[] =>
        partitioned().overflow.map((a) => ({
            kind: 'action',
            value: a.id,
            label: a.label,
            icon: a.icon && a.icon !== '__search' ? () => <Icon name={a.icon} /> : undefined,
        }));

    const onOverflowSelect = (value: string) => {
        const action = partitioned().overflow.find((a) => a.id === value);
        if (!action) return;
        if (action.id === '__search' && inPlace()) return void setOpened(true);
        if (action.external) window.open(action.href, '_blank', 'noopener,noreferrer');
        else navigate(action.href);
    };

    // Compact, its tabs and buttons are a size down the scale; the reader's scrolling sets it, and a new page keeps it
    // (head-stick.ts).
    const [compact, setCompact] = createSignal(headCompact());
    const control = () => (compact() ? 'mini' : 'small');
    const tabSize = () => (compact() ? 'sm' : head().tabs_size);
    const stick = (el: HTMLElement) => {
        const stop = stickHead(el, setCompact);
        onCleanup(stop);
    };

    const showRow = () => !!up() || head().title_visible || partitioned().visible.length > 0 || partitioned().overflow.length > 0;

    return (
        <header
            ref={stick}
            class="page-head"
            data-ui="page-header"
            data-section={head().section ?? undefined}
            data-compact={compact() ? '' : undefined}
            data-vt-skip=""
        >
            <Show when={head().cover_visible}>
                <div class="page-cover" data-ui="page-cover" data-hidden-on={coverHidden()} aria-hidden="true">
                    <Show when={coverSrc()}>{(src) => <img src={src()} alt="" />}</Show>
                </div>
            </Show>

            <Show when={showRow()}>
                <div class="page-head-row" data-hidden-on={!up() && !partitioned().visible.length && !partitioned().overflow.length ? titleHidden() : undefined}>
                    <Show when={up()}>{(places) => <UpBar up={places()} size={control()} />}</Show>
                    <Show when={!up() && head().title_visible}>
                        <div class="page-head-lead" data-hidden-on={titleHidden()}>
                            <Show when={head().icon}>
                                {(name) => (
                                    <span class="page-head-icon" aria-hidden="true">
                                        <Icon name={name()} />
                                    </span>
                                )}
                            </Show>
                            <Show
                                when={crumbs().length > 0}
                                fallback={<h1 class="page-head-title">{title()}</h1>}
                            >
                                <nav class="page-head-crumbs" aria-label={t('web.page.breadcrumbs')}>
                                    <For each={crumbs()}>
                                        {(crumb, i) => {
                                            const text = () => labelFor(crumb.label, crumb.label_key);
                                            const last = () => i() === crumbs().length - 1;
                                            return (
                                                <>
                                                    <Show when={i() > 0}>
                                                        <span class="page-head-crumb-sep" aria-hidden="true">/</span>
                                                    </Show>
                                                    <Show
                                                        when={!last() && crumb.path}
                                                        fallback={<h1 class="page-head-title">{text()}</h1>}
                                                    >
                                                        {(path) => (
                                                            <a class="page-head-crumb" href={path()}>
                                                                {text()}
                                                            </a>
                                                        )}
                                                    </Show>
                                                </>
                                            );
                                        }}
                                    </For>
                                </nav>
                            </Show>
                        </div>
                    </Show>

                    <Show when={partitioned().visible.length > 0 || partitioned().overflow.length > 0}>
                        <div class="page-head-actions" data-ui="page-header-actions" ref={(el: HTMLDivElement) => (actionsRow = el)}>
                            <Show when={searching()}>
                                <ListSearch q={words()} list={props.list!} size={control()} path={location.pathname} focus={opened()} open={() => setOpened(true)} close={closeSearch} />
                            </Show>
                            <For each={partitioned().visible}>
                                {(action) => {
                                    if (action.id === '__search')
                                        return (
                                            <Show when={!searching()}>
                                                <SearchAction />
                                            </Show>
                                        );
                                    const cls = () =>
                                        action.emphasis === 'primary'
                                            ? `button primary ${control()}`
                                            : action.emphasis === 'icon'
                                              ? `button ${control()} icon`
                                              : `button ${control()}`;
                                    return (
                                        <a
                                            href={action.href}
                                            class={cls()}
                                            aria-label={action.emphasis === 'icon' ? action.label : undefined}
                                            data-ui={action.ui ?? 'page-header-action'}
                                            data-emphasis={action.emphasis}
                                            target={action.external ? '_blank' : undefined}
                                            rel={action.external ? 'noopener noreferrer' : undefined}
                                        >
                                            <Show when={action.icon}>
                                                {(name) => <Icon name={name()} />}
                                            </Show>
                                            <Show when={action.emphasis !== 'icon'}>
                                                <span class="page-head-label">{action.label}</span>
                                            </Show>
                                        </a>
                                    );
                                }}
                            </For>
                            <Show when={partitioned().overflow.length > 0}>
                                <OnIntent
                                    load={() => import('../ui/menu')}
                                    arrows
                                    button={(on) => (
                                        <button
                                            type="button"
                                            class={`button ${control()} icon`}
                                            aria-label={t('web.nav.more')}
                                            aria-haspopup="menu"
                                            aria-expanded="false"
                                            data-ui="page-header-more"
                                            {...on}
                                        >
                                            <Icon name="ellipsis" />
                                        </button>
                                    )}
                                >
                                    {(m, focus) => (
                                        <m.Menu
                                            label={t('web.nav.more')}
                                            pendingLabel={t('web.working')}
                                            triggerClass={`button ${control()} icon`}
                                            trigger={<Icon name="ellipsis" />}
                                            entries={overflowEntries()}
                                            onAction={onOverflowSelect}
                                            openOnMount={focus}
                                        />
                                    )}
                                </OnIntent>
                            </Show>
                        </div>
                    </Show>
                </div>
            </Show>

            <Show when={tabs().length > 0 || listed()}>
                <nav
                    class="page-head-tabs"
                    data-ui="page-header-tabs"
                    data-vt-skip=""
                    data-vt-tabs=""
                    data-vt-indicator="none"
                    data-variant={head().tabs_variant}
                    data-size={tabSize()}
                    aria-label={title() || t('web.page.sections')}
                >
                    <div class="u-tabs" data-vt-indicator-host="" data-variant={head().tabs_variant} data-size={tabSize()}>
                        {/* Keyed by where a tab goes: the page read again (a tab renamed) keeps its tabs, and focus on one. */}
                        <For each={tabs()} keyed={(item: MenuItem) => `${item.id}:${hrefOf(item) ?? ''}`}>
                            {(item: () => MenuItem) => {
                                const href = () => hrefOf(item()) ?? '/';
                                const ext = () => isExternal(item());
                                // Drawn once: its menu, when it comes, gives the same link what it needs, so a tab under the
                                // pointer, or with focus, isn't replaced.
                                const [area, setArea] = createSignal<JSX.HTMLAttributes<HTMLAnchorElement>>({}, { ownedWrite: true });
                                const tab = (
                                    <a
                                        {...(merge(area) as JSX.HTMLAttributes<HTMLAnchorElement>)}
                                        href={views.isTab(href()) ? views.keep(href()) : href()}
                                        class="u-tab"
                                        aria-current={current() === href() ? 'page' : undefined}
                                        data-ui="page-tab"
                                        target={ext() ? '_blank' : undefined}
                                        rel={ext() ? 'noopener noreferrer' : undefined}
                                    >
                                        <Show when={item().icon}>{(name) => <Icon name={name()} />}</Show>
                                        <span>{labelOf(item())}</span>
                                    </a>
                                );
                                // An admin's tab of the list has a menu that changes it for everyone, once its code is in.
                                return (
                                    <Show when={views.admin() && views.isTab(href()) ? menus() : null} fallback={tab}>
                                        {(m) => {
                                            const Tab = m().SectionTab;
                                            return <Tab views={views} path={href()} name={labelOf(item())} first={tabs()[0]?.id === item().id} render={(p) => (setArea(() => p), tab)} />;
                                        }}
                                    </Show>
                                );
                            }}
                        </For>
                        <Show when={listed()}>
                            <PersonalTabs views={views} />
                            <AddViewTab views={views} size={control()} />
                        </Show>
                    </div>
                    <Show when={listed()}>
                        <div class="page-head-tabs-end">
                            <ViewTools views={views} size={control()} />
                        </div>
                    </Show>
                </nav>
            </Show>
        </header>
    );
}
