/**
 * What settings read from una-rs (docs/web-member-settings.md): the
 * account's links to sign-in providers, kept for the tab (the confirm
 * dialog reads them too, so it is small and imports nothing of settings'),
 * the sessions, the address with its pending change, and the site's
 * `settings` menu. Writes go through app/send.ts, in the sections.
 */
import { createSignal } from 'solid-js';
import { get, type Schemas } from '../app/api';

export type Link = Schemas['ExternalIdentityLink'];
export type Session = Schemas['SessionSummary'];
export type AccountEmail = Schemas['AccountEmail'];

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
