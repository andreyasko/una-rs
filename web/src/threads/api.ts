/**
 * The routes of threads (`/api/v1/threads`), in one place. A write goes
 * through `send` (app/send.ts): its Idempotency-Key, made once for the press,
 * keeps a message whose answer was lost from being posted twice.
 */
import { get, type Schemas } from '../app/api';
import { send } from '../app/send';
import type { Channel, InPlace, Message, MessagePage, Query, SummaryPage } from './model';

export type NewChannel = Schemas['NewThreadChannel'];
export type ChannelChanges = Schemas['ThreadChannelChanges'];

const id = encodeURIComponent;
/** As many as a page of channels or messages may have. */
const CHANNELS = 100;
const at = (cursor: string | null) => (cursor ? `cursor=${id(cursor)}` : '');

export const channels = (group: string, archived: boolean, cursor: string | null) =>
    get<Schemas['Page_ThreadChannel']>(`/threads/channels?context_id=${id(group)}&archived=${archived}&limit=${CHANNELS}&${at(cursor)}`);
export const channel = (c: string) => get<Channel>(`/threads/channels/${id(c)}`);
export const makeChannel = (channel: NewChannel) => send<Channel>('POST', '/threads/channels', channel);
export const changeChannel = (channel: string, changes: ChannelChanges) => send<Channel>('PATCH', `/threads/channels/${id(channel)}`, changes);
export const followChannel = (channel: string, on: boolean) => send(on ? 'PUT' : 'DELETE', `/threads/channels/${id(channel)}/follow`);

/** The page the change stream holds as `threads`. */
const THREADS = 30;
/** The threads of the viewer's groups, the last answered first. */
export const all = ({ filter, group }: Query, cursor: string | null) => get<SummaryPage>(`/threads?limit=${THREADS}&filter=${filter}${group === null ? '' : `&context_id=${id(group)}`}&${at(cursor)}`);
/** Read as far as `activeAt`, the thread's own `active_at` as the API sent it: through a `Date` it would lose its last digits. */
export const markRead = (thread: string, activeAt: string) => send('PUT', `/threads/messages/${id(thread)}/read`, { active_at: activeAt });
export const markAllRead = () => send('POST', '/threads/read');

/** A channel's threads, newest first. */
export const threads = (channel: string, cursor: string | null) => get<MessagePage>(`/threads/channels/${id(channel)}/messages?${at(cursor)}`);
/** A message's own replies, oldest first. */
export const replies = (message: string, cursor: string | null) => get<MessagePage>(`/threads/messages/${id(message)}/replies?${at(cursor)}`);
export const message = (m: string) => get<InPlace>(`/threads/messages/${id(m)}`);

type Writing = { body_html: string; media_ids: string[] };
export const start = (channel: string, writing: Writing) => send<Message>('POST', `/threads/channels/${id(channel)}/messages`, writing);
export const reply = (to: string, writing: Writing) => send<Message>('POST', `/threads/messages/${id(to)}/replies`, writing);
/** `revision` is the one the edit was made from: another's edit since is `409 revision_conflict`. */
export const edit = (m: string, revision: number, body_html: string) => send<Message>('PATCH', `/threads/messages/${id(m)}`, { expected_revision: revision, body_html });
export const remove = (m: string) => send('DELETE', `/threads/messages/${id(m)}`);
export const follow = (m: string, on: boolean) => send(on ? 'PUT' : 'DELETE', `/threads/messages/${id(m)}/follow`);
