/**
 * Where the reader was on each entry of the tab's history, so Back to a
 * feed lands on the post they left from. The browser's own restoration
 * runs before the page has put its content back and finds a short page;
 * this remembers the scroll by the entry's index (the router keeps one in
 * each entry's state) and a member page calls `restore` once what it held
 * for that address is drawn. With it goes the room the page's header kept
 * under it (head-stick.ts), which is part of where the content was.
 */
import { arrival } from '../app/router';
import { updating } from '../app/transition';

const index = (): number => (history.state as { i?: number } | null)?.i ?? 0;
/** `room`: what a compact header kept under it, null under a full one; `cover`: how much of that was its cover. */
export type Place = { y: number; room: number | null; cover: number };
const positions = new Map<number, Place>();
/** After Back or Forward: the entry and where it was, until the page is drawn. */
let pending: ({ entry: number } & Place) | null = null;

/** The page header's part (head-stick.ts): the room it keeps now, its cover's part of it, and how it is told to keep another's. */
export const header: { room: number | null; cover: number; keep?: (place: Place) => void } = { room: null, cover: 0 };
/** Where the page being come back to was left, until its scroll is put back. */
export const returning = (): Place | null => (pending && pending.entry === index() ? pending : null);
/** The header keeps another room now: so does the place of the entry shown. */
export function keeps(room: number | null): void {
    header.room = room;
    const place = returning() ? undefined : positions.get(index());
    if (place) Object.assign(place, { room, cover: header.cover });
}

function remember(): void {
    // Until the page is drawn again its scroll is the short page's, not the reader's.
    if (returning()) return;
    pending = null;
    positions.set(index(), { y: scrollY, room: header.room, cover: header.cover });
}
addEventListener('scroll', remember, { passive: true });
// Where the page is as a link is followed, before the router sees the press: a header that changed its size can leave
// the page a pixel from where the last `scroll` said (the browser's scroll anchoring).
addEventListener('click', remember, { capture: true });
// Captured, so it is known before the router draws the page, whichever of the two listened first.
addEventListener(
    'popstate',
    () => {
        const place = positions.get(index());
        const mine = (pending = place ? { entry: index(), ...place } : null);
        // A page that never asks (it isn't a member page, or what it held is gone) gets its scroll remembered again.
        setTimeout(() => pending === mine && (pending = null), 3000);
    },
    { capture: true },
);

/** Nothing is drawn for this entry, whose page is shown already: where the browser puts the scroll is where it is. */
export function stay(): void {
    pending = null;
}

/** Puts the scroll back where it was on this entry, if the page came here by Back or Forward and it is known. Call once the page's content is drawn. */
export function restore(): void {
    const to = pending;
    if (!to || !arrival.back || to.entry !== index()) {
        pending = null;
        return;
    }
    // The header's room is there from the first frame: the browser may have put the scroll back already, measured with it.
    header.keep?.(to);
    const put = () => {
        scrollTo(0, to.y);
        pending = null;
    };
    // Inside a view transition's update the page is in its picture now, and frames wait for it: at once
    // (app/transition.ts), so Back's picture is the feed at the post the reader left from.
    if (updating()) return put();
    // Two frames: the content is in the document after the first, and laid out for the second.
    requestAnimationFrame(() =>
        requestAnimationFrame(() => {
            if (pending === to) put();
        }),
    );
}
