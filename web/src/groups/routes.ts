/**
 * Which of a group's addresses is which (docs/web-member-groups.md): the
 * timeline is the layout's page, `/groups/{id}`, and a group's other
 * sections are sections of that page (`groupSectionAt`), shown in the
 * timeline's place under the same header, as a profile's are; its invite
 * link's landing and a new group are the app's own screens. Apart from
 * the rest of the groups' logic (model.ts) because the member's page reads
 * it on every address, and the rest comes with a group's page alone. Pure,
 * with no imports: scripts/test-groups.mjs runs it in Node.
 */

/** A group's section. The timeline is the layout's page, `/groups/{id}`; the rest are its sections, `/groups/{id}/about`. */
export type Section = 'timeline' | 'about' | 'members' | 'content' | 'settings';

/** The screens of the app's own under `/groups`: a group's invite link's landing, and a new group. */
export type Screen = { kind: 'join'; id: string } | { kind: 'new' };

const SECTIONS: Record<string, Exclude<Section, 'timeline'>> = { about: 'about', members: 'members', content: 'content', edit: 'settings' };

/** The app's own group screen at `path`, or null for any other path (the timeline and its sections, `/groups`, which are the layout's). */
export function screenAt(path: string): Screen | null {
    const parts = path.replace(/\/+$/, '').split('/');
    if (parts[0] !== '' || parts[1] !== 'groups') return null;
    if (parts.length === 3 && parts[2] === 'new') return { kind: 'new' };
    const id = parts[2];
    if (parts.length !== 4 || !id || !/^\d+$/.test(id)) return null;
    return parts[3] === 'join' ? { kind: 'join', id } : null;
}

/** The section of a group's page at `path` other than its timeline, with the page it is a section of; null for any other path. */
export function groupSectionAt(path: string): { id: string; page: string; section: Exclude<Section, 'timeline'> } | null {
    const parts = path.replace(/\/+$/, '').split('/');
    const id = parts[2];
    if (parts.length !== 4 || parts[0] !== '' || parts[1] !== 'groups' || !id || !/^\d+$/.test(id)) return null;
    const section = Object.hasOwn(SECTIONS, parts[3]!) ? SECTIONS[parts[3]!] : undefined;
    return section ? { id, page: `/groups/${id}`, section } : null;
}

/** Where a section of the group `id` is. */
export const sectionPath = (id: string, section: Section): string => (section === 'timeline' ? `/groups/${id}` : `/groups/${id}/${section === 'settings' ? 'edit' : section}`);

