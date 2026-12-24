/**
 * Views a member's pages keep (docs/web-offline.md, "Pages from the store"): an item's, a profile's or a group's
 * layout page, named by what it is about; a conversation's newest messages; a profile's connections. Each is the
 * API's own answer, kept at the version the change stream checks it by (docs/sync-design.md, section 2, "Views").
 *
 * - **Kept twice.** In this tab, for as long as it lives (the newest `BOUND` of each type), so Back and a link draw
 *   at once; and in the account's store, through the sync worker, so another tab, a reload and a page opened with no
 *   network find it too (`readView`).
 * - **Checked when shown.** `holdView` holds it at the version kept while a page shows it: the stream answers it
 *   again only when the server's is different, and with a tombstone when the viewer may no longer see it. A view
 *   isn't pushed while it is shown: the page's own parts keep themselves current, as they did.
 * - **Gone everywhere.** A tombstone in any frame takes the view out of this tab's memory (the worker takes it out of
 *   the store, and whatever else is kept of the same thing), whether or not this tab held it, and tells whoever
 *   listens (`onViewGone`).
 *
 * Who it belongs to is the session's profile: `forgetViews` empties it when that changes (member/store.ts `claim`).
 * A lazy module, loaded with the member's pages after the first paint.
 */
import { status } from './live';
import { offline } from './kept';
import { hold, onFrame, onWho, readStored, storeView, viaWorker, type Change } from './realtime';
import { VIEW_TYPES, type ViewType } from '../sync/protocol';
import { linksExpire } from '../member/views-model';

export type { ViewType };
/** A view as kept: the version the stream checks it by (`''` when its answer carried none), and the answer. */
export type Kept<T = unknown> = { version: string; data: T };

/** The views of each type this tab keeps in memory, as the store keeps on its lists (the core's `VIEWS`). */
const BOUND = 20;
const key = (type: ViewType, id: string) => `${type}:${id}`;
/** By type and id, oldest first. */
const kept = new Map<string, Kept>();
const listeners = new Map<string, Set<(now: Kept | null) => void>>();
const gone = new Set<(type: ViewType, id: string) => void>();
const TYPES = new Set<string>(VIEW_TYPES);

function remember(type: ViewType, id: string, view: Kept) {
    const k = key(type, id);
    kept.delete(k);
    kept.set(k, view);
    let n = 0;
    for (const other of [...kept.keys()].reverse()) if (other.startsWith(`${type}:`) && ++n > BOUND) kept.delete(other);
}

/** Keeps what a page read: in this tab, and in the store. `version` is the one its answer carried, or `''`. */
export function keepView<T>(type: ViewType, id: string, data: T, version = ''): void {
    remember(type, id, { version, data });
    storeView(type, id, version, data);
}

/** The view this tab keeps, if it does. */
export const viewNow = <T>(type: ViewType, id: string): Kept<T> | undefined => kept.get(key(type, id)) as Kept<T> | undefined;

/** Whether the browser has no network, or the page was drawn from the store for want of it. */
export const noNetwork = (): boolean => offline() || (typeof navigator !== 'undefined' && navigator.onLine === false);

/**
 * Whether what is kept may be drawn as it is: in a page opened with no network, as what was saved (under the offline
 * line); otherwise only while the stream is live, which checks it as soon as it is held. With the stream down (the
 * server gone, a socket still connecting, the network lost after the page opened, with no line to say so) a page is
 * asked for as before, and fails as before, rather than drawn from a copy nothing checks.
 */
export const drawable = (): boolean => offline() || (viaWorker() && status() === 'live');

/** A copy's file links work for a minute more at least (online, one whose links died is asked for anew). */
const linksLive = (data: unknown, now = Date.now()): boolean => {
    const at = linksExpire(data);
    return at === null || at * 1000 > now + 60_000;
};

/**
 * The view as this tab or the store keeps it, when it may be drawn (`drawable`): at once from this tab, else from
 * the store within `ms` (a moment online, where the network is the other way; longer with none). Undefined when
 * neither has it, when it may not be drawn now, or, online, when its file links have stopped working.
 */
export async function readView<T>(type: ViewType, id: string, ms: number): Promise<Kept<T> | undefined> {
    if (!drawable()) return undefined;
    const online = !noNetwork();
    const here = viewNow<T>(type, id);
    if (here) return !online || linksLive(here.data) ? here : undefined;
    if (!viaWorker()) return undefined;
    const text = await readStored(type, id, ms);
    if (!text) return undefined;
    try {
        const view = JSON.parse(text) as Kept<T>;
        // Read meanwhile in this tab (or gone): this tab's is the newer.
        const now = viewNow<T>(type, id);
        if (now) return now;
        if (online && !linksLive(view.data)) return undefined;
        remember(type, id, view);
        return view;
    } catch {
        return undefined;
    }
}

/**
 * Holds the view while a page shows it, at the version kept: the stream answers it when the server's differs
 * (`listen` hears it, with what it is now) or is gone (`listen` hears null). Answers how to let go.
 */
export function holdView<T>(type: ViewType, id: string, listen?: (now: Kept<T> | null) => void): () => void {
    const k = key(type, id);
    // Its own for each hold: a page drawn anew listens with the same function before the one it replaces lets go.
    const mine = listen && ((now: Kept | null) => listen(now as Kept<T> | null));
    if (mine) {
        let set = listeners.get(k);
        if (!set) listeners.set(k, (set = new Set()));
        set.add(mine);
    }
    const release = hold({ type, id, version: kept.get(k)?.version ?? '' });
    return () => {
        release();
        if (mine) listeners.get(k)?.delete(mine);
    };
}

/**
 * Asks the stream to check a view again now, whatever version is kept: a tombstone read for what it is about (an
 * item's activity) says it may be gone. The server answers it whole, or with its tombstone, which takes it out of the
 * store and makes void the writes about it there. Held for a few seconds, which is when the answer comes.
 */
export function recheckView(type: ViewType, id: string): void {
    const k = key(type, id);
    // A few at a time (a block can take many cards away at once; a request holds at most 64 views of a type).
    if (rechecking.has(k) || rechecking.size >= RECHECKS) return;
    rechecking.add(k);
    const release = hold({ type, id, version: '' });
    setTimeout(() => {
        release();
        rechecking.delete(k);
    }, 5000);
}
const RECHECKS = 8;
const rechecking = new Set<string>();

/** Hears every view the stream says is gone; answers how to stop. */
export function onViewGone(listener: (type: ViewType, id: string) => void): () => void {
    gone.add(listener);
    return () => void gone.delete(listener);
}

/** Forgets every view: the session acts as another profile, whose they aren't. */
export function forgetViews(): void {
    kept.clear();
}

function tell(k: string, now: Kept | null) {
    for (const listen of [...(listeners.get(k) ?? [])]) {
        try {
            listen(now);
        } catch {
            // Each is its own.
        }
    }
}

function changed(change: Change) {
    if (!TYPES.has(change.type)) return;
    const type = change.type as ViewType;
    const k = key(type, change.id);
    if (change.gone || change.data === undefined || change.data === null) {
        kept.delete(k);
        tell(k, null);
        for (const listen of [...gone]) {
            try {
                listen(type, change.id);
            } catch {
                // Each is its own.
            }
        }
        return;
    }
    const view: Kept = { version: change.version ?? '', data: change.data };
    // The worker keeps it in the store already (it applies every frame); here it is this tab's, if this tab keeps it
    // or a page listens for it.
    if (kept.has(k) || listeners.get(k)?.size) remember(type, change.id, view);
    tell(k, view);
}

onFrame((frame) => {
    if (frame.type !== 'sync') return;
    for (const change of frame.data?.changes ?? []) changed(change);
});

// A stream for someone else (another profile, another account): nothing kept here is theirs.
let whose: string | null = null;
onWho((key) => {
    if (whose !== null && whose !== key) forgetViews();
    whose = key;
});
