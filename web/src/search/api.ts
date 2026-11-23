/**
 * The routes the search page asks, in one place. It only reads: a row's
 * actions write through rows/actions.tsx.
 */
import { get, type Schemas } from '../app/api';
import type { Group } from '../groups/model';
import { contentPath, groupsPath, peoplePath, type ContentTab, type Hit } from './model';

type Page<T> = { items: T[]; next_cursor: string | null };

export const people = (q: string, cursor: string | null, limit?: number) => get<Page<Schemas['ProfileRow']>>(peoplePath(q, cursor, limit));
export const groups = (q: string, cursor: string | null, limit?: number) => get<Page<Group>>(groupsPath(q, cursor, limit));
export const content = (q: string, tab: ContentTab | null, cursor: string | null, limit?: number) => get<Page<Hit>>(contentPath(q, tab, cursor, limit));

let modules: Promise<string[] | null> | null = null;
/** The site's modules (`GET /system/discovery`), asked once a tab; null when it didn't answer, asked again next time. */
export function siteModules(): Promise<string[] | null> {
    modules ??= get<Schemas['Discovery']>('/system/discovery').then(
        (d) => d.modules.map((m) => m.name),
        () => {
            modules = null;
            return null;
        },
    );
    return modules;
}
