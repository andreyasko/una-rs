/**
 * The navigation on phones whose site lays it out vertically (app/navigation.ts): the sidebar's menu in a drawer
 * from the start edge, opened by the top bar's menu button. The site at its head, the menu as the sidebar's vertical
 * capsule tabs, then what the member can make (the add menu, as the sidebar's Create button has it); a press on one
 * follows it and closes the drawer. Escape, the close icon or a press outside close it,
 * and focus goes back to the button. UI SDK's dialog behind the wrapper (ui/dialog.tsx). Lazy: its code comes with
 * the first press.
 */
import { createUniqueId, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { navigation } from '../app/navigation';
import { Drawer as Root } from '../ui/dialog';
// The whole set of icons: what the member can make has some the navigation's own lacks.
import './icon';
import { usable } from './links';
import { Item, RAIL_TABS, withStudio } from './nav';

export function Drawer(props: { open: boolean; brand: JSX.Element; finalFocus: HTMLElement | null; onOpenChange: (open: boolean) => void }): JSX.Element {
    const items = () => withStudio((navigation()?.rail.items ?? []).filter(usable));
    const adds = () => (navigation()?.add?.items ?? []).filter(usable);
    const create = createUniqueId();
    return (
        <Root open={props.open} title={t('web.nav.sections')} hiddenTitle closeLabel={t('web.close')} finalFocus={props.finalFocus} onOpenChange={props.onOpenChange}>
            <div class="rail-head">{props.brand}</div>
            <nav class="drawer-nav" data-ui="drawer-nav" data-vt-nav data-vt-indicator="none" aria-label={t('web.nav.sections')}>
                <div class="u-tabs rail-items" data-vt-indicator-host="" {...RAIL_TABS}>
                    <For each={items()}>{(link) => <Item link={link} tab onClick={() => props.onOpenChange(false)} />}</For>
                </div>
            </nav>
            <Show when={adds().length > 0}>
                <section class="drawer-create" data-ui="drawer-create" aria-labelledby={create}>
                    <h2 class="drawer-heading muted small" id={create}>
                        {t('web.nav.create')}
                    </h2>
                    <div class="u-tabs rail-items" {...RAIL_TABS}>
                        <For each={adds()}>{(link) => <Item link={link} tab onClick={() => props.onOpenChange(false)} />}</For>
                    </div>
                </section>
            </Show>
        </Root>
    );
}
