// The same flow as the Rust core's (web/spike/sync/worker.js) on TanStack DB 1.0 (docs/stage5-spike.md): held
// activities, the home list and the cursor in IndexedDB collections, the first page from a live query, and writes
// through @tanstack/offline-transactions' outbox (IndexedDB, Idempotency-Key, FIFO, retries). What the Rust core
// does in the stream's terms (holds, tombstones, heads, gap, reset) is written here again in TypeScript, as each
// native app would write it again. Runs on the page, where TanStack DB's live queries feed the UI. Not part of
// the app.
import { createCollection, createIndexedDB, createLiveQueryCollection, createTransaction, eq, indexedDBCollectionOptions, localOnlyCollectionOptions } from '@tanstack/db';
import { startOfflineExecutor } from '@tanstack/offline-transactions';

const now = () => performance.now();
let activities, home, meta, reactions, offline;

export async function boot() {
    const t0 = now();
    const db = await createIndexedDB({ name: 'spike', version: 1, stores: ['activities', 'home', 'meta'] });
    activities = createCollection(indexedDBCollectionOptions({ id: 'activities', db, name: 'activities', getKey: (r) => r.id }));
    home = createCollection(indexedDBCollectionOptions({ id: 'home', db, name: 'home', getKey: (r) => r.id }));
    meta = createCollection(indexedDBCollectionOptions({ id: 'meta', db, name: 'meta', getKey: (r) => r.key }));
    reactions = createCollection(localOnlyCollectionOptions({ id: 'reactions', getKey: (r) => r.id }));
    const t1 = now();
    // An IndexedDB collection reads all its rows into memory before it is ready.
    await Promise.all([activities.preload(), home.preload(), meta.preload()]);
    const t2 = now();
    offline = startOfflineExecutor({
        collections: { reactions },
        // Stands in for fetch: una-rs answering 201 at once.
        mutationFns: { send: async () => {} },
    });
    await offline.waitForInit();
    return { import_ms: 0, init_ms: t1 - t0, open_ms: now() - t1, load_ms: t2 - t1, memory: 0 };
}

/** One local transaction over the three collections, persisted to IndexedDB together. */
async function atomically(fn) {
    const tx = createTransaction({
        autoCommit: false,
        mutationFn: async ({ transaction }) => {
            await activities.utils.acceptMutations(transaction);
            await home.utils.acceptMutations(transaction);
            await meta.utils.acceptMutations(transaction);
        },
    });
    tx.mutate(fn);
    await tx.commit();
}

const put = (c, row) => (c.has(row.id ?? row.key) ? c.update(row.id ?? row.key, (d) => Object.assign(d, row)) : c.insert(row));

async function keep(page) {
    await atomically(() => {
        if (home.size) home.delete([...home.keys()]);
        page.forEach((e, i) => {
            put(activities, { id: e.id, type: e.type, version: e.version, data: e.data });
            home.insert({ id: e.id, pos: i });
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
    await atomically(() => {
        if (answer.reset && home.size) home.delete([...home.keys()]);
        for (const c of answer.changes ?? []) {
            if (c.gone) {
                if (activities.has(c.id)) activities.delete(c.id);
                if (home.has(c.id)) home.delete(c.id);
                applied.gone++;
            } else if (activities.has(c.id) && activities.get(c.id).version !== c.version) {
                activities.update(c.id, (d) => {
                    d.version = c.version;
                    d.data = c.data;
                });
                applied.changed++;
            }
        }
        const list = answer.lists?.home;
        if (list) {
            if (list.gap && home.size) home.delete([...home.keys()]);
            let top = Infinity;
            for (const h of home.values()) top = Math.min(top, h.pos);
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
        tx.mutate(() => reactions.insert({ id: `${i}-${Math.random()}`, item: String(i % 20), reaction: 'like' }));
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
