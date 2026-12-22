/**
 * A content item's menu entries from what una-rs offers the viewer on it (`RowAction`s, docs/web-frame.md, "Content's
 * row actions"): worded and drawn as una-rs names them, Delete last and apart. Shared by a list's rows' menu
 * (content-menu.tsx) and an item's bar (social/actions.tsx), so it holds nothing of the menu's own code.
 */
import { For } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { CardGlyph } from '../cards/glyphs';
import type { MenuEntry } from '../ui/menu';
import { LOCAL, step, type RowAction } from './logic';

/** Lucide's icons for the actions a row's menu offers, by the names una-rs sends (`RowAction.icon`). */
const ICONS: Record<string, string[]> = {
    award: ['m15.477 12.89 1.515 8.526a.5.5 0 0 1-.81.47l-3.58-2.687a1 1 0 0 0-1.197 0l-3.586 2.686a.5.5 0 0 1-.81-.469l1.514-8.526', 'M12 2a6 6 0 1 0 0 12 6 6 0 1 0 0-12'],
    bell: ['M10.268 21a2 2 0 0 0 3.464 0', 'M3.262 15.326A1 1 0 0 0 4 17h16a1 1 0 0 0 .74-1.673C19.41 13.956 18 12.499 18 8A6 6 0 0 0 6 8c0 4.499-1.411 5.956-2.738 7.326'],
    'calendar-check': ['M8 2v4', 'M16 2v4', 'M5 4h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2z', 'M3 10h18', 'm9 16 2 2 4-4'],
    'check-check': ['M18 6 7 17l-5-5', 'm22 10-7.5 7.5L13 16'],
    pencil: ['M21.174 6.812a1 1 0 0 0-3.986-3.987L3.842 16.174a2 2 0 0 0-.5.83l-1.321 4.352a.5.5 0 0 0 .623.622l4.353-1.32a2 2 0 0 0 .83-.497z', 'm15 5 4 4'],
    'circle-check': ['M12 2a10 10 0 1 0 0 20 10 10 0 1 0 0-20', 'm9 12 2 2 4-4'],
    flag: ['M4 22V4a1 1 0 0 1 .4-.8A6 6 0 0 1 8 2c3 0 5 2 7.333 2q2 0 3.067-.8A1 1 0 0 1 20 4v10a1 1 0 0 1-.4.8A6 6 0 0 1 16 16c-3 0-5-2-8-2a6 6 0 0 0-4 1.528'],
    'trash-2': ['M3 6h18', 'M19 6v14c0 1-1 2-2 2H7c-1 0-2-1-2-2V6', 'M8 6V4c0-1 1-2 2-2h4c1 0 2 1 2 2v2', 'M10 11v6', 'M14 11v6'],
};

/** An action's icon, as una-rs names it; undefined for one this client hasn't drawn. */
export const rowIcon = (name: string): (() => JSX.Element) | undefined => {
    if (name === 'star' || name === 'pin' || name === 'lock') return () => <CardGlyph name={name} size={16} />;
    const paths = ICONS[name];
    if (!paths) return undefined;
    return () => (
        <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <For each={paths}>{(d) => <path d={d} />}</For>
        </svg>
    );
};

/** A menu's entry for `a` (its value the action's name, or `value`), worded as una-rs words it; Delete marked as such. */
export const rowEntry = (a: RowAction, value = a.action): MenuEntry => ({ kind: 'action', value, label: t(a.label_key), icon: rowIcon(a.icon), destructive: a.action === 'social.delete' });

/** What of `actions` this client performs: the local ones and those with a step. */
export const performed = (actions: RowAction[], id: string): RowAction[] => actions.filter((a) => LOCAL.includes(a.action) || step(a.action, a.state, id) !== null);

/** `actions` as a menu's entries after `lead`: the rest, then Delete last and apart. */
export function rowEntries(lead: MenuEntry[], actions: RowAction[], entry: (a: RowAction) => MenuEntry = (a) => rowEntry(a)): MenuEntry[] {
    const rest = actions.filter((a) => a.action !== 'social.delete');
    const remove = actions.find((a) => a.action === 'social.delete');
    const apart = (before: MenuEntry[]): MenuEntry[] => (before.length ? [...before, { kind: 'separator' }] : []);
    const head = rest.length ? [...apart(lead), ...rest.map(entry)] : lead;
    return remove ? [...apart(head), entry(remove)] : head;
}
