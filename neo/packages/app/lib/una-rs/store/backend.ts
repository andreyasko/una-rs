/**
 * The native store's tables, in SQLite (`expo-sqlite`), in the app's
 * sandbox. The web uses IndexedDB (`backend.web.ts`); both keep the same
 * four tables of keyed JSON rows:
 *
 * - `entities`: activities by `activity:<id>`, pages by `page:<path>`.
 * - `lists`: each list's pages by endpoint, activities as references.
 * - `pending`: writes waiting to be sent.
 * - `meta`: the owner, the stream cursor, the viewer, menus, catalogs.
 */
import * as SQLite from 'expo-sqlite';

import type { Backend, Row, Table } from './backend.types';

export type { Backend, Row, Table };

const TABLES: Table[] = ['entities', 'lists', 'pending', 'meta'];

let opened: Promise<SQLite.SQLiteDatabase | null> | null = null;

function open(): Promise<SQLite.SQLiteDatabase | null> {
    opened ??= (async () => {
        try {
            const db = await SQLite.openDatabaseAsync('una-rs.db');
            await db.execAsync(
                'PRAGMA journal_mode = WAL;' +
                    TABLES.map((t) => `CREATE TABLE IF NOT EXISTS ${t} (key TEXT PRIMARY KEY NOT NULL, value TEXT NOT NULL, at INTEGER NOT NULL);`).join(''),
            );
            return db;
        } catch {
            // A build without the native module: the app works from the network.
            return null;
        }
    })();
    return opened;
}

/** SQLite takes at most 999 bound values a statement. */
const CHUNK = 500;

function chunks<T>(items: T[]): T[][] {
    const out: T[][] = [];
    for (let i = 0; i < items.length; i += CHUNK) out.push(items.slice(i, i + CHUNK));
    return out;
}

const marks = (n: number) => Array(n).fill('?').join(',');

export const backend: Backend = {
    async available() {
        return (await open()) !== null;
    },

    async get<T>(table: Table, keys: string[]) {
        const db = await open();
        if (!db || !keys.length) return keys.map(() => undefined);
        const found = new Map<string, T>();
        for (const part of chunks(keys)) {
            const rows = await db.getAllAsync<{ key: string; value: string }>(
                `SELECT key, value FROM ${table} WHERE key IN (${marks(part.length)})`,
                part,
            );
            for (const row of rows) found.set(row.key, JSON.parse(row.value) as T);
        }
        return keys.map((key) => found.get(key));
    },

    async put<T>(table: Table, rows: [string, T][]) {
        const db = await open();
        if (!db || !rows.length) return;
        const at = Date.now();
        await db.withTransactionAsync(async () => {
            for (const part of chunks(rows)) {
                await db.runAsync(
                    `INSERT OR REPLACE INTO ${table} (key, value, at) VALUES ${part.map(() => '(?,?,?)').join(',')}`,
                    part.flatMap(([key, value]) => [key, JSON.stringify(value), at]),
                );
            }
        });
    },

    async remove(table: Table, keys: string[]) {
        const db = await open();
        if (!db || !keys.length) return;
        for (const part of chunks(keys)) {
            await db.runAsync(`DELETE FROM ${table} WHERE key IN (${marks(part.length)})`, part);
        }
    },

    async all<T>(table: Table) {
        const db = await open();
        if (!db) return [];
        const rows = await db.getAllAsync<{ key: string; value: string; at: number }>(`SELECT key, value, at FROM ${table}`);
        return rows.map((row) => [row.key, { value: JSON.parse(row.value) as T, at: row.at }] as [string, Row<T>]);
    },

    async clear() {
        const db = await open();
        if (!db) return;
        await db.execAsync(TABLES.map((t) => `DELETE FROM ${t};`).join(''));
    },
};
