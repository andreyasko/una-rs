/**
 * What a member's write tells the lists that are open: a post written (it
 * goes on top of a feed that shows the profile's posts), an item changed (an
 * edit), an item deleted (it leaves every list it is in). The writes are in
 * src/compose/ and src/social/; a list (the feed block here, stage 4a's
 * feeds) listens with `onItems`.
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

/** The activity that shows an item on this page, by the item's id: what a comment thread holds to hear of new comments. */
const activities = new Map<string, { id: string; version: string }>();
const waiting = new Set<() => void>();

export function know(item: string, activity: { id: string; version: string }): void {
    activities.set(item, activity);
    for (const f of [...waiting]) f();
}

export const activityOf = (item: string) => activities.get(item) ?? null;

/** Called when an item's activity becomes known; returns how to stop. */
export function onKnown(f: () => void): () => void {
    waiting.add(f);
    return () => void waiting.delete(f);
}
