/**
 * What the lists keep outside their components (docs/list-navigation.md): the pages read after a list's first, by
 * history entry and endpoint, so Back shows the same rows; the rows changed since they were read, by a row's menu, a
 * vote or a comment anywhere in the tab; and the items deleted. A change is laid over every copy of a list read before
 * it, a page held for Back too, and a copy read after it is newer and shows as it came.
 *
 * All of it is one viewer's: the member store forgets it with what else it holds when the viewer changes
 * (member/store.ts, `forget`), which is why this file imports nothing heavier than the bus.
 */
import { createSignal } from 'solid-js';
import { onItems } from '../social/bus';

export type Paged<T> = { items: T[]; next_cursor?: string | null };
type Row = { id: string; stats?: unknown; viewer?: unknown };

/** What changed of one item, each part with its place among all the changes (`turn`). */
type Changed = {
    /** The row as una-rs read it again after a write. */
    row?: { at: number; row: Row };
    vote?: { at: number; score: number | null; vote: 1 | -1 | null };
    comments?: { at: number; count: number };
};

const pages = new Map<string, Paged<unknown>[]>();
const changed = new Map<string, Changed>();
const deleted = new Set<string>();
/** The changes so far; an answer remembers how many there were when it came. */
let turn = 0;
let seen = new WeakMap<object, number>();
/** Bumped by every change, so the lists that are open draw it. */
const [news, setNews] = createSignal(0);
/** How often the lists were forgotten: an answer asked for before that is another viewer's. */
let era = 0;
export const listsEra = (): number => era;

/** The pages kept for a list, in the order they were read. */
export const keptPages = <T>(key: string): Paged<T>[] => (pages.get(key) as Paged<T>[] | undefined) ?? [];
export function keepPages<T>(key: string, all: Paged<T>[]): void {
    pages.set(key, all);
}
export const dropPages = (key: string): void => void pages.delete(key);

/** Forgets every kept page, changed row and deleted item: another profile, another viewer. */
export function forgetLists(): void {
    pages.clear();
    changed.clear();
    deleted.clear();
    seen = new WeakMap();
    era++;
    setNews(++turn);
}

/** Remembers when `answer` was read, the first time it is asked: `like` when it is a part of an answer read before. */
export function readAt(answer: object, like?: object): number {
    const known = seen.get(answer);
    if (known !== undefined) return known;
    const at = like ? readAt(like) : turn;
    seen.set(answer, at);
    return at;
}

/** The row of an item as una-rs answered it after a write: it says everything the changes before it did. */
export function changeRow(row: Row): void {
    changed.set(row.id, { row: { at: ++turn, row } });
    setNews(turn);
}

// Heard for the tab's life, whatever is open: the item's own page writes while its list waits behind Back.
onItems((event) => {
    if (event.type === 'deleted') {
        deleted.add(event.item);
        turn++;
    } else if (event.type === 'voted') {
        changed.set(event.item, { ...changed.get(event.item), vote: { at: ++turn, score: event.score, vote: event.vote } });
    } else if (event.type === 'counted') {
        changed.set(event.item, { ...changed.get(event.item), comments: { at: ++turn, count: event.comments } });
    } else return;
    setNews(turn);
});

/**
 * The rows of `answer` as they stand now: what changed since it was read laid over them, the deleted left out. Read in
 * a memo, it is read again when anything changes.
 */
export function rowsNow<T extends { id: string }>(answer: Paged<T>): T[] {
    news();
    const at = readAt(answer);
    return answer.items.flatMap((row) => {
        if (deleted.has(row.id)) return [];
        const change = changed.get(row.id);
        return [change ? (laid(row, change, at) as T) : row];
    });
}

function laid(own: Row, change: Changed, read: number): Row {
    let row = change.row && change.row.at > read ? change.row.row : own;
    const { vote, comments } = change;
    if (vote && vote.at > read) {
        const stats = row.stats as { score?: number | null } | null | undefined;
        if (stats && 'score' in stats) row = { ...row, stats: { ...stats, score: vote.score ?? stats.score } };
        if (row.viewer) row = { ...row, viewer: { ...row.viewer, vote: vote.vote } };
    }
    if (comments && comments.at > read) {
        // A discussion's replies are its comments, all of them (`content_stats.comments`, as the other kinds' are).
        const stats = row.stats as Record<string, unknown> | null | undefined;
        const name = stats && ('replies' in stats ? 'replies' : 'comments' in stats ? 'comments' : null);
        if (name) row = { ...row, stats: { ...stats, [name]: comments.count } };
    }
    return row;
}
