/**
 * The web store's tables, in IndexedDB. The browser keeps it per origin and
 * clears it with the site's data. On the web server there is no store.
 */
import type { Backend, Row, Table } from './backend.types';

const NAME = 'una-rs';
const VERSION = 1;
const TABLES: Table[] = ['entities', 'lists', 'pending', 'meta'];

let opened: Promise<IDBDatabase | null> | null = null;

function open(): Promise<IDBDatabase | null> {
    opened ??= new Promise((resolve) => {
        if (typeof indexedDB === 'undefined') return resolve(null);
        let request: IDBOpenDBRequest;
        try {
            request = indexedDB.open(NAME, VERSION);
        } catch {
            return resolve(null);
        }
        request.onupgradeneeded = () => {
            for (const table of TABLES) {
                if (!request.result.objectStoreNames.contains(table)) request.result.createObjectStore(table);
            }
        };
        request.onsuccess = () => resolve(request.result);
        // Private windows and blocked storage: no store, the app works from the network.
        request.onerror = () => resolve(null);
        request.onblocked = () => resolve(null);
    });
    return opened;
}

function done(tx: IDBTransaction): Promise<void> {
    return new Promise((resolve, reject) => {
        tx.oncomplete = () => resolve();
        tx.onerror = () => reject(tx.error);
        tx.onabort = () => reject(tx.error);
    });
}

function result<T>(request: IDBRequest<T>): Promise<T> {
    return new Promise((resolve, reject) => {
        request.onsuccess = () => resolve(request.result);
        request.onerror = () => reject(request.error);
    });
}

export const backend: Backend = {
    async available() {
        return (await open()) !== null;
    },

    async get<T>(table: Table, keys: string[]) {
        const db = await open();
        if (!db || !keys.length) return keys.map(() => undefined);
        const store = db.transaction(table, 'readonly').objectStore(table);
        const rows = await Promise.all(keys.map((key) => result(store.get(key) as IDBRequest<Row<T> | undefined>)));
        return rows.map((row) => row?.value);
    },

    async put<T>(table: Table, rows: [string, T][]) {
        const db = await open();
        if (!db || !rows.length) return;
        const tx = db.transaction(table, 'readwrite');
        const store = tx.objectStore(table);
        const at = Date.now();
        for (const [key, value] of rows) store.put({ value, at } satisfies Row<T>, key);
        await done(tx);
    },

    async remove(table: Table, keys: string[]) {
        const db = await open();
        if (!db || !keys.length) return;
        const tx = db.transaction(table, 'readwrite');
        const store = tx.objectStore(table);
        for (const key of keys) store.delete(key);
        await done(tx);
    },

    async all<T>(table: Table) {
        const db = await open();
        if (!db) return [];
        const store = db.transaction(table, 'readonly').objectStore(table);
        const [keys, rows] = await Promise.all([
            result(store.getAllKeys()),
            result(store.getAll() as IDBRequest<Row<T>[]>),
        ]);
        return keys.map((key, i) => [String(key), rows[i]!] as [string, Row<T>]);
    },

    async clear() {
        const db = await open();
        if (!db) return;
        const tx = db.transaction(TABLES, 'readwrite');
        for (const table of TABLES) tx.objectStore(table).clear();
        await done(tx);
    },
};
