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
 * An item's way back, where a list has its title: Back, and the places the item is in (`ResolvedPage.up`). Back goes
 * back in history when the reader came from inside the app, so the list is as they left it; opened from outside, it
 * goes to the nearest place instead, as its link says. A phone shows the nearest place alone.
 */
export function UpBar(props: { up: Crumb[]; size: 'mini' | 'small' }): JSX.Element {
    const nearest = () => props.up[props.up.length - 1]?.path ?? '/';
    const back = (e: MouseEvent) => {
        const delta = backToApp();
        if (delta === null || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
        e.preventDefault();
        history.go(delta);
    };
    return (
        <nav class="up-bar" data-ui="item-up" aria-label={t('web.page.breadcrumbs')}>
            <a class={`button ghost ${props.size} icon up-back`} href={nearest()} data-ui="item-back" aria-label={t('web.item.back')} onClick={back}>
                <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                    <path d="m15 18-6-6 6-6" />
                </svg>
            </a>
            <Crumbs places={props.up} />
        </nav>
    );
}
