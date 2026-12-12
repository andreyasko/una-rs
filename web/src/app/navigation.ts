/**
 * The frame's navigation (`GET /layout/navigation`): which layout the site
 * chose and the rail's, the phone bar's and the account's menus for this
 * viewer, all from the `navigation` settings group and the menus Studio's
 * Navigation edits, never from a list in the app. Asked at boot with the
 * rest (boot.ts's time limit and retries) and again when who is signed in
 * changes, as `visible_to` makes each menu the viewer's.
 *
 * The types are written out until `una-rs-client` is regenerated from this
 * openapi.json (the coordinator's step): then `Schemas['Navigation']`.
 */
import { createSignal } from 'solid-js';
import { get, type Schemas } from './api';
import { patiently } from './boot';
import { embeddedNavLayout } from './embedded';
import { recall } from './storage';

export type ItemCount = { source: 'badge'; badge: string } | { source: 'studio_notices'; fields: string[] };
export type NavLink = Schemas['MenuLink'] & { count?: ItemCount | null };
export type NavItem = NavLink & { children: NavLink[] };
export type NavMenu = { name: string; items: NavItem[] };
export type Navigation = { layout: 'rail' | 'top'; bar_items: number; rail: NavMenu; bar: NavMenu; account: NavMenu };

const [navigation, setNavigation] = createSignal<Navigation | null>(null);
export { navigation };

/** Whether this browser folded the rail to its icons: the frame keeps its room to match before the rail's code comes. */
const [folded, setFolded] = createSignal(recall('una.rail') === 'icons');
export { folded, setFolded };

/** The layout before the site's is known, and when it never comes. */
export const layout = () => navigation()?.layout ?? embeddedNavLayout() ?? 'rail';

let asking = 0;
/** Asks once; a later call wins over an earlier one still asking. */
export async function loadNavigation(signal?: AbortSignal): Promise<void> {
    const mine = ++asking;
    const n = await get<Navigation>('/layout/navigation', signal);
    if (mine === asking) setNavigation(n);
}

/** The navigation as the browser kept it, for a page opened offline (app/offline.tsx); an answer later replaces it. */
export const adoptNavigation = (n: Navigation) => void setNavigation(n);

/** Asks until it answers (boot.ts), as after a sign-in or a switch of profile. */
export const reloadNavigation = () => patiently(loadNavigation).catch(() => {});
