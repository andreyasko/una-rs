/**
 * Whether the page was drawn from what this browser kept, the network being gone (docs/web-offline.md, "Opening
 * offline"), and what of it the lists start from. app/offline.ts sets it at boot; the notifications and the inbox
 * read their kept first page from here rather than ask, and the home's page came through embedded.ts. When who
 * is signed in answers again, `offline()` turns false and what waited for it (`whenBack`) runs: each list reads
 * itself anew behind what it shows, as it does after a socket's first frame.
 *
 * A lazy module: the first load has none of it.
 */
import { createSignal } from 'solid-js';
import type { Schemas } from './api';

const [offline, setOffline] = createSignal(false);
export { offline };

/** When the store was last brought up to date, in ms since the epoch; null when it never said. */
let savedAt: number | null = null;
export const saved = () => savedAt;

/** The kept first pages, taken once each by the list they are. */
const lists: { notifications?: Schemas['Notification'][]; inbox?: Schemas['Conversation'][] } = {};
let back: (() => void)[] = [];

/** The kept inbox's conversations by id, for a conversation opened with no network (messages/store.ts). */
const conversations = new Map<string, Schemas['Conversation']>();
export const keptConversation = (id: string): Schemas['Conversation'] | undefined => (offline() ? conversations.get(id) : undefined);

export function drawnFromStore(at: number | null, kept: typeof lists): void {
    savedAt = at;
    for (const c of kept.inbox ?? []) conversations.set(c.id, c);
    lists.notifications = kept.notifications;
    lists.inbox = kept.inbox;
    setOffline(true);
}

/** A list's kept first page while the page is drawn from the store, once. */
export function takeKept<K extends keyof typeof lists>(name: K): (typeof lists)[K] | undefined {
    if (!offline()) return undefined;
    const kept = lists[name];
    lists[name] = undefined;
    return kept;
}

/** Runs `run` once who is signed in answers again (at once when the page wasn't drawn from the store). */
export function whenBack(run: () => void): void {
    if (!offline()) run();
    else back.push(run);
}

/** Who is signed in answered: the page is the network's again. */
export function online(): void {
    if (!offline()) return;
    setOffline(false);
    lists.notifications = lists.inbox = undefined;
    conversations.clear();
    const waiting = back;
    back = [];
    for (const run of waiting) {
        try {
            run();
        } catch {
            // Each is its own.
        }
    }
}
