/**
 * The hover highlight every menu and tab bar shares, as UNA's and NEO's: one fill for a whole list, which fades in on
 * the first row the pointer (or the keyboard) reaches and slides from there to the next, so rows never fade their own
 * fills in and out as the pointer crosses them. What is chosen is another matter: its fill crossfades on a press
 * (docs/web-controls.md, "One highlight follows the pointer").
 *
 * One set of listeners on the document serves every list (`HOSTS`), now and later: a list drawn anew, or one whose rows
 * are, keeps its highlight where the pointer is, at once and with no fade, as the app does when it takes over the
 * server's page. The fill is the list's `::before` (ui/controls.css), placed by custom properties, so no node is added to
 * what the app draws and the CSP sees no inline style. Until this runs, and where nothing can hover, rows light
 * themselves (`:root:not([data-glide])`).
 */
const HOSTS = '.u-tabs, .u-menu, .more-list, .ui-menu, .settings-list, .switcher-body, .settings-nav';
const ROWS = '.u-tab, .u-menu-row, .ui-menu-item, .nav-item, .settings-link, .switcher-home, .switcher-item, .settings-groups a';
/** Rows with a fill of their own, or none to give: the highlight leaves them. */
const APART = "[aria-current='page'], [aria-selected='true'], [data-selected], [data-current], [data-no-glider], [disabled], [aria-disabled='true']";
/** How long a list drawn under the pointer stays without transitions: until the browser says what is hovered. */
const STILL_MS = 300;

let host: HTMLElement | null = null;
let row: HTMLElement | null = null;
/** The size `host` had when its highlight was placed. */
let size = '';
/** Where the pointer is; null when it isn't over the page, or is a finger. */
let at: [number, number] | null = null;
/** The keyboard lit it, not the pointer. */
let keys = false;
/** The row under the pointer went away, and nothing has come in its place yet. */
let lost = false;

const rowOf = (el: EventTarget | null): HTMLElement | null => {
    const r = el instanceof Element ? el.closest<HTMLElement>(ROWS) : null;
    return r?.closest(HOSTS) ? r : null;
};
const sizeOf = (h: HTMLElement) => `${h.offsetWidth} ${h.offsetHeight}`;

function hide() {
    if (host) {
        host.dataset.glider = '';
        host.removeAttribute('data-snap');
    }
    host = row = null;
    lost = false;
}

/**
 * Lights `r`. `still` puts the highlight there with no fade and no slide: `all` for a row drawn where a lit one was,
 * whose own colours don't fade in again either, `plate` for a list that changed size, whose rows move as they do.
 */
function light(r: HTMLElement, byKeys = false, still?: 'all' | 'plate') {
    keys = byKeys;
    if (r === row && !still) return;
    const h = r.closest<HTMLElement>(HOSTS)!;
    if (h !== host || r.matches(APART)) hide();
    if (r.matches(APART)) return;
    const lit = !!h.dataset.glider;
    h.dataset.glider ??= '';
    // Boxes are on screen, so scaled while a menu grows in or a tab is held down: back to the list's own pixels.
    const list = h.getBoundingClientRect();
    const box = r.getBoundingClientRect();
    const look = getComputedStyle(r);
    // By the height it is laid out at, which `offsetHeight` rounds and no scrollbar beside its rows changes: a menu a hair
    // under its size counts too, or its highlight would stay that much too small on the row once it is grown.
    const zoom = list.height / Number.parseFloat(getComputedStyle(h).height) || 1;
    const press = zoom * (Number.parseFloat(look.scale) || 1);
    const w = box.width / press;
    const t = box.height / press;
    const put = (name: string, value: number) => h.style.setProperty(`--glider-${name}`, `${value}px`);
    // The first row it lights fades in where it is, later ones slide to theirs; one still fading out slides on.
    const first = !lit && getComputedStyle(h, '::before').opacity === '0';
    if (still) h.dataset.snap = still;
    else if (first) h.dataset.snap = '';
    else h.removeAttribute('data-snap');
    put('x', (box.left + box.width / 2 - list.left) / zoom - w / 2 - h.clientLeft + h.scrollLeft);
    put('y', (box.top + box.height / 2 - list.top) / zoom - t / 2 - h.clientTop + h.scrollTop);
    put('w', w);
    put('h', t);
    h.style.setProperty('--glider-r', look.borderRadius);
    h.dataset.glider = r.hasAttribute('data-destructive') ? 'danger' : 'on';
    if (still === 'all') setTimeout(() => h.dataset.snap === 'all' && h.removeAttribute('data-snap'), STILL_MS);
    if (h !== host) {
        resized.disconnect();
        resized.observe(h);
    }
    host = h;
    row = r;
    size = sizeOf(h);
    lost = false;
}

/** The row drawn where the pointer is, lit at once. */
function renew() {
    const r = at && rowOf(document.elementFromPoint(...at));
    if (r) light(r, false, 'all');
}

// The list changed size under it (the sidebar folds, a header turns compact).
const resized = new ResizeObserver(() => row?.isConnected && host && sizeOf(host) !== size && light(row, keys, 'plate'));

/** Starts it, once. */
export function glide() {
    const root = document.documentElement;
    if ('glide' in root.dataset || !matchMedia('(any-hover: hover)').matches) return;
    const seen = (e: PointerEvent) => (at = e.pointerType === 'touch' ? null : [e.clientX, e.clientY]);

    // A row the pointer rests on already: its own fill hands over in place.
    const under = rowOf([...document.querySelectorAll(':hover')].pop() ?? null);
    root.dataset.glide = '';
    if (under) {
        const b = under.getBoundingClientRect();
        at = [b.left + b.width / 2, b.top + b.height / 2];
        light(under, false, 'all');
    }

    const on = { capture: true, passive: true };
    document.addEventListener('pointermove', seen, on);
    document.addEventListener(
        'pointerover',
        (e) => {
            if (!seen(e)) return;
            lost = false;
            const r = rowOf(e.target);
            if (r) return light(r);
            // Between two rows it stays on the last; over anything else to press, or outside the list, it goes.
            const el = e.target instanceof Element ? e.target : null;
            if (host && (el?.closest(HOSTS) !== host || el?.closest('a, button, input, [data-no-glider]'))) hide();
        },
        on,
    );
    document.addEventListener('pointerout', (e) => e.relatedTarget === null && row?.isConnected && ((at = null), hide()), on);
    document.addEventListener(
        'focusin',
        (e) => {
            const r = rowOf(e.target);
            if (r && (r.matches(':focus-visible') || r.hasAttribute('data-highlighted'))) light(r, true);
            else if (keys) hide();
        },
        on,
    );
    document.addEventListener('focusout', (e) => keys && e.relatedTarget === null && hide(), on);
    document.addEventListener('keydown', (e) => e.key === 'Escape' && hide(), on);

    new MutationObserver((records) => {
        for (const { target, attributeName } of records) {
            // A menu's own highlight, which its arrow keys move (UI SDK).
            if (attributeName === 'data-highlighted' && target instanceof HTMLElement && target.dataset.highlighted !== undefined && rowOf(target) === target)
                light(target, keys);
        }
        if (row && !row.isConnected) {
            const pointed = !keys;
            hide();
            lost = pointed;
        } else if (row?.matches(APART)) hide();
        if (lost) renew();
    }).observe(document, {
        subtree: true,
        childList: true,
        attributes: true,
        attributeFilter: ['aria-current', 'aria-selected', 'data-selected', 'data-current', 'data-highlighted'],
    });
}
