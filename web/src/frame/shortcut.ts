/**
 * The palette's shortcut: ⌘K on a Mac, Ctrl+K elsewhere (a Mac's Ctrl+K is
 * its text fields' "delete to the end of the line"), anywhere, opens the
 * palette, and again closes it: the K by its letter, or by its key's place
 * on a layout whose letter there isn't Latin (Russian's л). Not before
 * there are words, and not over
 * another dialog. The palette's code loads with the K, or as the search
 * field is pointed at or focused, never sooner: not with ⌘ or Ctrl alone,
 * nor with ⌘C. What is typed while it comes is kept for its field.
 *
 * Installed by the navigation's chunk (nav.tsx), which every page with
 * words loads at once, so the entry chunk doesn't carry it.
 */
import { catalog } from '../app/i18n';
import { asked, closePalette, mac, openPalette, setTyped, typed } from './frame';

function shortcut(e: KeyboardEvent) {
    const a = asked();
    // Typed while its code comes: kept for its field, which has no focus yet.
    if (a?.open && !document.activeElement?.closest('[data-ui="palette"]')) {
        if (e.key.length === 1 && !e.metaKey && !e.ctrlKey && !e.altKey) {
            e.preventDefault();
            setTyped(typed() + e.key);
            return;
        }
        if (e.key === 'Backspace') {
            e.preventDefault();
            setTyped(typed().slice(0, -1));
            return;
        }
    }
    // The K by its letter, or by its place when the layout's letter there isn't Latin (Russian's л): a Russian
    // member types with that layout on, and Chrome and Firefox off a Mac report its letter for Ctrl+K.
    const k = /^[a-z]$/i.test(e.key ?? '') ? e.key.toLowerCase() === 'k' : e.code === 'KeyK';
    if (!k || !(mac ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey) || e.altKey || e.shiftKey) return;
    if (!catalog()) return;
    if (a?.open) {
        e.preventDefault();
        closePalette();
        return;
    }
    if ([...document.querySelectorAll('[aria-modal="true"]')].some((d) => !d.closest('[data-ui="palette"]'))) return;
    e.preventDefault();
    openPalette();
}

let installed = false;
export function installShortcut() {
    if (installed) return;
    installed = true;
    addEventListener('keydown', shortcut);
}
