/**
 * Lazy chunks whose failure isn't kept. A chunk can fail to come: a moment
 * offline, or a deploy that removed the hashed files a long-lived tab still
 * names. Neither Solid's `lazy` nor Vite's preloader asks twice: `lazy` keeps
 * the rejected promise for the tab's life, and Vite marks a stylesheet it
 * failed to load as seen and never asks for it again, so a chunk that came
 * on a second try would show without its styles. So every stylesheet that
 * failed is asked for again (`mend`) before a chunk is.
 *
 * - `patient(load)`: what the frame shows by itself (the navigation, toasts,
 *   the routes' pages), for `lazy`. Asked again with boot.ts's backoff, and
 *   at once when the browser comes back online or Try again is pressed,
 *   until it comes: the frame's fallback stands meanwhile.
 * - `pressed(load)`: what a press opens (the palette, More, the confirm
 *   dialog). `get` makes one attempt, which the caller closes on failure;
 *   the next press asks again. `mod` is the module once it came, to render.
 *
 * Every rejection here has a catch, so a failure is never an uncaught error
 * (Vite's `vite:preloadError` is left to reject the import, which is caught).
 */
import { createSignal } from 'solid-js';
import { patiently } from './boot';

/** Stylesheets that failed to load, and the attempt to load each again. */
const broken = new Map<HTMLLinkElement, Promise<void> | null>();
addEventListener(
    'error',
    (e) => {
        const l = e.target;
        if (l instanceof HTMLLinkElement && l.rel === 'stylesheet' && !broken.has(l)) broken.set(l, null);
    },
    true,
);

/** Asks again for each stylesheet that failed (a copy beside it, which replaces it once loaded); fails if one fails again. */
const mend = () =>
    Promise.all(
        [...broken.keys()].map((old) => {
            let p = broken.get(old);
            if (!p) {
                const copy = old.cloneNode() as HTMLLinkElement;
                p = new Promise<void>((resolve, reject) => {
                    copy.onload = () => (broken.delete(old), old.remove(), resolve());
                    copy.onerror = () => (broken.delete(copy), copy.remove(), broken.set(old, null), reject(new Error('stylesheet')));
                });
                broken.set(old, p);
                old.after(copy);
            }
            return p;
        }),
    );

/** `load`, after what failed before has been asked for again: for a load the caller retries itself (frame/intent.tsx). */
export const fresh =
    <T>(load: () => Promise<T>) =>
    () =>
        mend().then(load);

/** For `lazy`: asked until it comes. */
export const patient =
    <T>(load: () => Promise<T>) =>
    () =>
        patiently(fresh(load));

/** A module a press asks for: `get` loads it (again, after a failure), `mod` is it once it came. */
export function pressed<T>(load: () => Promise<T>) {
    const [mod, setMod] = createSignal<T>();
    let pending: Promise<T> | undefined;
    const get = () =>
        (pending ??= fresh(load)().then(
            (m) => (setMod(() => m), m),
            (e) => {
                pending = undefined;
                throw e;
            },
        ));
    return { mod, get };
}
