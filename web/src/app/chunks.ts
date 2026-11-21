/**
 * Lazy chunks whose failure isn't kept, and the deploy told apart from
 * being offline. A chunk can fail to come: a moment offline, or a deploy
 * that removed the hashed files a long-lived tab still names. Neither
 * Solid's `lazy` nor Vite's preloader asks twice: `lazy` keeps the
 * rejected promise for the tab's life, and Vite marks a stylesheet it
 * failed to load as seen and never asks for it again, so a chunk that came
 * on a second try would show without its styles. So the stylesheets that
 * failed are asked for again (`mend`) before a chunk is: best effort, as a
 * chunk without one shared stylesheet is better than no chunk. One that
 * failed three times, or once the page is known to be stale, isn't asked
 * for again, and `mend` waits for none longer than an attempt's time.
 *
 * A failure is a new build when the browser is online and the server
 * answers 404 for this page's own entry script: serve.rs answers a hashed
 * name the build doesn't have with a lasting 404, and the entry's name
 * changes with any chunk's. Then `stale()` turns true, for good, and the
 * frame offers a reload (frame.tsx); nothing else gets this page out of
 * it. Otherwise (offline, a server error) it is a network failure, retried.
 *
 * - `patient(load)`: what the frame shows by itself (the navigation, toasts,
 *   the routes' pages), for `lazy`. Asked again with boot.ts's backoff, and
 *   at once when the browser comes back online or Try again is pressed,
 *   until it comes or the page is known to be stale: the frame's fallback
 *   stands meanwhile.
 * - `pressed(load)`: what a press opens (the palette, More, the confirm
 *   dialog). `get` makes one attempt, which the caller closes on failure
 *   and tells with `failed`; the next press asks again. `mod` is the module
 *   once it came, to render.
 *
 * Every rejection here has a catch, so a failure is never an uncaught error
 * (Vite's `vite:preloadError` is left to reject the import, which is caught).
 */
import { createSignal } from 'solid-js';
import { ATTEMPT_MS, patiently, pause } from './boot';
import { t } from './i18n';
import { notify } from './notify';

const [stale, setStale] = createSignal(false);
/** This page's build is no longer the site's: a deploy since it loaded. */
export { stale };

let probe: Promise<boolean> | undefined;
/** After a failure: whether a new build is out (a 404 for this page's entry script; offline, the probe fails), one probe at a time. */
export const newBuild = (): Promise<boolean> => {
    const entry = document.querySelector<HTMLScriptElement>('script[type=module][src]');
    return stale() || !entry
        ? Promise.resolve(stale())
        : (probe ??= fetch(entry.src, { method: 'HEAD', cache: 'no-store', signal: AbortSignal.timeout(ATTEMPT_MS) }).then(
              (r) => ((probe = undefined), r.status === 404 && (setStale(true), true)),
              () => ((probe = undefined), false),
          ));
};

/** A press whose code didn't come: a toast when it was the network; for a new build the frame's reload says it. */
export const failed = () => void newBuild().then((s) => s || notify({ title: t('web.problem.network'), kind: 'error' }));

/** Stylesheets that failed to load: the attempt to load each again, and how many failed. */
const broken = new Map<HTMLLinkElement, { p: Promise<void> | null; n: number }>();
addEventListener(
    'error',
    (e) => {
        const l = e.target;
        if (l instanceof HTMLLinkElement && l.rel === 'stylesheet' && !l.dataset.mend && !broken.has(l)) broken.set(l, { p: null, n: 0 });
    },
    true,
);

/** Asks again for each stylesheet that failed (a copy beside it, which replaces it once loaded); settles either way, within an attempt's time. Before every chunk. */
const mend = () =>
    Promise.race([
        Promise.all(
            [...broken].map(([old, b]) => {
                if (!b.p) {
                    const copy = old.cloneNode() as HTMLLinkElement;
                    copy.dataset.mend = '';
                    b.p = new Promise<void>((resolve) => {
                        copy.onload = () => (broken.delete(old), old.remove(), resolve());
                        copy.onerror = () => {
                            copy.remove();
                            b.p = null;
                            if (stale() || ++b.n >= 3) broken.delete(old);
                            resolve();
                        };
                    });
                    old.after(copy);
                }
                return b.p;
            }),
        ),
        pause(ATTEMPT_MS),
    ]);

/** For `lazy`: asked until it comes, or until the page is known to be stale, when the frame's reload is the way on. */
export const patient =
    <T>(load: () => Promise<T>) =>
    () =>
        patiently((_, n) => (n && stale() ? new Promise<T>(() => {}) : mend().then(load)), newBuild);

/** A module a press asks for: `get` loads it (again, after a failure), `mod` is it once it came. */
export function pressed<T>(load: () => Promise<T>) {
    const [mod, setMod] = createSignal<T>();
    let pending: Promise<T> | undefined;
    const get = () =>
        (pending ??= mend().then(load).then(
            (m) => (setMod(() => m), m),
            (e) => {
                pending = undefined;
                throw e;
            },
        ));
    return { mod, get };
}
