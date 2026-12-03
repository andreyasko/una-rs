/**
 * What the desktop layer asks of the desktop app (docs/desktop.md): a window of its own for an item, and a native
 * pop-up menu. Both are commands the app grants the server's pages alone (desktop/src-tauri/src/lib.rs, `grant`);
 * an item's window may open menus but not windows. In a browser none of it runs.
 */
import { desktop, invoke } from '../app/local';
import type { NativeEntry } from '../ui/menu';

type Internals = { __TAURI_INTERNALS__?: { metadata?: { currentWindow?: { label?: string } } } };

/** The app's label for this window: `main`, or `item-…` for an item's window of its own; null in a browser. */
export const windowLabel = (): string | null => (desktop() ? ((globalThis as Internals).__TAURI_INTERNALS__?.metadata?.currentWindow?.label ?? null) : null);
export const itemWindow = (): boolean => windowLabel()?.startsWith('item-') ?? false;
/** Whether this window may open others: the app's main one. */
export const opensWindows = (): boolean => windowLabel() === 'main';

/** Opens `path` (an item's, a conversation's, a profile's or a group's page) in a window of its own. */
export const openWindow = (path: string): Promise<void> => invoke<void>('open_window', { path });

/** Opens a native menu of `entries` at (`x`, `y`) in this window's page; answers the index chosen, or null. */
export const popup = (entries: NativeEntry[], x: number, y: number): Promise<number | null> => invoke<number | null>('popup_menu', { entries, x, y });
