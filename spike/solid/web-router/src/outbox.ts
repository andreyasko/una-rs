/**
 * Writes made offline wait here, in IndexedDB, with the Idempotency-Key they
 * were given when made, and are sent in order when the connection returns.
 * A reload or a closed tab loses nothing; a retry after a lost answer is
 * answered from una-rs's idempotency record instead of applied twice.
 */
import { createSignal } from 'solid-js';
import { send } from './api';

export type Write = { seq?: number; key: string; method: string; path: string; body?: unknown; target: string; made: number };

const DB = 'una-outbox';
const [pending, setPending] = createSignal<Write[]>([]);
export { pending };
export const [online, setOnline] = createSignal(navigator.onLine);

function open(): Promise<IDBDatabase> {
    return new Promise((resolve, reject) => {
        const req = indexedDB.open(DB, 1);
        req.onupgradeneeded = () => req.result.createObjectStore('writes', { keyPath: 'seq', autoIncrement: true });
        req.onsuccess = () => resolve(req.result);
        req.onerror = () => reject(req.error);
    });
}

async function tx<T>(mode: IDBTransactionMode, run: (s: IDBObjectStore) => IDBRequest<T>): Promise<T> {
    const db = await open();
    return new Promise((resolve, reject) => {
        const r = run(db.transaction('writes', mode).objectStore('writes'));
        r.onsuccess = () => resolve(r.result);
        r.onerror = () => reject(r.error);
    });
}

async function reload() {
    setPending(await tx('readonly', (s) => s.getAll() as IDBRequest<Write[]>));
}

/** Queues a write; a later write to the same target replaces an unsent one. */
export async function enqueue(w: Omit<Write, 'made' | 'key'>) {
    for (const old of pending().filter((p) => p.target === w.target)) await tx('readwrite', (s) => s.delete(old.seq!));
    await tx('readwrite', (s) => s.add({ ...w, key: crypto.randomUUID(), made: Date.now() }));
    await reload();
    void reload().then(flush);
}

let flushing = false;
export async function flush() {
    if (flushing || !navigator.onLine) return;
    flushing = true;
    try {
        await reload();
        for (const w of pending()) {
            let res: Response;
            try {
                res = await send(w.method, w.path, w.body, w.key);
            } catch {
                break; // still offline: keep it, keep the order
            }
            // 5xx and 429 are retried later with the same key; any other answer is final.
            if (res.status >= 500 || res.status === 429) break;
            if (!res.ok) console.warn('outbox: dropped', w.method, w.path, res.status);
            await tx('readwrite', (s) => s.delete(w.seq!));
        }
    } finally {
        flushing = false;
        await reload();
    }
}

addEventListener('online', () => { setOnline(true); void flush(); });
addEventListener('offline', () => setOnline(false));
void reload().then(flush);
