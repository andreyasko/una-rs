/**
 * Which part of a profile an address shows (`?section=…`, `&kind=…`), and
 * the address of each: on its own, as the member's page reads it to know
 * whether the timeline gives way to a section, and a module of its own so
 * that page doesn't carry the rest of logic.ts.
 */
export const SECTIONS = ['about', 'content', 'followers', 'following', 'friends'] as const;
export type Section = (typeof SECTIONS)[number];
/** The kinds a profile's content is listed by, each its module's list with `author=`. */
export const CONTENT_KINDS = ['posts', 'discussions', 'photos', 'videos', 'files', 'events', 'albums'] as const;
export type ContentKind = (typeof CONTENT_KINDS)[number];

/** The part of the profile the query names; null for its timeline (no `section`, or one this app doesn't know). */
export function sectionOf(search: string): { section: Section; kind: ContentKind } | null {
    const q = new URLSearchParams(search);
    const s = q.get('section');
    if (!s || !(SECTIONS as readonly string[]).includes(s)) return null;
    const k = q.get('kind');
    const kind = k && (CONTENT_KINDS as readonly string[]).includes(k) ? (k as ContentKind) : 'posts';
    return { section: s as Section, kind };
}

/** The address of a section of the profile at `path`; null is its timeline. */
export function sectionHref(path: string, section: Section | null, kind?: ContentKind): string {
    if (!section) return path;
    return `${path}?section=${section}${section === 'content' && kind && kind !== 'posts' ? `&kind=${kind}` : ''}`;
}
