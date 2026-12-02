/**
 * The acting profile's notifications as the page and the bell's quick view
 * both show them: one list, read a page at a time (`GET /notifications`, a
 * keyset cursor) and kept in step by the realtime socket, never by polling.
 *
 * - **Arrivals.** A `sync` frame's `changes` of type `notification` are new
 *   ones, ones the server grouped another person into, and ones marked
 *   read. One the list shows is replaced where it stands; a new one waits
 *   (`held().waiting`) until the reader asks for it, so nothing being read
 *   moves (logic.ts's `take`).
 * - **Read.** `read(ids)` and `readAll()` post `/notifications/read`, lower
 *   the badge at once (the stream's next frame confirms it; a refusal puts
 *   it back) and mark the rows. `fresh()` remembers which rows this visit
 *   marked by showing them, so they still look new until the page is left.
 * - **Elsewhere.** `notifications_read` is the hint that the profile's
 *   notifications were marked on another device, or removed because one of
 *   two people blocked the other: the first page is read again and set
 *   against what is shown (`reconcile`). Not after this tab's own mark.
 * - **The gap.** A list read before the socket's first `sync` frame may
 *   miss what arrived between the two; that frame reads the first page
 *   again once. So does `reset`, and another profile starts over.
 * - **Kept.** Each page read is handed to the sync worker's store
 *   (docs/web-offline.md); a page opened offline starts from what it kept
 *   (app/kept.ts), marks nothing read while it can't say so, and reads the
 *   first page again behind it with the socket's first frame once the
 *   network is back.
 *
 * A lazy chunk's module: the first load has none of it.
 */
import { createSignal } from 'solid-js';
import { get, type Schemas } from '../app/api';
import { badges, setBadges, status } from '../app/live';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { offline, takeKept } from '../app/kept';
import { onFrame, storeList } from '../app/realtime';
import * as outbox from '../app/outbox';
import { queue, send } from '../app/send';
import { me } from '../app/session';
import { swap } from '../app/transition';
import { countAfter, markRead, newerFirst, reconcile, reveal, take, type Held, type Notification } from './logic';

/** Rows a page, as the server's default. */
export const PAGE = 20;
const BADGE = 'notifications';
type Page = Schemas['Page_Notification'];

const EMPTY: Held = { shown: [], waiting: [], more: false };
let now: Held = EMPTY;
const [held, setHeld] = createSignal<Held>(EMPTY);
/** Rows marked read by a write the outbox still holds (offline, before a reload): drawn read until it is sent. */
const markedHere = (): Set<string> => {
    const ids = new Set<string>();
    for (const e of outbox.current()) if (e.kind === 'read' && e.state !== 'refused' && e.state !== 'void') for (const id of (e.body as { ids?: string[] } | null)?.ids ?? []) ids.add(id);
    return ids;
};
const put = (next: Held) => {
    const marked = markedHere();
    now = marked.size ? markRead(next, marked) : next;
    setHeld(now);
};

export type Phase = 'idle' | 'loading' | 'ready' | 'failed';
const [phase, setPhase] = createSignal<Phase>('idle');
const [older, setOlder] = createSignal<'idle' | 'loading' | 'failed'>('idle');
const [failure, setFailure] = createSignal<unknown>(null);
const [fresh, setFresh] = createSignal<ReadonlySet<string>>(new Set());
export { held, phase, older, failure, fresh };

/** The profile the list is; another one starts over. */
let owner: string | null = null;
let cursor: string | null = null;
/** Counts loads, so an answer for a list since replaced is dropped. */
let round = 0;
/** Whether the socket had answered when the list was read: if not, its first frame reads the first page again. */
let covered = false;
/** The list shown is what the store kept: the first page read again sets where older pages start. */
let fromStore = false;
/** When this tab last marked something read: the hint that follows is its own. */
let markedAt = 0;

const profile = () => me()?.active_profile_id ?? null;
const first = () => get<Page>(`/notifications?limit=${PAGE}`);
/** A page as the store keeps it: the notifications carry no version of their own, and the stream's replaces them. */
const kept = (items: Notification[], fresh: boolean) =>
    storeList('notifications', items.map((n) => ({ type: 'notification', id: n.id, version: (n as { version?: string }).version ?? '', data: n })), fresh);

/** Reads the list from the top, for the profile acting now. */
export async function load(): Promise<void> {
    const mine = ++round;
    owner = profile();
    cursor = null;
    put(EMPTY);
    setFresh(new Set<string>());
    setOlder('idle');
    const stored = takeKept('notifications');
    fromStore = !!stored;
    if (stored) {
        // Drawn from the store at once, in its final size: the socket's first frame once the network is back reads
        // the first page again (`covered`).
        covered = false;
        put({ shown: [...stored].sort(newerFirst), waiting: [], more: false });
        setPhase('ready');
        return;
    }
    setPhase('loading');
    covered = status() === 'live';
    try {
        const page = await first();
        if (mine !== round) return;
        cursor = page.next_cursor ?? null;
        put({ shown: page.items, waiting: [], more: cursor !== null });
        setPhase('ready');
        kept(page.items, true);
    } catch (e) {
        if (mine !== round) return;
        setFailure(e);
        setPhase('failed');
    }
}

/** What a view calls as it shows: reads the list unless it is this profile's already. */
export function open(): void {
    if (owner !== profile() || phase() === 'idle' || phase() === 'failed') void load();
}

/** The next older page; answers the first row it added, for focus, or null. */
export async function loadOlder(): Promise<string | null> {
    if (cursor === null || older() === 'loading' || phase() !== 'ready') return null;
    const mine = round;
    setOlder('loading');
    try {
        const page = await get<Page>(`/notifications?limit=${PAGE}&cursor=${encodeURIComponent(cursor)}`);
        if (mine !== round) return null;
        cursor = page.next_cursor ?? null;
        const have = new Set(now.shown.map((n) => n.id));
        const added = page.items.filter((n) => !have.has(n.id));
        // One that waited and is on this page is shown where the page has it.
        const ids = new Set(added.map((n) => n.id));
        put({ shown: [...now.shown, ...added], waiting: now.waiting.filter((n) => !ids.has(n.id)), more: cursor !== null });
        setOlder('idle');
        kept(page.items, false);
        return added[0]?.id ?? null;
    } catch (e) {
        if (mine !== round) return null;
        setFailure(e);
        setOlder('failed');
        return null;
    }
}

/** Shows what waited; answers the first of them, for focus. */
export function showWaiting(): string | null {
    const next = reveal(now);
    const firstNew = next.shown.find((n) => now.waiting.some((w) => w.id === n.id))?.id ?? null;
    put(next);
    return firstNew;
}

/** The first page again, set against what is shown. One at a time; a failure leaves the list as it is. */
let refreshing = false;
async function refresh(): Promise<void> {
    if (refreshing || phase() !== 'ready') return;
    const mine = round;
    refreshing = true;
    try {
        const page = await first();
        if (mine !== round) return;
        if (fromStore) {
            // What the store kept, set against the network's first page: older pages start after it from now on.
            fromStore = false;
            cursor = page.next_cursor ?? null;
            put(reconcile({ ...now, more: cursor !== null }, page.items, cursor === null));
            kept(page.items, true);
        } else put(reconcile(now, page.items, page.next_cursor == null));
    } catch {
        // The next frame or visit reads it.
    } finally {
        refreshing = false;
    }
}

const count = () => badges()[BADGE] ?? 0;
const setCount = (n: number) => setBadges({ ...badges(), [BADGE]: n });

async function mark(ids: string[] | null): Promise<void> {
    const before = count();
    const after = countAfter(before, ids === null ? null : ids.length);
    const rows = now;
    put(markRead(now, ids === null ? null : new Set(ids)));
    setCount(after);
    markedAt = Date.now();
    try {
        // Marked by their ids, through the outbox (docs/web-offline.md, "The outbox"): kept when offline, and sent once
        // the network is back. "All" goes at once or not at all: sent later, it would mark ones never seen.
        if (ids === null) await send('POST', '/notifications/read', {});
        else {
            const q = await queue('POST', '/notifications/read', { ids });
            try {
                await q.first;
            } catch (e) {
                outbox.dismiss(q.key);
                throw e;
            }
        }
    } catch (e) {
        // Refused: the rows and the count as they were, unless the stream has said otherwise since.
        if (now.shown.length === rows.shown.length) put({ ...rows, waiting: now.waiting });
        if (count() === after) setCount(before);
        const text = problemText(e);
        if (text) notify({ title: text, kind: 'error' });
    }
}

/**
 * Marks these read: the unread ones a view showed, or the one followed.
 * `seen` keeps them looking new for this visit. At most 500 an ask, as
 * the API takes them; a page is 20.
 */
export function read(ids: string[], seen = false): void {
    // Drawn from the store with no network and no outbox to keep it: nothing to tell the server yet, nothing marked.
    if (offline() && !outbox.worker()) return;
    const unread = new Set(now.shown.filter((n) => !n.read).map((n) => n.id));
    const mine = ids.filter((id) => unread.has(id)).slice(0, 500);
    if (mine.length === 0) return;
    if (seen) setFresh(new Set([...fresh(), ...mine]));
    void mark(mine);
}

/** Marks every notification of the profile read, shown here or not. */
export function readAll(): void {
    // Offline, "all" is what this list shows, by their ids, which the outbox keeps: what the member sees is marked.
    const away = offline() || !navigator.onLine;
    if (away && !outbox.worker()) return;
    const ids = away ? now.shown.filter((n) => !n.read).map((n) => n.id).slice(0, 500) : null;
    if (ids?.length === 0) return;
    // The rows lose their unread look in one short crossfade (docs/web-transitions.md, "Lists").
    void swap(() => void mark(ids), 'same');
}

/** Forgets which rows this visit marked by showing them: the page was left. */
export function settle(): void {
    if (fresh().size > 0) setFresh(new Set<string>());
}

type Change = { type?: string; id?: string; data?: Notification | null; gone?: boolean };

onFrame((frame) => {
    if (phase() !== 'ready' || owner !== profile()) return;
    if (frame.type === 'notifications_read') {
        if (Date.now() - markedAt > 3000) void refresh();
        return;
    }
    if (frame.type !== 'sync' || !frame.data) return;
    if (frame.data.reset) {
        void load();
        return;
    }
    const changes = ((frame.data.changes ?? []) as Change[]).filter((c) => c.type === 'notification');
    const gone = new Set(changes.filter((c) => c.gone && c.id).map((c) => c.id!));
    if (gone.size > 0) put({ shown: now.shown.filter((n) => !gone.has(n.id)), waiting: now.waiting.filter((n) => !gone.has(n.id)), more: now.more });
    const changed = changes.flatMap((c) => (c.data && !c.gone ? [c.data] : []));
    if (changed.length > 0) put(take(now, changed));
    // The first frame after a hello, for a list read before the socket had a cursor: what came in between.
    if (frame.protocol !== undefined && !covered) {
        covered = true;
        void refresh();
    }
});

/** The time, a minute at a time, for "5 minutes ago". */
const [clock, setClock] = createSignal(Date.now());
setInterval(() => setClock(Date.now()), 60_000);
export { clock };
