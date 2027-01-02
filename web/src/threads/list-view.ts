/**
 * How the list of every group's threads draws one (docs/web-member-threads.md, "Every group's threads"): `extended`, with
 * the latest reply, or `compact`, the group, the channel and what the thread began with. This browser keeps it, the same
 * in every tab; the app-wide density (app/theme.ts) is another thing.
 */
import { createSignal } from 'solid-js';
import { recall, remember } from '../app/storage';

export const LIST_VIEWS = ['extended', 'compact'] as const;
export type ListView = (typeof LIST_VIEWS)[number];
export const LIST_VIEW_KEY = 'una.threads.view';

const kept = (): ListView => (recall(LIST_VIEW_KEY) === 'compact' ? 'compact' : 'extended');
const [listView, setSignal] = createSignal<ListView>(kept());
export { listView };

export function setListView(next: ListView): void {
    setSignal(next);
    remember(LIST_VIEW_KEY, next === 'compact' ? next : null);
}

if (typeof window !== 'undefined') {
    window.addEventListener('storage', (e) => {
        if (e.key === null || e.key === LIST_VIEW_KEY) setSignal(kept());
    });
}
