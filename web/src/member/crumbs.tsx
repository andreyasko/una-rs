/**
 * The places a page is in, in its header (member/page-header.tsx; docs/list-navigation.md, "An item's way back"), as
 * crates/una-web/templates/crumbs.html and up_bar.html draw them for guests.
 */
import { For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { backToApp } from '../app/back';
import { nameOf, t } from '../app/i18n';
import { Icon } from '../frame/icon';

export type Crumb = Schemas['HeaderBreadcrumb'];

/** The places, nearest last, each with its page's or category's icon before its name; `titled`, the last is the page and its title. */
export function Crumbs(props: { places: Crumb[]; titled?: boolean }): JSX.Element {
    // A place not named yet (the page is still asked for) is Back's alone.
    const named = () => props.places.filter((c) => nameOf(c.label, c.label_key));
    return (
        <ol class="page-head-crumbs">
            <For each={named()}>
                {(c, i) => (
                    <li class="page-head-crumb">
                        <Show
                            when={props.titled && i() === named().length - 1}
                            fallback={
                                <a href={c.path ?? '/'}>
                                    {/* An icon this build doesn't have is a folder, as in the categories' list. */}
                                    <Show when={c.icon}>{(icon) => <Icon name={icon()} or="folder" />}</Show>
                                    <span>{nameOf(c.label, c.label_key)}</span>
                                </a>
                            }
                        >
                            <h1 class="page-head-title">{nameOf(c.label, c.label_key)}</h1>
                        </Show>
                    </li>
                )}
            </For>
        </ol>
    );
}

/**
 * Back, to the page before when that is one of the app's and else to the nearest place, as its link says. The browser
 * has a Back of its own beside a desktop's page, so it is drawn on phones and tablets, and where the app is installed
 * and has no browser around it (ui/controls.css, `.up-back`).
 */
export function BackLink(props: { up: Crumb[]; size: 'mini' | 'small' }): JSX.Element {
    const nearest = () => props.up[props.up.length - 1]?.path ?? '/';
    const back = (e: MouseEvent) => {
        const delta = backToApp();
        if (delta === null || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
        e.preventDefault();
        history.go(delta);
    };
    return (
        <a class={`button ghost ${props.size} icon up-back`} href={nearest()} data-ui="item-back" aria-label={t('web.item.back')} onClick={back}>
            <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                <path d="m15 18-6-6 6-6" />
            </svg>
        </a>
    );
}

/** An item's way back: Back, then every place it is in, nearest last. A phone shows the nearest place alone. */
export function UpBar(props: { up: Crumb[]; size: 'mini' | 'small' }): JSX.Element {
    return (
        <nav class="up-bar" data-ui="item-up" aria-label={t('web.page.breadcrumbs')}>
            <BackLink up={props.up} size={props.size} />
            <Crumbs places={props.up} />
        </nav>
    );
}
