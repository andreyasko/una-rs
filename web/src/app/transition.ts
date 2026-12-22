/**
 * View transitions (docs/web-transitions.md). Every navigation and in-page
 * swap goes through `swap`: where the browser has same-document view
 * transitions and the viewer hasn't asked for reduced motion it runs the
 * update as one, and everywhere else it runs it at once.
 *
 * - The update is the draw, never a wait for the network: it runs with
 *   Solid's updates flushed, and a draw a few microtasks behind it (a page
 *   this tab held) is taken into the same picture (`arrive`). A view that
 *   isn't ready a moment after its update (a placeholder is on it, or a
 *   draw is still on its way) is swapped without a transition, and the draw
 *   that comes within READY_MS of the navigation starts one of its own.
 *   Until then the page being left stays as it is, its scroll too (`landed`).
 * - The motion (`forward`, `back`, `section`, `same`, with `forward` or
 *   `back` for a section's direction) is on <html> as `data-vt` while it
 *   runs, and given as the transition's types where the browser has them.
 * - Parts that morph are named by `tag` alone, which takes a name from any
 *   other element first: a name held twice aborts a transition.
 * - One at a time: a swap while one runs ends the old one at once and runs
 *   plainly, and so does a press, whose click then reaches the page.
 *   Errors of the update pass through to the caller; the transition's own
 *   promises (a skip, a hidden tab) are never errors.
 *
 * A chunk of its own, outside the first load: the router asks for it once
 * the page is up and runs navigations at once until it has come (`go`);
 * the member app imports it. What the member app morphs is added by
 * member/morph.ts through `morphs`.
 */
import { flush } from 'solid-js';
import { observeNavIndicators, syncNavIndicator } from './indicator';

/** How a change moves: through history, between an entity's sections, or in place. */
export type Motion = 'forward' | 'back' | 'section' | 'same';
/** Axis of a navigator-driven section transition: horizontal (`x`) or vertical (`y`). */
export type NavAxis = 'x' | 'y';
/** A move between two items of the same persistent navigator (`[data-vt-nav]`). */
export type NavMove = { dir: 'forward' | 'back'; axis: NavAxis; nav: Element };
/** Names what morphs: `old` on the view leaving, before its picture is taken; `new` on the view coming, once drawn. */
export type Plan = { old?: () => void; new?: () => void };

/**
 * How long after a navigation a page drawn late still has its transition: as long as the member page keeps the one
 * being left on screen for it (member/page.tsx). Past it a placeholder is shown, and the page comes in plainly.
 */
export const READY_MS = 300;

type Transition = { ready: Promise<void>; finished: Promise<void>; updateCallbackDone: Promise<void>; skipTransition(): void };
/** A navigation's motion and plan, from when it began; `drawn` once its view is. */
type Intent = { motion: Motion; dir?: string; axis?: NavAxis; activeNav?: Element; plan?: Plan; at: number; drawn?: boolean };
/** The running transition: its update (which runs once) and what ends it. */
type Running = { vt: Transition; run: () => void; clear: () => void };

let running: Running | null = null;
/** While a transition's update runs, before the picture of the new view is taken. */
let open = false;
/** Draws on their way (`arrive`), which an open update waits a moment for. */
let coming = 0;
/** A navigation whose page is still to be drawn: a draw within READY_MS of it has its transition. */
let intent: Intent | null = null;
/** The scroll of a navigation whose page is still to be drawn: its top or its `#fragment`, or where the browser put it back. */
let landing: (() => void) | null = null;

/**
 * What the member app morphs on a navigation (member/morph.ts), by the history entries it goes between: `link` is
 * the link followed to a new entry, undefined through Back and Forward.
 */
export const morphs: { plan?: (motion: Motion, from: number, to: number, link?: Element) => Plan | undefined } = {};

/** Whether a change may animate now: the API is there, the tab is seen, and motion isn't reduced. */
export function animates(): boolean {
    const d = globalThis.document as { startViewTransition?: unknown; visibilityState?: string } | undefined;
    return typeof d?.startViewTransition === 'function' && d.visibilityState === 'visible' && !globalThis.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
}

/** Whether a transition's update is running: what is drawn now is in its picture (member/scroll.ts puts the scroll back at once then). */
export const updating = (): boolean => open;

/**
 * Settles once no transition runs: at once when none does, else when the running one has finished. A page that draws
 * something at once (an item a feed held) and its whole a moment later (from the store) waits for it, so the first
 * draw's transition isn't skipped for the second's (`coming`).
 */
export const settled = (): Promise<void> => (running ? running.vt.finished.then(() => {}, () => {}) : Promise.resolve());

/** Gives `el` the morph name `name` (`[data-vt]`, which CSS maps to a `view-transition-name`), taken from any other holder first. */
export function tag(el: Element | null | undefined, name: string): void {
    if (!el) return;
    for (const other of document.querySelectorAll(`[data-vt="${name}"]`)) if (other !== el) other.removeAttribute('data-vt');
    el.setAttribute('data-vt', name);
}
/** Takes every part's name away: what <html> carries is the motion, not a name. */
const untag = () => document.querySelectorAll('[data-vt]:not(:root)').forEach((e) => e.removeAttribute('data-vt'));

/** Whether the view is still loading: a `<div>` marked busy with nothing in it, or only the orb of a long wait (ui/wait.tsx), is a placeholder (docs/web-transitions.md, "Ready to draw"). */
const loading = () => !!document.querySelector('main div[aria-busy="true"]:is(:empty, :has(> .ui-wait))');
const tick = () => new Promise((r) => setTimeout(r));

/**
 * Runs `update` as a transition of `motion` where one may run, else at once. `plan` names what morphs; `dir` is a
 * second type: a section's direction, or `list` for a list's own change. Settles once the update has run,
 * rejecting with its error.
 */
export function swap(update: () => void, motion: Motion, plan?: Plan, dir?: string, axis?: NavAxis, activeNav?: Element): Promise<void> {
    if (running || !animates()) {
        finish();
        intent = null;
        update();
        if (activeNav) syncNavIndicator(activeNav, true);
        return Promise.resolve();
    }
    return start(update, (intent = { motion, dir, axis, activeNav, plan, at: performance.now() }));
}

/** Ends the running transition at once, its update first when it hasn't run. */
function finish() {
    const r = running;
    if (!r) return;
    r.clear();
    r.vt.skipTransition();
    r.run();
}

/** Called by the member page once it has drawn what a navigation led to, or a placeholder for it: puts its scroll, once, and says whether it did. */
export function landed(): boolean {
    const scroll = landing;
    landing = null;
    scroll?.();
    return !!scroll;
}

function start(update: () => void, it: Intent): Promise<void> {
    let ran = false;
    const run = () => {
        if (ran) return;
        ran = true;
        it.drawn = true;
        update();
        flush();
        if (it.activeNav) syncNavIndicator(it.activeNav, true);
    };
    const root = document.documentElement;
    const types = [it.motion, ...(it.dir ? [it.dir] : []), ...(it.axis === 'y' ? ['vertical'] : [])];
    const clear = () => {
        if (running !== me) return;
        running = null;
        delete root.dataset.vt;
        it.activeNav?.removeAttribute('data-vt-active');
        untag();
    };
    root.dataset.vt = types.join(' ');
    untag();
    it.activeNav?.setAttribute('data-vt-active', '');
    it.plan?.old?.();
    const callback = async () => {
        if (running !== me) return run();
        open = true;
        try {
            run();
            // A held page draws a few microtasks after its address: in this picture, not after it.
            await tick();
            if (running !== me) return;
            // Not ready: no picture of a half-drawn view. The draw to come may have a transition of its own.
            if (coming > 0 || loading()) {
                clear();
                return me.vt.skipTransition();
            }
            intent = null;
            untag();
            it.plan?.new?.();
        } finally {
            open = false;
        }
    };
    const d = document as unknown as { startViewTransition(a: unknown): Transition };
    const vt = d.startViewTransition(typeof ViewTransition !== 'undefined' && 'types' in ViewTransition.prototype ? { update: callback, types } : callback);
    const me: Running = { vt, run, clear };
    running = me;
    vt.ready.catch(() => {});
    vt.finished.then(clear, clear);
    return vt.updateCallbackDone;
}

/**
 * A press while a transition animates: until it ends the browser hit-tests <html> alone, so the press would be lost.
 * It ends the transition at once, and the click that follows (on <html>, as its press was) is given to what was under
 * the pointer, focused first as a press would have.
 */
let pressed: Element | null = null;
if (typeof window !== 'undefined') {
    addEventListener(
        'pointerdown',
        (e) => {
            pressed = null;
            if (!running) return;
            finish();
            const el = document.elementFromPoint(e.clientX, e.clientY);
            if (el && el !== document.documentElement) pressed = el;
        },
        true,
    );
    addEventListener(
        'click',
        (e) => {
            const el = pressed;
            pressed = null;
            if (!el?.isConnected || e.target !== document.documentElement) return;
            e.stopImmediatePropagation();
            el.closest<HTMLElement>('a[href], button, input, select, textarea, [tabindex]')?.focus({ preventScroll: true });
            el.dispatchEvent(new MouseEvent('click', e));
        },
        true,
    );
}

/**
 * A draw that waits for `ready` first (member/page.tsx's `draw`, which waits for what a page needs): inside the
 * open update when it comes in time, after the running animation when one runs (never replacing what it shows),
 * as a transition of its own when its navigation began less than READY_MS ago, and at once otherwise.
 */
export function arrive(ready: Promise<unknown>, draw: () => void): void {
    coming++;
    const land = () => {
        coming--;
        if (open) return draw();
        if (running) return void running.vt.finished.then(draw, draw);
        const it = intent;
        intent = null;
        if (it && performance.now() - it.at <= READY_MS && animates()) return void start(draw, it);
        if (it) it.drawn = true;
        draw();
    };
    void ready.then(land, land);
}

/**
 * A navigation of the router's (app/router.tsx, which runs them through this once it has come) from the history
 * entry `from` to the one now in `history.state` (the router keeps its index there): by history's direction, or between sections by their order. `link` is the link
 * followed, undefined through Back and Forward. (A move the app's own code makes isn't one: it swaps at once.)
 * `update` changes the address, `scroll` puts a new entry at its top or its fragment, and `leaving` is the path left.
 */
export function go(address: () => void, from: number, link?: Element, scroll?: () => void, leaving?: string): void {
    const to: number = (history.state as { i?: number } | null)?.i ?? 0;
    const nav = navMove(location.pathname + location.search, link, leaving);
    const comes = !!later?.(location.pathname + location.search);
    landing = comes ? (scroll ?? null) : null;
    const update = () => {
        address();
        if (comes) return;
        // The new view is what is scrolled, not the one its update replaces.
        if (scroll) flush();
        scroll?.();
    };
    // In-place filter navigators (e.g. Discussions categories, section header tabs) update sibling content
    // reactively without a full-document view transition so the menu/header stays live and motionless.
    if (
        (typeof nav?.nav.hasAttribute === 'function' && nav.nav.hasAttribute('data-vt-skip')) ||
        (typeof link?.closest === 'function' && link.closest('[data-vt-skip]'))
    ) {
        finish();
        intent = null;
        update();
        flush();
        if (nav) syncNavIndicator(nav.nav, true);
        return;
    }
    const fromNav = !nav && link && typeof link.closest === 'function' ? link.closest(NAV_SELECTOR) : null;
    // Peer frame links whose nav has no current item to slide from (e.g. clicking the rail from /settings, or the brand)
    // crossfade in place rather than sliding as a drill-in.
    const peer = !nav && !!link && typeof link.closest === 'function' && !!link.closest('.rail, .sections, .tabbar, .brand, .studio-site-link');
    const motion: Motion = nav ? 'section' : peer ? 'same' : to < from ? 'back' : 'forward';
    const dir = nav?.dir;
    const axis = nav?.axis;
    const activeNav = nav?.nav ?? (fromNav && visible(fromNav) ? fromNav : undefined);
    const plan = morphs.plan?.(motion, from, to, link);
    // A page the member page holds is drawn once what it needs is in (`arrive`; a profile's connections are asked for
    // again), its leaving view shown as it is until then. So the address changes now, outside a transition, and that
    // draw starts the one transition (where one may run), its first picture the leaving view, live until then: never one
    // started and skipped because its view wasn't drawn yet. Through history the leaving view stays where its reader
    // left it.
    if (comes) {
        finish();
        const it: Intent = (intent = { motion, dir, axis, activeNav, plan, at: performance.now() });
        if (link === undefined) {
            const left = scrollY;
            requestAnimationFrame(() => {
                if (it.drawn) return;
                const put = scrollY;
                scrollTo(scrollX, left);
                landing = () => scrollTo(scrollX, put);
            });
        }
        update();
        flush();
        if (activeNav) syncNavIndicator(activeNav, true);
        return;
    }
    let draw = update;
    // Through history the browser puts the scroll back once the event is over, on the page still shown. The leaving
    // page's picture (taken after the next frame's callbacks) is where its reader left it; the coming page is where
    // the browser put it, as without a transition, unless a page drawn behind it puts back its own (member/scroll.ts).
    if (link === undefined && !running && animates()) {
        const left = scrollY;
        let put: number | null = null;
        let drawn = false;
        requestAnimationFrame(() => {
            if (drawn) return;
            put = scrollY;
            scrollTo(scrollX, left);
        });
        draw = () => {
            drawn = true;
            update();
            flush();
            if (put !== null && coming === 0) scrollTo(scrollX, put);
        };
    }
    void swap(draw, motion, plan, dir, axis, activeNav);
}

/** Whether the member page draws the address `path` later, from a copy it holds (member/page.tsx). */
let later: ((path: string) => boolean) | null = null;
/** Sets that check while the member page shows a page; returns how to take it away. */
export function drawsLater(check: (path: string) => boolean): () => void {
    later = check;
    return () => void (later === check && (later = null));
}

const NAV_SELECTOR = '[data-vt-nav], [data-vt-tabs]';

function visible(el: Element): boolean {
    if (typeof el.getBoundingClientRect !== 'function') return true;
    const r = el.getBoundingClientRect();
    return r.width > 0 && r.height > 0;
}

/** Measures whether `nav` lays its links out vertically (`y`) or horizontally (`x`) at the current breakpoint. */
function axisOf(nav: Element, links: Element[], from: Element, to: Element): NavAxis {
    const explicit = nav.getAttribute?.('data-vt-axis');
    if (explicit === 'x' || explicit === 'y') return explicit;
    // Compare the first two visible sibling links so wrapped horizontal tab strips still measure as horizontal.
    const shown = links.filter((el) => typeof el.getBoundingClientRect === 'function' && el.getBoundingClientRect().width > 0 && el.getBoundingClientRect().height > 0);
    const aEl = shown.length >= 2 ? shown[0]! : from;
    const bEl = shown.length >= 2 ? shown[1]! : to;
    if (typeof aEl.getBoundingClientRect !== 'function' || typeof bEl.getBoundingClientRect !== 'function') return 'x';
    const a = aEl.getBoundingClientRect();
    const b = bEl.getBoundingClientRect();
    if (a.width === 0 || a.height === 0 || b.width === 0 || b.height === 0) return 'x';
    const dx = Math.abs(b.left + b.width / 2 - (a.left + a.width / 2));
    const dy = Math.abs(b.top + b.height / 2 - (a.top + a.height / 2));
    return dy > dx ? 'y' : 'x';
}

function checkNav(nav: Element, to: string, link?: Element, leaving?: string): NavMove | null {
    if (!visible(nav)) return null;
    const links = [...nav.querySelectorAll('a')].filter((a) => typeof a.closest !== 'function' || a.closest(NAV_SELECTOR) === nav || a.closest(NAV_SELECTOR) === null);
    let i = links.findIndex((a) => a.pathname + a.search === to);
    if (i < 0 && link) i = links.indexOf(link as HTMLAnchorElement);
    if (i < 0) return null;
    const j = links.findIndex((a) => a.hasAttribute('aria-current') || a.hasAttribute('data-current'));
    if (j < 0 || i === j) return null;
    // Back from an item to a feed isn't a move between two of the rail's sections: the current one is only the item's.
    if (!link && leaving !== undefined && links[j]!.pathname !== leaving) return null;
    return { dir: i > j ? 'forward' : 'back', axis: axisOf(nav, links, links[j]!, links[i]!), nav };
}

/**
 * Finds whether moving to `to` switches between two items of a persistent `[data-vt-nav]` navigator, along with its
 * direction by item index and its rendered axis (`x` or `y`). On a link click, only the navigator enclosing that link
 * is consulted; on Back/Forward, visible navigators are checked innermost-first, and only one whose current item is
 * the page being left (`leaving`).
 */
export function navMove(to: string, link?: Element, leaving?: string): NavMove | null {
    if (link) {
        if (typeof link.closest !== 'function') return null;
        const nav = link.closest(NAV_SELECTOR);
        return nav ? checkNav(nav, to, link) : null;
    }
    const navs = [...document.querySelectorAll(NAV_SELECTOR)].reverse();
    for (const nav of navs) {
        const move = checkNav(nav, to, undefined, leaving);
        if (move) return move;
    }
    return null;
}

/** The direction of a move to `to` between the sections a `[data-vt-nav]` / `[data-vt-tabs]` nav links to; null otherwise. */
export function sectionDir(to: string): 'forward' | 'back' | null {
    return navMove(to)?.dir ?? null;
}

observeNavIndicators();
