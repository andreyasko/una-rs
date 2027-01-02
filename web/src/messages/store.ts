/**
 * The messenger's state (docs/web-member-messenger.md, "Live updates"): the
 * inbox, one list a page at a time, and the open conversation, kept in step
 * by the realtime socket (app/realtime.ts), never on a timer.
 *
 * - **The inbox.** Its first page from `listConversations`, each row held
 *   (`hold`), so the stream sends it again when it changes; the socket's
 *   frames carry those and the viewer's other conversations that changed
 *   (a new one, one further down), put in place by model.ts's `putChanged`.
 *   A `reset`, another profile or the first frame after a list read before
 *   the socket answered read the first page again. The whole inbox's pages
 *   are handed to the sync worker's store (docs/web-offline.md), and a page
 *   opened offline starts from what it kept (app/kept.ts).
 * - **The open conversation** (`openThread`): history a page at a time
 *   either way, what is being sent (`Pending`, under the newest until the
 *   answer takes its place), and the hints for it (`messages.*`), gathered
 *   for a moment so a burst asks once a kind (model.ts's `plan`). The first
 *   frame after the socket opens again reads what came meanwhile and the
 *   newest page again.
 *
 * A lazy chunk's module: nothing of it loads before a `/messages` address.
 */
import { createEffect, createSignal, type Accessor } from 'solid-js';
import { Problem, type Schemas } from '../app/api';
import { badges, setBadges, status } from '../app/live';
import { keptConversation, takeKept } from '../app/kept';
import { hold, onFrame, storeList, viaWorker, type Frame } from '../app/realtime';
import { holdView, keepView, noNetwork, readView } from '../app/views';
import * as outbox from '../app/outbox';
import { me, standingOf } from '../app/session';
import * as api from './api';
import {
    addPage,
    byNewest,
    clearedTo,
    cmpId,
    deleted,
    fits,
    idle,
    merge,
    messageBody,
    plan,
    putChanged,
    pendingOf,
    readFrom,
    readNow,
    takeOut,
    TYPING_SHOWN_MS,
    type Conversation,
    type Inbox,
    type Message,
    type Pending,
} from './model';
import type { Filter } from './routes';

const profile = () => me()?.active_profile_id ?? null;
const BADGE = 'messages';
const count = () => badges()[BADGE] ?? 0;

// ---------- The inbox ----------

export type Phase = 'idle' | 'loading' | 'ready' | 'failed';
const EMPTY: Inbox = { items: [], more: false };
let now: Inbox = EMPTY;
const [inbox, setInbox] = createSignal<Inbox>(EMPTY);
const [phase, setPhase] = createSignal<Phase>('idle');
const [older, setOlder] = createSignal<'idle' | 'loading' | 'failed'>('idle');
const [failure, setFailure] = createSignal<unknown>(null);
export { inbox, phase, older, failure };

/** What the inbox is: its filter and search, and whose it is. */
let shownAs: { filter: Filter; q: string; owner: string | null } | null = null;
let cursor: string | null = null;
let round = 0;
let covered = false;
/** The inbox shown is what the store kept: the first page read again sets where older pages start. */
let fromStore = false;
/** The whole inbox, unsearched, is what the store keeps. */
const whole = () => shownAs?.filter === 'all' && !shownAs.q;
const kept = (items: Conversation[], fresh: boolean) =>
    whole() && storeList('inbox', items.map((c) => ({ type: 'conversation', id: c.id, version: c.version, data: c })), fresh);
/** Rows held, with the version each is held at. */
const holding = new Map<string, { version: string; release: () => void }>();

function put(next: Inbox) {
    now = next;
    setInbox(next);
    const ids = new Set(next.items.map((c) => c.id));
    for (const [id, h] of holding) {
        if (!ids.has(id)) {
            h.release();
            holding.delete(id);
        }
    }
    for (const c of next.items) {
        const h = holding.get(c.id);
        if (h?.version === c.version) continue;
        h?.release();
        holding.set(c.id, { version: c.version, release: hold({ type: 'conversation', id: c.id, version: c.version }) });
    }
}

/** A row as the viewer's own write left it, before the stream says so. */
export function patchRow(c: Conversation): void {
    if (now.items.some((x) => x.id === c.id)) put({ items: now.items.map((x) => (x.id === c.id ? c : x)), more: now.more });
}

/** A conversation the viewer left or hid, out of the inbox at once, before the stream says so. */
export function dropRow(id: string): void {
    if (now.items.some((x) => x.id === id)) put(takeOut(now, id));
}

export const rowOf = (id: string): Conversation | undefined => now.items.find((c) => c.id === id);

async function loadInbox(filter: Filter, q: string): Promise<void> {
    const mine = ++round;
    shownAs = { filter, q, owner: profile() };
    cursor = null;
    put(EMPTY);
    setOlder('idle');
    const stored = filter === 'all' && !q ? takeKept('inbox') : undefined;
    fromStore = !!stored;
    if (stored) {
        // Drawn from the store at once: the socket's first frame once the network is back reads the first page again.
        covered = false;
        put({ items: stored.filter((c) => fits(c, filter)).sort(byNewest), more: false });
        setPhase('ready');
        return;
    }
    setPhase('loading');
    covered = status() === 'live';
    try {
        const page = await api.inbox(filter, q, null);
        if (mine !== round) return;
        cursor = page.next_cursor ?? null;
        put({ items: page.items, more: cursor !== null });
        setPhase('ready');
        kept(page.items, true);
    } catch (e) {
        if (mine !== round) return;
        setFailure(e);
        setPhase('failed');
    }
}

/** What the inbox calls as it shows: reads it unless it is this one, for this profile, already. */
export function openInbox(filter: Filter, q: string): void {
    if (!shownAs || shownAs.filter !== filter || shownAs.q !== q || shownAs.owner !== profile() || phase() === 'idle' || phase() === 'failed') void loadInbox(filter, q);
}

/** The next page; answers the first row it added, for focus. */
export async function moreInbox(): Promise<string | null> {
    if (cursor === null || older() === 'loading' || phase() !== 'ready' || !shownAs) return null;
    const mine = round;
    setOlder('loading');
    try {
        const page = await api.inbox(shownAs.filter, shownAs.q, cursor);
        if (mine !== round) return null;
        cursor = page.next_cursor ?? null;
        const have = new Set(now.items.map((c) => c.id));
        put(addPage(now, page.items, cursor !== null));
        setOlder('idle');
        kept(page.items, false);
        return page.items.find((c) => !have.has(c.id))?.id ?? null;
    } catch (e) {
        if (mine !== round) return null;
        setFailure(e);
        setOlder('failed');
        return null;
    }
}

let refreshing = false;
async function refreshInbox(): Promise<void> {
    if (refreshing || phase() !== 'ready' || !shownAs) return;
    const mine = round;
    refreshing = true;
    try {
        const page = await api.inbox(shownAs.filter, shownAs.q, null);
        if (mine !== round) return;
        let next = now;
        if (fromStore) {
            // What the store kept, set against the network's first page: older pages start after it from now on.
            fromStore = false;
            cursor = page.next_cursor ?? null;
            next = { items: next.items, more: cursor !== null };
            kept(page.items, true);
        }
        for (const c of page.items) next = putChanged(next, c, shownAs.filter);
        put(next);
    } catch {
        // The next frame or visit reads it.
    } finally {
        refreshing = false;
    }
}

type Change = { type?: string; id?: string; data?: Conversation | null; gone?: boolean };

onFrame((frame) => {
    if (frame.type !== 'sync' || !frame.data || !shownAs) return;
    if (shownAs.owner !== profile()) return;
    if (frame.data.reset) {
        if (phase() !== 'idle') void loadInbox(shownAs.filter, shownAs.q);
        return;
    }
    if (phase() !== 'ready') return;
    const changes = ((frame.data.changes ?? []) as Change[]).filter((c) => c.type === 'conversation' && c.id);
    let next = now;
    for (const c of changes) {
        if (c.gone || !c.data) next = takeOut(next, c.id!);
        else if (!shownAs.q) next = putChanged(next, c.data, shownAs.filter);
        else if (next.items.some((x) => x.id === c.id)) next = putChanged(next, c.data, shownAs.filter);
    }
    if (next !== now) put(next);
    for (const c of changes) if (c.data && !c.gone) thread?.conversationChanged(c.data);
    if (frame.protocol !== undefined && !covered) {
        covered = true;
        void refreshInbox();
    }
});

// ---------- The open conversation ----------

export type ThreadPhase = 'loading' | 'ready' | 'failed' | 'missing';

export type Thread = {
    id: string;
    conversation: Accessor<Conversation | null>;
    messages: Accessor<Message[]>;
    pending: Accessor<Pending[]>;
    phase: Accessor<ThreadPhase>;
    error: Accessor<unknown>;
    /** Older history to read; null when the first message is shown. */
    hasOlder: Accessor<boolean>;
    /** Whether the newest message is shown; false when history was opened in the middle. */
    atEnd: Accessor<boolean>;
    /** Messages that arrived while history was opened elsewhere, or scrolled away from. */
    arrived: Accessor<number>;
    /** Who is typing, by profile id. */
    typing: Accessor<string[]>;
    /** "New message from …": the latest arrival from others, for the live region. */
    news: Accessor<{ from: string; n: number } | null>;
    /** The message the "new messages" line goes above, fixed when it opened. */
    line: Accessor<string | null>;
    loadOlder: () => Promise<boolean>;
    loadNewer: () => Promise<void>;
    /** Back to the newest page: "Jump to latest". */
    latest: () => Promise<void>;
    write: (text: string, media: Schemas['Media'][], replyTo: Message | null) => void;
    retry: (key: string) => void;
    discard: (key: string) => void;
    replaceMessage: (m: Message) => void;
    markDeleted: (id: string) => void;
    read: (message: string) => void;
    conversationChanged: (c: Conversation) => void;
    close: () => void;
};

let thread: Thread | null = null;

/** Opens conversation `id`, at `at` (a message the address names) or where the viewer left off. */
export function openThread(id: string, at: string | null): Thread {
    thread?.close();
    // What the logic reads is kept in plain variables as well as in signals: a signal written in Solid 2 is read
    // back as it was until the change has settled, and a write here is often read back at once.
    let conv: Conversation | null = rowOf(id) ?? null;
    let list: Message[] = [];
    const path = `/conversations/${encodeURIComponent(id)}/messages`;
    // What is being sent is the outbox's (app/outbox.ts): kept across a reload and in every tab, sent by the worker.
    const mine = (all: outbox.Entry[]) => all.filter((e) => e.kind === 'message' && e.path === path);
    const pending: Accessor<Pending[]> = () => mine(outbox.entries()).map(pendingOf);
    const [conversation, setConversationSignal] = createSignal<Conversation | null>(conv);
    const [messages, setMessagesSignal] = createSignal<Message[]>(list);
    const setConversation = (c: Conversation) => {
        conv = c;
        setConversationSignal(c);
    };
    const setMessages = (next: Message[]) => {
        list = next;
        setMessagesSignal(next);
    };
    const [phase, setPhase] = createSignal<ThreadPhase>('loading');
    const [error, setError] = createSignal<unknown>(null);
    const [olderCursor, setOlderCursor] = createSignal<string | null>(null);
    const [atEnd, setAtEnd] = createSignal(true);
    const [arrived, setArrived] = createSignal(0);
    const [typing, setTyping] = createSignal<string[]>([]);
    const [news, setNews] = createSignal<{ from: string; n: number } | null>(null);
    const [line, setLine] = createSignal<string | null>(null);
    let closed = false;
    let release: (() => void) | null = null;
    let posted: string | null = null;
    /** Messages of the viewer's that came by the stream while one was being sent: shown once the answer has come. */
    let deferred: Message[] = [];
    const typers = new Map<string, number>();
    let typingTimer: ReturnType<typeof setTimeout> | undefined;

    const holdIt = (c: Conversation) => {
        release?.();
        release = hold({ type: 'conversation', id: c.id, version: c.version });
    };
    const setConv = (c: Conversation) => {
        setConversation(c);
        holdIt(c);
    };
    const sending = () => mine(outbox.current()).some((e) => e.state === 'sending');
    const take = (incoming: Message[]) => {
        const mine = profile();
        const known = new Set(list.map((m) => m.id));
        const keep: Message[] = [];
        for (const m of incoming) {
            if (sending() && m.author?.id === mine && !known.has(m.id)) deferred.push(m);
            else keep.push(m);
        }
        const cleared = conv?.viewer.cleared_message_id;
        const shown = merge(list, keep);
        setMessages(cleared ? clearedTo(shown, cleared) : shown);
    };
    const flush = () => {
        if (sending() || deferred.length === 0) return;
        const d = deferred;
        deferred = [];
        take(d);
    };

    /** The newest messages are a view the store keeps (app/views.ts), held while the conversation is open. */
    let viewHeld = false;
    let releaseView: (() => void) | null = null;
    async function start() {
        try {
            let c = conv ?? keptConversation(id) ?? null;
            if (!c) c = await api.conversation(id);
            if (closed) return;
            setConv(c);
            const lastRead = c.viewer.last_read_message_id;
            const from = at ?? (c.unread > 0 && lastRead ? lastRead : null);
            // Where the leader's worker keeps the store: the newest messages as kept, drawn at once with no request,
            // and checked by the stream (it answers them when they differ). With no network, whatever was asked for.
            // Opened at the read marker, online, it reads around the marker as before: what came since the kept copy
            // is what is unread, and the line goes above the first of it, which only the server's answer says. With no
            // network, the kept page serves (the line above the first unread among what it has).
            const stored = viaWorker() && !at && (!from || noNetwork()) ? await readView<Schemas['Page_Message']>('messages', id, noNetwork() ? 4000 : 100) : undefined;
            const kept = stored;
            if (closed) return;
            if (kept) {
                take(kept.data.items);
                setOlderCursor(kept.data.next_cursor ?? null);
                setAtEnd(true);
                if (from) marker = from;
                lineFrom(list);
                follow();
            } else if (from) {
                const [before, after] = await Promise.all([api.history(id, { from, order: 'older' }), api.history(id, { from, order: 'newer', limit: 50 })]);
                if (closed) return;
                take([...before.items, ...after.items]);
                setOlderCursor(before.next_cursor ?? null);
                setAtEnd(!after.next_cursor);
                // The line goes above the first message after the marker that isn't the viewer's.
                if (!at) setLine(after.items.find((m) => m.author?.id !== profile() && !m.deleted)?.id ?? null);
                // Read up to the newest: what it shows is kept as the view (newest first, as the API pages it), at no
                // version, so the stream sends the server's own once it is held, and Back draws it with no request.
                if (viaWorker() && !after.next_cursor) {
                    keepView('messages', id, { items: [...list].reverse(), next_cursor: before.next_cursor ?? null });
                    follow();
                }
            } else {
                const page = await api.history(id, {});
                if (closed) return;
                take(page.items);
                setOlderCursor(page.next_cursor ?? null);
                setAtEnd(true);
                if (viaWorker()) {
                    keepView('messages', id, page);
                    follow();
                }
            }
            setPhase('ready');
        } catch (e) {
            if (closed) return;
            setError(e);
            setPhase(e instanceof Problem && e.status === 404 ? 'missing' : 'failed');
        }
    }

    /** Opened at the read marker from the kept page: the line goes above the first message after it that isn't the viewer's, once there is one. */
    let marker: string | null = null;
    const lineFrom = (shown: Message[]) => {
        if (!marker || line()) return;
        const m = shown.find((x) => cmpId(x.id, marker!) > 0 && x.author?.id !== profile() && !x.deleted);
        if (m) setLine(m.id);
    };
    /** Holds the kept view: what the stream answers of it comes in as a page read again would; gone, the conversation is. */
    function follow() {
        if (viewHeld) return;
        viewHeld = true;
        releaseView = holdView<Schemas['Page_Message']>('messages', id, (now) => {
            if (closed) return;
            if (!now) return setPhase('missing');
            take(now.data.items);
            lineFrom(list);
        });
    }

    const newest = () => (list.length ? list[list.length - 1]!.id : null);
    let reading = false;
    /** Messages that arrived and haven't been read yet: one told of while a page is read may not be in it. */
    const missing = new Set<string>();
    async function loadNewer(created: readonly string[] = []) {
        for (const m of created) missing.add(m);
        if (reading) return;
        reading = true;
        try {
            let asked: string[];
            let end: boolean;
            do {
                asked = [...missing];
                const from = readFrom(list, asked);
                const shownTo = newest();
                const page = from ? await api.history(id, { from, order: 'newer', limit: 50 }) : await api.history(id, {});
                if (closed) return;
                take(page.items);
                // Where a page with more after it stopped: what it didn't reach stays missing, for the next one.
                const upTo = (from && page.next_cursor && page.items.at(-1)?.id) || null;
                for (const m of asked) if (!upTo || cmpId(m, upTo) <= 0) missing.delete(m);
                end = !upTo || (!!shownTo && cmpId(upTo, shownTo) <= 0 && !asked.some((m) => missing.has(m)));
                if (from) setAtEnd(end);
            } while (end && missing.size > 0);
        } catch {
            // The next hint, or Jump to latest, asks again.
        } finally {
            reading = false;
        }
    }
    let readingOlder = false;
    async function loadOlder(): Promise<boolean> {
        const c = olderCursor();
        if (!c || readingOlder) return false;
        readingOlder = true;
        try {
            const page = await api.history(id, { cursor: c });
            if (closed) return false;
            take(page.items);
            setOlderCursor(page.next_cursor ?? null);
            return true;
        } catch {
            return false;
        } finally {
            readingOlder = false;
        }
    }
    /** The end of the conversation in place of what is shown; what is shown stays when it can't be read, which the caller says. */
    async function latest() {
        const page = await api.history(id, {});
        if (closed) return;
        setMessages([]);
        take(page.items);
        setOlderCursor(page.next_cursor ?? null);
        setAtEnd(true);
        setArrived(0);
    }

    /** Reads every message shown again, newest first: what each allows follows the account's standing. */
    async function reread() {
        const oldest = list[0]?.id;
        let o: Parameters<typeof api.history>[1] | null = { from: newest(), limit: 50 };
        try {
            while (o && oldest && !closed) {
                const page: Awaited<ReturnType<typeof api.history>> = await api.history(id, o);
                if (closed) return;
                const shown = new Set(list.map((m) => m.id));
                take(page.items.filter((m) => shown.has(m.id)));
                const last = page.items.at(-1)?.id;
                o = page.next_cursor && last && cmpId(last, oldest) > 0 ? { cursor: page.next_cursor, limit: 50 } : null;
            }
        } catch {
            // Offered as before; what is refused says why.
        }
    }
    // By `me()`, not by the stream's `me` frame: after the socket opens again `/me` says it, and what was being read
    // meanwhile was answered as things stood before.
    let stood = standingOf(me());
    createEffect(
        () => {
            const m = me();
            return phase() === 'ready' && m ? { standing: standingOf(m) } : null;
        },
        (now) => {
            if (!now || now.standing === stood) return;
            stood = now.standing;
            void reread();
        },
    );

    // ---------- Hints ----------
    let queue: Frame[] = [];
    let batching: ReturnType<typeof setTimeout> | undefined;
    const run = async () => {
        batching = undefined;
        const frames = queue;
        queue = [];
        const shown = new Set(list.map((m) => m.id));
        const p = plan(frames as { type?: string; data?: Record<string, unknown> }[], id, shown, profile());
        if (idle(p)) return;
        if (p.cleared) setMessages(clearedTo(list, p.cleared));
        for (const d of p.deleted) setMessages(deleted(list, d));
        if (p.saved.length) setMessages(list.map((m) => {
            const s = p.saved.find((x) => x.message === m.id);
            return s ? { ...m, viewer: { ...m.viewer, saved: s.saved } } : m;
        }));
        const c = conv;
        const other = c?.kind === 'direct' ? c.members.find((x) => x.id !== profile())?.id : null;
        for (const r of p.read) {
            const cur = conv;
            if (cur && r.profile === other && (!cur.other_read_message_id || cmpId(r.message, cur.other_read_message_id) > 0)) setConversation({ ...cur, other_read_message_id: r.message });
        }
        if (p.typing.length) {
            const until = Date.now() + TYPING_SHOWN_MS;
            for (const t of p.typing) typers.set(t, until);
            showTyping();
        }
        if (p.arrivedFrom.length) {
            // Someone who wrote isn't typing any more.
            for (const a of p.arrivedFrom) typers.delete(a);
            showTyping();
            setNews({ from: p.arrivedFrom[p.arrivedFrom.length - 1]!, n: (news()?.n ?? 0) + 1 });
        }
        if (p.newer) {
            if (atEnd()) await loadNewer(p.created);
            else setArrived(arrived() + 1);
        }
        if (p.again.length) {
            const again = await Promise.all(p.again.map((m) => api.message(m).catch(() => null)));
            if (!closed) take(again.filter((m): m is Message => !!m));
        }
    };
    const showTyping = () => {
        clearTimeout(typingTimer);
        const t = Date.now();
        for (const [who, until] of typers) if (until <= t) typers.delete(who);
        setTyping([...typers.keys()]);
        if (typers.size) typingTimer = setTimeout(showTyping, Math.min(...typers.values()) - t + 10);
    };
    const stop = onFrame((frame) => {
        if (closed || phase() !== 'ready') return;
        if (frame.type === 'sync') {
            // The socket opened (again): what came meanwhile, and the newest page for edits and reactions missed.
            // Held as a view, the `hello` checked it already: what changed came with it.
            if (frame.protocol !== undefined && !viewHeld) {
                void loadNewer();
                void api.history(id, {}).then((page) => !closed && take(page.items), () => {});
            }
            return;
        }
        if (!frame.type?.startsWith('messages.')) return;
        queue.push(frame);
        batching ??= setTimeout(() => void run(), 40);
    });

    // ---------- Writes ----------
    // A message the server accepted takes its pending one's place in the same moment the outbox lets that go, by
    // the answer (here, in another tab, after a reload); what came by the stream meanwhile is shown once it has.
    const ours = new Set<string>();
    const stopAnswers = outbox.onAnswer((a) => {
        if (closed || a.status < 200 || a.status >= 300 || !a.data) return;
        const m = a.data as Message;
        if (m.conversation_id !== id && !ours.has(a.key)) return;
        ours.delete(a.key);
        take([m]);
    });
    const stopEntries = outbox.watchEntries(() => !closed && flush());
    const write = (text: string, media: Schemas['Media'][], replyTo: Message | null) => {
        setLine(null);
        const body = messageBody(text, media.map((m) => m.id), replyTo?.id ?? null);
        void api.queueMessage(id, body, { text, media, reply_to: replyTo }).then(
            (q) => {
                ours.add(q.key);
                // Its refusal is drawn from the outbox, under its bubble.
                q.first.catch(() => {});
            },
            () => {},
        );
    };
    const retry = (key: string) => outbox.retry(key);
    const discard = (key: string) => {
        outbox.dismiss(key);
        flush();
    };

    // ---------- Read ----------
    let readTimer: ReturnType<typeof setTimeout> | undefined;
    let lastPost = 0;
    const read = (message: string) => {
        if (posted && cmpId(message, posted) <= 0) return;
        const c = conv;
        if (c?.viewer.last_read_message_id && cmpId(message, c.viewer.last_read_message_id) <= 0) return;
        const wait = Math.max(0, lastPost + 1000 - Date.now());
        clearTimeout(readTimer);
        readTimer = setTimeout(() => {
            if (closed || (posted && cmpId(message, posted) <= 0)) return;
            posted = message;
            lastPost = Date.now();
            const cur = conv;
            if (cur) {
                const had = cur.unread > 0;
                const done = readNow(cur.last_message && cmpId(message, cur.last_message.id) >= 0 ? cur : { ...cur, last_message: null });
                const mineNow = { ...done, viewer: { ...done.viewer, last_read_message_id: message } };
                setConversation(mineNow);
                patchRow(mineNow);
                if (had && count() > 0) setBadges({ ...badges(), [BADGE]: count() - 1 });
            }
            api.read(id, message).catch(() => {
                posted = null;
            });
        }, wait);
    };

    const t: Thread = {
        id,
        conversation,
        messages,
        pending,
        phase,
        error,
        hasOlder: () => olderCursor() !== null,
        atEnd,
        arrived,
        typing,
        news,
        line,
        loadOlder,
        loadNewer: () => loadNewer(),
        latest,
        write,
        retry,
        discard,
        replaceMessage: (m) => take([m]),
        markDeleted: (m) => setMessages(deleted(list, m)),
        read,
        conversationChanged: (c) => {
            if (c.id !== id || closed) return;
            const was = conv;
            setConversation(c);
            if (c.viewer.cleared_message_id && c.viewer.cleared_message_id !== was?.viewer.cleared_message_id) setMessages(clearedTo(list, c.viewer.cleared_message_id));
        },
        close: () => {
            closed = true;
            stop();
            stopAnswers();
            stopEntries();
            release?.();
            releaseView?.();
            clearTimeout(batching);
            clearTimeout(typingTimer);
            clearTimeout(readTimer);
            if (thread === t) thread = null;
        },
    };
    thread = t;
    // Once the view that opens it is set up: a kept conversation is written at once, before any await, and writing it
    // while that view is being made is refused (REACTIVE_WRITE_IN_OWNED_SCOPE). Still this task, so before a paint.
    queueMicrotask(() => {
        if (!closed) void start();
    });
    return t;
}
