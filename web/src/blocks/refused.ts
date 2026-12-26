/**
 * Why a page has nothing to be about: the guests' page (pages/resolved.tsx) and a member's (member/page.tsx) say so
 * then, by the rule una-rs answers such an address `404` by (`no_subject` in
 * crates/una-web/src/public/mod.rs).
 */
import { Problem, type ResolvedPage, type Schemas } from '../app/api';
import { Activity } from './activity';
import { Album } from './album';
import { Discussion } from './discussion';
import { Event } from './event';
import { Group } from './group';
import { Media } from './media';
import { Post } from './post';
import { Profile } from './profile';
import { BLOCKS } from './registry';

type ResolvedBlock = Schemas['ResolvedBlock'];

/** The components of what a page with a `{segment}` is about, as the server's SUBJECTS (render.rs). */
const SUBJECTS = new Set<unknown>([Post, Discussion, Profile, Group, Activity, Media, Album, Event]);

/**
 * The block the page is about: a person's, a group's or an item's own that the address names (`from_path`), so that one
 * an admin put beside it, set to someone else, says nothing about the page. Of several, one that answered: what the
 * address names is there then. A page of one block, of a kind nothing here draws (an agent's chat), is about what that
 * block shows. The server's rule is `about` in crates/una-web/src/public/subject.rs; scripts/fixtures/page-subjects.json
 * holds both to one set of cases.
 */
export function about(page: Pick<ResolvedPage, 'cells'>): ResolvedBlock | undefined {
    const blocks = page.cells.flatMap((c) => c.blocks);
    const alone = blocks.length === 1 && !BLOCKS[blocks[0]!.kind];
    const named = blocks.filter((b) => b.from_path && (alone || SUBJECTS.has(BLOCKS[b.kind])));
    return named.find((b) => !b.error && b.data != null) ?? named[0];
}

/**
 * What the block the page is about was refused with, if it was: the server sends the shell for such a page
 * (`public_blocks`), and an item the viewer may not see answers as one that never was.
 */
export function refused(page: Pick<ResolvedPage, 'cells'>): Problem | null {
    const error = about(page)?.error;
    return error ? new Problem(error.status, error.code ?? 'not_found') : null;
}

/** Whether what the page is about isn't there, as far as the viewer may know. */
export const nobodyThere = (page: Pick<ResolvedPage, 'cells'>): boolean => refused(page)?.status === 404;
