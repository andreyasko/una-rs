/** The store's tables, shared by the native (`backend.ts`) and web (`backend.web.ts`) backends. */
export type Table = 'entities' | 'lists' | 'pending' | 'meta';
export type Row<T> = { value: T; at: number };

export interface Backend {
    /** Whether there is a store at all (not on the web server or in a blocked browser). */
    available(): Promise<boolean>;
    get<T>(table: Table, keys: string[]): Promise<(T | undefined)[]>;
    put<T>(table: Table, rows: [string, T][]): Promise<void>;
    remove(table: Table, keys: string[]): Promise<void>;
    all<T>(table: Table): Promise<[string, Row<T>][]>;
    clear(): Promise<void>;
}
