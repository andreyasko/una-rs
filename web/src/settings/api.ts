/**
 * What settings read from una-rs (docs/web-member-settings.md): the
 * account's links to sign-in providers, kept for the tab (the confirm
 * dialog reads them too, so it is small and imports nothing of settings'),
 * the sessions, the address with its pending change, the site's
 * `settings` menu; the acting profile's privacy (its edit form, with the
 * audiences chosen) and its default audience for new posts; the people it
 * blocks, mutes and hid from People, a page at a time; the new profile's
 * form. Writes go through app/send.ts, in the sections.
 */
import { createSignal } from 'solid-js';
import { get, type Schemas } from '../app/api';

export type Link = Schemas['ExternalIdentityLink'];
export type Session = Schemas['SessionSummary'];
export type AccountEmail = Schemas['AccountEmail'];
export type Connected = Schemas['Connected'];
export type Form = Schemas['Form'];
export type ContentDefaults = Schemas['ContentDefaults'];
export type MyExport = Schemas['MyExport'];
export type DataExport = Schemas['DataExport'];
/** The acting profile's three lists of people on Blocked and muted, and the routes they are read and undone at. */
export type PeopleList = 'blocks' | 'mutes' | 'dismissed';

const [links, setLinks] = createSignal<Link[] | null>(null);
/** The account's links as last asked, null until they have come. */
export { links };

let asking: Promise<Link[]> | null = null;
let account: string | null = null;

/** Asks once for the tab (again with `fresh`, after a change, or for another account). */
export function loadLinks(owner: string, fresh = false): Promise<Link[]> {
    if (owner !== account) {
        account = owner;
        asking = null;
        setLinks(null);
    }
    if (!asking || fresh) {
        const mine = (asking = get<Link[]>('/me/external-identities').then(
            (l) => {
                if (asking === mine) setLinks(l);
                return l;
            },
            (e) => {
                if (asking === mine) asking = null;
                throw e;
            },
        ));
    }
    return asking;
}

export const loadSessions = (): Promise<Session[]> => get<Session[]>('/me/sessions');
export const loadEmail = (): Promise<AccountEmail> => get<AccountEmail>('/me/email');
export const loadMenu = (): Promise<Schemas['Menu']> => get<Schemas['Menu']>('/layout/menus/settings');

/** A page of one of the acting profile's lists, newest first. */
export const loadPeople = (list: PeopleList, cursor: string | null): Promise<Schemas['Page_Connected']> =>
    get<Schemas['Page_Connected']>(`/me/${list}?limit=20${cursor ? `&cursor=${encodeURIComponent(cursor)}` : ''}`);
/** A profile's edit form: its audiences, and its fields' with the audience chosen for each value (`<field>.audience`). */
export const loadProfileForm = (profile: string): Promise<Form> => get<Form>(`/forms/identity.profile?id=${encodeURIComponent(profile)}`);
export const loadNewProfileForm = (): Promise<Form> => get<Form>('/forms/identity.new_profile');
export const loadContentDefaults = (): Promise<ContentDefaults> => get<ContentDefaults>('/me/content-defaults');
/** The account's latest export of its data, with a download link that works for minutes when it's ready: asked again for each download. */
export const loadExport = (): Promise<MyExport> => get<MyExport>('/me/export');
