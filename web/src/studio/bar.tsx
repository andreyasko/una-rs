/**
 * Studio's dedicated OS top bar: lives completely outside the member site shell
 * so search, notices, dock, and navigation belong unambiguously to Studio.
 *
 * - Left: Studio launcher link + inline app filter on `/studio`, or Breadcrumb
 *   (`[Studio] / [App Icon + Name]`) + categorized App Switcher inside an app.
 * - Center: Dock of featured & bookmarked apps, a divider, and recent apps,
 *   carrying `data-vt-nav` so its active indicator glides horizontally in sync.
 * - Right: Studio ⌘K search (when inside an app), Studio operational notices,
 *   Back to site, Display settings, and Operator account menu.
 */
import { createEffect, createSignal, For, onCleanup, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { useNavigate } from '../app/router';
import { activeProfile, me } from '../app/session';
import { Avatar, mac, openPalette } from '../frame/frame';
import { OnIntent } from '../frame/intent';
import { observeStickyBar } from '../frame/sticky';
import { areaPath, type Area } from './areas';
import { AppBadge, BellIcon, ChevronDownIcon, DisplayIcon, SearchIcon, SiteIcon } from './icons';
import type { StudioShell } from './launcher';

export function StudioBar(props: { shell: StudioShell; slug: string; area?: Area }): JSX.Element {
    const navigate = useNavigate();
    const isHome = () => props.slug === 'home';
    const pinned = () => props.shell.dockPinned();
    const recent = () => props.shell.dockRecent(props.area?.app);
    const hasDock = () => pinned().length > 0 || recent().length > 0;
    const noticeTotal = () => props.shell.noticeCount();

    const firstMatch = () => {
        const q = props.shell.query().trim().toLowerCase();
        if (!q) return null;
        return (
            props.shell.visibleApps().find((a) => {
                const name = t(`web.studio.area.${a.slug}`).toLowerCase();
                const about = t(`web.studio.area.${a.slug}.about`).toLowerCase();
                const catKey = props.shell.categoryOf(a);
                const cat = catKey ? props.shell.categoryLabel(catKey).toLowerCase() : '';
                return name.includes(q) || about.includes(q) || cat.includes(q) || a.slug.includes(q);
            }) ?? null
        );
    };

    const DockItem = (p: { app: Area }) => {
        const name = () => t(`web.studio.area.${p.app.slug}`);
        const count = () => (p.app.notice ? props.shell.noticeCount(p.app.notice) : 0);
        return (
            <a
                href={areaPath(p.app.slug)}
                class="studio-dock-item"
                data-ui="dock-app"
                data-area={p.app.slug}
                title={name()}
                aria-label={name()}
                aria-current={props.slug === p.app.slug ? 'page' : undefined}
            >
                <AppBadge icon={p.app.icon} category={p.app.category} size="sm" />
                <Show when={count() > 0}>
                    <span class="studio-dock-dot" aria-hidden="true" />
                </Show>
            </a>
        );
    };

    const operator = () => {
        const m = me();
        return activeProfile(m)?.display_name ?? m?.account.email ?? '';
    };

    const noticeLabel = () =>
        noticeTotal() > 0 ? t('web.studio.notices_count', { count: noticeTotal() }) : t('web.studio.home.attention');

    const noticeTrigger = () => (
        <>
            <BellIcon />
            <Show when={noticeTotal() > 0}>
                <span class="badge" aria-hidden="true" data-ui="studio-notices-count">
                    {noticeTotal() >= 100 ? '99+' : noticeTotal()}
                </span>
            </Show>
        </>
    );

    const switcherTrigger = () => (
        <>
            <span class="studio-switcher-label">{t('web.studio.apps_switcher')}</span>
            <ChevronDownIcon />
        </>
    );

    const [barEl, setBarEl] = createSignal<HTMLElement | undefined>(undefined);
    let stopSticky: (() => void) | undefined;
    createEffect(barEl, (el) => {
        stopSticky?.();
        stopSticky = el ? observeStickyBar(el) : undefined;
    });
    onCleanup(() => stopSticky?.());

    return (
        <header class="studio-bar" data-ui="studio-bar" ref={setBarEl}>
            <div class="studio-bar-start">
                <a
                    class="studio-brand"
                    href="/studio"
                    data-ui="studio-home-link"
                    aria-current={isHome() ? 'page' : undefined}
                    onClick={() => props.shell.setQuery('')}
                >
                    <AppBadge icon="home" size="sm" />
                    <span class="studio-brand-name">{t('menu.studio')}</span>
                </a>
                <span class="studio-sep" aria-hidden="true" />
                <Show
                    when={!isHome() && props.area}
                    fallback={
                        <div class="studio-search-wrap">
                            <span class="studio-search-icon" aria-hidden="true">
                                <SearchIcon />
                            </span>
                            <input
                                type="search"
                                class="ui-input studio-search"
                                data-ui="studio-search"
                                aria-label={t('web.studio.filter_apps')}
                                placeholder={t('web.studio.filter_apps')}
                                value={props.shell.query()}
                                onInput={(e) => props.shell.setQuery(e.currentTarget.value)}
                                onKeyDown={(e) => {
                                    if (e.key === 'Enter') {
                                        const hit = firstMatch();
                                        if (hit) {
                                            e.preventDefault();
                                            props.shell.setQuery('');
                                            navigate(areaPath(hit.slug));
                                        }
                                    } else if (e.key === 'Escape' && props.shell.query()) {
                                        e.preventDefault();
                                        props.shell.setQuery('');
                                    }
                                }}
                            />
                        </div>
                    }
                >
                    {(a) => (
                        <nav class="studio-crumb" aria-label={t('web.studio.breadcrumb')}>
                            <a
                                class="studio-crumb-app"
                                href={areaPath(a().slug)}
                                data-ui="studio-crumb-app"
                                aria-current="page"
                            >
                                <AppBadge icon={a().icon} category={a().category} size="sm" />
                                <span class="studio-crumb-title">{t(`web.studio.area.${a().slug}`)}</span>
                            </a>
                        </nav>
                    )}
                </Show>
                <Show when={!isHome()}>
                    <OnIntent
                        load={() => import('./popovers')}
                        button={(on) => (
                            <button
                                type="button"
                                class="button ghost small studio-switcher-btn"
                                aria-haspopup="dialog"
                                aria-expanded="false"
                                aria-label={t('web.studio.apps_switcher')}
                                data-ui="studio-switcher-trigger"
                                {...on}
                            >
                                {switcherTrigger()}
                            </button>
                        )}
                    >
                        {(mod) => (
                            <mod.AppSwitcherPopover
                                shell={props.shell}
                                currentSlug={props.slug}
                                trigger={switcherTrigger()}
                                label={t('web.studio.apps_switcher')}
                                opened
                            />
                        )}
                    </OnIntent>
                </Show>
            </div>

            <Show when={hasDock()}>
                <nav class="studio-dock" data-ui="studio-dock" data-vt-nav aria-label={t('web.studio.dock')}>
                    <For each={pinned()}>{(app) => <DockItem app={app} />}</For>
                    <Show when={pinned().length > 0 && recent().length > 0}>
                        <span class="studio-sep" aria-hidden="true" />
                    </Show>
                    <For each={recent()}>{(app) => <DockItem app={app} />}</For>
                </nav>
            </Show>

            <div class="studio-bar-end">
                <Show when={!isHome()}>
                    <button
                        type="button"
                        class="button ghost small studio-cmd-btn"
                        data-ui="palette-open"
                        aria-haspopup="dialog"
                        aria-keyshortcuts={mac ? 'Meta+K' : 'Control+K'}
                        aria-label={t('web.studio.search_title')}
                        onClick={openPalette}
                    >
                        <SearchIcon />
                        <kbd class="search-key" dir="ltr" aria-hidden="true">
                            {mac ? '⌘K' : 'Ctrl K'}
                        </kbd>
                    </button>
                </Show>
                <Show when={props.shell.notices}>
                    <OnIntent
                        load={() => import('./popovers')}
                        button={(on) => (
                            <button
                                type="button"
                                class="button icon studio-notices-btn"
                                aria-label={noticeLabel()}
                                aria-haspopup="dialog"
                                aria-expanded="false"
                                data-ui="studio-notices-trigger"
                                {...on}
                            >
                                {noticeTrigger()}
                            </button>
                        )}
                    >
                        {(mod) => (
                            <mod.StudioNoticesPopover
                                shell={props.shell}
                                trigger={noticeTrigger()}
                                label={noticeLabel()}
                                opened
                            />
                        )}
                    </OnIntent>
                </Show>
                <a
                    class="button ghost small studio-site-link"
                    href="/"
                    data-ui="studio-site-link"
                    title={t('web.studio.back_to_site')}
                >
                    <SiteIcon />
                    <span class="studio-site-label">{t('web.studio.site')}</span>
                </a>
                <OnIntent
                    load={() => import('../frame/display')}
                    button={(on) => (
                        <button
                            type="button"
                            class="button ghost icon"
                            aria-label={t('web.display.title')}
                            aria-haspopup="dialog"
                            aria-expanded="false"
                            data-ui="popover-trigger"
                            {...on}
                        >
                            <DisplayIcon />
                        </button>
                    )}
                >
                    {(mod) => <mod.Display trigger={<DisplayIcon />} opened />}
                </OnIntent>
                <Show when={me()}>
                    {(m) => {
                        const face = () => (
                            <>
                                <Avatar name={operator()} src={activeProfile(m())?.avatar} />
                                <span class="account-name">{operator()}</span>
                            </>
                        );
                        return (
                            <OnIntent
                                load={() => import('./account-menu')}
                                arrows
                                button={(on) => (
                                    <button
                                        type="button"
                                        class="button ghost account-button"
                                        aria-label={t('web.account.menu', { name: operator() })}
                                        aria-haspopup="menu"
                                        aria-expanded="false"
                                        data-ui="menu-trigger"
                                        {...on}
                                    >
                                        {face()}
                                    </button>
                                )}
                            >
                                {(mod, focus) => (
                                    <mod.StudioAccountMenu
                                        me={m()}
                                        trigger={face()}
                                        label={t('web.account.menu', { name: operator() })}
                                        opened={focus}
                                    />
                                )}
                            </OnIntent>
                        );
                    }}
                </Show>
            </div>
        </header>
    );
}
