/**
 * The frame's navigation (`GET /layout/navigation`): how the site lays it
 * out on each screen size for this viewer (members and guests have their
 * own) and the main menu's, the phone bar's, the account's and the footer's
 * menus for this viewer, all from the `navigation` settings group and the menus Studio's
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
import { embeddedArrangement } from './embedded';
import { recall } from './storage';

export type ItemCount = { source: 'badge'; badge: string } | { source: 'studio_notices'; fields: string[] };
export type NavLink = Schemas['MenuLink'] & { count?: ItemCount | null };
export type NavItem = NavLink & { children: NavLink[] };
export type NavMenu = { name: string; items: NavItem[] };
/** Which way the navigation runs on a screen size: a sidebar (a drawer on phones), or the top bar. */
export type NavOrientation = 'vertical' | 'horizontal';
/** How the viewer's screens lay out the navigation: desktops (1024 px and wider), tablets, phones, and the phone bar. */
export type NavArrangement = { desktop: NavOrientation; tablet: NavOrientation; phone: NavOrientation; phone_bar: boolean };
/** How much of the site's footer the viewer sees (frame/footer.tsx). */
export type FooterStyle = 'full' | 'compact' | 'none';
/** How far the top bar's content spreads: the window's width, or a 1280 px column as a website's header. */
export type HeaderWidth = 'full' | 'contained';
export type Navigation = {
    layout: 'rail' | 'top';
    arrangement?: NavArrangement;
    bar_items: number;
    rail: NavMenu;
    bar: NavMenu;
    account: NavMenu;
    /** What the viewer can make, behind the sidebar's Create button (frame/create-menu.tsx); absent from a server before it. */
    add?: NavMenu;
    /** The footer's menu and how much of it this viewer sees; absent from a server before the footer. */
    footer?: NavMenu;
    footer_style?: FooterStyle;
    /** The bar's width for this viewer; absent from a server before it. */
    header_width?: HeaderWidth;
};

/** The members' arrangement when the site's isn't known: a sidebar everywhere, a drawer on phones, and the phone bar. */
const MEMBERS: NavArrangement = { desktop: 'vertical', tablet: 'vertical', phone: 'vertical', phone_bar: true };
/** An answer from before arrangements: its one layout on every screen, the phone bar with the rail as it had. */
const fromLayout = (l: 'rail' | 'top'): NavArrangement =>
    l === 'top' ? { desktop: 'horizontal', tablet: 'horizontal', phone: 'horizontal', phone_bar: false } : MEMBERS;

const [navigation, setNavigation] = createSignal<Navigation | null>(null);
export { navigation };

/** Whether this browser folded the rail to its icons: the frame keeps its room to match before the rail's code comes. */
const [folded, setFolded] = createSignal(recall('una.rail') === 'icons');
export { folded, setFolded };

/** The arrangement for this viewer: the site's, the one the page carried before it is known, the members' when neither. */
export const arrangement = (): NavArrangement => {
    const n = navigation();
    if (n) return n.arrangement ?? fromLayout(n.layout);
    return embeddedArrangement() ?? MEMBERS;
};
/** Whether any screen runs the navigation this way: its part is drawn, and CSS shows it on the screens that do. */
export const runs = (o: NavOrientation) => {
    const a = arrangement();
    return a.desktop === o || a.tablet === o || a.phone === o;
};

let asking = 0;
/** Asks once; a later call wins over an earlier one still asking. */
export async function loadNavigation(signal?: AbortSignal): Promise<void> {
    const mine = ++asking;
    const n = await get<Navigation>('/layout/navigation', signal);
    // The same menus again (asked when the tab comes back) draw nothing anew: a row under the pointer stays that row.
    if (mine === asking && JSON.stringify(n) !== JSON.stringify(navigation())) setNavigation(n);
}

/** The navigation as the browser kept it, for a page opened offline (app/offline.tsx); an answer later replaces it. */
export const adoptNavigation = (n: Navigation) => void setNavigation(n);

/** Asks until it answers (boot.ts), as after a sign-in or a switch of profile. */
export const reloadNavigation = () => patiently(loadNavigation).catch(() => {});
