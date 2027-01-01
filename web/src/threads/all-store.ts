/**
 * The threads of all the viewer's groups as this page holds them
 * (docs/web-member-threads.md, "Every group's threads"): one list for each
 * filter asked for, shown at once when it is chosen again and read again
 * behind.
 *
 * The change stream sends the first page of the whole list when it changes
 * (live.ts). It has no filters, so a filtered list on show, or one searched
 * for words, is read again whenever that page or the number unread changes.
 * A searched one is shown once it is read, in the place of the list before
 * it, and isn't kept: each word typed asks for another.
 */
import { onFrame, type Frame } from '../app/realtime';
import * as api from './api';
import { held, inTurn } from './held';
import { followThreads } from './live';
import { further, renewed, type Query, type Summary, type SummaryPage } from './model';

export type AllState = { kind: 'loading' } | { kind: 'failed'; error: unknown } | { kind: 'ready'; items: readonly Summary[]; next: string | null };
export type MoreState = { kind: 'idle' } | { kind: 'loading' } | { kind: 'failed'; error: unknown };

function createRows(query: Query) {
    const state = held<AllState>({ kind: 'loading' });
    const more = held<MoreState>({ kind: 'idle' });
    /** Threads opened from Unread since it was chosen: read, they stay in it until it is chosen again. */
    let opened = new Set<string>();
    /** How many pages the stream sent: one read before the last of them is older than it. */
    let sent = 0;

    const take = (page: SummaryPage): void => {
        const now = state.now();
        state.set({ kind: 'ready', ...renewed(now.kind === 'ready' ? now : { items: [], next: null }, page, opened) });
    };
    const refresh = inTurn(async () => {
        const before = sent;
        try {
            const page = await api.all(query, null);
            if (before === sent) take(page);
        } catch (error) {
            // What is shown stays; only a list that never came says why.
            if (state.now().kind !== 'ready') state.set({ kind: 'failed', error });
        }
    });
    return {
        query,
        whole: query.filter === 'all' && query.group === null && !query.words,
        state: state.get,
        more: more.get,
        refresh,
        /** Chosen: read again, without what was only kept while it was open. */
        choose: (): Promise<void> => {
            opened = new Set();
            return refresh();
        },
        sent: (page: SummaryPage): void => {
            sent++;
            take(page);
        },
        /** The next page; answers the first thread it added, for focus. */
        readMore: async (): Promise<string | null> => {
            const was = state.now();
            if (was.kind !== 'ready' || was.next === null || more.now().kind === 'loading') return null;
            more.set({ kind: 'loading' });
            try {
                const page = await api.all(query, was.next);
                more.set({ kind: 'idle' });
                const now = state.now();
                // Read again meanwhile, with another end: this page may not be the one after it.
                if (now.kind !== 'ready' || now.next !== was.next) return null;
                const all = further(now, page);
                state.set({ kind: 'ready', ...all });
                return all.items[now.items.length]?.id ?? null;
            } catch (error) {
                more.set({ kind: 'failed', error });
                return null;
            }
        },
        read: (thread: string): void => {
            if (query.filter === 'unread') opened.add(thread);
            const now = state.now();
            if (now.kind === 'ready') state.set({ ...now, items: now.items.map((t) => (t.id === thread ? { ...t, unread: false } : t)) });
        },
    };
}

export type ThreadRows = ReturnType<typeof createRows>;

/** The lists of `profile`'s threads; `close` stops hearing of them. */
export function createAll(profile: string) {
    const lists = new Map<string, ThreadRows>();
    const chosen = held<ThreadRows | null>(null);
    /** The list to show: `chosen`, unless that is a searched one still on its way. */
    let wanted: ThreadRows | null = null;
    const listOf = (query: Query): ThreadRows => {
        if (query.words) return createRows(query);
        const key = `${query.filter} ${query.group ?? ''}`;
        const have = lists.get(key);
        if (have) return have;
        const made = createRows(query);
        lists.set(key, made);
        return made;
    };
    const stopThreads = followThreads(profile, (page) => listOf({ filter: 'all', group: null, words: '' }).sent(page));
    let unread: number | undefined;
    const stopFrames = onFrame((frame: Frame) => {
        if (frame.type !== 'sync' || !frame.data) return;
        const count = frame.data.badges?.threads ?? unread;
        const moved = count !== unread || frame.data.changes?.some((c) => c.type === 'threads') || frame.data.reset;
        unread = count;
        const list = chosen.now();
        if (moved && list && !list.whole) void list.refresh();
    });
    return {
        list: chosen.get,
        choose: (query: Query): void => {
            const list = (wanted = listOf(query));
            const read = list.choose();
            if (!query.words || !chosen.now()) chosen.set(list);
            else void read.then(() => wanted === list && chosen.set(list));
        },
        /** A thread was read here: shown so at once, before the stream says it. */
        read: (thread: string): void => {
            for (const list of new Set([...lists.values(), chosen.now()])) list?.read(thread);
        },
        refresh: (): void => void wanted?.choose(),
        close: (): void => {
            stopThreads();
            stopFrames();
        },
    };
}
