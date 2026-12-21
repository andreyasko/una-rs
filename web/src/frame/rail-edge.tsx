/**
 * The sidebar's edge, which nav.tsx draws once the browser is idle: a press folds the sidebar to its icons or
 * unfolds it, as its foot's toggle does; a drag sets its width between
 * MIN and MAX, which this browser keeps (`una.rail.width`, read by
 * index.html before the first paint, so a reload doesn't move the page).
 * Dragged well under MIN it folds; dragged out of the folded rail it
 * unfolds and follows. The arrow keys move it 16 px, Home and End go to
 * MIN and MAX, Enter and Space fold. 256 px by default, shadcn/ui's 16rem.
 *
 * The width goes to `--rail-width` on the root through the CSSOM, which
 * the CSP allows where a `style=` attribute isn't.
 */
import { createSignal, onCleanup, Show } from 'solid-js';
import { Portal, type JSX } from '@solidjs/web';
import type { t as T } from '../app/i18n';
import type { remember as Remember } from '../app/storage';

const MIN = 200;
const MAX = 360;
const STEP = 16;
/** How far under MIN (or past the folded rail) a drag goes before it folds (or unfolds). */
const SNAP = 56;
/** Less movement than this is a press, not a drag. */
const SLOP = 4;

type SetWidth = (px: number) => void;
/** What the navigation's chunk hands the edge: importing them here would make this chunk wait for the app's entry. */
type Deps = { t: typeof T; folded: () => boolean; fold: (next: boolean) => void; remember: typeof Remember };

/**
 * The edge: a window splitter (`role="separator"`) over the sidebar's edge line, its width as its value. It also
 * brings the sidebar's Create button (create.tsx), in a chunk of its own, into a node it puts under the site at the
 * sidebar's head, whose room nav.css keeps until then: the navigation's own chunk, in every first view's budget,
 * carries none of it. A sidebar without a head (Studio's) has none.
 */
export function Edge(d: Deps): JSX.Element {
    const { t, folded } = d;
    // What index.html set before the first paint, or the token's default.
    const [width, setWidth] = createSignal(Math.round(parseFloat(getComputedStyle(document.documentElement).getPropertyValue('--rail-width'))) || 256);
    const [create, setCreate] = createSignal<typeof import('./create')>();
    const host = document.createElement('div');
    host.className = 'rail-create-host';
    onCleanup(() => host.remove());
    const place = (edge: HTMLElement) =>
        queueMicrotask(() => {
            const head = edge.parentElement?.querySelector(':scope > .rail-head');
            if (head) void import('./create').then((m) => (head.after(host), setCreate(() => m)), () => head.after(host));
        });
    return (
        <>
            <Show when={create()}>{(m) => <Portal mount={host}>{m().Create({ t, folded })}</Portal>}</Show>
            <div
            ref={place}
            class="rail-edge"
            role="separator"
            tabindex="0"
            data-ui="rail-edge"
            aria-orientation="vertical"
            aria-controls="rail"
            aria-label={t('web.nav.width')}
            aria-valuemin={MIN}
            aria-valuemax={MAX}
            aria-valuenow={width()}
            aria-valuetext={folded() ? t('web.nav.collapse') : undefined}
            title={t(folded() ? 'web.nav.expand' : 'web.nav.width_hint')}
            onPointerMove={(e) => e.currentTarget.style.setProperty('--edge-y', `${e.offsetY}px`)}
            onPointerDown={(e) => grip(d, e.currentTarget, e, setWidth)}
            onKeyDown={(e) => key(d, e.currentTarget, e, setWidth)}
            onDragStart={(e) => e.preventDefault()}
        />
        </>
    );
}

function apply(d: Deps, px: number, set: SetWidth, keep: boolean) {
    const w = Math.round(Math.min(MAX, Math.max(MIN, px)));
    document.documentElement.style.setProperty('--rail-width', `${w}px`);
    set(w);
    if (keep) d.remember('una.rail.width', String(w));
}

/** A press or a drag that starts on the edge. */
function grip(d: Deps, edge: HTMLElement, down: PointerEvent, set: SetWidth) {
    if (down.button !== 0) return;
    // No text selection and no native drag on the way: either would cancel the pointer (pointercancel) mid-drag.
    down.preventDefault();
    const rail = edge.closest<HTMLElement>('.rail');
    const shell = rail?.closest<HTMLElement>('.shell');
    if (!rail || !shell) return;
    const rtl = getComputedStyle(rail).direction === 'rtl';
    const start = rail.getBoundingClientRect();
    const { folded, fold } = d;
    const icons = parseFloat(getComputedStyle(shell).getPropertyValue('--rail-icons')) || 64;
    edge.setPointerCapture(down.pointerId);
    let dragging = false;
    let last = 0;

    // A fold or an unfold on the way glides, as a press's does (nav.css), then the width follows the pointer again.
    let snapping = 0;
    const snap = (next: boolean) => {
        shell.removeAttribute('data-resizing');
        clearTimeout(snapping);
        snapping = window.setTimeout(() => dragging && shell.setAttribute('data-resizing', ''), 280);
        fold(next);
    };
    // Where the pointer is, as a width: folds, unfolds or resizes. A release is a position too, after a quick flick.
    const follow = (e: PointerEvent) => {
        const px = rtl ? start.right - e.clientX : e.clientX - start.left;
        last = px;
        if (folded()) {
            if (px > icons + SNAP) snap(false);
            else return;
        } else if (px < MIN - SNAP) {
            snap(true);
            return;
        }
        apply(d, px, set, false);
        edge.style.setProperty('--edge-y', `${e.clientY - start.top}px`);
    };
    const move = (e: PointerEvent) => {
        if (e.buttons === 0) return end(e);
        if (!dragging && Math.abs(e.clientX - down.clientX) < SLOP) return;
        if (!dragging) {
            dragging = true;
            shell.setAttribute('data-resizing', '');
        }
        follow(e);
    };
    const end = (e: PointerEvent) => {
        edge.removeEventListener('pointermove', move);
        edge.removeEventListener('pointerup', end);
        edge.removeEventListener('pointercancel', end);
        clearTimeout(snapping);
        shell.removeAttribute('data-resizing');
        if (dragging && e.type === 'pointerup') follow(e);
        // A cancelled drag keeps the width it shows; a cancelled press does nothing.
        if (!dragging) {
            if (e.type !== 'pointercancel') fold(!folded());
        } else if (!folded()) apply(d, last, set, true);
    };
    edge.addEventListener('pointermove', move);
    edge.addEventListener('pointerup', end);
    edge.addEventListener('pointercancel', end);
}

/** The edge's keys, as a window splitter's. */
function key(d: Deps, edge: HTMLElement, e: KeyboardEvent, set: SetWidth) {
    const { folded, fold } = d;
    const rtl = getComputedStyle(edge).direction === 'rtl';
    const now = Number(edge.getAttribute('aria-valuenow')) || MIN;
    const wider = rtl ? 'ArrowLeft' : 'ArrowRight';
    const narrower = rtl ? 'ArrowRight' : 'ArrowLeft';
    let to: number | null = null;
    if (e.key === 'Enter' || e.key === ' ') {
        e.preventDefault();
        fold(!folded());
        return;
    }
    if (e.key === wider) to = folded() ? now : now + STEP;
    else if (e.key === narrower) to = now - STEP;
    else if (e.key === 'Home') to = MIN;
    else if (e.key === 'End') to = MAX;
    if (to === null) return;
    e.preventDefault();
    if (folded()) {
        if (e.key === narrower || e.key === 'Home') return;
        fold(false);
    } else if (e.key === narrower && now <= MIN) {
        fold(true);
        return;
    }
    apply(d, to, set, true);
}
