/**
 * A menu button (the APG menu button pattern). The only file that imports
 * UI SDK's menu: arrow keys, Home and End, typeahead, Escape and focus back
 * to the button are its; the entries are the wrapper's.
 *
 * Entries are actions (`onAction` hears their value), links (followed like
 * any link, so the router takes them), choices (a radio group), switches,
 * separators, or non-interactive raw slots (e.g. a header or CTA button) excluded from
 * the 150ms hover/keyboard sliding highlight glider.
 *
 * `data-ui` marks the parts for tests: `menu-trigger`, `menu`, and
 * `menu-item` with `data-value`.
 *
 * In the desktop app a menu is the system's own (`NativeMenu`), unless its
 * caller keeps it the page's (`native={false}`: the account menu, whose
 * counts and profile choice read better drawn by the page).
 */
import { createSignal, For, merge, onSettled, Show, untrack } from 'solid-js';
import type { JSX } from '@solidjs/web';
import {
    createMenuController,
    Menu as Root,
    MenuContent,
    MenuContextTrigger,
    MenuGroupLabel,
    MenuItem,
    MenuItemIndicator,
    MenuRadioGroup,
    MenuRadioItem,
    MenuCheckboxItem,
    MenuSeparator,
    MenuSub,
    MenuSubContent,
    MenuSubTrigger,
    MenuTrigger,
} from '@ui-sdk/solid/menu';
import { navigate } from '../app/router';
import { BESIDE } from './beside';
import { Glyph } from './glyphs';
import { ScrollBar } from './scrollbar';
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
    | {
          kind: 'action';
          value: string;
          label: string;
          subtitle?: string;
          icon?: () => JSX.Element;
          avatar?: () => JSX.Element;
          trailing?: () => JSX.Element;
          tooltip?: string;
          destructive?: boolean;
          chipIcon?: boolean;
      }
    | {
          kind: 'link';
          href: string;
          label: string;
          subtitle?: string;
          icon?: () => JSX.Element;
          avatar?: () => JSX.Element;
          trailing?: () => JSX.Element;
          badge?: number;
          badgeLabel?: string;
          count?: number;
          current?: boolean;
          chipIcon?: boolean;
      }
    /**
     * A radio group, the chosen option in the current row's look; `close` shuts the menu once one is chosen (a menu of
     * one choice, whose button already says its words, so only screen readers hear them again).
     */
    | { kind: 'choice'; name: string; label: string; value: string; options: { value: string; label: string; hint?: string; icon?: () => JSX.Element }[]; close?: boolean }
    /** A row with a switch at its end, which stays in the menu as it is turned (`onCheck` hears it). */
    | { kind: 'check'; name: string; label: string; icon?: () => JSX.Element; checked: boolean }
    | { kind: 'separator' }
    | { kind: 'raw'; id: string; render: (close: () => void) => JSX.Element };

type Of<K extends MenuEntry['kind']> = Extract<MenuEntry, { kind: K }>;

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
                    : entry.kind === 'raw'
                      ? `raw:${entry.id}`
                      : `${entry.kind}:${entry.name}`;
        const n = seen.get(what) ?? 0;
        seen.set(what, n + 1);
        return { entry, key: `${what}#${n}` };
    });
}

function RowMedia(props: { avatar?: () => JSX.Element; icon?: () => JSX.Element; chipIcon?: boolean }): JSX.Element | null {
    if (props.avatar) return props.avatar();
    if (props.icon) {
        return (
            <span class={props.chipIcon ? 'u-menu-row-chip' : 'u-menu-row-icon'} aria-hidden="true">
                {props.icon()}
            </span>
        );
    }
    return null;
}

type MenuProps = {
    /** The button's content. */
    trigger: JSX.Element;
    /** The button's name when its content isn't text that says it. */
    label?: string;
    entries: MenuEntry[];
    onAction?: (value: string) => void | Promise<unknown>;
    onChoice?: (name: string, value: string) => void;
    onCheck?: (name: string, checked: boolean) => void;
    /** Open once on the page, with focus on the first entry or the last: the button was pressed before this chunk loaded. */
    openOnMount?: 'first' | 'last';
    /** What screen readers hear while a slow action runs. */
    pendingLabel: string;
    triggerClass?: string;
    popupClass?: string;
    header?: (close: () => void) => JSX.Element;
    footer?: (close: () => void) => JSX.Element;
    /** False keeps it the page's own in the desktop app, where menus are the system's (`nativeMenus`). */
    native?: boolean;
    /** Where it opens: under its button (the default), above it, or beside it at its end, as from a sidebar's row. */
    side?: 'bottom' | 'top' | 'end';
    align?: 'start' | 'end';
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
            else if (e.kind === 'raw') continue;
            else if (e.kind === 'action') add({ kind: 'item', text: e.label }, () => void props.onAction?.(e.value));
            else if (e.kind === 'link') add({ kind: 'item', text: e.badge ? `${e.label} (${e.badge > 99 ? '99+' : e.badge})` : e.label }, () => navigate(e.href));
            else if (e.kind === 'check') add({ kind: 'item', text: e.label, checked: e.checked }, () => props.onCheck?.(e.name, !e.checked));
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
    const close = () => void controller.close();
    onSettled(() => {
        if (props.openOnMount) void controller.open({ focus: props.openOnMount });
    });
    return (
        <Root controller={controller} onAction={(v) => props.onAction?.(v)} pendingAnnouncement={props.pendingLabel}>
            <MenuTrigger class={props.triggerClass ?? 'ui-button'} data-ui="menu-trigger" aria-label={props.label}>
                {props.trigger}
            </MenuTrigger>
            <MenuContent
                class={props.popupClass ? `ui-popup ui-menu ${props.popupClass}` : 'ui-popup ui-menu'}
                data-ui="menu"
                sideOffset={props.side === 'end' ? BESIDE : 6}
                side={props.side ?? 'bottom'}
                align={props.align ?? 'end'}
            >
                <Show when={props.header}>{(h) => h()(close)}</Show>
                <Entries entries={props.entries} close={close} onChoice={props.onChoice} onCheck={props.onCheck} />
                <Show when={props.footer}>{(f) => f()(close)}</Show>
                <ScrollBar />
            </MenuContent>
        </Root>
    );
}

/** The entries of a menu or a submenu, drawn as UI SDK's parts. */
function Entries(props: { entries: MenuEntry[]; close: () => void; onChoice?: (name: string, value: string) => void; onCheck?: (name: string, checked: boolean) => void }): JSX.Element {
    const close = () => props.close();
    return (
        <For each={keyed(props.entries)} keyed={(k) => k.key}>
            {(k) => {
                // Its kind is in its key, so it never changes; what it says (a count, a label) does, and is read where it is drawn.
                const kind = untrack(() => k().entry.kind);
                if (kind === 'separator') return <MenuSeparator class="ui-separator" />;
                if (kind === 'raw') {
                    const e = () => k().entry as Of<'raw'>;
                    return e().render(close);
                }
                if (kind === 'action') {
                    const e = () => k().entry as Of<'action'>;
                    return (
                        <MenuItem
                            class="ui-menu-item"
                            data-ui="menu-item"
                            data-value={e().value}
                            value={e().value}
                            destructive={e().destructive}
                            title={e().tooltip}
                        >
                            <RowMedia avatar={e().avatar} icon={e().icon} chipIcon={e().chipIcon} />
                            <span class="ui-menu-text">
                                <span>{e().label}</span>
                                <Show when={e().subtitle}>{(s) => <small>{s()}</small>}</Show>
                            </span>
                            {e().trailing?.()}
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
                            aria-current={e().current ? 'page' : undefined}
                            render={(p: JSX.HTMLAttributes<HTMLAnchorElement>) => <a {...p} href={e().href} />}
                            label={e().label}
                        >
                            <RowMedia avatar={e().avatar} icon={e().icon} chipIcon={e().chipIcon} />
                            <span class="ui-menu-text">
                                <span>{e().label}</span>
                                <Show when={e().subtitle}>{(s) => <small>{s()}</small>}</Show>
                            </span>
                            <Show when={e().count && e().count! > 0}>
                                <span class="u-count" aria-hidden="true">
                                    {e().count}
                                </span>
                            </Show>
                            {e().badge ? (
                                <>
                                    <span class="badge ui-menu-badge" aria-hidden="true">
                                        {e().badge! > 99 ? '99+' : e().badge}
                                    </span>
                                    <span class="visually-hidden">{e().badgeLabel}</span>
                                </>
                            ) : null}
                            {e().trailing?.()}
                        </MenuItem>
                    );
                }
                if (kind === 'check') {
                    const e = () => k().entry as Of<'check'>;
                    return (
                        <MenuCheckboxItem
                            class="ui-menu-item ui-menu-switch"
                            data-ui="menu-item"
                            data-value={e().name}
                            value={e().name}
                            checked={e().checked}
                            label={e().label}
                            onCheckedChange={(on: boolean) => props.onCheck?.(e().name, on)}
                        >
                            <RowMedia icon={e().icon} chipIcon />
                            <span class="ui-menu-text">
                                <span>{e().label}</span>
                            </span>
                            <span class="ui-switch" data-checked={e().checked ? '' : undefined} aria-hidden="true">
                                <span class="ui-switch-thumb" />
                            </span>
                        </MenuCheckboxItem>
                    );
                }
                const e = () => k().entry as Of<'choice'>;
                return (
                    <MenuRadioGroup value={e().value} onValueChange={(v: string) => props.onChoice?.(e().name, v)}>
                        <MenuGroupLabel class={e().close ? 'visually-hidden' : 'ui-menu-label'}>{e().label}</MenuGroupLabel>
                        <For each={e().options} keyed={(o) => o.value}>
                            {(o) => (
                                <MenuRadioItem class="ui-menu-item" data-ui="menu-item" data-value={o().value} data-current={o().value === e().value ? '' : undefined} value={o().value} label={o().label} closeOnSelect={e().close}>
                                    <Show when={o().icon}>{(icon) => <RowMedia icon={icon()} chipIcon />}</Show>
                                    <span class="ui-menu-text">
                                        <span>{o().label}</span>
                                        {o().hint ? <small>{o().hint}</small> : null}
                                    </span>
                                    <Show when={!o().icon}>
                                        <MenuItemIndicator class="ui-menu-check">
                                            <Glyph name="check" />
                                        </MenuItemIndicator>
                                    </Show>
                                </MenuRadioItem>
                            )}
                        </For>
                    </MenuRadioGroup>
                );
            }}
        </For>
    );
}

/**
 * A submenu, for a menu's header or footer (the account menu's tools): `trigger` is its button's face, `label` its
 * name, and its entries open beside it. Choices and switches keep the menu open unless a choice says `close`.
 */
export function SubMenu(props: {
    trigger: JSX.Element;
    label: string;
    triggerClass: string;
    ui: string;
    entries: MenuEntry[];
    close: () => void;
    onChoice?: (name: string, value: string) => void;
    onCheck?: (name: string, checked: boolean) => void;
}): JSX.Element {
    return (
        <MenuSub>
            <MenuSubTrigger class={props.triggerClass} data-ui={props.ui} aria-label={props.label} title={props.label}>
                {props.trigger}
            </MenuSubTrigger>
            <MenuSubContent class="ui-popup ui-menu" data-ui="menu">
                <Entries entries={props.entries} close={props.close} onChoice={props.onChoice} onCheck={props.onCheck} />
                <ScrollBar />
            </MenuSubContent>
        </MenuSub>
    );
}

/** One context menu's handle: each area that opens it, and the menu itself, are given the same one. */
export type ContextMenuHandle<P> = ReturnType<typeof createMenuController<P>>;

/** Makes the handle a context menu and its areas share. */
export function createContextMenu<P>(): ContextMenuHandle<P> {
    return createMenuController<P>();
}

/**
 * An element a right-click, a long press or Shift+F10 opens `menu` on, at the pointer, for `payload` (a view's tab, a
 * row). `render` draws the element itself with the props it is handed, so a tab stays the tab it was. `disabled`
 * leaves the browser's own menu there.
 */
export function ContextArea<P, E extends HTMLElement = HTMLElement>(props: {
    menu: ContextMenuHandle<P>;
    payload: P;
    disabled?: boolean;
    render: (p: JSX.HTMLAttributes<E>) => JSX.Element;
}): JSX.Element {
    // Shift+F10 and the menu key open it where the browser sends no context menu event for them (macOS): the key's
    // own event is stopped, so where it does send one the menu opens once.
    const onKeyDown = (e: KeyboardEvent) => {
        if (props.disabled || !((e.key === 'F10' && e.shiftKey) || e.key === 'ContextMenu')) return;
        e.preventDefault();
        e.currentTarget?.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, button: 0 }));
    };
    // Drawn once. UI SDK asks for the element again when the menu it opens has come up, a moment after the areas: drawn
    // again then, a list's rows would all be replaced, and what had focus in one (Back's link) would lose it.
    const [part, setPart] = createSignal<JSX.HTMLAttributes<HTMLElement>>({}, { ownedWrite: true });
    const element = untrack(() => props.render(merge(part, { onKeyDown }) as unknown as JSX.HTMLAttributes<E>));
    const render = (p: JSX.HTMLAttributes<HTMLElement>) => {
        setPart(() => p);
        return element;
    };
    return <MenuContextTrigger controller={props.menu} payload={props.payload} disabled={props.disabled} render={render} />;
}

/**
 * The menu every `ContextArea` of one handle opens: `entries` says what it offers for the area's payload, and
 * `onAction` hears the entry chosen and the payload. It is the page's own menu in the desktop app too (as
 * `native={false}` keeps a menu button's), so it opens where the pointer is.
 */
export function ContextMenu<P>(props: {
    menu: ContextMenuHandle<P>;
    entries: (payload: P) => MenuEntry[];
    onAction: (value: string, payload: P) => void | Promise<unknown>;
    /** What screen readers hear while a slow action runs. */
    pendingLabel: string;
}): JSX.Element {
    const close = () => void props.menu.close();
    return (
        <Root
            controller={props.menu}
            onAction={(v) => {
                const p = props.menu.getPayload();
                return p === undefined ? undefined : props.onAction(v, p);
            }}
            pendingAnnouncement={props.pendingLabel}
        >
            <MenuContent<P>
                class="ui-popup ui-menu"
                data-ui="context-menu"
            >
                {(state) => (
                    <>
                        <Show when={state.payload}>{(p) => <Entries entries={props.entries(p())} close={close} />}</Show>
                        <ScrollBar />
                    </>
                )}
            </MenuContent>
        </Root>
    );
}
