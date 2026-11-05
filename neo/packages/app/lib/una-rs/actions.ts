/**
 * Changes made from NEO: the cached lists are patched right away, so a card
 * scrolled back into view shows what the viewer did. Every change is still
 * checked by una-rs; components roll back when it says no.
 */
import type { InfiniteData, QueryClient } from '@tanstack/react-query';
import type { Page } from './client';

type Item = { id: string; object?: Item; [key: string]: unknown };

function isListKey(key: readonly unknown[]): boolean {
    return key[0] === 'una-rs' && key[1] === 'list';
}

/** Applies `change` to every cached list item with `id`, and to feed items whose object it is. */
export function patchCached(qc: QueryClient, id: string, change: (item: any) => any) {
    qc.setQueriesData<InfiniteData<Page<Item>>>({ predicate: (q) => isListKey(q.queryKey) }, (data) =>
        data && {
            ...data,
            pages: data.pages.map((page) => ({
                ...page,
                items: page.items.map((item) =>
                    item.id === id ? change(item) : item.object?.id === id ? { ...item, object: change(item.object) } : item,
                ),
            })),
        },
    );
}

/**
 * Marks the cached activities showing `id` as out of date, so the change
 * stream sends them as una-rs has them (after a refused change rolled back
 * a guess).
 */
export function staleCached(qc: QueryClient, id: string) {
    qc.setQueriesData<InfiniteData<Page<Item>>>({ predicate: (q) => isListKey(q.queryKey) }, (data) =>
        data && {
            ...data,
            pages: data.pages.map((page) => ({
                ...page,
                items: page.items.map((item) => (item.id === id || item.object?.id === id ? { ...item, version: 'stale' } : item)),
            })),
        },
    );
}

/** Drops an item from every cached list. */
export function removeCached(qc: QueryClient, id: string) {
    qc.setQueriesData<InfiniteData<Page<Item>>>({ predicate: (q) => isListKey(q.queryKey) }, (data) =>
        data && {
            ...data,
            pages: data.pages.map((page) => ({ ...page, items: page.items.filter((i) => i.id !== id && i.object?.id !== id) })),
        },
    );
}

/** Refetches the cached lists whose endpoint matches, after a change adds to them. */
export function refreshLists(qc: QueryClient, matches: (endpoint: string) => boolean) {
    return qc.invalidateQueries({ predicate: (q) => isListKey(q.queryKey) && matches(String(q.queryKey[2] ?? '')) });
}

/** A viewer state with `reaction` set or cleared, and the item's count moved to match. */
export function withReaction<T extends { viewer?: { reaction?: string | null } | null; stats?: { reactions: number } }>(
    item: T,
    reaction: string | null,
): T {
    const before = item.viewer?.reaction ?? null;
    const delta = (reaction ? 1 : 0) - (before ? 1 : 0);
    return {
        ...item,
        viewer: item.viewer ? { ...item.viewer, reaction } : item.viewer,
        stats: item.stats ? { ...item.stats, reactions: Math.max(0, item.stats.reactions + delta) } : item.stats,
    };
}

/** Escapes text typed into a composer into the paragraphs una-rs takes as `body_html`. */
export function textToHtml(text: string): string {
    return text
        .trim()
        .split(/\n{2,}/)
        .map((p) =>
            '<p>' +
            p.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;').replace(/\n/g, '<br>') +
            '</p>',
        )
        .join('');
}
