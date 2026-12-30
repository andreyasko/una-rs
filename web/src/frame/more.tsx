/**
 * The phone bar's More: a sheet over the page with the navigation's other
 * items, each with its icon and count. A press on one follows it and
 * closes the sheet; Escape, the close button, a press outside or a swipe
 * down close it, and focus goes back to More. UI SDK's dialog, presented as
 * a sheet, behind the wrapper (ui/dialog.tsx). Lazy.
 */
import { For } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import type { NavLink } from '../app/navigation';
import { Sheet } from '../ui/dialog';
// The whole set of icons, for the items a site gave one the navigation's own lacks.
import './icon';
import { Item } from './nav';

export function More(props: { open: boolean; items: NavLink[]; finalFocus: HTMLElement | null; onOpenChange: (open: boolean) => void }): JSX.Element {
    return (
        <Sheet open={props.open} title={t('web.nav.more')} closeLabel={t('web.close')} finalFocus={props.finalFocus} onOpenChange={props.onOpenChange}>
            <ul class="more-list" data-ui="more-list">
                <For each={props.items}>
                    {(link) => (
                        <li>
                            <Item link={link} onClick={() => props.onOpenChange(false)} />
                        </li>
                    )}
                </For>
            </ul>
        </Sheet>
    );
}
