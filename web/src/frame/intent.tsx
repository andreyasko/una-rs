/**
 * A control whose code loads on intent. Until it is pressed it is a plain
 * button that looks the same; a pointer over it or focus on it starts
 * loading the chunk, and a press swaps in the real control, told to open
 * (`opened`), which takes focus. So the first load carries none of UI SDK,
 * and a page nobody opens a menu on never loads it.
 */
import { createSignal, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';

export function OnIntent<T>(props: {
    load: () => Promise<T>;
    /** The stand-in: spread `on` onto the button. */
    button: (on: { onPointerEnter: () => void; onFocus: () => void; onClick: (e: MouseEvent) => void }) => JSX.Element;
    /** The real control, from the loaded module. */
    children: (module: T) => JSX.Element;
}): JSX.Element {
    const [loaded, setLoaded] = createSignal<{ module: T } | null>(null);
    let pending: Promise<T> | null = null;
    const prefetch = () => {
        pending ??= props.load();
        pending.catch(() => (pending = null));
        return pending;
    };
    const on = {
        onPointerEnter: () => void prefetch(),
        onFocus: () => void prefetch(),
        onClick: (e: MouseEvent) => {
            e.preventDefault();
            void prefetch().then((module) => setLoaded({ module }));
        },
    };
    return (
        <Show when={loaded()} fallback={props.button(on)}>
            {(l) => props.children(l().module)}
        </Show>
    );
}
