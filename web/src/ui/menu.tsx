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
import { For, onSettled, untrack } from 'solid-js';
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

type Of<K extends MenuEntry['kind']> = Extract<MenuEntry, { kind: K }>;

/**
 * Each entry with what it is across a rebuild: its action, its link, its group, or which separator it is. A
 * caller builds its entries anew when a count or a label changes (the account menu's, as the stream's badges come);
 * keyed by this, an item keeps its element, so focus stays on it, rather than every item being drawn again and focus
 * falling to the page.
 */
function keyed(entries: MenuEntry[]): { key: string; entry: MenuEntry }[] {
    // A key twice (two separators, a link listed twice) is told apart by how many came before it.
    const seen = new Map<string, number>();
    return entries.map((entry) => {
        const what =
            entry.kind === 'separator'
                ? 'separator'
                : entry.kind === 'action'
                  ? `action:${entry.value}`
                  : entry.kind === 'link'
                    ? `link:${entry.href}`
                    : `choice:${entry.name}`;
        const n = seen.get(what) ?? 0;
        seen.set(what, n + 1);
        return { entry, key: `${what}#${n}` };
    });
}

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
                <For each={keyed(props.entries)} keyed={(k) => k.key}>
                    {(k) => {
                        // Its kind is in its key, so it never changes; what it says (a count, a label) does, and is read where it is drawn.
                        const kind = untrack(() => k().entry.kind);
                        if (kind === 'separator') return <MenuSeparator class="ui-separator" />;
                        if (kind === 'action') {
                            const e = () => k().entry as Of<'action'>;
                            return (
                                <MenuItem class="ui-menu-item" data-ui="menu-item" data-value={e().value} value={e().value} destructive={e().destructive}>
                                    {e().label}
                                </MenuItem>
                            );
                        }
                        if (kind === 'link') {
                            const e = () => k().entry as Of<'link'>;
                            return (
                                <MenuItem
                                    class="ui-menu-item"
                                    data-ui="menu-item"
                                    data-value={e().href}
                                    render={(p: JSX.HTMLAttributes<HTMLAnchorElement>) => <a {...p} href={e().href} />}
                                    label={e().label}
                                >
                                    <span class="ui-menu-text">{e().label}</span>
                                    {e().badge ? (
                                        <>
                                            <span class="badge ui-menu-badge" aria-hidden="true">
                                                {e().badge! > 99 ? '99+' : e().badge}
                                            </span>
                                            <span class="visually-hidden">{e().badgeLabel}</span>
                                        </>
                                    ) : null}
                                </MenuItem>
                            );
                        }
                        const e = () => k().entry as Of<'choice'>;
                        return (
                            <MenuRadioGroup value={e().value} onValueChange={(v: string) => props.onChoice?.(e().name, v)}>
                                <MenuGroupLabel class="ui-menu-label">{e().label}</MenuGroupLabel>
                                <For each={e().options} keyed={(o) => o.value}>
                                    {(o) => (
                                        <MenuRadioItem class="ui-menu-item" data-ui="menu-item" data-value={o().value} value={o().value} label={o().label}>
                                            <MenuItemIndicator class="ui-menu-check" />
                                            <span class="ui-menu-text">
                                                {o().label}
                                                {o().hint ? <small>{o().hint}</small> : null}
                                            </span>
                                        </MenuRadioItem>
                                    )}
                                </For>
                            </MenuRadioGroup>
                        );
                    }}
                </For>
            </MenuContent>
        </Root>
    );
}
