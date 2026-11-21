/**
 * A menu button (the APG menu button pattern). The only file that imports
 * UI SDK's menu: arrow keys, Home and End, typeahead, Escape and focus back
 * to the button are its; the entries are the wrapper's.
 *
 * Entries are actions (`onAction` hears their value), links (followed like
 * any link, so the router takes them) and choices (a radio group: one of a
 * few, such as the profile a session acts as; `onChoice` hears it). The menu
 * stays open on a choice, as the pattern has it, so the change shows.
 *
 * A link may carry a count (`badge`), shown beside its words and said in
 * `badgeLabel` to screen readers.
 *
 * `data-ui` marks the parts for tests: `menu-trigger`, `menu`, and
 * `menu-item` with `data-value`.
 */
import { For, onSettled } from 'solid-js';
import type { JSX } from '@solidjs/web';
import {
    createMenuController,
    Menu as Root,
    MenuContent,
    MenuGroupLabel,
    MenuItem,
    MenuItemIndicator,
    MenuRadioGroup,
    MenuRadioItem,
    MenuSeparator,
    MenuTrigger,
} from '@ui-sdk/solid/menu';
import './ui.css';

export type MenuEntry =
    | { kind: 'action'; value: string; label: string; destructive?: boolean }
    | { kind: 'link'; href: string; label: string; badge?: number; badgeLabel?: string }
    | { kind: 'choice'; name: string; label: string; value: string; options: { value: string; label: string; hint?: string }[] }
    | { kind: 'separator' };

export function Menu(props: {
    /** The button's content. */
    trigger: JSX.Element;
    /** The button's name when its content isn't text that says it. */
    label?: string;
    entries: MenuEntry[];
    onAction?: (value: string) => void | Promise<unknown>;
    onChoice?: (name: string, value: string) => void;
    /** Open once on the page, with focus on the first entry or the last: the button was pressed before this chunk loaded. */
    openOnMount?: 'first' | 'last';
    /** What screen readers hear while a slow action runs. */
    pendingLabel: string;
    triggerClass?: string;
}): JSX.Element {
    const controller = createMenuController();
    onSettled(() => {
        if (props.openOnMount) void controller.open({ focus: props.openOnMount });
    });
    return (
        <Root controller={controller} onAction={(v) => props.onAction?.(v)} pendingAnnouncement={props.pendingLabel}>
            <MenuTrigger class={props.triggerClass ?? 'ui-button'} data-ui="menu-trigger" aria-label={props.label}>
                {props.trigger}
            </MenuTrigger>
            <MenuContent class="ui-popup ui-menu" data-ui="menu" sideOffset={6} align="end">
                <For each={props.entries}>
                    {(entry) =>
                        entry.kind === 'separator' ? (
                            <MenuSeparator class="ui-separator" />
                        ) : entry.kind === 'action' ? (
                            <MenuItem class="ui-menu-item" data-ui="menu-item" data-value={entry.value} value={entry.value} destructive={entry.destructive}>
                                {entry.label}
                            </MenuItem>
                        ) : entry.kind === 'link' ? (
                            <MenuItem
                                class="ui-menu-item"
                                data-ui="menu-item"
                                data-value={entry.href}
                                render={(p: JSX.HTMLAttributes<HTMLAnchorElement>) => <a {...p} href={entry.href} />}
                                label={entry.label}
                            >
                                <span class="ui-menu-text">{entry.label}</span>
                                {entry.badge ? (
                                    <>
                                        <span class="badge ui-menu-badge" aria-hidden="true">
                                            {entry.badge > 99 ? '99+' : entry.badge}
                                        </span>
                                        <span class="visually-hidden">{entry.badgeLabel}</span>
                                    </>
                                ) : null}
                            </MenuItem>
                        ) : (
                            <MenuRadioGroup value={entry.value} onValueChange={(v: string) => props.onChoice?.(entry.name, v)}>
                                <MenuGroupLabel class="ui-menu-label">{entry.label}</MenuGroupLabel>
                                <For each={entry.options}>
                                    {(o) => (
                                        <MenuRadioItem class="ui-menu-item" data-ui="menu-item" data-value={o.value} value={o.value} label={o.label}>
                                            <MenuItemIndicator class="ui-menu-check" />
                                            <span class="ui-menu-text">
                                                {o.label}
                                                {o.hint ? <small>{o.hint}</small> : null}
                                            </span>
                                        </MenuRadioItem>
                                    )}
                                </For>
                            </MenuRadioGroup>
                        )
                    }
                </For>
            </MenuContent>
        </Root>
    );
}
