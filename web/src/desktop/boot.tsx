/**
 * The desktop layer (docs/desktop.md, "The desktop layout"): what a member's page gains in a wide window and in the
 * desktop app, loaded after the first paint by app/realtime.ts once a member's stream starts, and only where it
 * does something (the app, or a window wide enough for the pane; a window that grows wide later loads it then).
 * Nothing of it is in the first load or the takeover.
 *
 * - **Everywhere it loads**: the detail pane beside feeds and the notifications (pane.tsx), and the command
 *   table's keys (commands.ts).
 * - **In the app**: the menu bar's commands reach the page; menus open as the system's own (ui/menu.tsx's
 *   `NativeMenu`); ⌘-click, ⌘Enter and a double-click on a row open its item, conversation, profile or group in a
 *   window of its own; a row's context menu offers the same. An item's own window (`data-window="item"` on <html>)
 *   shows the page without the frame's navigation and account, and opens no windows.
 * - **In a browser**: nothing of windows. The browser's ⌘-click already opens a link in a new tab, and a window it
 *   opens itself would be a pop-up.
 */
import { render } from '@solidjs/web';
import { desktop } from '../app/local';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { navigate } from '../app/router';
import { mac } from '../frame/frame';
import { act, installCommands } from './commands';
import { windowPath } from './model';
import { itemWindow, openWindow, opensWindows, popup } from './native';
import { closePane, memberParts, Pane, parts, takeClicks } from './pane';

/** The rows a double-click or a context menu opens: a feed's card or row, a notification, a conversation, a person. */
const ROWS = '[data-ui="feed-card"], [data-ui="feed-row"], [data-ui="notification"], [data-ui="conversation-row"], [data-ui="person"]';

/** The address a row stands for: a card's item, else its first link that opens in a window of its own. */
function rowPath(row: Element, at?: Element | null): string | null {
    const link = at?.closest('a');
    const own = link && row.contains(link) ? windowPath(link.href, location.origin) : null;
    if (own) return own;
    const card = row.closest<HTMLElement>('[data-ui="feed-card"], [data-ui="feed-row"]');
    const member = parts();
    if (member && card?.dataset.kind && card.dataset.item) return member.itemPath(card.dataset.kind, card.dataset.item);
    for (const a of row.querySelectorAll('a')) {
        const path = windowPath(a.href, location.origin);
        if (path) return path;
    }
    return null;
}

const busy = () =>
    !!document.querySelector('[aria-modal="true"]') || !!document.activeElement?.closest('input, textarea, select, [contenteditable=""], [contenteditable="true"]');

/** ⌘-click (Ctrl-click off a Mac) on a link, ⌘Enter on a focused row or link, and a double-click on a row. */
function windowGestures() {
    const cmd = (e: MouseEvent | KeyboardEvent) => (mac ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey) && !e.altKey && !e.shiftKey;
    addEventListener(
        'click',
        (e) => {
            if (e.button !== 0 || !cmd(e)) return;
            const a = e.composedPath().find((el): el is HTMLAnchorElement => el instanceof HTMLAnchorElement);
            const path = a && !a.target ? windowPath(a.href, location.origin) : null;
            if (!path) return;
            // Not the web view's own new window (lib.rs would open the same), nor the router's.
            e.preventDefault();
            e.stopPropagation();
            void openWindow(path).catch(() => {});
        },
        true,
    );
    addEventListener('dblclick', (e) => {
        const target = e.target instanceof Element ? e.target : null;
        const row = target?.closest(ROWS);
        if (!row || target!.closest('button, input, textarea, select, [contenteditable]')) return;
        const path = rowPath(row, target);
        if (!path) return;
        getSelection()?.removeAllRanges();
        void openWindow(path).catch(() => {});
    });
    act('open-window', () => {
        const at = document.activeElement;
        const row = at?.closest(ROWS);
        const path = (row && rowPath(row, at)) || (at instanceof HTMLAnchorElement ? windowPath(at.href, location.origin) : null);
        if (!path) return false;
        void openWindow(path).catch(() => {});
        return true;
    });
}

/** A row's context menu in the app: open it, open it in a window of its own, copy its link. Text and fields keep the system's. */
function contextMenus() {
    addEventListener('contextmenu', (e) => {
        const target = e.target instanceof Element ? e.target : null;
        const row = target?.closest(ROWS);
        if (!row || target!.closest('input, textarea, select, [contenteditable]') || !getSelection()?.isCollapsed) return;
        const path = rowPath(row, target);
        if (!path) return;
        e.preventDefault();
        const choices: [string, () => void][] = [[t('web.desktop.open'), () => navigate(path)]];
        if (opensWindows()) choices.push([t('web.desktop.open_window'), () => void openWindow(path).catch(() => {})]);
        choices.push([
            t('web.desktop.copy_link'),
            () =>
                void navigator.clipboard.writeText(new URL(path, location.origin).href).then(
                    () => notify({ title: t('web.desktop.copied'), kind: 'success' }),
                    () => {},
                ),
        ]);
        void popup(
            choices.map(([text]) => ({ kind: 'item', text })),
            e.clientX,
            e.clientY,
        ).then(
            (i) => i !== null && choices[i]?.[1](),
            () => {},
        );
    });
}

let started = false;

/** Starts the layer once, for this page. */
export function start() {
    if (started) return;
    started = true;
    // The page's first script has said `main` (index.html): this window has no browser around it, so an item's Back stays (ui/controls.css).
    if (itemWindow()) document.documentElement.dataset.window = 'item';
    installCommands();
    act('close-pane', () => !busy() && closePane());
    if (desktop()) {
        // The menu's own chunk, as every caller asks for it: importing it here would split it.
        void import('../ui/menu').then((m) => (m.nativeMenus.open = popup));
        contextMenus();
        if (opensWindows()) windowGestures();
    }
    if (!itemWindow()) {
        void memberParts.then((here) => {
            if (!here) return;
            takeClicks();
            const host = document.createElement('div');
            host.dataset.ui = 'desktop-layer';
            document.body.append(host);
            render(() => <Pane />, host);
        });
    }
    try {
        performance.mark('una-desktop', { detail: { desktop: desktop(), window: itemWindow() ? 'item' : desktop() ? 'main' : 'browser' } });
    } catch {
        // Marks are for the checks.
    }
}
