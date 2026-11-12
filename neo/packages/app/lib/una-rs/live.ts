/**
 * The change stream on the client (una-rs `docs/sync-design.md`, slice 3):
 * what the app shows stays current without refetching.
 *
 * When the socket opens, the app says `hello` with its cursor, every
 * activity in its cached lists (id and version) and the newest entry of
 * its home feed. una-rs answers what changed, then pushes more as things
 * change: new counts and edits replace the cached activity, ones the viewer
 * may no longer see are dropped, new home entries are put on top, and
 * notifications and the unread count follow. Lists loaded later are held
 * as they arrive (`hold`), and dropped lists are released.
 */
import type { InfiniteData, Query, QueryClient } from '@tanstack/react-query';
import type { Page } from './client';
import { sendRealtime } from './realtime';
import * as store from './store';

type Entity = { id: string; version?: string; verb?: string; promoted?: boolean; [key: string]: unknown };
type Change = { type: string; id: string; version?: string; data?: any; gone?: boolean };
type ListUpdate = { entries: Change[]; gap: boolean };
export type SyncFrame = {
    cursor: string;
    changes: Change[];
    lists: Record<string, ListUpdate>;
    badges: Record<string, number>;
    more: boolean;
    reset: boolean;
};

/** una-rs takes at most this many held entities. */
const MAX_HOLDS = 2000;
const HOME = /\/api\/v1\/feeds\/home(\?|$)/;
const NOTIFICATIONS = /\/api\/v1\/notifications(\?|$)/;

let cursor: string | undefined;
/** What una-rs was told this connection holds: activity id → version. */
let announced = new Map<string, string>();
let announcedHead: string | undefined;
let pending: ReturnType<typeof setTimeout> | null = null;

function isList(query: Query): boolean {
    const key = query.queryKey;
    return key[0] === 'una-rs' && key[1] === 'list';
}

function endpointOf(query: Query): string {
    return String(query.queryKey[2] ?? '');
}

function listsWhere(qc: QueryClient, matches: (endpoint: string) => boolean): Query[] {
    return qc.getQueryCache().findAll({ predicate: (q) => isList(q) && matches(endpointOf(q)) });
}

/** Activities in cached lists, most recently used lists first, up to the cap. */
function cachedActivities(qc: QueryClient): Map<string, string> {
    const held = new Map<string, string>();
    const lists = qc
        .getQueryCache()
        .findAll({ predicate: isList })
        .sort((a, b) => b.state.dataUpdatedAt - a.state.dataUpdatedAt);
    for (const list of lists) {
        const data = list.state.data as InfiniteData<Page<Entity>> | undefined;
        for (const page of data?.pages ?? []) {
            for (const item of page.items ?? []) {
                if (held.size >= MAX_HOLDS) return held;
                if (item.verb && item.version) held.set(item.id, item.version);
            }
        }
    }
    return held;
}

/** Ids are time-ordered numbers in strings; compare them as numbers. */
function newer(a: string, b: string): boolean {
    return a.length !== b.length ? a.length > b.length : a > b;
}

/** The newest entry the cached home feed shows, promoted ones aside. */
function homeHead(qc: QueryClient): string | undefined {
    let head: string | undefined;
    for (const list of listsWhere(qc, (e) => HOME.test(e))) {
        const first = (list.state.data as InfiniteData<Page<Entity>> | undefined)?.pages[0];
        for (const item of first?.items ?? []) {
            if (!item.promoted && (!head || newer(item.id, head))) head = item.id;
        }
    }
    return head;
}

const toHolds = (entries: Iterable<[string, string]>) =>
    [...entries].map(([id, version]) => ({ type: 'activity', id, version }));

/** The stream's cursor, to keep with the stored lists. */
export function currentCursor(): string | undefined {
    return cursor;
}

/** The version of the socket's frames this app speaks (`hello`'s `protocol`). */
const PROTOCOL = 1;

/**
 * Says hello on a freshly opened socket: the cursor, the holds and the heads.
 * After a restart the cursor comes from the device's store, kept with the
 * lists it went with.
 */
export async function hello(qc: QueryClient) {
    if (!cursor && store.currentOwner()) cursor = (await store.getMeta<string>('cursor')) ?? cursor;
    announced = cachedActivities(qc);
    const head = homeHead(qc);
    announcedHead = head;
    sendRealtime({
        type: 'hello',
        protocol: PROTOCOL,
        cursor,
        holds: toHolds(announced),
        heads: head ? { home: head } : {},
    });
}

/** Asks for a round now, as when the app comes back to the foreground. */
export function syncNow() {
    sendRealtime({ type: 'sync' });
}

/** Tells una-rs about lists loaded or dropped since, a moment after they change. */
export function cachesChanged(qc: QueryClient) {
    if (pending) return;
    pending = setTimeout(() => {
        pending = null;
        const now = cachedActivities(qc);
        const added = [...now].filter(([id, version]) => announced.get(id) !== version);
        const gone = [...announced.keys()].filter((id) => !now.has(id));
        // A home feed loaded after hello: una-rs learns its head here.
        const head = homeHead(qc);
        const heads = head && head !== announcedHead ? { home: head } : {};
        if ((added.length || head !== announcedHead) && sendRealtime({ type: 'hold', holds: toHolds(added), heads })) {
            for (const [id, version] of added) announced.set(id, version);
            announcedHead = head ?? announcedHead;
        }
        if (gone.length && sendRealtime({ type: 'release', holds: gone.map((id) => ({ type: 'activity', id, version: '' })) })) {
            for (const id of gone) announced.delete(id);
        }
    }, 500);
}

/** Whether a cache event is about a una-rs list, so holds may have changed. */
export function isListQuery(query: Query): boolean {
    return isList(query);
}

function mapLists(qc: QueryClient, matches: (endpoint: string) => boolean, change: (data: InfiniteData<Page<Entity>>) => InfiniteData<Page<Entity>>) {
    for (const list of listsWhere(qc, matches)) {
        qc.setQueryData<InfiniteData<Page<Entity>>>(list.queryKey, (data) => (data ? change(data) : data));
    }
}

function replaceEverywhere(qc: QueryClient, entity: Entity) {
    mapLists(qc, () => true, (data) => ({
        ...data,
        pages: data.pages.map((page) => ({
            ...page,
            items: page.items.map((item) => (item.id === entity.id && item.verb ? entity : item)),
        })),
    }));
}

function dropEverywhere(qc: QueryClient, id: string) {
    mapLists(qc, () => true, (data) => ({
        ...data,
        pages: data.pages.map((page) => ({ ...page, items: page.items.filter((item) => !(item.id === id && item.verb)) })),
    }));
}

/** Puts `entries` (newest first) on top of the first page of matching lists, skipping ones shown. */
function prepend(qc: QueryClient, matches: (endpoint: string) => boolean, entries: Entity[]) {
    mapLists(qc, matches, (data) => {
        const shown = new Set(data.pages.flatMap((page) => page.items.map((item) => item.id)));
        const fresh = entries.filter((entry) => !shown.has(entry.id));
        if (!fresh.length) return data;
        const [first, ...rest] = data.pages;
        return { ...data, pages: [{ ...first, items: [...fresh, ...(first?.items ?? [])] }, ...rest] };
    });
}

/** Applies a `sync` frame to the cached lists. `onBadges` gets the counts. */
export function applySync(qc: QueryClient, frame: SyncFrame, onBadges: (badges: Record<string, number>) => void) {
    cursor = frame.cursor;
    const notifications: Entity[] = [];
    const gone: string[] = [];
    for (const change of frame.changes) {
        if (change.type === 'activity') {
            if (change.gone) {
                dropEverywhere(qc, change.id);
                announced.delete(change.id);
                gone.push(change.id);
            } else if (change.data) {
                replaceEverywhere(qc, change.data);
                if (change.version) announced.set(change.id, change.version);
            }
        } else if (change.type === 'notification' && change.data) {
            notifications.push(change.data);
        }
    }
    if (notifications.length) {
        // Changed ones in place; new ones on top.
        const byId = new Map(notifications.map((n) => [n.id, n]));
        mapLists(qc, (e) => NOTIFICATIONS.test(e), (data) => ({
            ...data,
            pages: data.pages.map((page) => ({
                ...page,
                items: page.items.map((item) => {
                    const next = byId.get(item.id);
                    return next ?? item;
                }),
            })),
        }));
        prepend(qc, (e) => NOTIFICATIONS.test(e), [...notifications].reverse());
    }
    const home = frame.lists.home;
    if (home?.gap) {
        void qc.invalidateQueries({ predicate: (q) => isList(q) && HOME.test(endpointOf(q)) });
    } else if (home?.entries.length) {
        prepend(qc, (e) => HOME.test(e), home.entries.map((entry) => entry.data).filter(Boolean));
    }
    if (frame.reset) {
        void qc.invalidateQueries({ predicate: (q) => isList(q) && (HOME.test(endpointOf(q)) || NOTIFICATIONS.test(endpointOf(q))) });
    }
    if (gone.length) void store.forgetActivities(gone);
    if (Object.keys(frame.badges).length) onBadges(frame.badges);
}

/** Forgets the cursor and holds, when the viewer signs out or switches. */
store.onWipe(() => resetLive());

export function resetLive() {
    cursor = undefined;
    announced = new Map();
    announcedHead = undefined;
    if (pending) clearTimeout(pending);
    pending = null;
}
