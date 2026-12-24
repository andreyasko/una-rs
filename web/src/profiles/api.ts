/**
 * The routes a profile's page uses, in one place. Every write goes through
 * `send` (app/send.ts): an Idempotency-Key made once for the press, the
 * CSRF token, and the retries.
 */
import { get, type Schemas } from '../app/api';
import { dismiss } from '../app/outbox';
import { queue, send } from '../app/send';
import { route, type Action } from './logic';

export type Profile = Schemas['Profile'];
/** A profile as a row of People or search: with what its row offers the viewer. */
export type ProfileRow = Schemas['ProfileRow'];
export type Connections = Schemas['Connections'];
export type Connected = Schemas['Connected'];
export type ProfileInfo = Schemas['ProfileInfo'];
export type Form = Schemas['Form'];

const id = encodeURIComponent;

export const connections = (profile: string) => get<Connections>(`/profiles/${id(profile)}/connections`);
export const info = (profile: string) => get<ProfileInfo>(`/profiles/${id(profile)}/info`);
export const editForm = (profile: string) => get<Form>(`/forms/identity.profile?id=${id(profile)}`);

/** What `act` answers for a follow the outbox kept for later (offline). */
export const QUEUED = Symbol('queued');

/**
 * A press on the header: follow, friend, mute or block and their undoing. Following and unfollowing go through the
 * outbox (docs/web-offline.md, "The outbox"), so they can be made offline; a refusal of the first try throws.
 */
export async function act(profile: string, action: Action): Promise<unknown> {
    const r = route(action);
    const path = `/profiles/${id(profile)}/${r.path}`;
    if (action !== 'follow' && action !== 'unfollow') return send(r.method, path);
    const q = await queue(r.method, path);
    try {
        return 'queued' in (await q.first) ? QUEUED : undefined;
    } catch (e) {
        dismiss(q.key);
        throw e;
    }
}

export const update = (profile: string, body: Record<string, unknown>) => send<Profile>('PATCH', `/profiles/${id(profile)}`, body);
export const setPicture = (profile: string, which: 'avatar' | 'cover', media: string) => send<Profile>('PUT', `/profiles/${id(profile)}/${which}`, { media_id: media });
export const clearPicture = (profile: string, which: 'avatar' | 'cover') => send<Profile>('DELETE', `/profiles/${id(profile)}/${which}`);
export const setFeatured = (profile: string, on: boolean) => send(on ? 'PUT' : 'DELETE', `/profiles/${id(profile)}/featured`);

type Tab = Schemas['ProfileTab'];
/** The tabs a profile's owner or a group's admins add to its page (tab-menus.tsx). */
export const addTab = (profile: string, tab: Schemas['NewProfileTab']) => send<Tab>('POST', `/profiles/${id(profile)}/tabs`, tab);
export const changeTab = (profile: string, tab: string, changes: Schemas['ProfileTabChange']) => send<Tab>('PATCH', `/profiles/${id(profile)}/tabs/${id(tab)}`, changes);
export const orderTabs = (profile: string, ids: string[]) => send('PUT', `/profiles/${id(profile)}/tabs`, { ids });
export const removeTab = (profile: string, tab: string) => send('DELETE', `/profiles/${id(profile)}/tabs/${id(tab)}`);
