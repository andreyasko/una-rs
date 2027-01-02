/**
 * The messenger's rules, apart from the screens (docs/web-member-messenger.md):
 * the inbox's order and how a change or a page joins it, how a
 * conversation's messages are kept in order with what is on its way, where
 * a conversation opens and where the "new messages" line goes, when the read
 * marker is posted, what a frame's hints ask for, who a conversation is
 * named by, runs of messages and day dividers, and what a write sends. Pure,
 * with type imports only: scripts/test-messages.mjs runs it in Node.
 */
import type { Schemas } from '../app/api';
import type { Filter } from './routes';

export type Conversation = Schemas['Conversation'];
export type Message = Schemas['Message'];
export type Profile = Schemas['Profile'];

/** Ids are 64-bit numbers sent as strings: compared as numbers, without losing any. */
export function cmpId(a: string, b: string): number {
    return a.length - b.length || (a < b ? -1 : a > b ? 1 : 0);
}

// ---------- The inbox ----------

/** When a conversation's last message came, or when it started: the inbox's order. */
export const sortAt = (c: Conversation): string => c.last_message?.created_at ?? c.created_at;

/** Newest first, as `listConversations` answers: by the last message's time, then by id. */
export function byNewest(a: Conversation, b: Conversation): number {
    const at = sortAt(b).localeCompare(sortAt(a));
    return at || cmpId(b.id, a.id);
}

export type Inbox = { items: Conversation[]; more: boolean };

/** Whether a conversation belongs in a filtered inbox. */
export const fits = (c: Conversation, filter: Filter): boolean =>
    filter === 'all' || (filter === 'unread' ? c.unread > 0 : filter === 'mentions' ? c.mentions > 0 : c.viewer.starred);

/** A further page joins below what is shown, without repeats. */
export function addPage(inbox: Inbox, page: Conversation[], more: boolean): Inbox {
    const have = new Set(inbox.items.map((c) => c.id));
    return { items: [...inbox.items, ...page.filter((c) => !have.has(c.id))], more };
}

/**
 * A conversation as it is now (the stream's change), into the inbox: a row shown is replaced and moves by its
 * last message (a new message brings it to the top); one not shown is put in place when it falls among the
 * rows shown (or all are shown) and fits the filter, else left for the page it is on. A row shown that no
 * longer fits stays until the inbox is read again, so nothing being read moves out from under the pointer.
 */
export function putChanged(inbox: Inbox, c: Conversation, filter: Filter): Inbox {
    const shown = inbox.items.some((x) => x.id === c.id);
    const rest = inbox.items.filter((x) => x.id !== c.id);
    if (!shown) {
        if (!fits(c, filter)) return inbox;
        const last = rest[rest.length - 1];
        if (inbox.more && last && byNewest(c, last) > 0) return inbox;
    }
    return { items: [...rest, c].sort(byNewest), more: inbox.more };
}

/** A conversation the viewer no longer has (left, hidden), out of the inbox. */
export const takeOut = (inbox: Inbox, id: string): Inbox => ({ items: inbox.items.filter((c) => c.id !== id), more: inbox.more });

/** The viewer's own row, read up to the newest: what the inbox shows at once, before the stream says it. */
export function readNow(c: Conversation): Conversation {
    return { ...c, unread: 0, mentions: 0, viewer: { ...c.viewer, last_read_message_id: c.last_message?.id ?? c.viewer.last_read_message_id } };
}

/** A conversation's other members (the viewer is its last), for its name and picture. */
export function others(c: Conversation, me: string | null | undefined): Profile[] {
    return c.members.filter((p) => p.id !== me);
}

/**
 * What names a conversation: a group's title, a talk's title, else its other members' names, the first
 * three (`more` is how many are not named). A conversation the viewer is alone in names nobody.
 */
export function nameParts(c: Conversation, me: string | null | undefined): { title: string | null; names: string[]; more: number } {
    if (c.title) return { title: c.title, names: [], more: 0 };
    const rest = others(c, me);
    const names = rest.slice(0, 3).map((p) => p.display_name);
    return { title: null, names, more: Math.max(0, c.member_count - 1 - names.length) };
}

/** Who wrote the last message, as its excerpt is introduced: the viewer, another member by first name, or no one (a direct conversation's other). */
export function lastBy(c: Conversation, me: string | null | undefined): { kind: 'me' } | { kind: 'member'; name: string } | null {
    const author = c.last_message?.author_id;
    if (!author) return null;
    if (author === me) return { kind: 'me' };
    if (c.kind === 'direct') return null;
    const p = c.members.find((m) => m.id === author);
    return p ? { kind: 'member', name: p.display_name.split(/\s+/)[0] ?? p.display_name } : null;
}

// ---------- A conversation's messages ----------

/**
 * A message being sent: shown at once as mine, then replaced by the answer. `failed`: not sent yet (no network, or
 * nothing answered), to go by itself or with Try again; `sign_in`: waiting for the member to sign in again;
 * `unsure`: it may have been sent, and only the member can say to send it again; `expired`: not sent in a week.
 */
export type Pending = {
    /** The Idempotency-Key it is sent with, which also names it until it has an id. */
    key: string;
    state: 'sending' | 'failed' | 'refused' | 'sign_in' | 'unsure' | 'expired' | 'void';
    text: string;
    media: Schemas['Media'][];
    reply_to: Message | null;
    /** The refusal's problem code, when refused. */
    code?: string;
    at: string;
};

/** Messages in order, oldest first, each once: `incoming` (a page, an answer, a fetched one) replaces what had its id. */
export function merge(shown: Message[], incoming: Message[]): Message[] {
    if (incoming.length === 0) return shown;
    const by = new Map(shown.map((m) => [m.id, m]));
    for (const m of incoming) by.set(m.id, m);
    return [...by.values()].sort((a, b) => cmpId(a.id, b.id));
}

/** The messages a cleared history leaves: those after `upTo`. */
export const clearedTo = (shown: Message[], upTo: string): Message[] => shown.filter((m) => cmpId(m.id, upTo) > 0);

/** A message deleted where it is shown: a tombstone, as the API answers one. */
export function deleted(shown: Message[], id: string): Message[] {
    return shown.map((m) =>
        m.id === id ? { ...m, deleted: true, body_html: '', text: '', media: [], reactions: [], mentions: [], reply_to: null, viewer: { ...m.viewer, can_edit: false, can_delete: false } } : m,
    );
}

/**
 * The pending messages left once `message` has come for the one sent with `key` (the answer) or by the stream
 * (a page or a hint read it first): either way it is shown once. A message of the viewer's that came by the
 * stream while one was sending takes no pending one's place by itself: the answer does.
 */
export const settled = (pending: Pending[], key: string): Pending[] => pending.filter((p) => p.key !== key);

/** An outbox entry of a message (app/outbox.ts) as the thread draws it, from what the writer kept with it. */
export function pendingOf(e: { key: string; state: string; code: string | null; at: number; meta: unknown }): Pending {
    const meta = (e.meta ?? {}) as { text?: string; media?: Schemas['Media'][]; reply_to?: Message | null };
    const state: Pending['state'] = e.state === 'waiting' ? 'failed' : (e.state as Pending['state']);
    return { key: e.key, state, text: meta.text ?? '', media: meta.media ?? [], reply_to: meta.reply_to ?? null, code: e.code ?? undefined, at: new Date(e.at).toISOString() };
}

/** The first message the viewer hasn't read: after their marker and not theirs. Null when all is read. */
export function firstUnread(shown: Message[], lastRead: string | null | undefined, me: string | null | undefined): string | null {
    for (const m of shown) {
        if (m.deleted || m.author?.id === me) continue;
        if (!lastRead || cmpId(m.id, lastRead) > 0) return m.id;
    }
    return null;
}

/** Where a conversation opens: at the message the address names, else at the first unread with the line above it, else at the end. */
export function openAt(named: string | null, unread: string | null): { at: string | null; line: boolean } {
    if (named) return { at: named, line: false };
    if (unread) return { at: unread, line: true };
    return { at: null, line: false };
}

/**
 * The read marker to post: the newest message shown, when it is in view, the tab is shown and the window has
 * focus, it is newer than the marker, and it hasn't been posted already. Null otherwise.
 */
export function toRead(o: { newest: string | null; inView: boolean; visible: boolean; focused: boolean; marker: string | null | undefined; posted: string | null }): string | null {
    const { newest } = o;
    if (!newest || !o.inView || !o.visible || !o.focused) return null;
    if (o.marker && cmpId(newest, o.marker) <= 0) return null;
    if (o.posted && cmpId(newest, o.posted) <= 0) return null;
    return newest;
}

/** What a frame's hints for one conversation ask for: at most one request a kind. */
export type Plan = {
    /** Read what came after the newest shown (`listMessages?from=&order=newer`). */
    newer: boolean;
    /** The messages that arrived and aren't shown: what is read starts before the first of them (`readFrom`). */
    created: string[];
    /** Messages shown to read again (`getMessage`): edited or reacted to. */
    again: string[];
    /** Messages shown that were deleted: marked, nothing asked. */
    deleted: string[];
    /** Who started typing. */
    typing: string[];
    /** The newest each member has read up to. */
    read: { profile: string; message: string }[];
    /** The viewer cleared it up to here (another device). */
    cleared: string | null;
    /** Messages the viewer saved or took out of their saved ones (another device). */
    saved: { message: string; saved: boolean }[];
    /** Messages that arrived from others (for "New message from"). */
    arrivedFrom: string[];
};

type Hint = { type?: string; data?: Record<string, unknown> };

/** Reads the hints of `frames` for conversation `id`; `shown` says which messages are on screen. Hints for other conversations are left alone. */
export function plan(frames: Hint[], id: string, shown: ReadonlySet<string>, me: string | null | undefined): Plan {
    const out: Plan = { newer: false, created: [], again: [], deleted: [], typing: [], read: [], cleared: null, saved: [], arrivedFrom: [] };
    for (const f of frames) {
        const d = f.data ?? {};
        if (d.conversation_id !== id) continue;
        const message = typeof d.message_id === 'string' ? d.message_id : null;
        switch (f.type) {
            case 'messages.created':
                out.newer = true;
                if (message && !shown.has(message) && !out.created.includes(message)) out.created.push(message);
                if (typeof d.author_id === 'string' && d.author_id !== me) out.arrivedFrom.push(d.author_id);
                break;
            case 'messages.updated':
            case 'messages.reacted':
                if (message && shown.has(message) && !out.again.includes(message) && !out.deleted.includes(message)) out.again.push(message);
                break;
            case 'messages.deleted':
                if (message && shown.has(message)) {
                    out.deleted.push(message);
                    out.again = out.again.filter((m) => m !== message);
                }
                break;
            case 'messages.typing':
                if (typeof d.profile_id === 'string' && d.profile_id !== me && !out.typing.includes(d.profile_id)) out.typing.push(d.profile_id);
                break;
            case 'messages.read':
                if (typeof d.profile_id === 'string' && message) out.read.push({ profile: d.profile_id, message });
                break;
            case 'messages.cleared':
                if (message && (!out.cleared || cmpId(message, out.cleared) > 0)) out.cleared = message;
                break;
            case 'messages.saved':
                if (message) out.saved.push({ message, saved: d.saved === true });
                break;
        }
    }
    return out;
}

/**
 * The message to read on from: the newest shown, or the one shown before the first of `missing`. Messages don't
 * arrive in the order of their ids: one of the viewer's own is answered, or another's is saved, before one with an
 * earlier id, which is then no newer than the newest shown.
 */
export function readFrom(shown: readonly Pick<Message, 'id'>[], missing: readonly string[]): string | null {
    const first = missing.reduce<string | null>((a, b) => (a === null || cmpId(b, a) < 0 ? b : a), null);
    for (let i = shown.length - 1; i >= 0; i--) {
        const { id } = shown[i]!;
        if (first === null || cmpId(id, first) < 0) return id;
    }
    return null;
}

/** Whether a plan asks for nothing. */
export const idle = (p: Plan): boolean =>
    !p.newer && !p.again.length && !p.deleted.length && !p.typing.length && !p.read.length && !p.cleared && !p.saved.length;

// ---------- Seen ----------

/** In a direct conversation, the viewer's newest message the other member has read: "Seen" goes under it. */
export function seenAt(shown: Message[], c: Pick<Conversation, 'kind' | 'other_read_message_id'>, me: string | null | undefined): string | null {
    const upTo = c.kind === 'direct' ? c.other_read_message_id : null;
    if (!upTo) return null;
    let found: string | null = null;
    for (const m of shown) if (m.author?.id === me && !m.deleted && cmpId(m.id, upTo) <= 0) found = m.id;
    return found;
}

// ---------- Runs and days ----------

/** Messages of one author within this long of each other share a run: the name and picture show on its first. */
export const RUN_MS = 5 * 60_000;

/** For each message: whether it starts a run, and the day it starts when it is the first of a day. */
export function layout(shown: Message[], dayOf: (iso: string) => string): { first: boolean; day: string | null }[] {
    const out: { first: boolean; day: string | null }[] = [];
    let prev: Message | undefined;
    for (const m of shown) {
        const day = dayOf(m.created_at);
        const newDay = !prev || dayOf(prev.created_at) !== day;
        const first = newDay || !prev || prev.deleted || m.deleted || prev.author?.id !== m.author?.id || Date.parse(m.created_at) - Date.parse(prev.created_at) > RUN_MS;
        out.push({ first, day: newDay ? day : null });
        prev = m;
    }
    return out;
}

// ---------- What a write sends ----------

/** A message's body, as `queueMessage` sends it: the text (the editor's rich text), the uploads in order, what it replies to. */
export function messageBody(text: string, media: string[], replyTo: string | null): { text?: string; media_ids?: string[]; reply_to_id?: string } {
    const body: { text?: string; media_ids?: string[]; reply_to_id?: string } = {};
    if (text.trim()) body.text = text;
    if (media.length) body.media_ids = media.slice(0, 10);
    if (replyTo) body.reply_to_id = replyTo;
    return body;
}

/** `startConversation`'s body: the people, a group's name, and the first message. */
export function startBody(to: string[], title: string, text: string, media: string[]): { member_ids: string[]; title?: string; text?: string; media_ids?: string[] } {
    const body: { member_ids: string[]; title?: string; text?: string; media_ids?: string[] } = { member_ids: [...new Set(to)] };
    if (body.member_ids.length > 1 && title.trim()) body.title = title.trim();
    if (text.trim()) body.text = text;
    if (media.length) body.media_ids = media.slice(0, 10);
    return body;
}

/** The pending message a refused one gives back to the composer, to be changed and sent anew: its words, files and reply. */
export const giveBack = (p: Pending): { html: string; media: Schemas['Media'][]; replyTo: Message | null } => ({ html: p.text, media: p.media, replyTo: p.reply_to });

/**
 * Who `@` offers in a conversation: its other members whose handle starts with what was typed or whose name
 * has it, the first `max`. The members are every page of `listConversationMembers` read so far.
 */
export function mentionable(people: Profile[], q: string, me: string | null | undefined, max = 8): Profile[] {
    const needle = q.trim().toLowerCase();
    const out: Profile[] = [];
    const seen = new Set<string>();
    for (const p of people) {
        if (p.id === me || seen.has(p.id)) continue;
        if (needle && !(p.handle?.toLowerCase().startsWith(needle) || p.display_name.toLowerCase().includes(needle))) continue;
        seen.add(p.id);
        out.push(p);
        if (out.length >= max) break;
    }
    return out;
}

/** What may be done with a conversation's members in its details: rename and add and remove (a group's owner, unless `limited`: suspended or waiting for approval), leave or hide (anyone). */
export function detailsMay(c: Pick<Conversation, 'kind' | 'context' | 'viewer'>, limited = false): { rename: boolean; add: boolean; remove: boolean; leave: 'leave' | 'leave_chat' | 'hide' } {
    const owner = !limited && c.kind === 'group' && !c.context && c.viewer.role === 'owner';
    return { rename: owner, add: owner, remove: owner, leave: c.context ? 'leave_chat' : c.kind === 'group' ? 'leave' : 'hide' };
}

/** Whether a press of Enter sends: on a keyboard without Shift, never on touch, never while composing a character. */
export const enterSends = (e: { key: string; shiftKey: boolean; isComposing?: boolean }, touch: boolean): boolean => e.key === 'Enter' && !e.shiftKey && !e.isComposing && !touch;

/** Typing is told at most this often. */
export const TYPING_EVERY_MS = 3000;
/** Someone typing is shown this long after the last hint. */
export const TYPING_SHOWN_MS = 6000;

/** What `failed` says of a write: lost on the way (Try again with the same key), or refused (the catalog's words). */
export const lost = (code: string | undefined): boolean => code === 'network' || code === 'offline' || code === 'internal' || code === 'unavailable';
