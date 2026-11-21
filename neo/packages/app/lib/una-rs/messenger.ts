/**
 * NEO's messenger (`components/elements/messenger`, built for UNA's
 * `bx_messenger`) on una-rs's conversations API. The messenger asks api.php
 * for its data; on una-rs `unaRsFetch` hands those calls here, and this module
 * answers them from `/api/v1/conversations` in the shapes UNA sends, so the
 * messenger looks and behaves as it does on UNA. Its forms (sending, editing,
 * people to talk to) have una-rs variants that post here the same way.
 *
 * Realtime: una-rs's `messages.*` frames become the `bx_messenger` channel
 * events the messenger subscribes to (`lib/una-rs/bus.ts`).
 *
 * Reactions: a message's `reactions` become the reactions molecule's props
 * (object {@link JOT_REACTIONS}), and its vote, routed here by
 * {@link messengerVote}, or UNA's `jot_reaction` call, gives or takes one back.
 *
 * Search and saved messages: the talks list's search asks una-rs for
 * conversations by title or member name (`q`), a talk's search for its
 * messages (`searchMessages`), and the Saved section lists the conversations
 * holding the viewer's saved messages (`filter=saved`) and, in each, those
 * messages (`listSavedMessages`); a jot's bookmark saves or unsaves it.
 *
 * Clearing a talk (`clear_convo`) clears it for the viewer alone
 * (`clearConversation`). A message's mentions become UNA's `bx-mention` links
 * to the profiles, as UNA's editor writes them. A talk of a group or an event
 * (`context`) has no participants to edit: its members follow the group's or
 * the event's.
 */
import { emit, listening } from './bus';
import { unaRsRequest } from './http';
import { imageUrl, paths } from './client';
import { emojiFromReactionCode, emojiKey, reactionCodeFromEmoji as reactionCode } from 'app/lib/emoji/reaction-emoji';

/** Messages per page: one screen and a half. */
const PAGE = 30;
/** Messages found per page, as UNA pages a talk's search. */
const FOUND_PAGE = 20;

type Profile = { id: string; display_name: string; handle?: string | null; avatar?: string | null };
type Media = { id: string; kind?: string; url: string; variants?: Record<string, { url: string } | undefined> };

export type RsConversation = {
    id: string;
    kind: 'direct' | 'group';
    title: string | null;
    members: Profile[];
    member_count: number;
    last_message: { id: string; author_id: string; text: string; created_at: string; deleted: boolean } | null;
    unread: number;
    /** Unread messages that mention the viewer. */
    mentions?: number;
    /** The group or event whose talk this is. */
    context?: { kind: 'group' | 'event'; id: string } | null;
    viewer: { role: 'owner' | 'member'; muted: boolean; starred: boolean; last_read_message_id: string | null; cleared_message_id?: string | null };
    created_at: string;
    updated_at: string;
};

export type RsMessage = {
    id: string;
    conversation_id: string;
    author: Profile | null;
    body_html: string;
    text: string;
    reply_to: { id: string; author_id: string; text: string } | null;
    media: Media[];
    /** Each emoji members reacted with, the first used first (`MessageReaction`). */
    reactions?: RsReaction[];
    /** The members it mentions: `@` and `text` in it stand for the profile. */
    mentions?: RsMention[];
    created_at: string;
    edited_at: string | null;
    deleted: boolean;
    viewer: { can_edit: boolean; can_delete: boolean; saved?: boolean };
};

export type RsReaction = { emoji: string; count: number; mine: boolean };
export type RsMention = { profile_id: string; text: string };

const escapeRegExp = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
/** Whether id `a` is at most `b`: both decimal, without leading zeros. */
const idAtMost = (a: string, b: string) => a.length < b.length || (a.length === b.length && a <= b);
/** Text as una-rs writes it between tags: `&`, `<` and `>` as entities, quotes as they are. */
const escapeText = (text: string) => text.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');

/**
 * `html` with each mention's `@text` (any case, at the start of a word as
 * una-rs reads a mention, in text, not inside a tag or a link) made UNA's
 * `bx-mention` link to its profile. `a@bob.org` is no mention.
 */
export function withMentions(html: string, mentions: RsMention[] | undefined): string {
    if (!mentions?.length) return html;
    const byText = new Map(mentions.map((m) => [escapeText(m.text).toLowerCase(), m.profile_id]));
    const words = [...byText.keys()].sort((a, b) => b.length - a.length).map(escapeRegExp);
    const pattern = new RegExp(`(?<![\\p{L}\\p{N}_])@(${words.join('|')})(?![\\p{L}\\p{N}_])`, 'giu');
    let inLink = 0;
    return html
        .split(/(<[^>]*>)/)
        .map((part) => {
            if (part.startsWith('<')) {
                if (/^<a[\s>]/i.test(part)) inLink++;
                else if (/^<\/a>/i.test(part)) inLink = Math.max(0, inLink - 1);
                return part;
            }
            if (inLink) return part;
            return part.replace(pattern, (whole, text: string) => {
                const id = byText.get(text.toLowerCase());
                return id
                    ? `<a class="bx-mention" href="${escapeHtml(paths.profile(id))}" data-id="${escapeHtml(id)}">${whole}</a>`
                    : whole;
            });
        })
        .join('');
}

/** The reactions object messages carry, as the reactions molecule's `system`. */
export const JOT_REACTIONS = 'bx_messenger_jot_reactions';
/** Messages remembered for counting reactions at most; the oldest remembered go first. */
const KNOWN_AT_MOST = 1000;

/** The emoji the site offers (`listMessageReactions`), read once. */
let offered: string[] = [];
let offering: Promise<void> | null = null;
function loadOffered(): Promise<void> {
    offering ??= call<string[]>('/messages/reactions').then((r) => {
        if (r.status === 200 && Array.isArray(r.body)) offered = r.body;
        else offering = null;
    });
    return offering;
}

/** Messages listed lately, by id: what a reaction changes is counted on them. */
const known = new Map<string, RsMessage>();
function remember(m: RsMessage) {
    known.delete(m.id);
    known.set(m.id, m);
    while (known.size > KNOWN_AT_MOST) {
        const oldest = known.keys().next().value;
        if (oldest === undefined) break;
        known.delete(oldest);
    }
}

/** A message's reactions as the reactions molecule takes them (`item-jot.tsx` spreads them). */
function jotReactions(m: RsMessage) {
    const reactions = m.reactions ?? [];
    const mine = reactions.filter((r) => r.mine).map((r) => reactionCode(r.emoji));
    const emoji = [...offered, ...reactions.map((r) => r.emoji).filter((e) => !offered.includes(e))];
    return {
        type: 'reactions',
        system: JOT_REACTIONS,
        object_id: m.id,
        action: { is_voted: mine.length > 0, is_undo: true, reactions: mine, reaction: mine[mine.length - 1] ?? '' },
        counter: { type: 'reactions', items: reactions.map((r) => ({ name: reactionCode(r.emoji), count: r.count, emoji: r.emoji, title: r.emoji })) },
        // una-rs lets a member give each emoji it offers once, so all of them.
        options: { mode: 'few', default: '', per_user: emoji.length, items: emoji.map((e) => ({ name: reactionCode(e), title: e, emoji: e })) },
    };
}

/** What a vote answers the reactions molecule: the viewer's reactions and every count. */
function voteAnswer(m: RsMessage) {
    const reactions = m.reactions ?? [];
    const mine = reactions.filter((r) => r.mine).map((r) => reactionCode(r.emoji));
    const counter: Record<string, number> = {};
    for (const r of reactions) counter['count_' + reactionCode(r.emoji)] = r.count;
    return { code: 0, is_voted: mine.length > 0, reactions: mine, reaction: mine[mine.length - 1] ?? '', counter };
}

/**
 * Gives or takes back the viewer's reaction to a message (`jot`): `emoji` is the emoji or
 * its `e_…` code, `action` `add` or `remove` (UNA's `jot_reaction`), or, without one, the
 * opposite of what the viewer has. Answers as UNA's vote does.
 */
async function reactJot(jot: string, emoji: string, action?: string) {
    const glyph = emojiFromReactionCode(emoji) ?? emoji;
    const key = emojiKey;
    const before = known.get(jot);
    const had = before?.reactions?.some((r) => r.mine && key(r.emoji) === key(glyph)) ?? false;
    const add = action ? action !== 'remove' : !had;
    const r = await call(`/messages/${jot}/reactions/${encodeURIComponent(glyph)}`, add ? 'PUT' : 'DELETE');
    if (r.status >= 300) return refused(r.status);
    if (!before) return { code: 0 };
    // Counted here: una-rs answers 204, and the message may be older than a page.
    const site = offered.find((e) => key(e) === key(glyph)) ?? glyph;
    const reactions = (before.reactions ?? []).map((x) => ({ ...x }));
    const at = reactions.find((x) => key(x.emoji) === key(glyph));
    if (add && !(at?.mine ?? false)) {
        if (at) {
            at.count += 1;
            at.mine = true;
        } else reactions.push({ emoji: site, count: 1, mine: true });
    } else if (!add && at?.mine) {
        at.count -= 1;
        at.mine = false;
    }
    const after = { ...before, reactions: reactions.filter((x) => x.count > 0) };
    remember(after);
    return voteAnswer(after);
}

/**
 * Answers the reactions molecule's calls on a message (`TemplVoteServices` with
 * `s` = {@link JOT_REACTIONS}), or returns undefined for another object's. Only its vote
 * (`system/do/TemplVoteServices`) gives or takes back a reaction; asking who reacted
 * (`get_performed_by`, which sends the same params) answers nobody, as una-rs doesn't say,
 * and any other action is left to the caller.
 */
export async function messengerVote(url: string): Promise<any | undefined> {
    const p = paramsOf(url);
    if (p?.s !== JOT_REACTIONS || !p.o) return undefined;
    const route = new URLSearchParams(url.slice(url.indexOf('?') + 1)).get('r') ?? '';
    const action = /^system\/([a-z_]+)\/TemplVoteServices$/.exec(route)?.[1];
    if (action === 'get_performed_by') return { status: 200, data: { performed_by: {} } };
    if (action !== 'do' || !p.reaction) return undefined;
    return { status: 200, data: await reactJot(String(p.o), String(p.reaction)) };
}

type Page<T> = { items: T[]; next_cursor: string | null };

/** Older pages of each open conversation: where the last one ended. */
const older = new Map<string, string | null>();
/** Older pages of each conversation's saved messages. */
const olderSaved = new Map<string, string | null>();
/** Further pages of a talk's search, by talk and words: where the last one ended. */
const moreFound = new Map<string, string | null>();

/** The viewer, for leaving them out of names and lists. */
let me = '';
export function messengerViewer(id: string | number | null | undefined) {
    me = id ? String(id) : '';
}

const unix = (iso: string | null | undefined) => (iso ? Math.floor(Date.parse(iso) / 1000) : 0);

/** Ids are time-ordered decimal strings: longer is later, then by digits. */
const isLater = (a: string, b: string | null) => !b || a.length > b.length || (a.length === b.length && a > b);

const escapeHtml = (text: string) => text.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);

function person(p: Profile | null | undefined) {
    if (!p) return { id: '', display_name: '', url: '', url_avatar: '' };
    return { id: p.id, display_name: p.display_name, url: paths.profile(p.id), url_avatar: imageUrl(p.avatar ?? null, 'thumb'), online: 0 };
}

/** The others' names, as UNA titles a talk without a title. */
function names(c: RsConversation): string {
    return c.members.filter((m) => m.id !== me).map((m) => m.display_name).join(', ');
}

/** A conversation as UNA lists it (`_unitLot`). */
export function toConvo(c: RsConversation) {
    const others = c.members.filter((m) => m.id !== me);
    return {
        id: c.id,
        id2: c.id,
        kind: c.kind,
        title: c.title || names(c),
        message: c.last_message && !c.last_message.deleted ? escapeHtml(c.last_message.text) : '',
        date: unix(c.last_message?.created_at ?? c.updated_at),
        unread: c.unread,
        starred: c.viewer.starred ? 1 : 0,
        participants: c.members.map(person),
        author_data: person(others[0] ?? c.members[0]),
        // The gear menu: asked for when opened (`system/get_menu`, answered by `convoMenu`).
        menu: { object: CONVO_MENU, params: { lot: c.id } },
    };
}

function mediaSrc(m: Media): string {
    return m.variants?.medium?.url ?? m.variants?.large?.url ?? m.url;
}

/** A message as UNA's messenger lists it (`serviceGetConvoMessages`). */
export function toJot(m: RsMessage) {
    const items: { id: string; name: string; title: string }[] = [];
    if (m.viewer.can_edit) items.push({ id: 'edit', name: 'edit', title: 'Edit' });
    if (m.viewer.can_delete) items.push({ id: 'remove', name: 'remove', title: 'Delete' });
    if (!m.deleted) items.push({ id: 'save', name: 'save', title: saveTitle(Boolean(m.viewer.saved)) });
    remember(m);
    return {
        id: m.id,
        message: withMentions(m.body_html, m.mentions),
        text: m.text,
        created: unix(m.created_at),
        lot_id: m.conversation_id,
        lot_hash: m.conversation_id,
        reply: m.reply_to?.id ?? 0,
        reply_message: m.reply_to ? escapeHtml(m.reply_to.text) : '',
        saved: m.viewer.saved ? 1 : 0,
        files: m.media.filter((x) => x.kind !== 'file').map((x) => ({ id: x.id, src: mediaSrc(x), url: mediaSrc(x) })),
        menu: { items },
        reactions: m.deleted ? undefined : jotReactions(m),
        author_data: person(m.author),
    };
}

/** The bookmark's title for a message saved or not, as UNA words it. */
const saveTitle = (saved: boolean) => (saved ? 'Remove bookmark' : 'Bookmark');

/** Saves or unsaves a message (`jot`): the opposite of what the viewer has. Answers as UNA's `save_jot`. */
async function saveJot(jot: string) {
    let m = known.get(jot);
    if (!m) {
        const r = await call<RsMessage>(`/messages/${jot}`);
        if (r.status !== 200 || !r.body) return refused(r.status);
        m = r.body;
    }
    const save = !m.viewer.saved;
    const r = await call(`/messages/${jot}/save`, save ? 'PUT' : 'DELETE');
    if (r.status >= 300) return refused(r.status);
    remember({ ...m, viewer: { ...m.viewer, saved: save } });
    return { code: 0, value: save ? 1 : 0, title: saveTitle(save) };
}

async function call<T>(path: string, method?: 'POST' | 'PUT' | 'PATCH' | 'DELETE', body?: unknown) {
    return unaRsRequest<T>('/api/v1' + path, method ? { method, body: body ?? {} } : {});
}

/** UNA's refusal: what the messenger shows in its dialog. */
const refused = (status: number) => ({ code: 1, message: status === 403 ? 'You can’t do that here.' : 'Something didn’t go as planned. Please try again.' });

export { CONVO_MENU } from './messenger-loader';
import { CONVO_MENU } from './messenger-loader';

/** The gear menu of a conversation: what this viewer may do there (`headers.tsx` names). */
export async function convoMenu(params: { lot?: string } | undefined) {
    if (!params?.lot) return { items: [] };
    const r = await call<RsConversation>(`/conversations/${params.lot}`);
    const c = r.body;
    if (r.status !== 200 || !c) return { items: [] };
    const items: { name: string; title: string; value?: number }[] = [
        { name: 'star', title: c.viewer.starred ? 'Unmark as important' : 'Mark as important', value: c.viewer.starred ? 1 : 0 },
        { name: 'mute', title: c.viewer.muted ? 'Unmute' : 'Mute', value: c.viewer.muted ? 1 : 0 },
        { name: 'info', title: 'Info' },
    ];
    // A group's or an event's talk: its members follow the group or the event.
    if (c.kind === 'group' && c.viewer.role === 'owner' && !c.context) items.push({ name: 'add_participants', title: 'Edit participants list' });
    items.push({ name: 'clear', title: 'Clear history' });
    items.push(c.kind === 'group' ? { name: 'leave', title: 'Leave chat' } : { name: 'delete', title: 'Delete chat' });
    return { items };
}

/** The `params` of an api.php call: `params=<json>` or `params[]=<json>`. */
function paramsOf(url: string): any {
    const query = new URLSearchParams(url.slice(url.indexOf('?') + 1));
    const raw = query.get('params') ?? query.getAll('params[]')[0] ?? '';
    try {
        const value = JSON.parse(raw || '{}');
        return typeof value === 'string' ? JSON.parse(value) : value;
    } catch {
        return {};
    }
}

/** A form body's field, whatever the body is. */
function field(body: unknown, name: string): string {
    if (body && typeof (body as FormData).get === 'function') {
        const v = (body as FormData).get(name);
        return typeof v === 'string' ? v : '';
    }
    if (body && typeof body === 'object') {
        const v = (body as Record<string, unknown>)[name];
        return v == null ? '' : String(v);
    }
    return '';
}

type ConvoFilter = 'all' | 'unread' | 'starred' | 'saved';

/** The viewer's conversations, those of a filter, or those whose title or a member's name has `term`. */
async function listConvos(filter: ConvoFilter, term = ''): Promise<RsConversation[]> {
    const q = term ? `&q=${encodeURIComponent(term)}` : '';
    const r = await call<Page<RsConversation>>(`/conversations?filter=${filter}&limit=${PAGE}${q}`);
    return r.status === 200 && r.body ? r.body.items : [];
}

/** The filter of one of UNA's talks lists. */
const filterOf = (group: unknown): ConvoFilter => (group === 'favorites' ? 'starred' : group === 'saved' ? 'saved' : 'all');

/** A message the socket named, as it is now; null once the viewer doesn't see it. */
async function findMessage(id: string): Promise<RsMessage | null> {
    const r = await call<RsMessage>(`/messages/${id}`);
    return r.status === 200 && r.body ? r.body : null;
}

/** A page of a talk's saved messages, oldest first, as UNA's Saved section lists them. */
async function savedJots(lot: string, start: number) {
    const first = !(start > 0);
    const cursor = first ? null : olderSaved.get(lot);
    if (!first && !cursor) return { jots: [], params: { start, limit: PAGE } };
    const r = await call<Page<RsMessage>>(
        `/me/saved-messages?conversation_id=${lot}&limit=${PAGE}${cursor ? `&cursor=${encodeURIComponent(cursor)}` : ''}`,
    );
    await loadOffered();
    if (r.status !== 200 || !r.body) return { jots: [], params: { start: 0, limit: PAGE } };
    olderSaved.set(lot, r.body.next_cursor);
    return { jots: r.body.items.slice().reverse().map(toJot), params: { start: first ? 0 : start, limit: PAGE } };
}

/**
 * The first `n` characters of `text`, trimmed and without the control
 * characters una-rs refuses, counted as una-rs counts them (by code point):
 * cutting by UTF-16 unit could leave half an emoji, which
 * `encodeURIComponent` refuses.
 */
function searchTerm(text: string, n = 100): string {
    return Array.from(text.replace(/\p{Cc}/gu, ' ').trim()).slice(0, n).join('');
}

/** A page of a talk's messages with the words, newest first (UNA's `search_convo_messages`). */
async function searchConvo(lot: string, term: string, start: number) {
    const params = { start, per_page: FOUND_PAGE };
    // una-rs searches for 2 to 100 characters; fewer find nothing.
    const words = searchTerm(term);
    if (!lot || Array.from(words).length < 2) return { code: 0, jots: [], params };
    const key = `${lot} ${words}`;
    const cursor = start > 0 ? moreFound.get(key) : null;
    if (start > 0 && !cursor) return { code: 0, jots: [], params };
    const r = await call<Page<RsMessage>>(
        `/conversations/${lot}/messages/search?q=${encodeURIComponent(words)}&limit=${FOUND_PAGE}${cursor ? `&cursor=${encodeURIComponent(cursor)}` : ''}`,
    );
    if (r.status !== 200 || !r.body) return refused(r.status);
    moreFound.set(key, r.body.next_cursor);
    // A full page with nothing after it would offer one more that comes back empty.
    const jots = r.body.items.map((m) => ({ id: m.id, message: m.body_html, added: unix(m.created_at), author_data: person(m.author) }));
    return { code: 0, jots, params: { start, per_page: r.body.next_cursor ? FOUND_PAGE : jots.length + 1 } };
}

/** The viewer has seen up to `id` of `conversation`; the badge follows. */
async function markRead(conversation: string, id: string) {
    await call(`/conversations/${conversation}/read`, 'POST', { message_id: id });
    void refreshUnread();
}

let onUnread: ((count: number) => void) | null = null;
/** Who shows the number of conversations with unread messages (the header's messenger badge). */
export function onUnreadConversations(cb: ((count: number) => void) | null) {
    onUnread = cb;
}
export async function refreshUnread() {
    const r = await call<{ unread: number }>('/me/messages/unread-count');
    if (r.status === 200 && r.body && onUnread) onUnread(r.body.unread);
}

/**
 * Answers one `bx_messenger` api.php call, or returns undefined for one this
 * module doesn't know (the caller then answers `{}` as for other UNA calls).
 */
export async function messengerFetch(url: string, body?: unknown): Promise<any | undefined> {
    const method = /[?&]r=bx_messenger\/([a-z_]+)/.exec(url)?.[1];
    if (!method) return undefined;
    const p = paramsOf(url);
    const data = await answer(method, p, body);
    return data === undefined ? undefined : { status: 200, data };
}

async function answer(method: string, p: any, body: unknown): Promise<any> {
    switch (method) {
        case 'get_convos_list': {
            // UNA's inbox, one-to-one talks, starred talks and saved messages.
            const group = p.group ?? 'inbox';
            const list = await listConvos(filterOf(group));
            return (group === 'direct' ? list.filter((c) => c.kind === 'direct') : list).map(toConvo);
        }
        case 'search_lots': {
            // By title or another member's name or handle, as una-rs finds them (up to 100 characters).
            const term = searchTerm(String(p.term ?? ''));
            const list = await listConvos(filterOf(p.group), term);
            return { lots: (p.group === 'direct' ? list.filter((c) => c.kind === 'direct') : list).map(toConvo) };
        }
        case 'get_convo_messages': {
            const lot = String(p.lot ?? '');
            if (!lot) return { jots: [], params: { start: 0, limit: PAGE } };
            if (p.area_type === 'saved') return savedJots(lot, Number(p.start));
            const first = !(Number(p.start) > 0);
            const cursor = first ? null : older.get(lot);
            if (!first && !cursor) return { jots: [], params: { start: Number(p.start), limit: PAGE } };
            const [page, convo] = await Promise.all([
                call<Page<RsMessage>>(`/conversations/${lot}/messages?limit=${PAGE}${cursor ? `&cursor=${encodeURIComponent(cursor)}` : ''}`),
                first ? call<RsConversation>(`/conversations/${lot}`) : Promise.resolve(null),
            ]);
            // The emoji the site offers, read with the first page shown.
            await loadOffered();
            if (page.status !== 200 || !page.body) return { jots: [], params: { start: 0, limit: PAGE } };
            older.set(lot, page.body.next_cursor);
            // una-rs pages newest first; UNA's list runs oldest first.
            const messages = page.body.items.filter((m) => !m.deleted).reverse();
            const read = convo?.body?.viewer.last_read_message_id ?? null;
            const unread = first ? messages.filter((m) => m.author?.id !== me && isLater(m.id, read)) : [];
            const newest = messages[messages.length - 1];
            if (first && newest && isLater(newest.id, read)) void markRead(lot, newest.id);
            return {
                jots: messages.map(toJot),
                params: { start: first ? 0 : Number(p.start), limit: PAGE },
                unread_jots: unread.length,
                last_unread_jot: unread[0]?.id ?? 0,
            };
        }
        case 'get_convo': {
            const r = await call<RsConversation>(`/conversations/${p.lot}`);
            if (r.status !== 200 || !r.body) return refused(r.status);
            const c = r.body;
            return { lot: { parts: c.member_count, messages: '', files: '', author_data: person(c.members.find((m) => m.id !== me) ?? c.members[0]) } };
        }
        case 'delete_convo':
        case 'leave_convo': {
            const r = await call(`/conversations/${p.lot}`, 'DELETE');
            void refreshUnread();
            return r.status < 300 ? {} : refused(r.status);
        }
        case 'star_convo':
        case 'mute_convo': {
            const key = method === 'star_convo' ? 'starred' : 'muted';
            const now = await call<RsConversation>(`/conversations/${p.lot}`);
            if (now.status !== 200 || !now.body) return refused(now.status);
            const value = !now.body.viewer[key];
            const r = await call(`/conversations/${p.lot}`, 'PATCH', { [key]: value });
            return r.status < 300 ? { code: 0, value: value ? 1 : 0 } : refused(r.status);
        }
        case 'clear_convo': {
            // For the viewer alone: the others keep their history.
            const lot = String(p.lot ?? '');
            if (!lot) return { code: 1 };
            const r = await call<RsConversation>(`/conversations/${lot}/clear`, 'POST');
            if (r.status >= 300) return refused(r.status);
            older.delete(lot);
            olderSaved.delete(lot);
            void refreshUnread();
            return { code: 0 };
        }
        case 'get_convo_settings':
        case 'save_convo_settings':
            return { code: 1, message: 'Not available on this site.' };
        case 'get_convo_files':
            return { files: [] };
        case 'search_convo_messages':
            return searchConvo(String(p.lot ?? ''), String(p.term ?? ''), Math.max(0, Number(p.start) || 0));
        case 'get_agents':
            return [];
        case 'search_users': {
            const term = String(p.term ?? '').trim();
            if (term.length < 2) return [];
            const r = await call<Profile[]>(`/search/profiles?q=${encodeURIComponent(term)}`);
            return (r.body ?? []).filter((x) => x.id !== me).map(person);
        }
        case 'get_parts_list': {
            const r = await call<RsConversation>(`/conversations/${p.lot}`);
            return (r.body?.members ?? []).filter((m) => m.id !== me).map(person);
        }
        case 'save_parts_list': {
            const wanted: string[] = (p.parts ?? []).map(String).filter((id: string) => id && id !== me);
            if (!p.lot_id) {
                const r = await call<RsConversation>('/conversations', 'POST', { member_ids: wanted });
                return r.status < 300 && r.body ? { code: 0, convo: toConvo(r.body) } : refused(r.status);
            }
            const now = await call<RsConversation>(`/conversations/${p.lot_id}`);
            if (now.status !== 200 || !now.body) return refused(now.status);
            const current = now.body.members.map((m) => m.id).filter((id) => id !== me);
            const added = wanted.filter((id) => !current.includes(id));
            const removed = current.filter((id) => !wanted.includes(id));
            if (added.length) {
                const r = await call(`/conversations/${p.lot_id}/members`, 'POST', { profile_ids: added });
                if (r.status >= 300) return refused(r.status);
            }
            for (const id of removed) await call(`/conversations/${p.lot_id}/members/${id}`, 'DELETE');
            const after = await call<RsConversation>(`/conversations/${p.lot_id}`);
            return after.body ? { code: 0, convo: toConvo(after.body) } : refused(after.status);
        }
        case 'remove_jot': {
            const r = await call(`/messages/${p.jot_id}`, 'DELETE');
            return r.status < 300 ? { code: 0 } : refused(r.status);
        }
        case 'react_jot':
        case 'jot_reaction': {
            // UNA's names: the jot, the emoji (or its code), add or remove.
            const jot = String(p.jot ?? p.jot_id ?? '');
            const emoji = String(p.emoji_id ?? p.emoji?.native ?? p.emoji ?? '');
            if (!jot || !emoji) return { code: 1 };
            return reactJot(jot, emoji, p.action ? String(p.action) : undefined);
        }
        case 'save_jot': {
            const jot = String(p.jot ?? p.jot_id ?? '');
            return jot ? saveJot(jot) : { code: 1 };
        }
        case 'get_send_form': {
            // The send and edit forms post here (`useFetchForm`); without a body, nothing to do.
            if (!body) return {};
            const text = field(body, 'message').trim();
            if (field(body, 'action') === 'edit') {
                const id = field(body, 'message_id');
                const r = await call<RsMessage>(`/messages/${id}`, 'PATCH', { text });
                return r.status < 300 && r.body
                    ? { jot_id: r.body.id, data: { action: 'edited', data: { jots: [toJot(r.body)] } } }
                    : { data: { action: 'added', data: { msg: refused(r.status).message } } };
            }
            const lot = field(body, 'id') || String(p.convo_id ?? p.id ?? '');
            // Uploads the composer made (`components/una-rs/messenger-composer.tsx`), comma-separated.
            const media = field(body, 'media_ids').split(',').filter(Boolean);
            if (!lot || (!text && !media.length)) return {};
            const reply = p.reply_id && String(p.reply_id) !== '0' ? String(p.reply_id) : undefined;
            const r = await call<RsMessage>(`/conversations/${lot}/messages`, 'POST', {
                ...(text ? { text } : {}),
                ...(media.length ? { media_ids: media } : {}),
                ...(reply ? { reply_to_id: reply } : {}),
            });
            if (r.status >= 300 || !r.body) return { data: { action: 'added', data: { msg: refused(r.status).message } } };
            return { jot_id: r.body.id, data: { action: 'added', data: { jots: [toJot(r.body)] } } };
        }
        default:
            return undefined;
    }
}

/**
 * una-rs's `messages.*` socket frames as the messenger's channel events:
 * `profile_<me>` refreshes the list, `convo_<id>` adds, edits or removes a
 * message in the open conversation (which is then read).
 */
export async function messengerRealtime(type: string, data: any) {
    const conversation = data?.conversation_id ? String(data.conversation_id) : '';
    if (!conversation || !me) return;
    const convoEvent = 'convo_' + conversation;
    switch (type) {
        case 'messages.created': {
            emit('bx_messenger', 'profile_' + me, { id: conversation, user_id: data.author_id });
            if (listening('bx_messenger', convoEvent)) {
                const m = await findMessage(String(data.message_id));
                if (m) {
                    emit('bx_messenger', convoEvent, { id: conversation, action: 'added', data: { jots: [toJot(m)] } });
                    if (m.author?.id !== me) void markRead(conversation, m.id);
                }
            } else {
                void refreshUnread();
            }
            break;
        }
        case 'messages.updated': {
            if (!listening('bx_messenger', convoEvent)) break;
            const m = await findMessage(String(data.message_id));
            if (m) emit('bx_messenger', convoEvent, { id: conversation, action: 'edited', data: { jots: [toJot(m)] } });
            break;
        }
        case 'messages.reacted': {
            // Counts as una-rs has them now, for any message of the open talk.
            if (!listening('bx_messenger', convoEvent)) break;
            const m = await findMessage(String(data.message_id));
            if (m) emit('bx_messenger', convoEvent, { id: conversation, action: 'edited', data: { jots: [toJot(m)] } });
            break;
        }
        case 'messages.deleted':
            emit('bx_messenger', convoEvent, { id: conversation, action: 'deleted', data: String(data.message_id) });
            emit('bx_messenger', 'profile_' + me, { id: conversation, user_id: '' });
            break;
        case 'messages.conversation':
            emit('bx_messenger', 'profile_' + me, { id: conversation, user_id: '' });
            void refreshUnread();
            break;
        case 'messages.read':
            if (String(data.profile_id) === me) void refreshUnread();
            break;
        case 'messages.cleared': {
            // The viewer cleared it on another device: what they had of it
            // up to that message goes, from an open talk too.
            const upTo = String(data.message_id);
            const open = listening('bx_messenger', convoEvent);
            for (const m of [...known.values()]) {
                if (m.conversation_id !== conversation || !idAtMost(m.id, upTo)) continue;
                known.delete(m.id);
                if (open) emit('bx_messenger', convoEvent, { id: conversation, action: 'deleted', data: m.id });
            }
            older.delete(conversation);
            olderSaved.delete(conversation);
            emit('bx_messenger', 'profile_' + me, { id: conversation, user_id: '' });
            void refreshUnread();
            break;
        }
        case 'messages.saved': {
            // Saved or unsaved on another device.
            const m = known.get(String(data.message_id));
            if (m) {
                const after = { ...m, viewer: { ...m.viewer, saved: Boolean(data.saved) } };
                remember(after);
                if (listening('bx_messenger', convoEvent)) emit('bx_messenger', convoEvent, { id: conversation, action: 'edited', data: { jots: [toJot(after)] } });
            }
            break;
        }
    }
}
