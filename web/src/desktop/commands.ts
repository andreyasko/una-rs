/**
 * The commands (docs/desktop.md, "The menu bar and keys"): one table, `commands.json`, that the desktop app's menu
 * bar is built from (desktop/src-tauri/src/menu.rs) and that the page's keys read here.
 *
 * - **The menu bar** tells the page with an `una-command` event; the page says it took it (`preventDefault`), or
 *   the app does what the table says plainly (loads the path, Back, Forward, Reload).
 * - **Keys**: a command's `accel` is the menu bar's where there is one (the app on macOS), and the page's in the app
 *   elsewhere; its `keys` are always the page's, which knows what has focus (⌘Enter on a row, Escape over the
 *   pane). In a browser the page takes only those the table marks `browser`: the browser's own keys come first.
 * - An id this build doesn't know does nothing: the app is built with its copy of the table, the page is the
 *   server's build.
 */
import { desktop } from '../app/local';
import { navigate } from '../app/router';
import { openPalette, mac } from '../frame/frame';
import table from './commands.json';
import { keyMatches } from './model';

export type Command = { id: string; menu: string; accel?: string; keys?: string; path?: string; action?: string; target: string; browser?: boolean; en: string; ru: string };

export const COMMANDS = table.commands as Command[];

/** What an `action` does: true when it did something (an `open-window` with nothing under focus doesn't). */
const actions: Record<string, () => boolean> = {
    palette: () => (openPalette(), true),
    back: () => (history.back(), true),
    forward: () => (history.forward(), true),
    reload: () => (location.reload(), true),
};

/** Gives an action its doing (the pane's `close-pane`, the windows' `open-window`). */
export function act(action: string, run: () => boolean) {
    actions[action] = run;
}

/** Runs a command by its id; false when it isn't this build's or did nothing. */
export function run(id: string): boolean {
    const c = COMMANDS.find((x) => x.id === id);
    if (!c) return false;
    if (c.path) {
        navigate(c.path);
        return true;
    }
    return !!c.action && (actions[c.action]?.() ?? false);
}

/** Whether a native menu bar takes the commands' `accel` keys: the desktop app on macOS (menu.rs builds it there alone). */
const menuBar = () => desktop() && mac;

/** The command a key press is, here: its `keys` (in a browser only those marked `browser`), and its `accel` in the app where no menu bar takes them. */
export function commandFor(e: KeyboardEvent): Command | undefined {
    const app = desktop();
    return COMMANDS.find(
        (c) => (c.keys && (app || c.browser) && keyMatches(c.keys, e, mac)) || (c.accel && app && !menuBar() && keyMatches(c.accel, e, mac)),
    );
}

const mark = (id: string) => {
    try {
        performance.mark('una-command', { detail: id });
    } catch {
        // Marks are for the checks.
    }
};

/** Listens for the menu bar's commands and the table's keys. */
export function installCommands(): () => void {
    const fromMenu = (e: Event) => {
        const id = (e as CustomEvent<unknown>).detail;
        if (typeof id !== 'string') return;
        mark(id);
        if (run(id)) e.preventDefault();
    };
    const key = (e: KeyboardEvent) => {
        if (e.defaultPrevented || e.isComposing) return;
        const c = commandFor(e);
        if (c && run(c.id)) {
            mark(c.id);
            e.preventDefault();
        }
    };
    addEventListener('una-command', fromMenu);
    addEventListener('keydown', key);
    return () => {
        removeEventListener('una-command', fromMenu);
        removeEventListener('keydown', key);
    };
}
