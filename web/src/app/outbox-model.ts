/**
 * The outbox's entries as pages draw them, from what the sync worker says of its writes (app/outbox.ts): pure, so
 * scripts/test-sync.mjs runs it in Node.
 */
import type { OutWrite, Waiting } from '../sync/protocol';
import type { queueable as Rules, WriteKind } from '../sync/writes';

export const parse = (text: string | null | undefined): unknown => {
    if (text == null) return null;
    try {
        return JSON.parse(text);
    } catch {
        return null;
    }
};

/** How a waiting write is shown. */
export type EntryState = 'sending' | 'waiting' | 'sign_in' | 'refused' | 'unsure' | 'expired' | 'void';

export type Entry = {
    key: string;
    /** The worker's, or null for one this tab sends itself (no worker). */
    seq: number | null;
    method: string;
    path: string;
    kind: WriteKind;
    /** The item, conversation or profile it is about. */
    target: string | null;
    body: unknown;
    /** What the page that made it kept to draw it (its author, a message's files). */
    meta: unknown;
    state: EntryState;
    status: number | null;
    code: string | null;
    /** When it was made, in milliseconds. */
    at: number;
};

/** How the worker's write is shown, by its state and why writes wait. */
export function stateOf(w: Pick<OutWrite, 'state' | 'sending' | 'attempts' | 'status'>, waiting: Waiting): EntryState {
    switch (w.state) {
        case 'refused':
        case 'unsure':
        case 'expired':
        case 'void':
            return w.state;
        case 'waiting_sign_in':
            return 'sign_in';
    }
    if (w.sending) return 'sending';
    if (waiting === 'sign_in') return 'sign_in';
    if (waiting === 'offline') return 'waiting';
    // Never tried, online: about to go. Tried and not answered (or a 5xx, 429): waiting to go again.
    return w.attempts === 0 ? 'sending' : 'waiting';
}

/** The worker's writes as entries (pure: scripts/test-sync.mjs runs it). */
/** `rules` is sync/writes.ts's `queueable`, passed in so Node runs this file alone. */
export function entriesOf(writes: OutWrite[], waiting: Waiting, rules: typeof Rules): Entry[] {
    const out: Entry[] = [];
    for (const w of writes) {
        const rule = rules(w.method, w.path, w.body ?? undefined);
        if (!rule) continue;
        out.push({
            key: w.key,
            seq: w.seq,
            method: w.method,
            path: w.path,
            kind: rule.kind,
            target: rule.target,
            body: parse(w.body),
            meta: parse(w.meta),
            state: stateOf(w, waiting),
            status: w.status,
            code: w.code,
            at: w.created_at,
        });
    }
    return out;
}

/** Entries that will still be sent (or may be, when the person says so): what signing out would lose. */
export const unsent = (all: Entry[]): Entry[] => all.filter((e) => e.state !== 'refused' && e.state !== 'void');
/** Entries that are only shown, never sent again by themselves: refused, or void (what they were about is gone). */
export const settledOut = (state: EntryState): boolean => state === 'refused' || state === 'void';
