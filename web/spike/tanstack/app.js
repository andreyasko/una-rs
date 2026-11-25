// The same flow as the Rust core's (web/spike/sync/worker.js) on TanStack DB 1.0 (docs/stage5-spike.md): held
// activities, the home list and the cursor in collections, the first page from a live query, and writes through
// @tanstack/offline-transactions' outbox (IndexedDB, Idempotency-Key, FIFO, retries). What the Rust core does in
// the stream's terms (holds, tombstones, heads, gap, reset) is written here again in JavaScript, as each native
// app would write it again. Runs on the page, where TanStack DB's live queries feed the UI. Two ways in
// (`?mode=`):
//
// - `mutations`: IndexedDB collections (`indexedDBCollectionOptions`), the server's data written as one local
//   transaction (`createTransaction` and each collection's `acceptMutations`), which persists it.
// - `sync`: collections with their own sync (`begin`, `write`, `commit`), the way a server's data is meant to
//   arrive, kept in IndexedDB by this file in one transaction a batch, and read back at boot.
//
// Not part of the app.
import { createCollection, createIndexedDB, createLiveQueryCollection, createTransaction, eq, indexedDBCollectionOptions, localOnlyCollectionOptions } from '@tanstack/db';
import { startOfflineExecutor } from '@tanstack/offline-transactions';

const now = () => performance.now();
const MODE = new URLSearchParams(globalThis.location?.search ?? '').get('mode') ?? 'mutations';
const NAMES = ['activities', 'home', 'meta'];
let activities, home, meta, reactions, offline;
let idb;
const syncs = {};

const done = (req) => new Promise((resolve, reject) => ((req.onsuccess = () => resolve(req.result)), (req.onerror = () => reject(req.error))));
function openIdb() {
    const req = indexedDB.open('spike-sync', 1);
    req.onupgradeneeded = () => {
        req.result.createObjectStore('activities', { keyPath: 'id' });
        req.result.createObjectStore('home', { keyPath: 'id' });
        req.result.createObjectStore('meta', { keyPath: 'key' });
    };
    return done(req);
}

/** A collection fed by its own sync: at start, the rows IndexedDB keeps. */
function synced(name, getKey) {
    return createCollection({
        id: name,
        getKey,
        sync: {
            sync: (params) => {
                syncs[name] = params;
                const store = idb.transaction(name).objectStore(name);
                done(store.getAll()).then((rows) => {
                    params.begin();
                    for (const value of rows) params.write({ type: 'insert', value });
                    params.commit();
                    params.markReady();
                });
            },
        },
    });
}

export async function boot() {
    const t0 = now();
    if (MODE === 'sync') {
        idb = await openIdb();
        activities = synced('activities', (r) => r.id);
        home = synced('home', (r) => r.id);
        meta = synced('meta', (r) => r.key);
    } else {
        const db = await createIndexedDB({ name: 'spike', version: 1, stores: NAMES });
        activities = createCollection(indexedDBCollectionOptions({ id: 'activities', db, name: 'activities', getKey: (r) => r.id }));
        home = createCollection(indexedDBCollectionOptions({ id: 'home', db, name: 'home', getKey: (r) => r.id }));
        meta = createCollection(indexedDBCollectionOptions({ id: 'meta', db, name: 'meta', getKey: (r) => r.key }));
    }
    reactions = createCollection(localOnlyCollectionOptions({ id: 'reactions', getKey: (r) => r.id }));
    const t1 = now();
    // Either way every row is read into memory before a collection is ready.
    await Promise.all([activities.preload(), home.preload(), meta.preload()]);
    offline = startOfflineExecutor({
        collections: { reactions },
        // Stands in for fetch: una-rs answering 201 at once.
        mutationFns: { send: async () => {} },
    });
    await offline.waitForInit();
    return { import_ms: 0, init_ms: t1 - t0, open_ms: now() - t1, memory: 0 };
}

const keyOf = (row) => row.id ?? row.key;

/**
 * One batch of the server's data over the three collections: `fn` gets `put(collection, row)`, `del(collection,
 * key)` and `clear(collection)`, and the batch lands in memory and IndexedDB together.
 */
async function batch(fn) {
    if (MODE === 'sync') {
        const ops = new Map([activities, home, meta].map((c) => [c, []]));
        // Whether a key is there as the batch goes: a write is an insert or an update by that.
        const there = new Map([activities, home, meta].map((c) => [c, new Map()]));
        const has = (c, k) => (there.get(c).has(k) ? there.get(c).get(k) : c.has(k));
        fn({
            put: (c, row) => (ops.get(c).push({ type: has(c, keyOf(row)) ? 'update' : 'insert', value: row }), there.get(c).set(keyOf(row), true)),
            del: (c, key) => has(c, key) && (ops.get(c).push({ type: 'delete', key }), there.get(c).set(key, false)),
            clear: (c) => [...c.keys()].forEach((key) => has(c, key) && (ops.get(c).push({ type: 'delete', key }), there.get(c).set(key, false))),
        });
        const tx = idb.transaction(NAMES, 'readwrite');
        for (const c of [activities, home, meta]) {
            const list = ops.get(c);
            if (!list.length) continue;
            const p = syncs[c.id];
            p.begin();
            for (const op of list) p.write(op);
            p.commit();
            const store = tx.objectStore(c.id);
            for (const op of list) op.type === 'delete' ? store.delete(op.key) : store.put(op.value);
        }
        await new Promise((resolve, reject) => ((tx.oncomplete = resolve), (tx.onerror = () => reject(tx.error))));
        return;
    }
    const tx = createTransaction({
        autoCommit: false,
        mutationFn: async ({ transaction }) => {
            await activities.utils.acceptMutations(transaction);
            await home.utils.acceptMutations(transaction);
            await meta.utils.acceptMutations(transaction);
        },
    });
    tx.mutate(() =>
        fn({
            put: (c, row) => (c.has(keyOf(row)) ? c.update(keyOf(row), (d) => Object.assign(d, row)) : c.insert(row)),
            del: (c, key) => c.has(key) && c.delete(key),
            clear: (c) => c.size && c.delete([...c.keys()]),
        }),
    );
    await tx.commit();
}

async function keep(page) {
    await batch(({ put, clear }) => {
        clear(home);
        page.forEach((e, i) => {
            put(activities, { id: e.id, type: e.type, version: e.version, data: e.data });
            put(home, { id: e.id, pos: i });
        });
    });
    return page.length;
}

function request() {
    const holds = [];
    for (const a of activities.values()) if (holds.length < 2000) holds.push({ type: a.type, id: a.id, version: a.version });
    let head = null;
    let top = Infinity;
    for (const h of home.values()) if (h.pos < top) (top = h.pos), (head = h.id);
    return JSON.stringify({ cursor: meta.get('cursor')?.value ?? null, holds, heads: head ? { home: head } : {} });
}

async function apply(text) {
    const answer = JSON.parse(text);
    const applied = { changed: 0, gone: 0, added: 0 };
    await batch(({ put, del, clear }) => {
        if (answer.reset) clear(home);
        for (const c of answer.changes ?? []) {
            if (c.gone) {
                del(activities, c.id);
                del(home, c.id);
                applied.gone++;
            } else if (activities.has(c.id) && activities.get(c.id).version !== c.version) {
                put(activities, { id: c.id, type: c.type, version: c.version, data: c.data });
                applied.changed++;
            }
        }
        const list = answer.lists?.home;
        if (list) {
            let top = Infinity;
            if (list.gap) clear(home);
            else for (const h of home.values()) top = Math.min(top, h.pos);
            if (top === Infinity) top = 0;
            [...list.entries].reverse().forEach((e) => {
                put(activities, { id: e.id, type: e.type, version: e.version, data: e.data });
                put(home, { id: e.id, pos: --top });
                applied.added++;
            });
        }
        if (answer.cursor) put(meta, { key: 'cursor', value: answer.cursor });
    });
    return applied;
}

async function firstPage(limit = 50) {
    const q = createLiveQueryCollection({
        query: (q) =>
            q
                .from({ h: home })
                .join({ a: activities }, ({ h, a }) => eq(h.id, a.id), 'inner')
                .orderBy(({ h }) => h.pos, 'asc')
                .limit(limit)
                .select(({ a }) => ({ id: a.id, version: a.version, data: a.data })),
    });
    await q.preload();
    const rows = q.toArray;
    await q.cleanup();
    return rows;
}

async function outbox() {
    const settled = [];
    for (let i = 0; i < 100; i++) {
        const tx = offline.createOfflineTransaction({ mutationFnName: 'send', autoCommit: false });
        tx.mutate(() => reactions.insert({ id: `${i}-${Math.random()}`, item: String(i), reaction: 'like' }));
        settled.push(tx.commit());
    }
    await Promise.all(settled);
    return settled.length;
}

export async function scenario() {
    const out = {};
    const page = JSON.parse(await (await fetch('../data/page.json')).text());
    let t = now();
    out.keep = await keep(page);
    out.keep_ms = now() - t;
    t = now();
    const req = request();
    out.request_ms = now() - t;
    out.request_bytes = req.length;
    out.holds = JSON.parse(req).holds.length;
    const text = await (await fetch('../data/answer.json')).text();
    out.answer_bytes = text.length;
    t = now();
    out.applied = await apply(text);
    out.apply_ms = now() - t;
    t = now();
    out.list_bytes = JSON.stringify(await firstPage()).length;
    out.list_ms = now() - t;
    t = now();
    out.outbox_sent = await outbox();
    out.outbox_ms = now() - t;
    out.memory = 0;
    return out;
}

export { firstPage };
export const count = () => home.size;
