/**
 * Lazy chunks whose failure isn't kept, and the deploy told apart from
 * being offline. A chunk can fail to come: a moment offline, or a deploy
 * that removed the hashed files a long-lived tab still names. Neither
 * Solid's `lazy` nor Vite's preloader asks twice: `lazy` keeps the
 * rejected promise for the tab's life, and Vite marks a stylesheet it
 * failed to load as seen and never asks for it again, so a chunk that came
 * on a second try would show without its styles. So the stylesheets that
 * failed are asked for again (`mend`) before a chunk is: best effort, as a
 * chunk without one shared stylesheet is better than no chunk. One is
 * given up only when the server says it is gone (`missing`, a 404) or the
 * page is known to be stale: a failure that passes (offline, a 502 during
 * a deploy, a timeout) is never counted against it, however many there
 * were, as nothing else would ask for it again in this tab. `mend` waits
 * for none longer than an attempt's time.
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

/** Whether the server says the file at `url` is gone: its lasting 404 for a hashed name the build lacks. No answer (offline), or any other, isn't that. */
const missing = (url: string): Promise<boolean> =>
    fetch(url, { method: 'HEAD', cache: 'no-store', signal: AbortSignal.timeout(ATTEMPT_MS) }).then(
        (r) => r.status === 404,
        () => false,
    );

let probe: Promise<boolean> | undefined;
/** After a failure: whether a new build is out (this page's entry script is gone; offline, it isn't known to be), one probe at a time. */
export const newBuild = (): Promise<boolean> => {
    const entry = document.querySelector<HTMLScriptElement>('script[type=module][src]');
    return stale() || !entry ? Promise.resolve(stale()) : (probe ??= missing(entry.src).then((gone) => ((probe = undefined), gone && (setStale(true), true))));
};

/** A press whose code didn't come: a toast when it was the network; for a new build the frame's reload says it. */
export const failed = () => void newBuild().then((s) => s || notify({ title: t('web.problem.network'), kind: 'error' }));

/** Stylesheets that failed to load and aren't known to be gone, each with the attempt to load it again that is under way. */
const broken = new Map<HTMLLinkElement, { p: Promise<void> | null }>();
addEventListener(
    'error',
    (e) => {
        const l = e.target;
        // Not `mend`'s own copies (the mark is an empty string, so its presence is asked): one taken for a broken
        // stylesheet was copied in turn, off the page, where it never settles, and `mend` then waited its whole time.
        if (l instanceof HTMLLinkElement && l.rel === 'stylesheet' && !('mend' in l.dataset) && !broken.has(l)) broken.set(l, { p: null });
    },
    true,
);

/**
 * Asks again for each stylesheet that failed (a copy beside it, which replaces it once loaded); settles either way,
 * within an attempt's time. Before every chunk. A copy that fails is asked for again before the next chunk, unless
 * the server then says the file is gone or the page is stale: its dead link stays, so Vite, which skips a
 * stylesheet the document has a link for, goes on to the chunk without it.
 */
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
                            if (stale()) broken.delete(old);
                            else void missing(old.href).then((gone) => gone && broken.delete(old));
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
