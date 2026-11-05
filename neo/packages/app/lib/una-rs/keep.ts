/**
 * Keeps the app's lists and the stream's cursor in the device's store, a
 * moment after they change. Lists are written before the cursor, so the
 * stored cursor never runs ahead of the stored lists: after a restart the
 * stream sends whatever the lists miss.
 */
import type { InfiniteData, Query, QueryClient } from '@tanstack/react-query';
import type { Page } from './client';
import { currentCursor } from './live';
import * as store from './store';

const LIST = ['una-rs', 'list'] as const;
const DELAY_MS = 1000;

const dirty = new Set<string>();
let timer: ReturnType<typeof setTimeout> | null = null;
let cursorDirty = false;

export function isStoredList(query: Query): boolean {
    return query.queryKey[0] === LIST[0] && query.queryKey[1] === LIST[1] && typeof query.queryKey[2] === 'string';
}

function later(qc: QueryClient) {
    if (timer) return;
    timer = setTimeout(() => {
        timer = null;
        void flush(qc);
    }, DELAY_MS);
}

/** A list loaded or changed. */
export function listChanged(qc: QueryClient, query: Query) {
    if (!query.state.data) return;
    dirty.add(query.queryKey[2] as string);
    later(qc);
}

/** The stream moved its cursor. */
export function cursorChanged(qc: QueryClient) {
    cursorDirty = true;
    later(qc);
}

/** Writes what changed now (the app going to the background). */
export async function flush(qc: QueryClient) {
    if (timer) clearTimeout(timer);
    timer = null;
    const endpoints = [...dirty];
    dirty.clear();
    const lists = endpoints.flatMap((endpoint) => {
        const data = qc.getQueryData<InfiniteData<Page<any>>>([...LIST, endpoint]);
        return data?.pages?.length ? [{ endpoint, data }] : [];
    });
    if (lists.length) await store.saveLists(lists);
    const cursor = currentCursor();
    if ((cursorDirty || lists.length) && cursor) await store.setMeta('cursor', cursor);
    cursorDirty = false;
}

/** Forgets what's waiting to be written (sign-out). */
export function forgetDirty() {
    dirty.clear();
    cursorDirty = false;
    if (timer) clearTimeout(timer);
    timer = null;
}

/** Puts stored lists into the app's cache where it has none, so they show without the network. */
export async function seedLists(qc: QueryClient, endpoints: string[]) {
    await Promise.all(
        endpoints.map(async (endpoint) => {
            if (qc.getQueryData([...LIST, endpoint])) return;
            const stored = await store.loadList(endpoint);
            // Seeded as old, so the list refetches once una-rs answers again.
            if (stored && !qc.getQueryData([...LIST, endpoint])) qc.setQueryData([...LIST, endpoint], stored, { updatedAt: 1 });
        }),
    );
}
