/**
 * Which of settings' addresses is which (docs/web-member-settings.md,
 * "The proposed structure"): `/settings` (the list, and the checkup), each
 * section under it, and `/confirm`, the page a mailed confirmation links
 * to. The member's page reads it on every address to know when to hand the
 * page to the settings chunk, so it is apart from the rest and tiny.
 * Pure, with no imports: scripts/test-settings.mjs runs it in Node.
 *
 * Only the sections this app has built are here: privacy, blocked and
 * muted, your profiles and your data come with stage 4l, and until then
 * they are neither in the list nor answered (the gate's default list
 * leaves their addresses out).
 */

export type SectionId = 'account' | 'security' | 'notifications';
/** Whose a section is: the account's whichever profile acts, or the acting profile's. */
export type Group = 'account' | 'profile';

export type Section = {
    id: SectionId;
    path: string;
    group: Group;
    /** Its name in the list, the pane's heading and the palette (`web.settings.section.<id>`). */
    label: string;
    /** The palette's words for it besides its name (`web.settings.section.<id>.keywords`, comma-separated). */
    keywords: string;
    /** Its icon in the list, a name frame/nav's icons know. */
    icon: string;
};

const section = (id: SectionId, group: Group, icon: string): Section => ({
    id,
    path: `/settings/${id}`,
    group,
    label: `web.settings.section.${id}`,
    keywords: `web.settings.section.${id}.keywords`,
    icon,
});

/** The sections in the list's order: the account's, then the acting profile's. */
export const SECTIONS: readonly Section[] = [section('account', 'account', 'user'), section('security', 'account', 'key-round'), section('notifications', 'profile', 'bell')];

/** NEO's settings pages (the layout's seeded `settings` menu), and the section their job went to here. */
export const OLD_ADDRESSES: Readonly<Record<string, string>> = {
    '/settings/password': '/settings/security',
    '/settings/sessions': '/settings/security',
    '/settings/delete': '/settings/data',
};

export type Screen =
    /** `/settings`: the list, and the checkup (the pane on wide screens, above the list on phones). */
    | { kind: 'index' }
    /** A section; `moved` when the address was NEO's and the page should take the section's own. */
    | { kind: 'section'; id: SectionId; moved: boolean }
    /** `/confirm?token=`: the mailed confirmation's page. */
    | { kind: 'confirm'; token: string };

const trim = (path: string) => (path.length > 1 ? path.replace(/\/+$/, '') : path);

/** The settings screen at `path` (with `search`, the query), or null for any other address. */
export function settingsAt(path: string, search = ''): Screen | null {
    const p = trim(path);
    if (p === '/confirm') return { kind: 'confirm', token: (new URLSearchParams(search).get('token') ?? '').trim().slice(0, 512) };
    if (p === '/settings') return { kind: 'index' };
    const to = OLD_ADDRESSES[p];
    const at = SECTIONS.find((s) => s.path === (to ?? p));
    return at ? { kind: 'section', id: at.id, moved: to !== undefined } : null;
}

/**
 * Whether a link of the site's `settings` menu is the app's own: everything under `/settings` is (a section, NEO's
 * page for one, or one stage 4l builds). The others, a module's page elsewhere, are listed after the sections.
 */
export function known(path: string): boolean {
    const p = trim(path.split(/[?#]/)[0] ?? '');
    return p === '/settings' || p.startsWith('/settings/');
}

export const sectionOf = (id: SectionId): Section => SECTIONS.find((s) => s.id === id)!;
