/**
 * The routes of una-rs's groups the member app calls, in one place. Every
 * write goes through `send` (app/send.ts): an Idempotency-Key made once for
 * the press, the CSRF token, the retries. Making an invite link is
 * `x-una-secret` (its token is shown once), so it carries no key and isn't
 * sent again by itself (`UNKEYED`).
 */
import { get, type Schemas } from '../app/api';
import { send } from '../app/send';
import type { ContentKind, Details, Group, Member, MemberStatus, Role } from './model';
import { contentPath } from './model';

const id = encodeURIComponent;

export const group = (g: string) => get<Group>(`/groups/${id(g)}`);
export const browse = (q: string, cursor: string | null) => {
    const p = new URLSearchParams({ limit: '20' });
    if (q) p.set('q', q);
    if (cursor) p.set('cursor', cursor);
    return get<Schemas['Page_Group']>(`/groups?${p.toString()}`);
};
export const mine = () => get<Group[]>('/me/groups');
export const members = (g: string, status: MemberStatus, cursor: string | null) =>
    get<Schemas['Page_Member']>(`/groups/${id(g)}/members?status=${status}&limit=20${cursor ? `&cursor=${id(cursor)}` : ''}`);
export const content = (kind: ContentKind, g: string, cursor: string | null) => get<{ items: Record<string, unknown>[]; next_cursor: string | null }>(contentPath(kind, g, cursor));
export const people = (q: string) => get<Schemas['Profile'][]>(`/search/profiles?q=${id(q)}`);

export const create = (details: Partial<Details> & { handle?: string | null }) => send<Group>('POST', '/groups', details);
export const update = (g: string, details: Partial<Details>) => send<Group>('PATCH', `/groups/${id(g)}`, details);
export const remove = (g: string) => send('DELETE', `/groups/${id(g)}`);

export const join = (g: string, token?: string) => send<Schemas['JoinResult']>('POST', `/groups/${id(g)}/membership`, token ? { token } : {});
export const leave = (g: string) => send('DELETE', `/groups/${id(g)}/membership`);

export const approve = (g: string, p: string) => send('POST', `/groups/${id(g)}/members/${id(p)}/approve`);
export const removeMember = (g: string, p: string) => send('DELETE', `/groups/${id(g)}/members/${id(p)}`);
export const setRole = (g: string, p: string, role: Exclude<Role, 'owner'>) => send('PUT', `/groups/${id(g)}/members/${id(p)}/role`, { role });
export const ban = (g: string, p: string) => send('POST', `/groups/${id(g)}/members/${id(p)}/ban`);
export const unban = (g: string, p: string) => send('DELETE', `/groups/${id(g)}/members/${id(p)}/ban`);
export const transfer = (g: string, p: string) => send<Group>('POST', `/groups/${id(g)}/transfer`, { profile_id: p });

export const invite = (g: string, p: string) => send('POST', `/groups/${id(g)}/invitations`, { profile_id: p });
export const makeLink = (g: string, body: { max_uses?: number; days?: number }) => send<Schemas['InviteLink']>('POST', `/groups/${id(g)}/invite-links`, body);
export const revokeLink = (g: string, link: string) => send('DELETE', `/groups/${id(g)}/invite-links/${id(link)}`);

/** Opens the group's conversation for the viewer (it is made the first time a member asks), for the messenger to show. */
export const conversation = (g: string) => send<Schemas['Conversation']>('PUT', `/groups/${id(g)}/conversation`);

export type { Member };
