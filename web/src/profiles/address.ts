/**
 * Which part of a profile an address shows, and the address of each: a
 * section is a path under the profile's page (`/people/12/followers`,
 * `/organizations/7/content?kind=photos`), the page being its type's
 * (`profilePath`). On its own, as the member's page reads it to know which
 * layout page an address is and whether the timeline gives way to a
 * section, and a module of its own so that page doesn't carry the rest of
 * logic.ts.
 */
import { profilePaths } from '../app/embedded';

export const SECTIONS = ['about', 'content', 'followers', 'following', 'friends'] as const;
export type Section = (typeof SECTIONS)[number];
/** The kinds a profile's content is listed by, each its module's list with `author=`. */
export const CONTENT_KINDS = ['posts', 'discussions', 'photos', 'videos', 'files', 'events', 'albums'] as const;
export type ContentKind = (typeof CONTENT_KINDS)[number];

/** Whether `segment` starts a person's or an organization's pages, or another type's a module adds; a group's sections are the groups' own (groups/routes.ts). */
const profileSegment = (segment: string): boolean => {
    const paths = profilePaths();
    return segment !== paths.group && Object.values(paths).includes(segment);
};

/**
 * The profile's page and the section an address names: `/people/12/followers` is `/people/12`'s Followers, and
 * `?kind=` the content's kind. Null for any other address, the profile's page itself included (its timeline).
 */
export function sectionAt(pathname: string, search: string): { page: string; section: Section; kind: ContentKind } | null {
    const parts = pathname.replace(/\/+$/, '').split('/');
    if (parts.length !== 4 || parts[0] !== '' || !profileSegment(parts[1]!) || !/^\d+$/.test(parts[2]!)) return null;
    const s = parts[3]!;
    if (!(SECTIONS as readonly string[]).includes(s)) return null;
    const k = new URLSearchParams(search).get('kind');
    const kind = k && (CONTENT_KINDS as readonly string[]).includes(k) ? (k as ContentKind) : 'posts';
    return { page: `/${parts[1]}/${parts[2]}`, section: s as Section, kind };
}

/** The layout's page an address is: a section's is its profile's page, any other address its own. */
export const pageOf = (pathname: string): string => sectionAt(pathname, '')?.page ?? pathname;

/** The address of a section of the profile whose page is `page`; null is its timeline, the page itself. */
export function sectionHref(page: string, section: Section | null, kind?: ContentKind): string {
    if (!section) return page;
    return `${page}/${section}${section === 'content' && kind && kind !== 'posts' ? `?kind=${kind}` : ''}`;
}
