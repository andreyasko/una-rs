/**
 * A small dotted orb that turns while something is going on: someone typing, an agent's run. It sits beside the
 * words that say so and is hidden from screen readers; the words are the status.
 *
 * Drawn on a canvas in the text colour (`color` on `.ui-orb` or its parent), so it follows the theme. It only
 * animates on screen with the tab visible, and under Reduce motion (the device's or the app's) it draws one still
 * frame. The geometry is ui/orb-frames.ts.
 */
import { createEffect, onSettled } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { frame, links, type OrbState } from './orb-frames';
import './effects.css';

export type { OrbState };

/** Sizes in CSS px; the canvas is drawn at the screen's density, up to 2x. */
export type OrbSize = 16 | 20 | 32;

/** The instant a still orb shows: past the start, where every state reads as itself. */
const STILL_AT = 0.6;
/** How many frames the ink colour is kept before it is read again (a theme change shows within half a second). */
const INK_FRAMES = 30;

function stillMotion(query: MediaQueryList | null): boolean {
    return document.documentElement.dataset.motion === 'reduce' || !!query?.matches;
}

export function Orb(props: { state: OrbState; size?: OrbSize; class?: string }): JSX.Element {
    let canvas!: HTMLCanvasElement;
    const size = () => props.size ?? 20;
    let state: OrbState = props.state;
    let redraw = () => {};
    createEffect(
        () => props.state,
        (next) => {
            state = next;
            redraw();
        },
    );

    onSettled(() => {
        const ctx = canvas.getContext('2d');
        if (!ctx) return;
        const px = size();
        const dpr = Math.min(2, window.devicePixelRatio || 1);
        canvas.width = canvas.height = Math.round(px * dpr);
        ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
        const reduce = typeof matchMedia === 'function' ? matchMedia('(prefers-reduced-motion: reduce)') : null;

        let ink = '';
        let inkAge = INK_FRAMES;
        const paint = (t: number) => {
            if (inkAge++ >= INK_FRAMES) {
                ink = getComputedStyle(canvas).color;
                inkAge = 0;
            }
            ctx.clearRect(0, 0, px, px);
            ctx.fillStyle = ink;
            ctx.strokeStyle = ink;
            ctx.lineWidth = Math.max(0.5, px / 64);
            const dots = frame(state, px, t);
            for (const l of links(state, px, dots)) {
                ctx.globalAlpha = l.a;
                ctx.beginPath();
                ctx.moveTo(dots[l.i].x, dots[l.i].y);
                ctx.lineTo(dots[l.j].x, dots[l.j].y);
                ctx.stroke();
            }
            for (const d of dots) {
                ctx.globalAlpha = d.a;
                ctx.beginPath();
                ctx.arc(d.x, d.y, d.r, 0, Math.PI * 2);
                ctx.fill();
            }
            ctx.globalAlpha = 1;
        };

        let shown = true;
        let raf = 0;
        const tick = (now: number) => {
            raf = 0;
            if (!shown || document.hidden || stillMotion(reduce)) return;
            paint(now / 1000);
            raf = requestAnimationFrame(tick);
        };
        redraw = () => {
            inkAge = INK_FRAMES;
            if (stillMotion(reduce)) {
                if (raf) cancelAnimationFrame(raf);
                raf = 0;
                paint(STILL_AT);
            } else if (!raf && shown && !document.hidden) raf = requestAnimationFrame(tick);
        };

        const seen = typeof IntersectionObserver === 'function' ? new IntersectionObserver((entries) => {
            shown = entries.some((e) => e.isIntersecting);
            redraw();
        }) : null;
        seen?.observe(canvas);
        // The theme and Reduce motion are attributes on <html> (app/theme.ts, app/access.ts).
        const root = new MutationObserver(redraw);
        root.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme', 'data-motion', 'data-contrast'] });
        document.addEventListener('visibilitychange', redraw);
        reduce?.addEventListener('change', redraw);
        paint(STILL_AT);
        redraw();
        return () => {
            if (raf) cancelAnimationFrame(raf);
            seen?.disconnect();
            root.disconnect();
            document.removeEventListener('visibilitychange', redraw);
            reduce?.removeEventListener('change', redraw);
            redraw = () => {};
        };
    });

    return <canvas ref={canvas} class={props.class ? `ui-orb ${props.class}` : 'ui-orb'} data-size={size()} data-state={props.state} aria-hidden="true" />;
}
