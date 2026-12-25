/**
 * A list of una-rs's read a page at a time (Agents' approvals and rules), `query` saying which. Only the last request
 * asked is kept: a slow answer for a filter left since would otherwise replace the rows of the one chosen.
 */
import { createSignal } from 'solid-js';
import { get } from '../app/api';

export type Paged<T> = { items: () => T[]; next: () => string | null; busy: () => boolean; loaded: () => boolean; error: () => unknown; reload: () => Promise<void>; more: () => Promise<void> };

export function paged<T>(path: string, query: () => Record<string, string>): Paged<T> {
    const [items, setItems] = createSignal<T[]>([]);
    const [next, setNext] = createSignal<string | null>(null);
    const [busy, setBusy] = createSignal(false);
    const [loaded, setLoaded] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    let seq = 0;
    const fetchPage = async (more: boolean) => {
        const ask = ++seq;
        const cursor = more ? next() : null;
        setBusy(true);
        setError(null);
        try {
            const page = await get<{ items: T[]; next_cursor?: string | null }>(`${path}?${new URLSearchParams({ ...query(), ...(cursor ? { cursor } : {}) })}`);
            if (ask !== seq) return;
            setItems(more ? [...items(), ...page.items] : page.items);
            setNext(page.next_cursor ?? null);
            setLoaded(true);
        } catch (e) {
            if (ask !== seq) return;
            setError(e);
            // The cursor is the list's before this one, which may have had another filter.
            if (!more) setNext(null);
        } finally {
            if (ask === seq) setBusy(false);
        }
    };
    return { items, next, busy, loaded, error, reload: () => fetchPage(false), more: () => fetchPage(true) };
}
