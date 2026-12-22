/**
 * Where the reader was on each entry of the tab's history, so Back to a
 * feed lands on the post they left from. The browser's own restoration
 * runs before the page has put its content back and finds a short page;
 * this remembers the scroll by the entry's index (the router keeps one in
 * each entry's state) and a member page calls `restore` once what it held
 * for that address is drawn.
 */
import { arrival } from '../app/router';
import { updating } from '../app/transition';

const index = (): number => (history.state as { i?: number } | null)?.i ?? 0;
const positions = new Map<number, number>();
/** After Back or Forward: the entry and where it was, until the page is drawn. */
let pending: { entry: number; y: number } | null = null;

addEventListener(
    'scroll',
    () => {
        // Until the page is drawn again its scroll is the short page's, not the reader's.
        if (pending && pending.entry === index()) return;
        pending = null;
        positions.set(index(), scrollY);
    },
    { passive: true },
);
addEventListener('popstate', () => {
    const y = positions.get(index());
    const mine = (pending = y === undefined ? null : { entry: index(), y });
    // A page that never asks (it isn't a member page, or what it held is gone) gets its scroll remembered again.
    setTimeout(() => pending === mine && (pending = null), 3000);
});

/** Puts the scroll back where it was on this entry, if the page came here by Back or Forward and it is known. Call once the page's content is drawn. */
export function restore(): void {
    const to = pending;
    if (!to || !arrival.back || to.entry !== index()) {
        pending = null;
        return;
    }
    // Inside a view transition's update the page is in its picture now, and frames wait for it: at once
    // (app/transition.ts), so Back's picture is the feed at the post the reader left from.
    if (updating()) {
        scrollTo(0, to.y);
        pending = null;
        return;
    }
    // Two frames: the content is in the document after the first, and laid out for the second.
    requestAnimationFrame(() =>
        requestAnimationFrame(() => {
            if (pending === to) {
                scrollTo(0, to.y);
                pending = null;
            }
        }),
    );
}
