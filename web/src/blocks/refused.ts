/**
 * Why a page has nothing to be about: the guests' page (pages/resolved.tsx) and a member's (member/page.tsx,
 * member/elsewhere.tsx) say so then, by the rule una-rs answers such an address `404` by (`no_subject` in
 * crates/una-web/src/public/mod.rs).
 */
import { Problem, type ResolvedPage } from '../app/api';
import { Activity } from './activity';
import { Album } from './album';
import { Discussion } from './discussion';
import { Event } from './event';
import { Group } from './group';
import { Media } from './media';
import { Post } from './post';
import { Profile } from './profile';
import { BLOCKS } from './registry';

/** The components of what a page with a `{segment}` is about, as the server's SUBJECTS (render.rs). */
const SUBJECTS = new Set<unknown>([Post, Discussion, Profile, Group, Activity, Media, Album, Event]);

/**
 * What the page's first subject block answered, when it wasn't the item: the server sends the shell for such a page
 * (`public_blocks`), and an item the viewer may not see answers as one that never was. A page of one block, of a kind
 * nothing here draws (an agent's chat), is about what that block shows, so its error counts too.
 */
export function refused(page: ResolvedPage): Problem | null {
    if (!Object.keys(page.params).length) return null;
    const blocks = page.cells.flatMap((c) => c.blocks);
    const about = blocks.find((b) => SUBJECTS.has(BLOCKS[b.kind]));
    if (about) return about.error || about.data == null ? new Problem(about.error?.status ?? 404, about.error?.code ?? 'not_found') : null;
    const alone = blocks.length === 1 && !BLOCKS[blocks[0]!.kind] ? blocks[0]!.error : null;
    return alone ? new Problem(alone.status, alone.code ?? 'not_found') : null;
}

/** Whether what the page is about isn't there, as far as the viewer may know. */
export const nobodyThere = (page: ResolvedPage): boolean => refused(page)?.status === 404;
