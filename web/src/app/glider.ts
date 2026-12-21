/**
 * Synchronized 150ms hover / keyboard highlight glider behind vertical MenuRow lists.
 * Positions the glider plate exclusively via CSS custom properties (--glider-y,
 * --glider-h, --glider-o) on the host container so CSP never sees inline styles.
 */
export function attachGlider(host: HTMLElement, rowSelector = '.u-menu-row, .ui-menu-item, .nav-item, .settings-link'): () => void {
    let plate = host.querySelector<HTMLElement>(':scope > .u-menu-glider');
    if (!plate) {
        plate = document.createElement('div');
        plate.className = 'u-menu-glider';
        plate.setAttribute('aria-hidden', 'true');
        host.prepend(plate);
    }
    host.setAttribute('data-glider', '1');

    const moveTo = (row: HTMLElement | null) => {
        if (
            !row ||
            !host.contains(row) ||
            row.matches("[aria-current='page'], [data-current], [data-no-glider], [disabled], [aria-disabled='true']")
        ) {
            host.style.setProperty('--glider-o', '0');
            return;
        }
        if (row.hasAttribute('data-destructive')) plate!.setAttribute('data-tone', 'danger');
        else plate!.removeAttribute('data-tone');
        const hostRect = host.getBoundingClientRect();
        const rowRect = row.getBoundingClientRect();
        const left = rowRect.left - hostRect.left + host.scrollLeft - host.clientLeft;
        const top = rowRect.top - hostRect.top + host.scrollTop - host.clientTop;
        // A plate that has faded out appears where the row is and only fades in: gliding from where it was last
        // (on the first hover, the host's corner at no size) flashes across the list. One still fading glides on.
        const snap = getComputedStyle(plate!).opacity === '0';
        if (snap) plate!.setAttribute('data-snap', '');
        host.style.setProperty('--glider-x', `${left}px`);
        host.style.setProperty('--glider-y', `${top}px`);
        host.style.setProperty('--glider-w', `${rowRect.width}px`);
        host.style.setProperty('--glider-h', `${rowRect.height}px`);
        if (snap) {
            void plate!.offsetWidth;
            plate!.removeAttribute('data-snap');
        }
        host.style.setProperty('--glider-o', '1');
    };

    const hide = () => host.style.setProperty('--glider-o', '0');
    const reset = () => {
        host.style.setProperty('--glider-o', '0');
        host.style.setProperty('--glider-w', '0px');
        host.style.setProperty('--glider-h', '0px');
    };

    const rowFrom = (target: EventTarget | null) =>
        target instanceof Element ? target.closest<HTMLElement>(rowSelector) : null;

    const onPointerOver = (e: PointerEvent) => {
        if (e.pointerType === 'touch') return;
        moveTo(rowFrom(e.target));
    };
    const onFocusIn = (e: FocusEvent) => {
        const row = rowFrom(e.target);
        if (row && (row.matches(':focus-visible') || row.hasAttribute('data-highlighted'))) moveTo(row);
        else if (!row) hide();
    };
    const onFocusOut = (e: FocusEvent) => {
        const next = e.relatedTarget instanceof Node ? e.relatedTarget : null;
        if (!next || !host.contains(next)) hide();
    };
    const onKeyDown = (e: KeyboardEvent) => {
        if (e.key === 'Escape') hide();
    };

    const observer = new MutationObserver(() => {
        const highlighted = host.querySelector<HTMLElement>('[data-highlighted]');
        if (highlighted && highlighted.matches(rowSelector)) moveTo(highlighted);
    });
    observer.observe(host, { subtree: true, attributes: true, attributeFilter: ['data-highlighted'] });

    const resize = typeof ResizeObserver !== 'undefined' ? new ResizeObserver(reset) : null;
    resize?.observe(host);

    host.addEventListener('pointerover', onPointerOver);
    host.addEventListener('pointerleave', hide);
    host.addEventListener('focusin', onFocusIn);
    host.addEventListener('focusout', onFocusOut);
    host.addEventListener('keydown', onKeyDown);

    return () => {
        observer.disconnect();
        resize?.disconnect();
        host.removeEventListener('pointerover', onPointerOver);
        host.removeEventListener('pointerleave', hide);
        host.removeEventListener('focusin', onFocusIn);
        host.removeEventListener('focusout', onFocusOut);
        host.removeEventListener('keydown', onKeyDown);
        host.removeAttribute('data-glider');
        plate?.remove();
    };
}
