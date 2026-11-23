/**
 * Which of a group's addresses is which (docs/web-member-groups.md): the
 * timeline is the layout's page, `/groups/{id}`; a group's other sections,
 * its invite link's landing and a new group are the app's own. Apart from
 * the rest of the groups' logic (model.ts) because the member's page reads
 * it on every address, and the rest comes with a group's page alone. Pure,
 * with no imports: scripts/test-groups.mjs runs it in Node.
 */

/** A group's section and the address it is at. The timeline is the layout's page, `/groups/{id}`; the rest are the app's. */
export type Section = 'timeline' | 'about' | 'members' | 'content' | 'settings';

/** The screens of the app's own under `/groups`: a section of one group, its invite link's landing, and a new group. */
export type Screen = { kind: 'section'; id: string; section: Exclude<Section, 'timeline'> } | { kind: 'join'; id: string } | { kind: 'new' };

const SECTIONS: Record<string, Exclude<Section, 'timeline'>> = { about: 'about', members: 'members', content: 'content', edit: 'settings' };

/** The app's own group screen at `path`, or null for any other path (the timeline, `/groups`, which are the layout's). */
export function screenAt(path: string): Screen | null {
    const parts = path.replace(/\/+$/, '').split('/');
    if (parts[0] !== '' || parts[1] !== 'groups') return null;
    if (parts.length === 3 && parts[2] === 'new') return { kind: 'new' };
    const id = parts[2];
    if (parts.length !== 4 || !id || !/^\d+$/.test(id)) return null;
    const rest = parts[3]!;
    if (rest === 'join') return { kind: 'join', id };
    return Object.hasOwn(SECTIONS, rest) ? { kind: 'section', id, section: SECTIONS[rest]! } : null;
}

/** Where a section of the group `id` is. */
export const sectionPath = (id: string, section: Section): string => (section === 'timeline' ? `/groups/${id}` : `/groups/${id}/${section === 'settings' ? 'edit' : section}`);

