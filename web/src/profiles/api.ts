/**
 * The routes a profile's page uses, in one place. Every write goes through
 * `send` (app/send.ts): an Idempotency-Key made once for the press, the
 * CSRF token, and the retries.
 */
import { get, type Schemas } from '../app/api';
import { send } from '../app/send';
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
export const search = (q: string) => get<ProfileRow[]>(`/search/profiles?q=${id(q)}`);

/** A press on the header: follow, friend, mute or block and their undoing. */
export function act(profile: string, action: Action): Promise<unknown> {
    const r = route(action);
    return send(r.method, `/profiles/${id(profile)}/${r.path}`);
}

export const update = (profile: string, body: Record<string, unknown>) => send<Profile>('PATCH', `/profiles/${id(profile)}`, body);
export const setPicture = (profile: string, which: 'avatar' | 'cover', media: string) => send<Profile>('PUT', `/profiles/${id(profile)}/${which}`, { media_id: media });
export const clearPicture = (profile: string, which: 'avatar' | 'cover') => send<Profile>('DELETE', `/profiles/${id(profile)}/${which}`);
export const setFeatured = (profile: string, on: boolean) => send(on ? 'PUT' : 'DELETE', `/profiles/${id(profile)}/featured`);
