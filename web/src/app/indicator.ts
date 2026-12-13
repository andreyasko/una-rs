/**
 * Sliding active-item indicator for navigators (`[data-vt-nav]`) and in-page
 * tabs (`.u-tabs`, ui/tabs.tsx). Draws one absolutely positioned `<span class="nav-indicator">`
 * behind the active link or tab and moves it along the navigator's axis
 * whenever the active item changes, while snapping without travel on first
 * mount, resize, density change or sidebar fold.
 *
 * Positions are written through CSSOM custom properties (`setProperty`), never
 * inline `style=` attributes, so `style-src 'self'` CSP allows every move.
 * Reduced motion disables transitions in CSS (`app.css`, `ui.css`).
 */

export type IndicatorKind = 'pill' | 'line' | 'top-line' | 'side-line' | 'chip';

export type IndicatorHandle = {
    /** Measures the current active item and updates the indicator (`animate` glides from the previous position). */
    sync: (animate?: boolean) => void;
    /** Removes the indicator element and disconnects observers. */
    destroy: () => void;
};

const NAV_SELECTOR = '[data-vt-nav], [data-vt-tabs]';
const ACTIVE_SELECTOR = "a[aria-current='page'], a[aria-current='true'], [role='tab'][data-selected], [role='tab'][aria-selected='true'], [data-current]";
const LAYOUT_ATTRS = new Set(['data-folded', 'data-studio', 'data-density', 'dir']);

const attached = new Map<HTMLElement, IndicatorHandle>();
let observing = false;

/** Picks the element that actually hosts the indicator (an explicit inner list host when given, else the nav itself). */
function hostOf(nav: HTMLElement): HTMLElement {
    return nav.querySelector<HTMLElement>('[data-vt-indicator-host]') ?? nav;
}

/** Finds the active item inside `host`, ignoring any nested navigator's own items. */
function activeIn(host: HTMLElement): HTMLElement | null {
    for (const el of host.querySelectorAll<HTMLElement>(ACTIVE_SELECTOR)) {
        const owner = el.closest<HTMLElement>(NAV_SELECTOR);
        if (!owner || owner === host || hostOf(owner) === host) return el;
    }
    return null;
}

/**
 * Attaches a sliding indicator to `nav` (idempotent: returns the existing handle
 * if already attached). Pass `kindOverride` for in-page tabs (ui/tabs.tsx)
 * that don't carry `data-vt-indicator`.
 */
export function attachIndicator(nav: HTMLElement, kindOverride?: IndicatorKind | 'none'): IndicatorHandle {
    const existing = attached.get(nav);
    if (existing) return existing;

    const raw = kindOverride ?? nav.getAttribute('data-vt-indicator') ?? 'pill';
    if (raw === 'none') {
        const noop: IndicatorHandle = { sync: () => {}, destroy: () => {} };
        attached.set(nav, noop);
        return noop;
    }
    const kind = raw as IndicatorKind;
    const host = hostOf(nav);

    const pill = document.createElement('span');
    pill.className = 'nav-indicator';
    pill.setAttribute('aria-hidden', 'true');
    pill.setAttribute('data-indicator', kind);
    host.append(pill);
    host.setAttribute('data-has-indicator', kind);

    let hadActive = false;
    let ready = false;
    let lastX = 0;
    let lastY = 0;
    let readyFrame = 0;

    const arm = () => {
        if (readyFrame) cancelAnimationFrame(readyFrame);
        readyFrame = requestAnimationFrame(() => {
            readyFrame = 0;
            if (pill.isConnected) {
                ready = true;
                pill.setAttribute('data-ready', '');
            }
        });
    };

    const place = (animate = false) => {
        if (!host.isConnected) return;
        const active = activeIn(host);
        if (!active) {
            hadActive = false;
            pill.removeAttribute('data-visible');
            return;
        }
        const cRect = host.getBoundingClientRect();
        // The tab's own box, not as drawn: a tab chosen by a press is still shrunk by it (scale about its centre),
        // and a mark sized to that would stay small once the tab springs back.
        const drawn = active.getBoundingClientRect();
        const shrunk = Number.parseFloat(getComputedStyle(active).scale) || 1;
        const w = drawn.width / shrunk;
        const h = drawn.height / shrunk;
        const iRect = { left: drawn.left + (drawn.width - w) / 2, top: drawn.top + (drawn.height - h) / 2, width: w, height: h };
        if (iRect.width === 0 || iRect.height === 0 || cRect.width === 0 || cRect.height === 0) {
            hadActive = false;
            pill.removeAttribute('data-visible');
            return;
        }

        // Padding-box coordinates relative to `host`, compensating for borders and scroll in both LTR and RTL.
        const x = iRect.left - cRect.left - host.clientLeft + host.scrollLeft;
        const y = iRect.top - cRect.top - host.clientTop + host.scrollTop;
        const shouldMove = animate && hadActive && ready;

        if (!shouldMove) {
            ready = false;
            pill.removeAttribute('data-ready');
        }

        pill.style.setProperty('--ind-x', `${x}px`);
        pill.style.setProperty('--ind-y', `${y}px`);
        pill.style.setProperty('--ind-w', `${iRect.width}px`);
        pill.style.setProperty('--ind-h', `${iRect.height}px`);
        // Edges, for a mark that stretches (its leading edge first): `data-dir` says which way it moves.
        pill.style.setProperty('--ind-s', `${x}px`);
        pill.style.setProperty('--ind-e', `${x + iRect.width}px`);
        pill.style.setProperty('--ind-t', `${y}px`);
        pill.style.setProperty('--ind-b', `${y + iRect.height}px`);
        if (shouldMove) pill.setAttribute('data-dir', x > lastX || (x === lastX && y > lastY) ? 'fwd' : 'back');
        lastX = x;
        lastY = y;
        // The bundler turns `:dir()` into language selectors, so the side the line sits on is read here.
        if (kind === 'side-line') pill.toggleAttribute('data-rtl', getComputedStyle(host).direction === 'rtl');
        if (kind === 'pill' || kind === 'chip') {
            pill.style.setProperty('--ind-r', getComputedStyle(active).borderRadius);
        }
        pill.setAttribute('data-visible', '');
        hadActive = true;

        if (!shouldMove) arm();
    };

    const ro = typeof ResizeObserver !== 'undefined' ? new ResizeObserver(() => place(false)) : null;
    ro?.observe(host);
    // Initial placement: snap without travel on first paint.
    place(false);

    const handle: IndicatorHandle = {
        sync: (animate = false) => place(animate),
        destroy: () => {
            if (readyFrame) cancelAnimationFrame(readyFrame);
            ro?.disconnect();
            pill.remove();
            host.removeAttribute('data-has-indicator');
            attached.delete(nav);
        },
    };
    attached.set(nav, handle);
    return handle;
}

/** Immediately syncs the indicator for `nav` (called right after `flush()` inside a view transition). */
export function syncNavIndicator(nav: Element | null | undefined, animate = true): void {
    if (!nav || !(nav instanceof HTMLElement)) return;
    attachIndicator(nav).sync(animate);
}

/**
 * Watches the document for `[data-vt-nav]` navigators, attaching a sliding
 * indicator to each and syncing it whenever `aria-current` or layout changes.
 */
export function observeNavIndicators(): void {
    if (observing || typeof document === 'undefined' || typeof MutationObserver === 'undefined') return;
    observing = true;

    const scan = () => {
        for (const [nav, handle] of [...attached]) {
            if (!nav.isConnected) handle.destroy();
        }
        for (const el of document.querySelectorAll<HTMLElement>(NAV_SELECTOR)) {
            if (!attached.has(el)) attachIndicator(el);
        }
    };

    const observer = new MutationObserver((records) => {
        let rescan = false;
        let snapAll = false;
        const animateNavs = new Set<HTMLElement>();
        const snapNavs = new Set<HTMLElement>();

        for (const r of records) {
            if (r.type === 'childList') {
                rescan = true;
                const parent = r.target instanceof HTMLElement ? r.target.closest<HTMLElement>(NAV_SELECTOR) : null;
                if (parent && attached.has(parent)) snapNavs.add(parent);
            } else if (r.type === 'attributes' && r.target instanceof HTMLElement) {
                if (r.attributeName && LAYOUT_ATTRS.has(r.attributeName)) {
                    snapAll = true;
                } else {
                    const nav = r.target.closest<HTMLElement>(NAV_SELECTOR);
                    if (nav) animateNavs.add(nav);
                }
            }
        }

        if (rescan) scan();
        if (snapAll) {
            for (const handle of attached.values()) handle.sync(false);
            return;
        }
        for (const nav of animateNavs) attachIndicator(nav).sync(true);
        for (const nav of snapNavs) {
            if (!animateNavs.has(nav)) attached.get(nav)?.sync(false);
        }
    });

    scan();
    observer.observe(document.documentElement, {
        childList: true,
        subtree: true,
        attributes: true,
        attributeFilter: ['aria-current', 'data-current', 'data-selected', 'aria-selected', 'data-folded', 'data-studio', 'data-density', 'dir'],
    });
    document.fonts?.ready.then(() => {
        for (const handle of attached.values()) handle.sync(false);
    }, () => {});
}
