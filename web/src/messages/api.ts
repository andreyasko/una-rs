/**
 * The routes of una-rs's messages the messenger calls, in one place
 * (modules/messages). Every write goes through `send` (app/send.ts): an
 * Idempotency-Key made once for the press, the CSRF token, the retries. A
 * message's own key is the caller's (`sendKeyed`), made when it is written,
 * so Try again sends it with the same key and it is never sent twice.
 * Typing is the one write sent once, with no retry: it isn't worth one.
 */
import { csrf, get, PREFIX, type Schemas } from '../app/api';
import { queue, send } from '../app/send';

/** A key for a message's intent, made when it is written (app/send.ts). */
export { newKey } from '../app/send';
import type { Conversation, Message } from './model';
import type { Filter } from './routes';

const id = encodeURIComponent;

type Page<T> = { items: T[]; next_cursor?: string | null };

export const inbox = (filter: Filter, q: string, cursor: string | null) => {
    const p = new URLSearchParams({ limit: '20' });
    if (filter !== 'all') p.set('filter', filter);
    if (q) p.set('q', q);
    if (cursor) p.set('cursor', cursor);
    return get<Page<Conversation>>(`/conversations?${p.toString()}`);
};
/** The conversations holding the viewer's saved messages, to name each saved message's (`filter=saved`). */
export const savedIn = () => get<Page<Conversation>>('/conversations?filter=saved&limit=100');
export const conversation = (c: string) => get<Conversation>(`/conversations/${id(c)}`);
/** The direct conversation with `profile`, or a 404 when the two have none: nothing is made. */
export const direct = (profile: string) => get<Conversation>(`/conversations/direct/${id(profile)}`);
export const members = (c: string, cursor: string | null, limit = 50) =>
    get<Page<Schemas['ConversationMember']>>(`/conversations/${id(c)}/members?limit=${limit}${cursor ? `&cursor=${id(cursor)}` : ''}`);
/** A conversation's messages with the words, newest first (`searchMessages`). */
export const search = (c: string, q: string, cursor: string | null) =>
    get<Page<Message>>(`/conversations/${id(c)}/messages/search?q=${id(q)}&limit=20${cursor ? `&cursor=${id(cursor)}` : ''}`);

/** A page of history: newest first going back (`older`), or oldest first after `from` (`newer`). */
export const history = (c: string, o: { from?: string | null; order?: 'older' | 'newer'; cursor?: string | null; limit?: number }) => {
    const p = new URLSearchParams({ limit: String(o.limit ?? 30) });
    if (o.cursor) p.set('cursor', o.cursor);
    else {
        if (o.from) p.set('from', o.from);
        if (o.order === 'newer') p.set('order', 'newer');
    }
    return get<Page<Message>>(`/conversations/${id(c)}/messages?${p.toString()}`);
};
export const message = (m: string) => get<Message>(`/messages/${id(m)}`);
export const reactions = () => get<string[]>('/messages/reactions');
/** The viewer's saved messages, the latest saved first: every conversation's, or one's. */
export const saved = (cursor: string | null, conversation?: string) =>
    get<Page<Message>>(`/me/saved-messages?limit=20${conversation ? `&conversation_id=${id(conversation)}` : ''}${cursor ? `&cursor=${id(cursor)}` : ''}`);
export const people = (q: string) => get<Schemas['Profile'][]>(`/search/profiles?q=${id(q)}&limit=8`);

/**
 * Sends a message through the outbox (app/send.ts's `queue`, docs/web-offline.md, "The outbox"): kept and sent once
 * the network is back when there is none, drawn meanwhile from what the writer kept (`meta`).
 */
export const queueMessage = (c: string, body: unknown, meta: unknown) => queue<Message>('POST', `/conversations/${id(c)}/messages`, body, { meta });
/** Sends a message with the key it was written with; the same key again is the same message. */
export const sendMessage = (c: string, body: unknown, key: string) => send<Message>('POST', `/conversations/${id(c)}/messages`, body, key);
/** Starts a conversation with its first message, keyed as a message is. */
export const start = (body: unknown, key: string) => send<Conversation>('POST', '/conversations', body, key);
export const edit = (m: string, text: string) => send<Message>('PATCH', `/messages/${id(m)}`, { text });
export const remove = (m: string) => send('DELETE', `/messages/${id(m)}`);
export const react = (m: string, emoji: string) => send('PUT', `/messages/${id(m)}/reactions/${id(emoji)}`);
export const unreact = (m: string, emoji: string) => send('DELETE', `/messages/${id(m)}/reactions/${id(emoji)}`);
export const save = (m: string) => send('PUT', `/messages/${id(m)}/save`);
export const unsave = (m: string) => send('DELETE', `/messages/${id(m)}/save`);
export const read = (c: string, m: string) => send('POST', `/conversations/${id(c)}/read`, { message_id: m });
export const update = (c: string, changes: { muted?: boolean; starred?: boolean; title?: string | null }) => send<Conversation>('PATCH', `/conversations/${id(c)}`, changes);
export const addMembers = (c: string, profiles: string[]) => send<Conversation>('POST', `/conversations/${id(c)}/members`, { profile_ids: profiles });
export const removeMember = (c: string, profile: string) => send('DELETE', `/conversations/${id(c)}/members/${id(profile)}`);
/** The viewer's history of it starts after its newest message; the others keep theirs. */
export const clear = (c: string) => send<Conversation>('POST', `/conversations/${id(c)}/clear`);
/** Leaves a group or a talk, hides a direct conversation until its next message. */
export const leave = (c: string) => send('DELETE', `/conversations/${id(c)}`);
export const openGroupChat = (g: string) => send<Conversation>('PUT', `/groups/${id(g)}/conversation`);
export const openEventChat = (e: string) => send<Conversation>('PUT', `/events/${id(e)}/conversation`);

/** Says the viewer is typing: once, no key, no retry; a failure is nobody's business. */
export function typing(c: string): void {
    const token = csrf();
    void fetch(`${PREFIX}/conversations/${id(c)}/typing`, {
        method: 'POST',
        credentials: 'same-origin',
        headers: { accept: 'application/json', ...(token ? { 'x-csrf-token': token } : {}) },
    }).catch(() => {});
}
