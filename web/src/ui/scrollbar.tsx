/**
 * The bar of a rounded box that scrolls (a menu, a popover, a dialog, Studio's settings navigation), as UNA's popups
 * and Studio's blocks have (`bx_scrollbar_overlay`): a thin track and thumb over the box's end edge, which run round
 * its corners with it. The browser's own bar is hidden there (ui.css, `:has(> .ui-scrollbar)`): it is square, cuts the
 * corners off and takes room from the rows.
 *
 * The box's last child, drawn by whoever draws the box. It takes no room and no focus, and is hidden from screen
 * readers: the box scrolls by wheel, finger and keyboard as ever, and a mouse can drag the thumb. It shows while the
 * pointer or the focus is in the box, or the box scrolls, and all the time in the palette, whose focus is in its field.
 * Boxes with square corners have the browser's thin bar (app.css).
 */
import { onSettled } from 'solid-js';
import type { JSX } from '@solidjs/web';
import './ui.css';

/** From the box's edge to the middle of the bar, which is 4 px wide: 2 px clear of the edge and of a menu's rows. */
const INSET = 4;
const SHORTEST = 24;
/** How long it stays once the box has stopped scrolling. */
const LINGER_MS = 800;

export function ScrollBar(): JSX.Element {
    let bar: HTMLSpanElement | undefined;
    onSettled(() => (bar?.parentElement ? follow(bar, bar.parentElement) : undefined));
    return (
        <span class="ui-scrollbar" data-ui="scrollbar" aria-hidden="true" hidden ref={(el: HTMLSpanElement) => (bar = el)}>
            <svg>
                <path class="ui-scrollbar-track" />
                <path class="ui-scrollbar-thumb" />
                <path class="ui-scrollbar-grip" />
            </svg>
        </span>
    );
}

/** Keeps `bar` on `box` until the function it answers is called. */
function follow(bar: HTMLElement, box: HTMLElement): () => void {
    const drawing = bar.querySelector('svg')!;
    const [track, thumb, grip] = bar.querySelectorAll('path');
    let range = 0;
    let length = 0;
    let shown = 0;
    let linger: ReturnType<typeof setTimeout> | undefined;

    const place = () => {
        const offset = range > 0 ? -((length - shown) * Math.min(Math.max(box.scrollTop / range, 0), 1)) : 0;
        for (const path of [thumb!, grip!]) path.setAttribute('stroke-dashoffset', String(offset));
    };
    const measure = () => {
        // Its own height is the content's, so the content is measured without it.
        bar.hidden = true;
        const full = box.scrollHeight;
        const height = box.clientHeight;
        range = full - height;
        if (range <= 1) return;
        bar.hidden = false;
        bar.style.blockSize = `${full}px`;
        // What sticks in a box stops at its padding: back up by that, to its edge. On screen a popup is scaled as it grows in.
        const edge = box.getBoundingClientRect();
        drawing.style.insetBlockStart = '0';
        drawing.style.insetBlockStart = `${box.clientTop - (drawing.getBoundingClientRect().top - edge.top) * (box.offsetHeight / edge.height || 1)}px`;
        const look = getComputedStyle(box);
        const round = (radius: string) => Math.max(Math.min(Number.parseFloat(radius) || 0, height / 2) - INSET, 0);
        const top = round(look.borderStartEndRadius);
        const bottom = round(look.borderEndEndRadius);
        const x = box.clientWidth - INSET;
        const turn = (r: number, dx: number, y: number) => (r ? `A${r} ${r} 0 0 1 ${x + dx} ${y}` : '');
        const d = `M${x - top} ${INSET}${turn(top, 0, INSET + top)}L${x} ${height - INSET - bottom}${turn(bottom, -bottom, height - INSET)}`;
        for (const path of [track!, thumb!, grip!]) path.setAttribute('d', d);
        length = track!.getTotalLength();
        shown = Math.min(Math.max((length * height) / full, SHORTEST), length);
        for (const path of [thumb!, grip!]) path.setAttribute('stroke-dasharray', `${shown} ${length}`);
        place();
    };

    const onScroll = () => {
        place();
        bar.dataset.scrolling = '';
        clearTimeout(linger);
        linger = setTimeout(() => bar.removeAttribute('data-scrolling'), LINGER_MS);
    };
    const onDown = (e: PointerEvent) => {
        if (e.button !== 0 || length <= shown) return;
        // The focus stays where it is in the box.
        e.preventDefault();
        const from = { y: e.clientY, top: box.scrollTop };
        const onMove = (m: PointerEvent) => (box.scrollTop = from.top + ((m.clientY - from.y) * range) / (length - shown));
        const onUp = () => {
            grip!.removeEventListener('pointermove', onMove);
            grip!.removeEventListener('lostpointercapture', onUp);
        };
        grip!.setPointerCapture(e.pointerId);
        grip!.addEventListener('pointermove', onMove);
        grip!.addEventListener('lostpointercapture', onUp);
    };

    // What the box holds can grow or shrink without the box doing so: its parts are watched, and which they are.
    const sizes = new ResizeObserver(measure);
    const watch = () => {
        sizes.disconnect();
        sizes.observe(box);
        for (const part of box.children) if (part !== bar) sizes.observe(part);
    };
    const parts = new MutationObserver(watch);
    parts.observe(box, { childList: true });
    watch();
    box.addEventListener('scroll', onScroll, { passive: true });
    grip!.addEventListener('pointerdown', onDown);
    return () => {
        sizes.disconnect();
        parts.disconnect();
        clearTimeout(linger);
        box.removeEventListener('scroll', onScroll);
        grip!.removeEventListener('pointerdown', onDown);
    };
}
