/**
 * What the Languages app works out about a language's messages without
 * asking una-rs: what a row shows, what a save changes in the count, and
 * which typed texts survive when the list is read again. No imports but
 * types, so the tests run it as it is.
 */
import type { Schema } from 'una-rs-client';

export type MessageKey = Schema<'MessageKey'>;
type Stored = Pick<Schema<'MessageOverride'>, 'message' | 'source' | 'updated_at'>;

/** The module name una-rs gives the site's own keys. */
export const CUSTOM = 'custom';

/** The text a language has for a message: the site's wording, else the one built in, else none. */
export function currentText(row: MessageKey): string {
    return row.message ?? row.builtin ?? '';
}

/** Whether the language has words of its own for the message. */
function worded(row: MessageKey): boolean {
    return row.message !== null || row.builtin !== null;
}

/**
 * How a change to one row moves the count of messages a language words.
 * Only keys of the built-in catalogs count: not the site's own, a module's
 * labels or orphans.
 */
export function countDelta(before: MessageKey, after: MessageKey | null): number {
    if (!before.editable || before.module === CUSTOM || !after) return 0;
    return Number(worded(after)) - Number(worded(before));
}

/** A row after its text was saved; without `stored` the text was the built-in one, and the site's wording is gone. */
export function savedRow(row: MessageKey, stored: Stored | null): MessageKey {
    return stored
        ? { ...row, message: stored.message, source: stored.source, updated_at: stored.updated_at, stale: false }
        : clearedRow(row);
}

/** A row after the site's wording of it was removed. */
export function clearedRow(row: MessageKey): MessageKey {
    return { ...row, message: null, source: null, updated_at: null, stale: false };
}

/** How much of the catalogs a language words, as a whole percentage that is 100 only when nothing is left. */
export function percent(translated: number, total: number): number {
    if (total <= 0 || translated >= total) return 100;
    return Math.max(0, Math.min(99, Math.floor((translated / total) * 100)));
}

/** A row changed here: what it is now, or `null` when it is gone. */
export type Change = { key: string; next: MessageKey | null };

/**
 * Rows with changes made here applied: an answer asked for before a save
 * still has the old text, and this puts the saved one back.
 */
export function replay(rows: MessageKey[], changes: Change[]): MessageKey[] {
    if (!changes.length) return rows;
    const last = new Map(changes.map((change) => [change.key, change.next]));
    return rows.flatMap((row) => {
        if (!last.has(row.key)) return [row];
        const next = last.get(row.key);
        return next ? [next] : [];
    });
}

/** `rows` with the next page after them, without the keys already there. */
export function appendPage(rows: MessageKey[], page: MessageKey[]): MessageKey[] {
    const have = new Set(rows.map((row) => row.key));
    return [...rows, ...page.filter((row) => !have.has(row.key))];
}

/** Text typed for a message and not saved, with the row it was typed in, by key. */
export type Unsaved = ReadonlyMap<string, { row: MessageKey; text: string }>;

/** `all` with what is typed for `row` now; text that is what the language already has is no draft. */
export function withDraft(all: Unsaved, row: MessageKey, text: string | null): Unsaved {
    const keep = text !== null && text !== currentText(row);
    if (!keep && !all.has(row.key)) return all;
    const next = new Map(all);
    if (keep) next.set(row.key, { row, text: text! });
    else next.delete(row.key);
    return next;
}

/**
 * The drafts once a row changed: `sent` is the text a save stored. A draft
 * that is still what was sent, or that the row now has anyway, is done;
 * text typed while the save was on its way stays a draft, of the row as it
 * is now. A row that is gone takes its draft with it.
 */
export function settleDraft(all: Unsaved, key: string, next: MessageKey | null, sent?: string): Unsaved {
    const draft = all.get(key);
    if (!draft) return all;
    const settled = new Map(all);
    if (!next || draft.text === sent || draft.text === currentText(next)) settled.delete(key);
    else settled.set(key, { row: next, text: draft.text });
    return settled;
}

/**
 * The drafts once rows were read again: each keeps its text against the
 * row as it is now, unless the row came back saying the same.
 */
export function keepDrafts(all: Unsaved, rows: MessageKey[]): Unsaved {
    if (!all.size) return all;
    let kept: Map<string, { row: MessageKey; text: string }> | null = null;
    for (const row of rows) {
        const draft = all.get(row.key);
        if (!draft || draft.row === row) continue;
        kept ??= new Map(all);
        if (draft.text === currentText(row)) kept.delete(row.key);
        else kept.set(row.key, { row, text: draft.text });
    }
    return kept ?? all;
}

/** The rows with unsaved text that the list doesn't show, in the order they were typed in. */
export function unlisted(all: Unsaved, rows: MessageKey[]): { row: MessageKey; text: string }[] {
    if (!all.size) return [];
    const listed = new Set(rows.map((row) => row.key));
    return [...all.values()].filter((draft) => !listed.has(draft.row.key));
}

/** `list` with the item at `from` moved to `to`; `null` when that is no move. */
export function moved<T>(list: readonly T[], from: number, to: number): T[] | null {
    if (from === to || from < 0 || to < 0 || from >= list.length || to >= list.length) return null;
    const order = [...list];
    const [item] = order.splice(from, 1);
    order.splice(to, 0, item as T);
    return order;
}

/** The key after `key` in `keys`, else the one before it: where to go on when its row is gone. */
export function neighbour(keys: readonly string[], key: string): string | null {
    const at = keys.indexOf(key);
    if (at < 0) return null;
    return keys[at + 1] ?? keys[at - 1] ?? null;
}
