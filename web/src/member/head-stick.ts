/**
 * The page header stays at the top while the page scrolls (ui/controls.css, `.page-head`), and once it has reached
 * the top it turns compact (`stuck`). Three things keep that steady:
 *
 * - The page under it doesn't move: while compact the header keeps the room it took at full size, as a margin under
 *   it (`--head-hold`), so the content's place never depends on whether the header is compact, and a page scrolled
 *   just past the point can't flip it back and forth.
 * - Its background and line span the content column, from the sidebar's edge to the window's (`--head-out-start`,
 *   `--head-out-end`): the header itself keeps to the page's column.
 * - What else sticks on the page (a side column, the feed's "new posts") sticks under it: the page's `--sticky-top`
 *   is the header's foot while it is compact.
 *
 * Every value is written through CSSOM custom properties, never `style=`, so `style-src 'self'` allows it.
 */

/** How far past the point the page scrolls before the header turns compact, and back before it turns full again. */
const SLACK = 2;

export function stickHead(head: HTMLElement, setStuck: (stuck: boolean) => void): () => void {
    let stuck = false;
    let full = 0;
    let frame = 0;
    // Read when needed: the header is handed over before it is in the page.
    let page: HTMLElement | null = null;
    const pageOf = () => (page ??= head.parentElement);

    /** Where the header's top sits with the page unscrolled, and where it stops while the page scrolls. */
    const restTop = () => {
        const at = pageOf();
        const box = at?.getBoundingClientRect();
        const pad = at ? parseFloat(getComputedStyle(at).paddingBlockStart) || 0 : 0;
        return (box ? box.top + pad : 0) + window.scrollY;
    };
    const stickTop = () => parseFloat(getComputedStyle(head).insetBlockStart) || 0;

    const measure = () => {
        if (!stuck) {
            full = head.offsetHeight;
            return;
        }
        head.style.setProperty('--head-hold', `${Math.max(0, full - head.offsetHeight)}px`);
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

    const check = () => {
        frame = 0;
        if (!head.isConnected) return;
        const past = window.scrollY + stickTop() - restTop();
        const next = stuck ? past > -SLACK : past > SLACK;
        if (next !== stuck) {
            if (next) full = head.offsetHeight;
            stuck = next;
            setStuck(next);
            if (!next) {
                head.style.removeProperty('--head-hold');
                page?.style.removeProperty('--sticky-top');
            }
        }
        if (stuck) measure();
    };
    const soon = () => {
        if (!frame) frame = requestAnimationFrame(check);
    };

    const resized = typeof ResizeObserver === 'function' ? new ResizeObserver(() => measure()) : null;
    resized?.observe(head);
    window.addEventListener('scroll', soon, { passive: true });
    window.addEventListener('resize', soon);
    // The phone's bar hiding moves the header up (ui/controls.css): where it has come to rest is measured again.
    head.addEventListener('transitionend', soon);
    soon();

    return () => {
        if (frame) cancelAnimationFrame(frame);
        resized?.disconnect();
        window.removeEventListener('scroll', soon);
        window.removeEventListener('resize', soon);
        head.removeEventListener('transitionend', soon);
        page?.style.removeProperty('--sticky-top');
    };
}
