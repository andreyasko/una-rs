/**
 * The page header stays at the top while the page scrolls (ui/controls.css, `.page-head`), and has two sizes: full,
 * and compact, its parts a step down the token scale (page-header.tsx). Which one shows follows the reader's scrolling,
 * not where the page is:
 *
 * - Scrolling down until the header reaches the top makes it compact. A cover scrolls away first (`--head-cover`): it
 *   is the line under it that stays.
 * - Scrolling up to the top, or past it (a wheel, a finger or a key pushing up at the top), makes it full.
 * - Nothing else changes it: a tab, or any other move to a page, keeps the size the header had, even when the new page
 *   opens at the top, since the page moved there and the reader didn't. A reload starts again from where the page is.
 *
 * Three things keep it steady:
 *
 * - It doesn't move: compact, it rises into the page's top padding, so it is at the top also on a page that opens at
 *   the top (a tab chosen while compact), where it would otherwise sit that padding lower.
 * - The page under it doesn't jump: turning compact while scrolled, the header keeps the room it took at full size
 *   (and the padding it rose into) as a margin under it (`--head-hold`), and gives it back as it grows again.
 * - A page that opens at the top while it is compact (a tab) starts right under it: there is no jump to keep from
 *   there, so it keeps no room, which would only be a gap. Back to a page puts back the room it was left with
 *   (scroll.ts), so what was read sits where it was.
 * - Its background and line span the content column, from the sidebar's edge to the window's (`--head-out-start`,
 *   `--head-out-end`): the header itself keeps to the page's column.
 * - What else sticks on the page (a side column, the feed's "new posts") sticks under it: the page's `--sticky-top`
 *   is the header's foot while it is compact.
 *
 * Every value is written through CSSOM custom properties, never `style=`, so `style-src 'self'` allows it.
 */
import { flush } from 'solid-js';
import { header, keeps, returning, type Place } from './scroll';

/** The size the last header had, for the next page's: unset until a header has been shown since the page loaded. */
let kept: boolean | undefined;

/**
 * The size a new header starts at: as it was left on a page come back to partway down (full, partly past its cover),
 * else the last one's, or full on a page just loaded (the first check corrects it).
 */
export const headCompact = (): boolean => {
    const back = returning();
    return back && back.y > 0 ? back.room !== null : (kept ?? false);
};

/** How far past the top the header must be pushed before it turns compact. */
const SLACK = 2;
/** A scroll this soon after the reader's own wheel, finger, key or scrollbar is theirs (momentum included). */
const OWN_MS = 400;
const UP_KEYS = new Set(['ArrowUp', 'PageUp', 'Home']);
const SCROLL_KEYS = new Set([...UP_KEYS, 'ArrowDown', 'PageDown', 'End', ' ']);

export function stickHead(head: HTMLElement, setCompact: (compact: boolean) => void): () => void {
    let compact = headCompact();
    let decided = compact || kept !== undefined;
    if (compact || returning()) kept = compact;
    /** The size it had when it turned compact while scrolled, whose room it keeps; 0 when it keeps none. */
    let full = 0;
    /**
     * The room of a page come back to, or of the header this one takes over from partway down the page, kept as it was
     * until the header grows: it was never full here.
     */
    let given = compact ? (returning()?.room ?? (window.scrollY > 0 ? header.room : 0) ?? 0) : 0;
    /**
     * How much of it is cover, over its first line, when it is full: scrolled away before the header stays. Compact it
     * shows none, so it is known then from the page it keeps the room of; null until it is measured.
     */
    let cover: number | null = compact ? (given && (returning()?.cover ?? header.cover)) : null;
    header.cover = cover ?? 0;
    let frame = 0;
    let lastY = window.scrollY;
    let ownAt = 0;
    let dragging = false;
    let touchY = 0;
    let settle = 0;
    /** The reader has scrolled up since the last check. */
    let rose = false;
    // Read when needed: the header is handed over before it is in the page.
    let page: HTMLElement | null = null;
    const pageOf = () => (page ??= head.parentElement);

    /** How far the page has scrolled past the point where the header reaches the top (negative before it). */
    const past = () => {
        const at = pageOf();
        const box = at?.getBoundingClientRect();
        const pad = at ? parseFloat(getComputedStyle(at).paddingBlockStart) || 0 : 0;
        const rest = (box ? box.top + pad : 0) + window.scrollY;
        // Full, its place at the top is the cover's height over the window's (ui/controls.css).
        const top = (parseFloat(getComputedStyle(head).insetBlockStart) || 0) + (compact ? 0 : (cover ?? 0));
        return window.scrollY + top - rest - (cover ?? 0);
    };

    const hold = (px: number) => {
        if (px) head.style.setProperty('--head-hold', `${px}px`);
        else head.style.removeProperty('--head-hold');
        keeps(compact ? px : null);
    };
    /** Back on a page: its header as it was left, at once. Growing or shrinking into it would move what was read. */
    const keep = ({ y, room, cover: over }: Place) => {
        // Left at its top there is nothing to put back: the header stays as the reader has it.
        if (y <= 0 && (room === null || !compact)) return;
        const small = room !== null;
        if (!small && !compact) return;
        full = 0;
        given = room ?? 0;
        header.cover = cover = over;
        if (over) head.style.setProperty('--head-cover', `${over}px`);
        head.dataset.still = '';
        requestAnimationFrame(() => requestAnimationFrame(() => delete head.dataset.still));
        if (small !== compact) {
            decided = true;
            compact = kept = small;
            setCompact(small);
            if (!small) pageOf()?.style.removeProperty('--sticky-top');
        }
        hold(given);
        requestAnimationFrame(measure);
    };
    /** Whether the reader is back at the top. With no room to give back, growing moves the page: only at its very top. */
    const risen = () => (full || given ? past() <= 0 : window.scrollY <= 0);

    const measure = () => {
        const height = head.offsetHeight;
        if (!compact) {
            const row = head.querySelector<HTMLElement>('.page-head-row');
            header.cover = cover = row && head.querySelector('.page-cover') ? Math.max(0, row.offsetTop - (parseFloat(getComputedStyle(head).paddingBlockStart) || 0)) : 0;
            if (cover) head.style.setProperty('--head-cover', `${cover}px`);
            else head.style.removeProperty('--head-cover');
        }
        // Compact, the header also rises into the page's top padding (ui/controls.css): that room is kept too.
        const pull = -(parseFloat(getComputedStyle(head).marginBlockStart) || 0);
        if (full) {
            const room = Math.max(0, full - height + pull);
            // Full again and grown back: the room it kept is its own again.
            if (!compact && room === 0) full = 0;
            hold(room);
        }
        if (!compact) return;
        const column = head.closest('main') ?? pageOf();
        if (column) {
            const outer = column.getBoundingClientRect();
            const inner = head.getBoundingClientRect();
            const rtl = getComputedStyle(head).direction === 'rtl';
            const left = Math.max(0, inner.left - outer.left);
            const right = Math.max(0, outer.right - inner.right);
            head.style.setProperty('--head-out-start', `${rtl ? right : left}px`);
            head.style.setProperty('--head-out-end', `${rtl ? left : right}px`);
        }
        pageOf()?.style.setProperty('--sticky-top', `${Math.round(head.getBoundingClientRect().bottom) + 16}px`);
    };

    const become = (next: boolean) => {
        decided = true;
        kept = next;
        if (next === compact) return;
        // Turning compact while scrolled: the room it takes now is kept under it.
        if (next && past() > 0 && !full) full = head.offsetHeight;
        // Growing on a page come back to: into the room it was given.
        if (!next && given) {
            full = head.offsetHeight + given + (parseFloat(getComputedStyle(head).marginBlockStart) || 0);
            given = 0;
        }
        compact = next;
        // All its room before it shrinks, what it doesn't need given back once measured: shorter for one layout, the
        // page would be scrolled up by as much (the browser's scroll anchoring), and near its top it would jump there.
        if (next && full) hold(full);
        setCompact(next);
        keeps(next ? 0 : null);
        if (!next) {
            pageOf()?.style.removeProperty('--sticky-top');
            // With motion reduced (or a size that didn't change) nothing grows: give the room back once it has settled.
            clearTimeout(settle);
            settle = window.setTimeout(() => {
                if (!compact && full) {
                    full = 0;
                    hold(0);
                }
            }, 400);
        }
        flush();
        measure();
        requestAnimationFrame(measure);
    };

    const check = () => {
        frame = 0;
        if (!head.isConnected) return;
        // Back: the browser puts the scroll back before the page is drawn, under the header of the page being left. Not
        // the reader's scrolling, so nothing is decided from it until the page is there (scroll.ts, `restore`).
        if (returning()) return soon();
        // Before the header's own observer has: without its cover, one scrolled partly past it would look past its top.
        if (cover === null) measure();
        const at = past();
        if (!decided) become(at > SLACK);
        else if (at > SLACK) become(true);
        else if (rose && risen()) become(false);
        // The page moved to its top, not the reader: it starts right under the header (before this frame is drawn).
        else if (compact && (full || given) && window.scrollY <= 0) {
            full = given = 0;
            hold(0);
        }
        rose = false;
        measure();
    };
    const soon = () => {
        if (!frame) frame = requestAnimationFrame(check);
    };
    // Whose scroll it was and which way it went are read as it happens, not a frame later.
    const onScroll = () => {
        const y = window.scrollY;
        const now = performance.now();
        if (dragging || now - ownAt < OWN_MS) {
            ownAt = now;
            if (y < lastY) rose = true;
        }
        if (y > lastY) rose = false;
        lastY = y;
        soon();
    };

    /** The reader pushing up with the header already back in place: there is no scroll to see, so it is seen here. */
    const pushedUp = () => {
        ownAt = performance.now();
        if (compact && risen()) become(false);
    };
    const onWheel = (e: WheelEvent) => {
        ownAt = performance.now();
        if (e.deltaY < 0) pushedUp();
    };
    const onTouchStart = (e: TouchEvent) => {
        touchY = e.touches[0]?.clientY ?? 0;
    };
    const onTouchMove = (e: TouchEvent) => {
        const dy = (e.touches[0]?.clientY ?? touchY) - touchY;
        // A tap that wobbles is still a tap.
        if (Math.abs(dy) < 8) return;
        ownAt = performance.now();
        if (dy > 0) pushedUp();
    };
    const onKey = (e: KeyboardEvent) => {
        // A link followed ends the scroll before it: the page moves next, not the reader.
        if (e.key === 'Enter') ownAt = 0;
        if (!SCROLL_KEYS.has(e.key) || e.altKey || e.ctrlKey || e.metaKey) return;
        const target = e.target;
        if (target instanceof Element && target.closest('input, textarea, select, button, [contenteditable], [role="tab"], [role="menu"], [role="listbox"], [role="dialog"]')) return;
        ownAt = performance.now();
        if (UP_KEYS.has(e.key)) pushedUp();
    };
    // Only the page's own scrollbar: a press anywhere else (a tab) is no scrolling, and ends the scroll before it.
    const onPointerDown = (e: PointerEvent) => {
        const root = document.documentElement;
        ownAt = 0;
        if (e.target === root && e.clientX >= root.clientWidth) dragging = true;
    };
    const onPointerUp = () => {
        if (!dragging) return;
        dragging = false;
        ownAt = performance.now();
    };

    const resized = typeof ResizeObserver === 'function' ? new ResizeObserver(() => measure()) : null;
    resized?.observe(head);
    const on: [EventTarget, string, EventListener][] = [
        [window, 'scroll', onScroll],
        [window, 'resize', soon],
        [window, 'wheel', onWheel as EventListener],
        [window, 'touchstart', onTouchStart as EventListener],
        [window, 'touchmove', onTouchMove as EventListener],
        [window, 'keydown', onKey as EventListener],
        [window, 'pointerdown', onPointerDown as EventListener],
        [window, 'pointerup', onPointerUp],
        // The phone's bar hiding moves the header up (ui/controls.css): where it has come to rest is measured again.
        [head, 'transitionend', soon],
    ];
    for (const [target, type, fn] of on) target.addEventListener(type, fn, { passive: true });
    header.keep = keep;
    hold(given);
    soon();

    return () => {
        if (header.keep === keep) header.keep = undefined;
        if (frame) cancelAnimationFrame(frame);
        clearTimeout(settle);
        resized?.disconnect();
        for (const [target, type, fn] of on) target.removeEventListener(type, fn);
        page?.style.removeProperty('--sticky-top');
    };
}
