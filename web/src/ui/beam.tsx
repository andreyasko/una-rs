/**
 * A light that travels round the edge of a block while it works on something that takes a while (more than about
 * three seconds): a post waiting for its uploads. Put it last inside the block, which takes the `ui-beam-host`
 * class; it follows the block's corners and never takes the pointer.
 *
 * Pure CSS (ui/effects.css): it fades in and out with `active`, pauses off screen, and under Reduce motion (the
 * device's or the app's) shows a still accent ring instead. It says nothing to screen readers: the block's own
 * status line does.
 */
import { createEffect, createSignal, onCleanup, onSettled } from 'solid-js';
import type { JSX } from '@solidjs/web';
import './effects.css';

/** How long the fade out takes (`.ui-beam`'s transition); the layers stop after it. */
const FADE_OUT_MS = 500;

/** The four edges each layer paints its light along (ui/effects.css, `.ui-beam-edge`). */
function Edges(): JSX.Element {
    return (
        <>
            <span class="ui-beam-edge" data-edge="t" />
            <span class="ui-beam-edge" data-edge="r" />
            <span class="ui-beam-edge" data-edge="b" />
            <span class="ui-beam-edge" data-edge="l" />
        </>
    );
}

export function Beam(props: { active: boolean }): JSX.Element {
    let el!: HTMLSpanElement;
    const [phase, setPhase] = createSignal<'on' | 'fading' | null>(null);
    const [paused, setPaused] = createSignal(false);
    let timer: ReturnType<typeof setTimeout> | undefined;
    createEffect(
        () => props.active,
        (active) => {
            clearTimeout(timer);
            if (active) setPhase('on');
            else if (phase()) {
                setPhase('fading');
                timer = setTimeout(() => setPhase(null), FADE_OUT_MS);
            }
        },
    );
    onCleanup(() => clearTimeout(timer));
    onSettled(() => {
        if (typeof IntersectionObserver !== 'function') return;
        const seen = new IntersectionObserver((entries) => setPaused(!entries.some((e) => e.isIntersecting)), { rootMargin: '256px' });
        seen.observe(el);
        return () => seen.disconnect();
    });
    return (
        <span ref={el} class="ui-beam" data-phase={phase() ?? undefined} data-paused={paused() ? '' : undefined} aria-hidden="true">
            <span class="ui-beam-bloom">
                <span class="ui-beam-band">
                    <Edges />
                </span>
            </span>
            <span class="ui-beam-inner">
                <span class="ui-beam-glow">
                    <Edges />
                </span>
            </span>
            <span class="ui-beam-ring">
                <Edges />
            </span>
        </span>
    );
}
