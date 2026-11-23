/**
 * The groups this tab has been answered, as the viewer sees them: one copy
 * however many places show a group (its header on the timeline and on each
 * section, the composer's right to post there, a card in the list), so a
 * join or an edit in one place shows in all of them. A group is as the
 * viewer's profile sees it (`viewer`), so another profile forgets them.
 *
 * Kept as it is now and as a signal: a signal written in Solid 2 reads as
 * before until the next flush, and a write's answer is read at once.
 */
import { createSignal } from 'solid-js';
import { activeProfile } from '../app/session';
import type { Group } from './model';

let owner: string | null = null;
const now = new Map<string, Group>();
const [version, setVersion] = createSignal(0);

function mine(): Map<string, Group> {
    const viewer = activeProfile()?.id ?? null;
    if (viewer !== owner) {
        owner = viewer;
        now.clear();
    }
    return now;
}

/** The group `id` as this tab last heard it, read reactively; undefined when it hasn't. */
export function groupOf(id: string): Group | undefined {
    version();
    return mine().get(id);
}

/** Keeps what the API answered of a group; every place that shows it shows this. */
export function keepGroup(group: Group): Group {
    mine().set(group.id, group);
    setVersion((v) => v + 1);
    return group;
}

/** Forgets a group that is gone (deleted, or no longer the viewer's to see). */
export function dropGroup(id: string): void {
    if (mine().delete(id)) setVersion((v) => v + 1);
}
