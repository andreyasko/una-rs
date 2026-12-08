/**
 * Desktop fixed header (`>= 1024px`), shy mobile/tablet scroll-hide (`< 1024px`),
 * and dynamic `--sticky-top` (`toolbarHeight + 16px` when visible, `16px` when hidden).
 */

export interface ShyState {
    hidden: boolean;
    lastY: number;
}

const DESKTOP_QUERY = '(min-width: 1024px)';
const COMPACT_SHOW_SCROLL_Y = 8;
const HIDE_DELTA = 10;
const SHOW_DELTA = -6;

/** Pure step function for shy header visibility below `1024px`. */
export function stepShyBar(state: ShyState, nextY: number, minHideY: number, desktop: boolean): ShyState {
    const y = Math.max(0, nextY);
    if (desktop) return { hidden: false, lastY: y };
    if (y <= COMPACT_SHOW_SCROLL_Y) return { hidden: false, lastY: y };
    const delta = y - state.lastY;
    if (delta > HIDE_DELTA && y > minHideY) return { hidden: true, lastY: y };
    if (delta < SHOW_DELTA) return { hidden: false, lastY: y };
    return { hidden: state.hidden, lastY: y };
}

/** Tracks `bar`'s rendered height and toggles `:root[data-bar="hidden"]` below `1024px`. */
export function observeStickyBar(bar: HTMLElement): () => void {
    const root = document.documentElement;
    const mq = window.matchMedia(DESKTOP_QUERY);
    let height = Math.round(bar.getBoundingClientRect().height) || 64;
    let state: ShyState = { hidden: false, lastY: Math.max(0, window.scrollY) };
    let raf = 0;

    const applyBarHeight = (nextHeight: number) => {
        if (nextHeight <= 0) return;
        height = nextHeight;
        root.style.setProperty('--bar-visible-height', `${nextHeight}px`);
    };

    const syncHiddenAttr = (hidden: boolean) => {
        if (hidden) root.setAttribute('data-bar', 'hidden');
        else root.removeAttribute('data-bar');
    };

    applyBarHeight(height);
    syncHiddenAttr(false);

    const onScroll = () => {
        if (raf !== 0) return;
        raf = window.requestAnimationFrame(() => {
            raf = 0;
            // Do not hide while focus is inside the header or a header menu/popover is open.
            if (bar.contains(document.activeElement) || bar.querySelector('[aria-expanded="true"]')) {
                state = { hidden: false, lastY: Math.max(0, window.scrollY) };
                syncHiddenAttr(false);
                return;
            }
            const next = stepShyBar(state, window.scrollY, height, mq.matches);
            if (next.hidden !== state.hidden) syncHiddenAttr(next.hidden);
            state = next;
        });
    };

    const onMediaChange = () => {
        state = stepShyBar(state, window.scrollY, height, mq.matches);
        syncHiddenAttr(state.hidden);
    };

    const onFocusIn = () => {
        if (state.hidden && bar.contains(document.activeElement)) {
            state = { hidden: false, lastY: Math.max(0, window.scrollY) };
            syncHiddenAttr(false);
        }
    };

    const ro =
        typeof ResizeObserver === 'function'
            ? new ResizeObserver((entries) => {
                  const rect = entries[0]?.contentRect;
                  const next = rect ? Math.round(rect.height) : Math.round(bar.getBoundingClientRect().height);
                  if (next > 0 && next !== height) applyBarHeight(next);
              })
            : null;
    ro?.observe(bar);

    window.addEventListener('scroll', onScroll, { passive: true });
    mq.addEventListener('change', onMediaChange);
    bar.addEventListener('focusin', onFocusIn);

    return () => {
        if (raf !== 0) window.cancelAnimationFrame(raf);
        ro?.disconnect();
        window.removeEventListener('scroll', onScroll);
        mq.removeEventListener('change', onMediaChange);
        bar.removeEventListener('focusin', onFocusIn);
        root.removeAttribute('data-bar');
        root.style.removeProperty('--bar-visible-height');
    };
}
