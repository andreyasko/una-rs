/**
 * The main navigation, filled from the site's menus (`GET
 * /layout/navigation`), in the slot the frame asks for:
 *
 * - `rail`: the rail menu's items beside the page, icons and labels, with
 *   their counts and the current one marked; a button folds it to icons,
 *   which this browser remembers. Tablets and Studio get the icons alone:
 *   Studio's own rail of areas sits beside it, so the app's sections stay
 *   one press away there and keep their meaning (docs/web-frame.md).
 * - `bar`: phones. The bar menu's first `bar_items` items and More, a sheet
 *   with the rest of the bar's menu and the rail's items it doesn't have.
 *   56 px tall, above the home indicator's inset.
 * - `sections`: the `top` layout, the rail menu's items in the top bar, as
 *   the frame had them before.
 *
 * Studio is the last item of each for those who may open it, as the top
 * bar had it. Items Studio's menus hide on this screen (UNA's "Hidden on")
 * are left out, and so is what this app can't open (an action that runs in
 * place, words, the copyright line). A lazy chunk: the frame reserves its
 * room until it comes.
 */
import { createSignal, For, lazy, Loading, Show } from 'solid-js';
import { useLocation } from '@solidjs/router';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { folded, navigation, setFolded, type NavLink } from '../app/navigation';
import { me } from '../app/session';
import { remember } from '../app/storage';
import { canOpenStudio } from '../app/studio-access';
import { ALIASES, ICONS } from './icons.gen';
import { countOf, hrefOf, isCurrent, isExternal, labelOf, sameAs, shortCount, usable } from './links';
import './nav.css';

const More = lazy(() => import('./more').then((m) => ({ default: m.More })));

/** A Lucide icon by the name a menu item carries; a dot for one this build doesn't have. */
export function Icon(props: { name?: string | null }): JSX.Element {
    const inner = () => ICONS[ALIASES[props.name ?? ''] ?? props.name ?? ''] ?? '<circle cx="12" cy="12" r="3"/>';
    return <svg class="icon" viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" innerHTML={inner()} />;
}

/** Studio, as the last item, for those who may open it. */
const STUDIO: NavLink = { id: 'studio', label: 'Studio', label_key: 'menu.studio', icon: 'wrench', target: { type: 'action', action: 'studio' } } as NavLink;

function withStudio(items: NavLink[]): NavLink[] {
    return canOpenStudio(me()) && !items.some((i) => sameAs(i, STUDIO)) ? [...items, STUDIO] : items;
}

/** A link of the navigation: its icon, its words, its count (in the badge, and in words for screen readers). */
export function Item(props: { link: NavLink; icon?: boolean; onClick?: () => void }): JSX.Element {
    const location = useLocation();
    const href = () => hrefOf(props.link) ?? '/';
    const count = () => countOf(props.link);
    const external = () => isExternal(props.link);
    return (
        <a
            href={href()}
            class="nav-item"
            aria-current={isCurrent(location.pathname, href()) ? 'page' : undefined}
            data-ui={sameAs(props.link, STUDIO) ? 'nav-studio' : 'nav-item'}
            data-href={href()}
            title={labelOf(props.link)}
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

function Rail(): JSX.Element {
    const items = () => withStudio((navigation()?.rail.items ?? []).filter(usable));
    return (
        <nav class="rail" id="rail" data-ui="rail" aria-label={t('web.nav.sections')}>
            <ul>
                <For each={items()}>
                    {(link) => (
                        <li>
                            <Item link={link} />
                        </li>
                    )}
                </For>
            </ul>
            <button
                type="button"
                class="nav-item rail-toggle"
                data-ui="rail-toggle"
                aria-controls="rail"
                aria-expanded={folded() ? 'false' : 'true'}
                title={t(folded() ? 'web.nav.expand' : 'web.nav.collapse')}
                onClick={() => {
                    const next = !folded();
                    setFolded(next);
                    remember('una.rail', next ? 'icons' : null);
                }}
            >
                <span class="nav-icon">
                    <Icon name={folded() ? 'panel-left-open' : 'panel-left-close'} />
                </span>
                <span class="nav-label">{t(folded() ? 'web.nav.expand' : 'web.nav.collapse')}</span>
            </button>
        </nav>
    );
}

function Bar(): JSX.Element {
    const location = useLocation();
    const size = () => navigation()?.bar_items ?? 4;
    const bar = () => (navigation()?.bar.items ?? []).filter(usable);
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
    return (
        <nav class="tabbar" data-ui="tabbar" aria-label={t('web.nav.sections')}>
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
                            onPointerEnter={() => void import('./more')}
                            onClick={() => setMore(true)}
                        >
                            <span class="nav-icon">
                                <Icon name="ellipsis" />
                                <Show when={rest().some((l) => countOf(l) > 0)}>
                                    <span class="badge nav-count dot" aria-hidden="true" />
                                </Show>
                            </span>
                            <span class="nav-label">{t('web.nav.more')}</span>
                        </button>
                    </li>
                </Show>
            </ul>
            <Show when={more() !== null}>
                <Loading>
                    <More open={more() === true} items={rest()} finalFocus={button ?? null} onOpenChange={(open) => setMore(open)} />
                </Loading>
            </Show>
        </nav>
    );
}

function Sections(): JSX.Element {
    const items = () => withStudio((navigation()?.rail.items ?? []).filter(usable));
    return (
        <nav class="sections" aria-label={t('web.nav.sections')} data-ui="sections">
            <For each={items()}>{(link) => <Item link={link} icon={false} />}</For>
        </nav>
    );
}

/** `rail`: the rail, and the phone bar, which CSS shows on phones instead; `sections`: the top layout's. */
export function Nav(props: { slot: 'rail' | 'sections' }): JSX.Element {
    return props.slot === 'rail' ? (
        <>
            <Rail />
            <Bar />
        </>
    ) : (
        <Sections />
    );
}
