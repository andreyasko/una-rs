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

/** How a change moves: through history, between an entity's sections, or in place. */
export type Motion = 'forward' | 'back' | 'section' | 'same';
/** Names what morphs: `old` on the view leaving, before its picture is taken; `new` on the view coming, once drawn. */
export type Plan = { old?: () => void; new?: () => void };

/** How long after a navigation a page drawn late still has its transition. */
export const READY_MS = 150;

type Transition = { ready: Promise<void>; finished: Promise<void>; updateCallbackDone: Promise<void>; skipTransition(): void };
/** A navigation's motion and plan, from when it began; `drawn` once its view is. */
type Intent = { motion: Motion; dir?: string; plan?: Plan; at: number; drawn?: boolean };
/** The running transition: its update (which runs once) and what ends it. */
type Running = { vt: Transition; run: () => void; clear: () => void };

let running: Running | null = null;
/** While a transition's update runs, before the picture of the new view is taken. */
let open = false;
/** Draws on their way (`arrive`), which an open update waits a moment for. */
let coming = 0;
/** A navigation whose page is still to be drawn: a draw within READY_MS of it has its transition. */
let intent: Intent | null = null;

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

/** Whether the view is still loading: an empty `<div>` marked busy is a placeholder (docs/web-transitions.md, "Ready to draw"). */
const loading = () => !!document.querySelector('main div[aria-busy="true"]:empty');
const tick = () => new Promise((r) => setTimeout(r));

/**
 * Runs `update` as a transition of `motion` where one may run, else at once. `plan` names what morphs; `dir` is a
 * second type: a section's direction, or `list` for a list's own change. Settles once the update has run,
 * rejecting with its error.
 */
export function swap(update: () => void, motion: Motion, plan?: Plan, dir?: string): Promise<void> {
    if (running || !animates()) {
        finish();
        intent = null;
        update();
        return Promise.resolve();
    }
    return start(update, (intent = { motion, dir, plan, at: performance.now() }));
}

/** Ends the running transition at once, its update first when it hasn't run. */
function finish() {
    const r = running;
    if (!r) return;
    r.clear();
    r.vt.skipTransition();
    r.run();
}

function start(update: () => void, it: Intent): Promise<void> {
    let ran = false;
    const run = () => {
        if (ran) return;
        ran = true;
        it.drawn = true;
        update();
        flush();
    };
    const root = document.documentElement;
    const types = [it.motion, ...(it.dir ? [it.dir] : [])];
    const clear = () => {
        if (running !== me) return;
        running = null;
        delete root.dataset.vt;
        untag();
    };
    root.dataset.vt = types.join(' ');
    untag();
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
 */
export function go(update: () => void, from: number, link?: Element): void {
    const to: number = (history.state as { i?: number } | null)?.i ?? 0;
    const dir = sectionDir(location.pathname + location.search);
    // Top-level peer destinations in the frame's navigation (rail, top sections, phone bar, brand) crossfade in place
    // rather than sliding sideways: they are siblings, not a drill-in.
    const peer = !!link && typeof link.closest === 'function' && !!link.closest('.rail, .sections, .tabbar, .brand');
    const motion: Motion = dir ? 'section' : peer ? 'same' : to < from ? 'back' : 'forward';
    const plan = morphs.plan?.(motion, from, to, link);
    // A page the member page holds is drawn once what it needs is in (`arrive`; a profile's connections are asked for
    // again), its leaving view shown as it is until then. So the address changes now, outside a transition, and that
    // draw starts the one transition, its first picture the leaving view, live until then: never one started and
    // skipped because its view wasn't drawn yet. Through history the leaving view stays where its reader left it.
    if (!running && animates() && later?.(location.pathname)) {
        const it: Intent = (intent = { motion, dir: dir ?? undefined, plan, at: performance.now() });
        if (link === undefined) {
            const left = scrollY;
            requestAnimationFrame(() => it.drawn || scrollTo(scrollX, left));
        }
        update();
        flush();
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
    void swap(draw, motion, plan, dir ?? undefined);
}

/** Whether the member page draws the address `path` later, from a copy it holds (member/page.tsx). */
let later: ((path: string) => boolean) | null = null;
/** Sets that check while the member page shows a page; returns how to take it away. */
export function drawsLater(check: (path: string) => boolean): () => void {
    later = check;
    return () => void (later === check && (later = null));
}

/** The direction of a move to `to` between the sections a `[data-vt-tabs]` nav links to, by their order; null for any other move. */
export function sectionDir(to: string): 'forward' | 'back' | null {
    for (const nav of document.querySelectorAll('[data-vt-tabs]')) {
        const links = [...nav.querySelectorAll('a')];
        const i = links.findIndex((a) => a.pathname + a.search === to);
        if (i < 0) continue;
        const j = links.findIndex((a) => a.hasAttribute('aria-current'));
        return i === j ? null : i > j ? 'forward' : 'back';
    }
    return null;
}
