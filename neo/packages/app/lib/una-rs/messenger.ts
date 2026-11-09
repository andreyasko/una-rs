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
 */
import { emit, listening } from './bus';
import { unaRsRequest } from './http';
import { imageUrl, paths } from './client';

/** Messages per page: one screen and a half. */
const PAGE = 30;
/** Conversations a search looks through. */
const SEARCH_POOL = 50;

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
    viewer: { role: 'owner' | 'member'; muted: boolean; starred: boolean; last_read_message_id: string | null };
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
    created_at: string;
    edited_at: string | null;
    deleted: boolean;
    viewer: { can_edit: boolean; can_delete: boolean };
};

type Page<T> = { items: T[]; next_cursor: string | null };

/** Older pages of each open conversation: where the last one ended. */
const older = new Map<string, string | null>();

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
    return {
        id: m.id,
        message: m.body_html,
        text: m.text,
        created: unix(m.created_at),
        lot_id: m.conversation_id,
        lot_hash: m.conversation_id,
        reply: m.reply_to?.id ?? 0,
        reply_message: m.reply_to ? escapeHtml(m.reply_to.text) : '',
        saved: 0,
        files: m.media.filter((x) => x.kind !== 'file').map((x) => ({ id: x.id, src: mediaSrc(x), url: mediaSrc(x) })),
        menu: { items },
        author_data: person(m.author),
    };
}

async function call<T>(path: string, method?: 'POST' | 'PATCH' | 'DELETE', body?: unknown) {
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
    if (c.kind === 'group' && c.viewer.role === 'owner') items.push({ name: 'add_participants', title: 'Edit participants list' });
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

async function listConvos(filter: 'all' | 'unread' | 'starred', limit = PAGE): Promise<RsConversation[]> {
    const r = await call<Page<RsConversation>>(`/conversations?filter=${filter}&limit=${limit}`);
    return r.status === 200 && r.body ? r.body.items : [];
}

/** The newest messages, to find one the socket named. */
async function findMessage(conversation: string, id: string): Promise<RsMessage | null> {
    const r = await call<Page<RsMessage>>(`/conversations/${conversation}/messages?limit=10`);
    return r.body?.items.find((m) => m.id === id) ?? null;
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
            if (group === 'saved') return [];
            const list = await listConvos(group === 'favorites' ? 'starred' : 'all');
            return (group === 'direct' ? list.filter((c) => c.kind === 'direct') : list).map(toConvo);
        }
        case 'search_lots': {
            const term = String(p.term ?? '').toLowerCase();
            const list = await listConvos(p.group === 'favorites' ? 'starred' : 'all', SEARCH_POOL);
            const lots = list.filter((c) => (c.title ?? '').toLowerCase().includes(term) || names(c).toLowerCase().includes(term));
            return { lots: lots.map(toConvo) };
        }
        case 'get_convo_messages': {
            const lot = String(p.lot ?? '');
            if (!lot || p.area_type === 'saved') return { jots: [], params: { start: 0, limit: PAGE } };
            const first = !(Number(p.start) > 0);
            const cursor = first ? null : older.get(lot);
            if (!first && !cursor) return { jots: [], params: { start: Number(p.start), limit: PAGE } };
            const [page, convo] = await Promise.all([
                call<Page<RsMessage>>(`/conversations/${lot}/messages?limit=${PAGE}${cursor ? `&cursor=${encodeURIComponent(cursor)}` : ''}`),
                first ? call<RsConversation>(`/conversations/${lot}`) : Promise.resolve(null),
            ]);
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
        case 'clear_convo':
        case 'get_convo_settings':
        case 'save_convo_settings':
            return { code: 1, message: 'Not available on this site.' };
        case 'get_convo_files':
            return { files: [] };
        case 'search_convo_messages':
            return { jots: [] };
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
        case 'save_jot':
            return { code: 1, message: 'Not available on this site.' };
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
                const m = await findMessage(conversation, String(data.message_id));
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
            const m = await findMessage(conversation, String(data.message_id));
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
    }
}
