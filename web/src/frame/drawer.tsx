/**
 * The navigation on phones whose site lays it out vertically (app/navigation.ts): the sidebar's menu in a drawer
 * from the start edge, opened by the top bar's menu button. The site at its head, the menu as the sidebar's vertical
 * capsule tabs; a press on one follows it and closes the drawer. Escape, the close icon or a press outside close it,
 * and focus goes back to the button. UI SDK's dialog behind the wrapper (ui/dialog.tsx). Lazy: its code comes with
 * the first press.
 */
import { For } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { navigation } from '../app/navigation';
import { Drawer as Root } from '../ui/dialog';
import { usable } from './links';
import { Item, RAIL_TABS, withStudio } from './nav';

export function Drawer(props: { open: boolean; brand: JSX.Element; finalFocus: HTMLElement | null; onOpenChange: (open: boolean) => void }): JSX.Element {
    const items = () => withStudio((navigation()?.rail.items ?? []).filter(usable));
    return (
        <Root open={props.open} title={t('web.nav.sections')} hiddenTitle closeLabel={t('web.close')} finalFocus={props.finalFocus} onOpenChange={props.onOpenChange}>
            <div class="rail-head">{props.brand}</div>
            <nav class="drawer-nav" data-ui="drawer-nav" data-vt-nav data-vt-indicator="chip" aria-label={t('web.nav.sections')}>
                <div class="u-tabs rail-items" data-vt-indicator-host="" {...RAIL_TABS}>
                    <For each={items()}>{(link) => <Item link={link} tab onClick={() => props.onOpenChange(false)} />}</For>
                </div>
            </nav>
        </Root>
    );
}
