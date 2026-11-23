/**
 * What a member's write tells the lists that are open: a post written (it
 * goes on top of a feed that shows the profile's posts), an item changed (an
 * edit), an item deleted (it leaves every list it is in). The writes are in
 * src/compose/ and src/social/; the member app's store (member/store.ts)
 * listens with `onItems` and changes every open list.
 */
import type { Activity } from './api';

export type ItemEvent = { type: 'posted'; activity: Activity } | { type: 'changed'; activity: Activity } | { type: 'deleted'; item: string };

const listeners = new Set<(event: ItemEvent) => void>();

export function tell(event: ItemEvent): void {
    for (const listener of [...listeners]) listener(event);
}

/** Hears every write to an item; returns how to stop. */
export function onItems(listener: (event: ItemEvent) => void): () => void {
    listeners.add(listener);
    return () => void listeners.delete(listener);
}
