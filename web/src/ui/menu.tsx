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
 *
 * In the desktop app a menu is the system's own (`NativeMenu`), unless its
 * caller keeps it the page's (`native={false}`: the account menu, whose
 * counts and profile choice read better drawn by the page).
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
import { navigate } from '../app/router';
import './ui.css';

/** An entry of a menu the system draws (desktop/native.ts hands it to the app's `popup_menu`). */
export type NativeEntry = { kind: 'item'; text: string; enabled?: boolean; checked?: boolean } | { kind: 'separator' };

/**
 * Where a menu opens as the system's own (docs/desktop.md, "Pop-up menus"): set by the desktop layer in the desktop
 * app (desktop/boot.tsx), unset in a browser.
 */
export const nativeMenus: {
    /** Opens a native menu of `entries` at (`x`, `y`) in the page; answers the index chosen, or null. */
    open?: (entries: NativeEntry[], x: number, y: number) => Promise<number | null>;
} = {};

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

type MenuProps = {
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
    /** False keeps it the page's own in the desktop app, where menus are the system's (`nativeMenus`). */
    native?: boolean;
};

export function Menu(props: MenuProps): JSX.Element {
    const open = props.native === false ? undefined : nativeMenus.open;
    return open ? <NativeMenu {...props} open={open} /> : <PageMenu {...props} />;
}

/**
 * The same menu as the system's own, in the desktop app (docs/desktop.md, "Pop-up menus"): the button opens it
 * under itself, and the item chosen does what the page's would. A choice's options are check items under its
 * words; a link's count is said after its words. Focus stays on the button, as the system's menus leave it.
 */
function NativeMenu(props: MenuProps & { open: NonNullable<typeof nativeMenus.open> }): JSX.Element {
    let button: HTMLButtonElement | undefined;
    let showing = false;
    const show = async () => {
        if (showing || !button) return;
        showing = true;
        const items: NativeEntry[] = [];
        const acts: (() => void)[] = [];
        const add = (entry: NativeEntry, act: () => void = () => {}) => (items.push(entry), acts.push(act));
        for (const e of props.entries) {
            if (e.kind === 'separator') add({ kind: 'separator' });
            else if (e.kind === 'action') add({ kind: 'item', text: e.label }, () => void props.onAction?.(e.value));
            else if (e.kind === 'link') add({ kind: 'item', text: e.badge ? `${e.label} (${e.badge > 99 ? '99+' : e.badge})` : e.label }, () => navigate(e.href));
            else {
                add({ kind: 'item', text: e.label, enabled: false });
                for (const o of e.options) add({ kind: 'item', text: o.label, checked: o.value === e.value }, () => props.onChoice?.(e.name, o.value));
            }
        }
        const r = button.getBoundingClientRect();
        button.setAttribute('aria-expanded', 'true');
        try {
            const chosen = await props.open(items, r.left, r.bottom + 4);
            if (chosen !== null) acts[chosen]?.();
        } catch {
            // No menu (the app refused it): nothing chosen.
        } finally {
            showing = false;
            button.setAttribute('aria-expanded', 'false');
        }
    };
    onSettled(() => {
        if (props.openOnMount) {
            button?.focus();
            void show();
        }
    });
    return (
        <button
            type="button"
            ref={(el: HTMLButtonElement) => (button = el)}
            class={props.triggerClass ?? 'ui-button'}
            data-ui="menu-trigger"
            data-native=""
            aria-haspopup="menu"
            aria-expanded="false"
            aria-label={props.label}
            onClick={() => void show()}
            onKeyDown={(e: KeyboardEvent) => {
                if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
                e.preventDefault();
                void show();
            }}
        >
            {props.trigger}
        </button>
    );
}

function PageMenu(props: MenuProps): JSX.Element {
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
