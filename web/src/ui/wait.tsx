/**
 * Loading indicators: the `working` orb (ui/orb.tsx) where something is on its way.
 *
 * - `Wait` stands in for a page, a pane or a section until it comes: the same block it always was (its classes,
 *   `aria-busy`), with an orb in its middle once the wait has passed a second, so a quick load shows nothing.
 * - `Busy` goes round words that say something is loading ("Loading…", "Working…"), in a line or a button: a
 *   16 px orb before them.
 *
 * What a first visit loads (main.tsx, pages/home.tsx, pages/resolved.tsx, frame/studio-gate.tsx) uses neither:
 * its waits stay blank blocks, for the first view's budget (scripts/budget.mjs) has no room.
 */
import { createSignal, onSettled, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Orb } from './orb';

/** How long a wait goes before it shows an orb. */
const WAIT_DELAY_MS = 1000;

/** The orb, once the wait has passed `WAIT_DELAY_MS`. */
function Late(props: { size: 20 | 32 }): JSX.Element {
    const [late, setLate] = createSignal(false);
    onSettled(() => {
        const timer = setTimeout(() => setLate(true), WAIT_DELAY_MS);
        return () => clearTimeout(timer);
    });
    return (
        <Show when={late()}>
            <span class="ui-wait">
                <Orb state="working" size={props.size} />
            </span>
        </Show>
    );
}

/** `part`: inside a page already drawn (a card's rows under its heading). A 20 px orb on a line kept for it, in a
 * `<p>`, which a view transition doesn't take for a page still loading (app/transition.ts, `loading`). */
export function Wait(props: { class?: string; ui?: string; size?: 20 | 32; part?: boolean }): JSX.Element {
    return (
        <Show
            when={props.part}
            fallback={
                <div class={props.class} aria-busy="true" data-ui={props.ui}>
                    <Late size={props.size ?? 32} />
                </div>
            }
        >
            <p class="ui-wait-part" aria-busy="true" data-ui={props.ui}>
                <Late size={20} />
            </p>
        </Show>
    );
}

export function Busy(props: { children: JSX.Element }): JSX.Element {
    return (
        <span class="ui-busy">
            <Orb state="working" size={16} />
            {props.children}
        </span>
    );
}
