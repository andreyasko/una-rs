/**
 * What the app's window splitters share (`role="separator"`: the sidebar's edge, rail-edge.tsx, and a page's columns',
 * column-edge.tsx): the drag, and the highlight that follows the pointer (splitter.css). What a drag does is each one's.
 */
import './splitter.css';

/** Less movement than this is a press, not a drag. */
const SLOP = 4;
/** How far an arrow key moves an edge. */
export const STEP = 16;

/** Where the highlight is brightest: at the pointer. */
export function glow(edge: HTMLElement, e: { clientY: number }) {
    edge.style.setProperty('--edge-y', `${e.clientY - edge.getBoundingClientRect().top}px`);
}

export type Drag = {
    /** The press has become a drag. */
    start?: () => void;
    /** Where the pointer is now, the release too: a quick flick may have no move before it. */
    move: (e: PointerEvent) => void;
    /** It ended: `dragged` when it was a drag, `cancelled` when the browser took the pointer. */
    end: (dragged: boolean, cancelled: boolean) => void;
};

/** Follows a press on `edge` until its release. */
export function follow(edge: HTMLElement, down: PointerEvent, drag: Drag) {
    if (down.button !== 0) return;
    // No text selection and no native drag on the way: either would cancel the pointer (pointercancel) mid-drag.
    down.preventDefault();
    edge.setPointerCapture(down.pointerId);
    let dragging = false;
    const to = (e: PointerEvent) => {
        drag.move(e);
        glow(edge, e);
    };
    const move = (e: PointerEvent) => {
        if (e.buttons === 0) return end(e);
        if (!dragging) {
            if (Math.abs(e.clientX - down.clientX) < SLOP) return;
            dragging = true;
            edge.setAttribute('data-dragging', '');
            drag.start?.();
        }
        to(e);
    };
    const end = (e: PointerEvent) => {
        edge.removeEventListener('pointermove', move);
        edge.removeEventListener('pointerup', end);
        edge.removeEventListener('pointercancel', end);
        edge.removeAttribute('data-dragging');
        if (dragging && e.type === 'pointerup') to(e);
        drag.end(dragging, e.type === 'pointercancel');
    };
    edge.addEventListener('pointermove', move);
    edge.addEventListener('pointerup', end);
    edge.addEventListener('pointercancel', end);
}
