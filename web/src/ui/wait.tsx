/**
 * Loading indicators: the `working` orb (ui/orb.tsx) where something is on its way.
 *
 * - `Wait` stands in for a page, a pane or a section until it comes: the same block it always was (its classes,
 *   `aria-busy`), with an orb in its middle once the wait has passed a second, so a quick load shows nothing.
 * - `Busy` goes round words that say something is loading ("Loading…", "Working…"), in a line or a button: a
 *   16 px orb before them, in room kept for it from the start so the words don't move when it draws.
 *
 * The orb's code loads the first time one is wanted, not with the page: a first visit carries only these few lines.
 */
import { createSignal, onSettled, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Orb as OrbComponent } from './orb';
import './wait.css';

/** How long a wait goes before it shows an orb. */
const WAIT_DELAY_MS = 1000;

let orb: typeof OrbComponent | undefined;
let loading: Promise<typeof OrbComponent> | undefined;
function loadOrb(): Promise<typeof OrbComponent> {
    loading ??= import('./orb').then((m) => (orb = m.Orb));
    return loading;
}

/** The orb component once its code is here, starting to fetch it after `delay` ms (a signal holding a component
 * keeps it in a box: Solid reads a function given to a signal as how to compute it). */
function useOrb(delay: number): () => typeof OrbComponent | undefined {
    const [ready, setReady] = createSignal<{ orb: typeof OrbComponent } | null>(!delay && orb ? { orb } : null);
    onSettled(() => {
        if (ready()) return;
        let gone = false;
        const timer = setTimeout(() => void loadOrb().then((o) => !gone && setReady({ orb: o })), delay);
        return () => {
            gone = true;
            clearTimeout(timer);
        };
    });
    return () => ready()?.orb;
}

export function Wait(props: { class?: string; ui?: string; size?: 20 | 32 }): JSX.Element {
    const ready = useOrb(WAIT_DELAY_MS);
    return (
        <div class={props.class} aria-busy="true" data-ui={props.ui}>
            <Show when={ready()}>
                {(o) => <span class="ui-wait">{o()({ state: 'working', size: props.size ?? 32 })}</span>}
            </Show>
        </div>
    );
}

export function Busy(props: { children: JSX.Element }): JSX.Element {
    const ready = useOrb(0);
    return (
        <span class="ui-busy">
            <span class="ui-busy-orb">
                <Show when={ready()}>{(o) => o()({ state: 'working', size: 16 })}</Show>
            </span>
            {props.children}
        </span>
    );
}
