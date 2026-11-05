/**
 * The device's copy of what the viewer has seen (una-rs `docs/sync-design.md`,
 * section 3): pages, lists with their activities, the stream cursor, the
 * viewer, menus and catalogs, and writes waiting to be sent. The app reads
 * it when una-rs can't be reached, and the change stream brings it up to
 * date when it can.
 *
 * One viewer at a time: the store belongs to the profile that filled it.
 * Signing out, the server saying the session ended, or another profile
 * signing in wipes it. Nothing is kept for guests.
 */
import type { InfiniteData } from '@tanstack/react-query';
import type { Page } from '../client';
import { backend } from './backend';
import type { Table } from './backend.types';

type Item = { id: string; verb?: string; version?: string; [key: string]: unknown };
/** An activity by reference, or any other item as it is. */
type StoredItem = { a: string } | { v: Item };
type StoredList = { pages: { items: StoredItem[]; next_cursor?: string | null }[] };

/** What a list keeps: its first pages, up to this many items. */
const MAX_PAGES = 3;
const MAX_ITEMS = 120;
/** Lists and pages kept, the least recently saved dropped first. */
const MAX_LISTS = 60;
const MAX_PAGES_KEPT = 40;

/** The profile whose data this session reads and writes, once known. */
let owner: string | null = null;
/** Bumped by every wipe: a write that started before one doesn't land. */
let generation = 0;
/** Versions of activities already written, so a flush writes only what changed. */
let written = new Map<string, string>();
let chain: Promise<unknown> = Promise.resolve();
let collected = false;
const wipeListeners = new Set<() => void>();

/** Runs store changes one after another, so a wipe never interleaves with a write. */
function serial<T>(task: () => Promise<T>): Promise<T> {
    const next = chain.then(task, task);
    chain = next.catch(() => undefined);
    return next;
}

const activityKey = (id: string) => 'activity:' + id;
const pageKey = (path: string) => 'page:' + path;

/** The profile the stored data belongs to, if any is stored. */
export async function storedOwner(): Promise<string | null> {
    const [stored] = await backend.get<string>('meta', ['owner']).catch(() => [undefined]);
    return stored ?? null;
}

/**
 * Makes `profile` the store's viewer: its data is kept, another's is wiped.
 * Call it when una-rs says who is signed in.
 */
export function openFor(profile: string): Promise<void> {
    return serial(async () => {
        if (owner === profile) return;
        if (!(await backend.available())) return;
        const stored = await storedOwner();
        if (stored && stored !== profile) await clearAll();
        if (stored !== profile) await backend.put('meta', [['owner', profile]]);
        owner = profile;
        collectSoon();
    });
}

/**
 * Takes the stored viewer as this session's, when una-rs can't be reached
 * to say who is signed in: the device shows what it showed last.
 */
export function adoptStored(): Promise<string | null> {
    return serial(async () => {
        if (owner) return owner;
        owner = await storedOwner();
        return owner;
    });
}

export function currentOwner(): string | null {
    return owner;
}

async function clearAll() {
    generation++;
    written = new Map();
    owner = null;
    await backend.clear().catch(() => undefined);
    for (const listener of wipeListeners) listener();
}

/** Forgets everything: sign-out, a session the server ended, another viewer. */
export function wipe(): Promise<void> {
    return serial(clearAll);
}

/** Hears wipes (the pending queue drops its writes, the stream its cursor). */
export function onWipe(listener: () => void): () => void {
    wipeListeners.add(listener);
    return () => wipeListeners.delete(listener);
}

/** A write for the current owner, dropped if a wipe came first. */
function write(task: () => Promise<void>): Promise<void> {
    const at = generation;
    return serial(async () => {
        if (!owner || at !== generation) return;
        await task().catch(() => undefined);
    });
}

export async function getMeta<T>(key: string): Promise<T | undefined> {
    const [value] = await backend.get<T>('meta', [key]).catch(() => [undefined]);
    return value;
}

export function setMeta<T>(key: string, value: T): Promise<void> {
    return write(() => backend.put('meta', [[key, value]]));
}

/** Drops the oldest rows of `table` whose key starts with `prefix`, down to `keep`. */
async function evict(table: Table, prefix: string, keep: number) {
    const rows = (await backend.all(table)).filter(([key]) => key.startsWith(prefix));
    if (rows.length <= keep) return;
    rows.sort((a, b) => a[1].at - b[1].at);
    await backend.remove(table, rows.slice(0, rows.length - keep).map(([key]) => key));
}

/** Keeps the lists the app shows, activities stored once however many lists show them. */
export function saveLists(lists: { endpoint: string; data: InfiniteData<Page<Item>> }[]): Promise<void> {
    return write(async () => {
        const entities: [string, Item][] = [];
        const rows: [string, StoredList][] = [];
        for (const { endpoint, data } of lists) {
            let count = 0;
            const pages: StoredList['pages'] = [];
            for (const page of data.pages.slice(0, MAX_PAGES)) {
                const items = (page.items ?? []).slice(0, Math.max(0, MAX_ITEMS - count));
                count += items.length;
                pages.push({
                    items: items.map((item) => {
                        if (!item.verb) return { v: item };
                        const version = item.version ?? JSON.stringify(item);
                        if (written.get(item.id) !== version) {
                            entities.push([activityKey(item.id), item]);
                            written.set(item.id, version);
                        }
                        return { a: item.id };
                    }),
                    // A list cut short pages on from where it was cut.
                    next_cursor: items.length < (page.items ?? []).length ? null : page.next_cursor,
                });
                if (count >= MAX_ITEMS) break;
            }
            rows.push([endpoint, { pages }]);
        }
        await backend.put('entities', entities);
        await backend.put('lists', rows);
        await evict('lists', '', MAX_LISTS);
    });
}

/** A stored list as the app's cached list, or undefined. */
export async function loadList(endpoint: string): Promise<InfiniteData<Page<Item>> | undefined> {
    const [stored] = await backend.get<StoredList>('lists', [endpoint]).catch(() => [undefined]);
    if (!stored) return undefined;
    const ids = stored.pages.flatMap((page) => page.items.flatMap((item) => ('a' in item ? [item.a] : [])));
    const found = await backend.get<Item>('entities', ids.map(activityKey)).catch(() => ids.map(() => undefined));
    const byId = new Map(ids.map((id, i) => [id, found[i]]));
    const pages = stored.pages.map((page) => ({
        items: page.items.flatMap((item) => {
            if ('v' in item) return [item.v];
            const activity = byId.get(item.a);
            return activity ? [activity] : [];
        }),
        next_cursor: page.next_cursor,
    }));
    const pageParams = pages.map((_, i) => (i === 0 ? undefined : (pages[i - 1]!.next_cursor ?? undefined)));
    return { pages, pageParams };
}

/** Forgets activities the viewer may no longer see. */
export function forgetActivities(ids: string[]): Promise<void> {
    for (const id of ids) written.delete(id);
    return write(() => backend.remove('entities', ids.map(activityKey)));
}

/** Keeps a page as una-rs resolved it, for when it can't be reached. */
export function savePage<T>(path: string, page: T): Promise<void> {
    return write(async () => {
        await backend.put('entities', [[pageKey(path), page]]);
        await evict('entities', 'page:', MAX_PAGES_KEPT);
    });
}

export async function loadPage<T>(path: string): Promise<T | undefined> {
    const [page] = await backend.get<T>('entities', [pageKey(path)]).catch(() => [undefined]);
    return page;
}

/** Writes waiting to be sent, by idempotency key. */
export async function pendingRows<T>(): Promise<[string, T][]> {
    const rows = await backend.all<T>('pending').catch(() => []);
    return rows.sort((a, b) => a[1].at - b[1].at).map(([key, row]) => [key, row.value]);
}

export function putPending<T>(key: string, value: T): Promise<void> {
    return write(() => backend.put('pending', [[key, value]]));
}

export function removePending(keys: string[]): Promise<void> {
    return write(() => backend.remove('pending', keys));
}

/** Once a session, a while after it opens: drops activities no list shows. */
function collectSoon() {
    if (collected) return;
    collected = true;
    setTimeout(() => {
        void write(async () => {
            const lists = await backend.all<StoredList>('lists');
            const shown = new Set(
                lists.flatMap(([, row]) => row.value.pages.flatMap((page) => page.items.flatMap((item) => ('a' in item ? [activityKey(item.a)] : [])))),
            );
            const stale = (await backend.all('entities'))
                .map(([key]) => key)
                .filter((key) => key.startsWith('activity:') && !shown.has(key));
            await backend.remove('entities', stale);
        });
    }, 15_000);
}
