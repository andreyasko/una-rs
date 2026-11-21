/**
 * How the boot asks una-rs for what the frame needs (the languages and the
 * catalog, the branding, who is signed in, the navigation): the first
 * attempt has `ATTEMPT_MS` to answer, each next one twice the time before
 * up to a minute (a link so slow that the catalog takes longer than 6 s
 * still gets it), and one that fails or doesn't answer in time is asked
 * again after 1 s, 2 s, 4 s … up to 30 s, for as long as it takes. The
 * Retry button and the browser coming back online cut both short: the
 * attempt under way is dropped and the next goes at once. During a deploy
 * a request can hang rather than fail, which once left a first load blank:
 * now index.html draws the frame's outline before any script runs, the
 * frame shows after the first failure, in the words below if the catalog
 * never came, and it keeps asking.
 *
 * `FALLBACK` is the only prose in the bundle: the error screen and its
 * button, in English and Russian, picked by the browser's languages (what
 * it sends as Accept-Language). Everything else is the catalog's.
 */
export const ATTEMPT_MS = 6000;
const MAX_ATTEMPT_MS = 60_000;
const MAX_WAIT_MS = 30_000;

/** How long attempt `n` (from 0) may take. */
export const attemptMs = (n: number) => Math.min(ATTEMPT_MS * 2 ** n, MAX_ATTEMPT_MS);

export const FALLBACK = {
    en: { lang: 'en', title: 'The site isn’t answering', text: 'This page keeps trying.', retry: 'Try again' },
    ru: { lang: 'ru', title: 'Сайт не отвечает', text: 'Страница пробует снова.', retry: 'Повторить' },
};

/** The fallback words in the browser's first language of the two, with that language's tag for `lang`. */
export function fallbackWords() {
    const ru = navigator.languages.find((l) => /^(ru|en)\b/i.test(l))?.toLowerCase().startsWith('ru');
    return ru ? FALLBACK.ru : FALLBACK.en;
}

let wake = new Set<() => void>();
/** Attempts under way; `retryNow` takes them out as it drops them. */
const running = new Set<AbortController>();
/** Cuts every wait and every attempt under way short: the next attempt goes now. */
export function retryNow() {
    const waiting = wake;
    wake = new Set();
    waiting.forEach((w) => w());
    running.forEach((c) => (running.delete(c), c.abort()));
}
addEventListener('online', retryNow);

/** Waits `ms`, or until `retryNow`. */
export function pause(ms: number): Promise<void> {
    return new Promise((resolve) => {
        const done = () => {
            clearTimeout(timer);
            wake.delete(done);
            resolve();
        };
        const timer = setTimeout(done, ms);
        wake.add(done);
    });
}

/**
 * `ask` until it answers, at most `tries` times: attempt `n` (from 0) gets
 * a signal that aborts after `attemptMs(n)`, and `failed` hears every failure. An
 * attempt `retryNow` dropped is asked again at once.
 */
export async function patiently<T>(ask: (signal: AbortSignal, attempt: number) => Promise<T>, failed?: (e: unknown) => void, tries = Infinity): Promise<T> {
    for (let n = 0; ; n++) {
        const c = new AbortController();
        running.add(c);
        const timer = setTimeout(() => c.abort(), attemptMs(n));
        try {
            return await ask(c.signal, n);
        } catch (e) {
            failed?.(e);
            if (n + 1 >= tries) throw e;
            // Dropped by Try again: no pause.
            if (running.has(c)) await pause(Math.min(1000 * 2 ** n, MAX_WAIT_MS));
        } finally {
            clearTimeout(timer);
            running.delete(c);
        }
    }
}
