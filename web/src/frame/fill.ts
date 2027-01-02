/**
 * How far down the page an element starts, for a screen that fills the
 * window from there (the messenger, a group's threads): its height is the
 * window's less this, whatever is above it.
 */
import { createSignal, onCleanup, onSettled } from 'solid-js';

export function createTop(): { ref: (el: HTMLElement) => void; top: () => string } {
    let root: HTMLElement | undefined;
    const [top, setTop] = createSignal(0);
    const measure = () => {
        if (root) setTop(Math.max(0, Math.round(root.getBoundingClientRect().top + scrollY)));
    };
    onSettled(measure);
    addEventListener('resize', measure);
    onCleanup(() => removeEventListener('resize', measure));
    return { ref: (el) => (root = el), top: () => `${top()}px` };
}
