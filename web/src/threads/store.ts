/**
 * A group's threads as this page holds them (docs/web-member-threads.md,
 * "What the page holds"): its channels, and each message once, whichever
 * column shows it. A thread's first message is a row in its channel and the
 * head of the open thread at the same time, so an edit, a reaction or one
 * more reply shows in both.
 *
 * Lists hold ids alone. One already read is shown at once when it is opened
 * again, and its newest page asked for behind it.
 *
 * Each message on show is held in the change stream (message.tsx), which says
 * what it is now when anybody edits, answers, reacts to or deletes it. What a
 * page answered that was asked for before that is older, and left out.
 */
import { onCleanup } from 'solid-js';
import { Problem } from '../app/api';
import { onChange, type Change } from '../app/realtime';
import * as api from './api';
import { held, inTurn } from './held';
import { readHere } from './live';
import { emptied, joined, latest, newest, type Channel, type InPlace, type Message, type MessagePage, type SummaryPage } from './model';

export type ListState = { kind: 'loading' } | { kind: 'failed'; error: unknown } | { kind: 'ready'; ids: readonly string[]; next: string | null };

const missing = (e: unknown): boolean => e instanceof Problem && e.status === 404;

type Reading = {
    read: (cursor: string | null) => Promise<MessagePage>;
    /** Which end pages are read from: a channel's newest threads first, a message's oldest replies first. */
    from: 'newest' | 'oldest';
};

function createList({ read, from }: Reading) {
    const state = held<ListState>({ kind: 'loading' });
    const more = held<{ kind: 'idle' } | { kind: 'loading' } | { kind: 'failed'; error: unknown }>({ kind: 'idle' });
    /** What the last page of replies was read with: read with it again, it has what came since. */
    let last: string | null = null;

    const page = async (cursor: string | null): Promise<MessagePage> => {
        const p = await read(cursor);
        if (from === 'oldest') last = cursor;
        return p;
    };
    /** Reads the list, or, once it is there, what is new in it. */
    const refresh = inTurn(async () => {
        const was = state.now();
        // Replies still to be read are read as the reader goes on to them.
        if (was.kind === 'ready' && from === 'oldest' && was.next !== null) return;
        try {
            const p = await page(was.kind === 'ready' ? last : null);
            const now = state.now();
            if (now.kind !== 'ready') return state.set({ kind: 'ready', ids: joined([], p.items.map((m) => m.id)), next: p.next_cursor });
            if (from === 'newest') state.set({ kind: 'ready', ...newest(now, p) });
            else state.set({ kind: 'ready', ids: latest(now.ids, p.items.map((m) => m.id)), next: p.next_cursor });
        } catch (error) {
            // What is shown stays; only a list that never came says why.
            if (state.now().kind !== 'ready') state.set({ kind: 'failed', error });
        }
    });
    return {
        state: state.get,
        more: more.get,
        refresh,
        readMore: async (): Promise<boolean> => {
            const was = state.now();
            if (was.kind !== 'ready' || was.next === null || more.now().kind === 'loading') return false;
            more.set({ kind: 'loading' });
            try {
                const p = await page(was.next);
                const now = state.now();
                if (now.kind === 'ready') state.set({ kind: 'ready', ids: joined(now.ids, p.items.map((m) => m.id)), next: p.next_cursor });
                more.set({ kind: 'idle' });
                return true;
            } catch (error) {
                more.set({ kind: 'failed', error });
                return false;
            }
        },
        add: (id: string): void => {
            const now = state.now();
            if (now.kind === 'ready') state.set({ ...now, ids: joined(now.ids, [id]) });
        },
        drop: (id: string): void => {
            const now = state.now();
            if (now.kind === 'ready') state.set({ ...now, ids: now.ids.filter((x) => x !== id) });
        },
        /** Whether it was read without `id`. */
        lacks: (id: string): boolean => {
            const now = state.now();
            return now.kind === 'ready' && !now.ids.includes(id);
        },
        /** Whether it was read to its end and has fewer than `n`. */
        hasFewerThan: (n: number): boolean => {
            const now = state.now();
            return now.kind === 'ready' && now.next === null && now.ids.length < n;
        },
    };
}

export type MessageList = ReturnType<typeof createList>;
export type ChannelsState = { kind: 'loading' } | { kind: 'failed'; error: unknown } | { kind: 'ready'; channels: readonly Channel[] };

/** Every channel of a group, a page at a time: a group has as many as the site lets it, a hundred or so. */
async function allChannels(group: string, archived: boolean): Promise<Channel[]> {
    const all: Channel[] = [];
    let cursor: string | null = null;
    do {
        const page: Awaited<ReturnType<typeof api.channels>> = await api.channels(group, archived, cursor);
        all.push(...page.items);
        cursor = page.next_cursor;
    } while (cursor !== null);
    return all;
}

export function createThreads(group: string) {
    const channels = held<ChannelsState>({ kind: 'loading' });
    /** Every channel answered here, archived ones too, which the list leaves out. */
    const known = held<ReadonlyMap<string, Channel>>(new Map());
    const messages = held<ReadonlyMap<string, Message>>(new Map());
    const lists = new Map<string, MessageList>();

    const keep = (came: readonly Message[]): void => {
        if (!came.length) return;
        const next = new Map(messages.now());
        for (const m of came) next.set(m.id, m);
        messages.set(next);
    };
    /** How many changes the stream sent, and which of them each message's last was. */
    let changes = 0;
    const changedAt = new Map<string, number>();
    /** Keeps the messages of an answer but those that changed since it was asked for. */
    const answered = async <T>(asked: Promise<T>, messagesOf: (answer: T) => readonly Message[]): Promise<T> => {
        const before = changes;
        const answer = await asked;
        keep(messagesOf(answer).filter((m) => (changedAt.get(m.id) ?? 0) <= before));
        return answer;
    };
    const list = (key: string, from: Reading['from'], read: Reading['read']): MessageList => {
        const have = lists.get(key);
        if (have) return have;
        const made = createList({ read: (cursor) => answered(read(cursor), (p) => p.items), from });
        lists.set(key, made);
        return made;
    };
    const threadsOf = (channel: string) => list(`channel ${channel}`, 'newest', (cursor) => api.threads(channel, cursor));
    const repliesTo = (message: string) => list(`message ${message}`, 'oldest', (cursor) => api.replies(message, cursor));
    /** The list a message is a row of. */
    const listOf = (m: Pick<Message, 'parent_id' | 'channel_id'>) => (m.parent_id === null ? threadsOf(m.channel_id) : repliesTo(m.parent_id));

    const drop = (m: Message): void => listOf(m).drop(m.id);
    /** A message as it is now. One that is gone leaves its list. */
    const read = async (id: string): Promise<InPlace | null> => {
        try {
            return await answered(api.message(id), (m) => [...m.ancestors, m]);
        } catch (e) {
            if (!missing(e)) throw e;
            const was = messages.now().get(id);
            if (was) drop(was);
            return null;
        }
    };
    /** Asks for what a write here changed elsewhere (a count, a place left empty); what is shown stays when it can't be read. */
    const readAgain = (id: string | null): void => {
        if (id !== null) void read(id).then((m) => m && catchUp(m), () => {});
    };

    /** Reads the replies on show again when `m` has more: somebody answered it. */
    const catchUp = (m: Message): void => {
        const list = lists.get(`message ${m.id}`);
        if (list?.hasFewerThan(m.replies)) void list.refresh();
    };
    const changed = (change: Change): void => {
        if (change.type !== 'thread_message') return;
        const was = messages.now().get(change.id);
        changedAt.set(change.id, ++changes);
        if (!change.data) {
            if (!was) return;
            const left = new Map(messages.now());
            left.delete(change.id);
            messages.set(left);
            return drop(was);
        }
        const now = change.data as Message;
        keep([now]);
        catchUp(now);
    };
    onCleanup(onChange(changed));

    /** Threads a channel was read again for: one too old to be on its first page isn't asked for twice. */
    const looked = new Set<string>();
    /** The viewer's first page of threads changed: one that somebody started in a channel on show is read into it. */
    const started = (page: SummaryPage): void => {
        for (const t of page.items) {
            const channel = lists.get(`channel ${t.channel.id}`);
            if (looked.has(t.id) || !channel?.lacks(t.id)) continue;
            looked.add(t.id);
            void channel.refresh();
        }
    };

    const keepChannels = (came: readonly Channel[]): void => known.set(new Map([...known.now(), ...came.map((c) => [c.id, c] as const)]));
    const loadChannels = async (): Promise<void> => {
        try {
            const all = await allChannels(group, false);
            keepChannels(all);
            channels.set({ kind: 'ready', channels: all });
        } catch (error) {
            if (channels.now().kind !== 'ready') channels.set({ kind: 'failed', error });
        }
    };
    const putChannel = (c: Channel): void => {
        keepChannels([c]);
        const now = channels.now();
        if (now.kind !== 'ready') return;
        const shown = now.channels.some((x) => x.id === c.id);
        const rest = c.archived_at !== null ? now.channels.filter((x) => x.id !== c.id) : shown ? now.channels.map((x) => (x.id === c.id ? c : x)) : [...now.channels, c];
        channels.set({ kind: 'ready', channels: rest });
    };

    return {
        channels: channels.get,
        channel: (id: string): Channel | undefined => known.get().get(id),
        /** A channel as it is now; null when it isn't there for the viewer. */
        readChannel: async (id: string): Promise<Channel | null> => {
            try {
                const c = await api.channel(id);
                putChannel(c);
                return c;
            } catch (e) {
                if (missing(e)) return null;
                throw e;
            }
        },
        message: (id: string): Message | undefined => messages.get().get(id),
        threadsOf,
        repliesTo,
        read,
        started,
        loadChannels,
        putChannel,
        archived: async (): Promise<Channel[]> => {
            const all = await allChannels(group, true);
            keepChannels(all);
            return all;
        },
        followChannel: async (c: Channel, on: boolean): Promise<Channel> => {
            await api.followChannel(c.id, on);
            const now = c.viewer ? { ...c, viewer: { ...c.viewer, following: on } } : c;
            putChannel(now);
            return now;
        },
        start: async (channel: string, html: string, media: readonly string[]): Promise<void> => {
            const m = await answered(api.start(channel, { body_html: html, media_ids: [...media] }), (made) => [made]);
            listOf(m).add(m.id);
        },
        reply: async (to: string, html: string, media: readonly string[]): Promise<void> => {
            const m = await answered(api.reply(to, { body_html: html, media_ids: [...media] }), (made) => [made]);
            listOf(m).add(m.id);
            readAgain(to);
        },
        edit: async (m: Message, html: string): Promise<void> => {
            if (!m.message) return;
            try {
                await answered(api.edit(m.id, m.message.revision, html), (made) => [made]);
            } catch (e) {
                // Someone was first: what they wrote is shown, and the words being written stay in their field.
                if (e instanceof Problem && e.code === 'revision_conflict') readAgain(m.id);
                throw e;
            }
        },
        removed: (id: string): void => {
            const m = messages.now().get(id);
            if (!m) return;
            const left = emptied(m);
            if (left) keep([left]);
            else drop(m);
            readAgain(m.parent_id);
        },
        /** Says the thread that began with `root` was read as far as it goes here. */
        markRead: async (root: Message): Promise<void> => {
            const undo = readHere(root.id, root.active_at);
            try {
                await api.markRead(root.id, root.active_at);
            } catch (e) {
                undo();
                throw e;
            }
        },
        follow: async (m: Message, on: boolean): Promise<void> => {
            await api.follow(m.id, on);
            const now = messages.now().get(m.id) ?? m;
            keep([{ ...now, following: on }]);
        },
    };
}

export type Threads = ReturnType<typeof createThreads>;
