/**
 * A control whose code loads on intent. Until it is pressed it is a plain
 * button that looks the same; a pointer over it or focus on it starts
 * loading the chunk, and a press swaps in the real control, told to open
 * (`opened`), which takes focus. So the first load carries none of UI SDK,
 * and a page nobody opens a menu on never loads it.
 *
 * With `arrows` (a menu button), ArrowDown and ArrowUp open it too, with
 * focus on the first item or the last, as the APG menu button pattern has
 * it; the real control is told which.
 */
import { createSignal, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { fresh } from '../app/chunks';
import { t } from '../app/i18n';
import { notify } from '../app/notify';

export type Opened = 'first' | 'last';

export function OnIntent<T>(props: {
    load: () => Promise<T>;
    arrows?: boolean;
    /** The stand-in: spread `on` onto the button. */
    button: (on: { onPointerEnter: () => void; onFocus: () => void; onClick: (e: MouseEvent) => void; onKeyDown: (e: KeyboardEvent) => void }) => JSX.Element;
    /** The real control, from the loaded module, and where focus goes as it opens. */
    children: (module: T, focus: Opened) => JSX.Element;
}): JSX.Element {
    const [loaded, setLoaded] = createSignal<{ module: T; focus: Opened } | null>(null);
    let pending: Promise<T> | null = null;
    const prefetch = () => {
        // A chunk that failed (offline, a deploy) is asked for again next time, its stylesheets too (app/chunks.ts).
        pending ??= fresh(props.load)().catch((e) => {
            pending = null;
            throw e;
        });
        return pending;
    };
    const warm = () => void prefetch().catch(() => {});
    const open = (focus: Opened) =>
        void prefetch().then(
            (module) => setLoaded({ module, focus }),
            () => notify({ title: t('web.problem.network'), kind: 'error' }),
        );
    const on = {
        onPointerEnter: warm,
        onFocus: warm,
        onClick: (e: MouseEvent) => {
            e.preventDefault();
            open('first');
        },
        onKeyDown: (e: KeyboardEvent) => {
            if (!props.arrows || (e.key !== 'ArrowDown' && e.key !== 'ArrowUp')) return;
            e.preventDefault();
            open(e.key === 'ArrowUp' ? 'last' : 'first');
        },
    };
    return (
        <Show when={loaded()} fallback={props.button(on)}>
            {(l) => props.children(l().module, l().focus)}
        </Show>
    );
}
