/**
 * The main navigation, filled from the site's menus (`GET
 * /layout/navigation`), in the slot the frame asks for:
 *
 * - `rail`: the rail menu's items beside the page, icons and labels, with
 *   their counts and the current one marked; a button or a press on its
 *   edge folds it to icons, and a drag on its edge sets its width
 *   (rail-edge.tsx), which this browser remembers. Tablets and Studio get the icons alone:
 *   Studio's own rail of areas sits beside it, so the app's sections stay
 *   one press away there and keep their meaning (docs/web-frame.md).
 * - `bar`: phones. The bar menu's first `bar_items` items and More, a sheet
 *   with the rest of the bar's menu and the rail's items it doesn't have;
 *   the rail's items when the bar's menu has none this phone shows. More
 *   says in words when it holds a count or the page shown. 56 px tall,
 *   above the home indicator's inset. After the page in the document, as
 *   it is drawn last.
 * - `sections`: the `top` layout, the rail menu's items in the top bar as
 *   capsule tabs (`.u-tabs`, controls.css), as UNA's and NEO's header menu.
 *
 * Its chunk also brings the palette's shortcut (shortcut.ts), asks for
 * the navigation again when the tab comes back after a minute or more,
 * and, once a new build is out (app/chunks.ts), lets a link load its page
 * from the server rather than from this page's chunks, which are gone.
 *
 * Studio is the last item of each for those who may open it, as the top
 * bar had it. Items Studio's menus hide on this screen (UNA's "Hidden on")
 * are left out, and so is what this app can't open (an action that runs in
 * place, words, the copyright line). A lazy chunk: the frame reserves its
 * room until it comes.
 */
import { createEffect, createSignal, For, Loading, Show } from 'solid-js';
import { useLocation } from '../app/router';
import type { JSX } from '@solidjs/web';
import { failed, pressed, stale } from '../app/chunks';
import { t } from '../app/i18n';
import { folded, navigation, reloadNavigation, setFolded, type NavLink } from '../app/navigation';
import { me } from '../app/session';
import { remember } from '../app/storage';
import { canOpenStudio } from '../app/studio-access';
import { Icon } from './icon';
import { countOf, hrefOf, isCurrent, isExternal, labelOf, refreshNotices, sameAs, shortCount, usable } from './links';
export { Icon };
import { installShortcut } from './shortcut';
import './nav.css';

// The site's navigation may have changed since it was asked (Studio, another tab): asked again when the tab is shown
// again, at most once a minute; the server answers it from memory.
let navAsked = Date.now();
document.addEventListener('visibilitychange', () => {
    if (document.visibilityState !== 'visible' || Date.now() - navAsked < 60_000) return;
    navAsked = Date.now();
    void reloadNavigation();
});

// A new build is out: a link is followed by the browser, which loads the new build's page, not by the router, whose
// chunks for it may be gone. Before the router's and the app's own handlers, which are delegated to the document.
addEventListener('click', (e) => stale() && e.target instanceof Element && e.target.closest('a[href]') && e.stopPropagation(), true);

// One attempt per press: a sheet whose code didn't come stays closed, says so, and the next press asks again.
const moreCode = pressed(() => import('./more'));
// The sidebar's edge (rail-edge.tsx) in a chunk of its own, asked for when the sidebar is drawn: the navigation's chunk
// is in every first view's budget, and the edge only draws over the sidebar's border, so nothing moves when it comes.
const edgeCode = pressed(() => import('./rail-edge'));

/** Folds the sidebar to its icons, or unfolds it, as this browser will remember. */
function fold(next: boolean) {
    setFolded(next);
    remember('una.rail', next ? 'icons' : null);
}

/** Studio, as the last item, for those who may open it. */
const STUDIO: NavLink = { id: 'studio', label: 'Studio', label_key: 'menu.studio', icon: 'wrench', target: { type: 'action', action: 'studio' } } as NavLink;

export function withStudio(items: NavLink[]): NavLink[] {
    return canOpenStudio(me()) && !items.some((i) => sameAs(i, STUDIO)) ? [...items, STUDIO] : items;
}

/** A link of the navigation: its icon, its words, its count (in the badge, and in words for screen readers). */
export function Item(props: { link: NavLink; icon?: boolean; tooltip?: boolean; tab?: boolean; onClick?: () => void }): JSX.Element {
    const location = useLocation();
    const href = () => hrefOf(props.link) ?? '/';
    const count = () => countOf(props.link);
    const external = () => isExternal(props.link);
    return (
        <a
            href={href()}
            class={props.tab ? 'u-tab nav-item' : 'nav-item'}
            aria-current={isCurrent(location.pathname, href()) ? 'page' : undefined}
            data-ui={sameAs(props.link, STUDIO) ? 'nav-studio' : 'nav-item'}
            data-href={href()}
            title={props.tooltip ? labelOf(props.link) : undefined}
            target={external() ? '_blank' : undefined}
            rel={external() ? 'noopener noreferrer' : undefined}
            onClick={() => props.onClick?.()}
        >
            <Show when={props.icon !== false}>
                <span class="nav-icon">
                    <Icon name={props.link.icon} />
                    <Show when={count() > 0}>
                        <span class="badge nav-count" aria-hidden="true" data-ui="nav-count">
                            {shortCount(count())}
                        </span>
                    </Show>
                </span>
            </Show>
            <span class="nav-label">{labelOf(props.link)}</span>
            <Show when={props.icon === false && count() > 0}>
                <span class="badge" aria-hidden="true">
                    {shortCount(count())}
                </span>
            </Show>
            <Show when={count() > 0}>
                <span class="visually-hidden">{t('web.nav.count', { count: count() })}</span>
            </Show>
        </a>
    );
}

/** The rail's rows: vertical capsule tabs, words alone until hovered, the page shown's fill crossfading in (nav.css). */
export const RAIL_TABS = { 'data-variant': 'capsule', 'data-orientation': 'vertical', 'data-size': 'lg', 'data-chrome': 'text', 'data-shape': 'rounded' } as const;

/**
 * The sidebar: the site at its head (`head`), the menu as vertical capsule tabs, and at its foot the tools the frame
 * hands it (`tools`: search, display, notifications, the account) above the fold's row. Its head and tools are given
 * only where the sidebar stands in for the top bar; Studio keeps its bar, and the rail beside it is the menu alone.
 */
function Rail(props: { head?: JSX.Element; tools?: JSX.Element }): JSX.Element {
    const items = () => withStudio((navigation()?.rail.items ?? []).filter(usable));
    const location = useLocation();
    const iconOnly = () => folded() || location.pathname.startsWith('/studio');
    void edgeCode.get().catch(() => {});
    return (
        <nav class="rail" id="rail" data-ui="rail" data-vt-nav data-vt-indicator="none" aria-label={t('web.nav.sections')}>
            <Show when={props.head}>
                <div class="rail-head">{props.head}</div>
            </Show>
            <div class="u-tabs rail-items" data-vt-indicator-host="" {...RAIL_TABS}>
                <For each={items()}>{(link) => <Item link={link} tooltip={iconOnly()} tab />}</For>
            </div>
            <div class="u-tabs rail-foot" {...RAIL_TABS}>
                {props.tools}
                <button
                    type="button"
                    class="u-tab nav-item rail-toggle"
                    data-ui="rail-toggle"
                    aria-controls="rail"
                    aria-expanded={folded() ? 'false' : 'true'}
                    title={folded() ? t('web.nav.expand') : undefined}
                    onClick={() => fold(!folded())}
                >
                    <span class="nav-icon">
                        <Icon name={folded() ? 'panel-left-open' : 'panel-left-close'} />
                    </span>
                    <span class="nav-label">{t(folded() ? 'web.nav.expand' : 'web.nav.collapse')}</span>
                </button>
            </div>
            {edgeCode.mod()?.Edge({ t, folded, fold, remember })}
        </nav>
    );
}

function Bar(): JSX.Element {
    const location = useLocation();
    const size = () => navigation()?.bar_items ?? 4;
    // The bar's menu as this phone shows it, else the rail's: never a bar of More alone.
    const bar = () => {
        const own = (navigation()?.bar.items ?? []).filter(usable);
        return own.length > 0 ? own : (navigation()?.rail.items ?? []).filter(usable);
    };
    const shown = () => bar().slice(0, size());
    // More: what the bar has no room for, then the rail's items it doesn't have.
    const rest = () => {
        const extra = [...bar().slice(size()), ...(navigation()?.rail.items ?? []).filter(usable)];
        const out: NavLink[] = [];
        for (const link of withStudio(extra)) if (!shown().some((s) => sameAs(s, link)) && !out.some((o) => sameAs(o, link))) out.push(link);
        return out;
    };
    const [more, setMore] = createSignal<boolean | null>(null);
    let button: HTMLButtonElement | undefined;
    const elsewhere = () => rest().some((l) => isCurrent(location.pathname, hrefOf(l)));
    const inside = () => rest().reduce((sum, l) => sum + countOf(l), 0);
    return (
        <nav class="tabbar" data-ui="tabbar" data-vt-nav data-vt-indicator="top-line" aria-label={t('web.nav.sections')}>
            <ul>
                <For each={shown()}>
                    {(link) => (
                        <li>
                            <Item link={link} />
                        </li>
                    )}
                </For>
                <Show when={rest().length > 0}>
                    <li>
                        <button
                            ref={button}
                            type="button"
                            class="nav-item"
                            data-ui="nav-more"
                            data-current={elsewhere() ? '' : undefined}
                            aria-haspopup="dialog"
                            aria-expanded={more() === true ? 'true' : 'false'}
                            onPointerEnter={() => void moreCode.get().catch(() => {})}
                            onClick={() => void moreCode.get().then(() => setMore(true), failed)}
                        >
                            <span class="nav-icon">
                                <Icon name="ellipsis" />
                                <Show when={inside() > 0}>
                                    <span class="badge nav-count dot" aria-hidden="true" />
                                </Show>
                            </span>
                            <span class="nav-label">{t('web.nav.more')}</span>
                            {/* What the dot and the colour say, in words: aria-current doesn't belong on a button that opens a dialog. */}
                            <Show when={inside() > 0}>
                                <span class="visually-hidden" data-ui="nav-more-count">
                                    {' '}
                                    {t('web.nav.count', { count: inside() })}
                                </span>
                            </Show>
                            <Show when={elsewhere()}>
                                <span class="visually-hidden" data-ui="nav-more-current">
                                    {' '}
                                    {t('web.nav.more_current')}
                                </span>
                            </Show>
                        </button>
                    </li>
                </Show>
            </ul>
            <Show when={more() !== null && moreCode.mod()}>
                {(m) => {
                    const More = m().More;
                    return (
                        <Loading>
                            <More open={more() === true} items={rest()} finalFocus={button ?? null} onOpenChange={(open) => setMore(open)} />
                        </Loading>
                    );
                }}
            </Show>
        </nav>
    );
}

/**
 * The top bar's sections: capsule tabs, words alone until hovered or chosen, as UNA's guest menu (`sys_site_visitor`,
 * Small, Capsule): 36 px pills (32 compact) with 14 px words, 8 px apart.
 */
export const BAR_TABS = { 'data-variant': 'capsule', 'data-chrome': 'text', 'data-vt-indicator': 'none' } as const;

function Sections(): JSX.Element {
    const items = () => withStudio((navigation()?.rail.items ?? []).filter(usable));
    return (
        <nav class="u-tabs sections" aria-label={t('web.nav.sections')} data-ui="sections" data-vt-nav {...BAR_TABS}>
            <For each={items()}>{(link) => <Item link={link} icon={false} tab />}</For>
        </nav>
    );
}

/**
 * `rail`: the rail; `bar`: the phone bar, which CSS shows on phones instead,
 * after the page; `sections`: the top layout's. Studio's count is asked
 * for whoever is signed in once the navigation shows (links.ts).
 */
export function Nav(props: { slot: 'rail' | 'bar' | 'sections'; head?: JSX.Element; tools?: JSX.Element }): JSX.Element {
    installShortcut();
    // An account's first count is asked at once. Signing in where guests have the top bar and members the sidebar draws
    // both, one after the other: the second takes what the first was answered.
    if (props.slot !== 'bar') createEffect(() => (canOpenStudio(me()) ? me()!.account.id : null), () => refreshNotices(15_000));
    return props.slot === 'rail' ? <Rail head={props.head} tools={props.tools} /> : props.slot === 'bar' ? <Bar /> : <Sections />;
}
