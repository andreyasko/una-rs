/**
 * How the boot asks una-rs for what the frame needs (the languages and the
 * catalog, the branding, who is signed in, the navigation): each attempt
 * has `ATTEMPT_MS` to answer, and one that fails or doesn't answer in time
 * is asked again after 1 s, 2 s, 4 s … up to 30 s, for as long as it takes;
 * the Retry button and the browser coming back online ask at once. During a
 * deploy a request can hang rather than fail, which once left a first load
 * blank: now the frame shows after the first failure, in the words below if
 * the catalog never came, and keeps asking.
 *
 * `FALLBACK` is the only prose in the bundle: the error screen and its
 * button, in English and Russian, picked by the browser's languages (what
 * it sends as Accept-Language). Everything else is the catalog's.
 */
export const ATTEMPT_MS = 6000;
const MAX_WAIT_MS = 30_000;

export const FALLBACK = {
    en: { title: 'The site isn’t answering', text: 'This page keeps trying.', retry: 'Try again' },
    ru: { title: 'Сайт не отвечает', text: 'Страница пробует снова.', retry: 'Повторить' },
};

/** The fallback words in the browser's first language of the two. */
export function fallbackWords() {
    const ru = navigator.languages.find((l) => /^(ru|en)\b/i.test(l))?.toLowerCase().startsWith('ru');
    return ru ? FALLBACK.ru : FALLBACK.en;
}

let wake = new Set<() => void>();
/** Cuts every wait short: the next attempt goes now. */
export function retryNow() {
    const waiting = wake;
    wake = new Set();
    waiting.forEach((w) => w());
}
addEventListener('online', retryNow);

function pause(ms: number): Promise<void> {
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
 * `ask` until it answers, at most `tries` times: each attempt gets a signal
 * that aborts after `ATTEMPT_MS`, and `failed` hears every failure.
 */
export async function patiently<T>(ask: (signal: AbortSignal) => Promise<T>, failed?: (e: unknown) => void, tries = Infinity): Promise<T> {
    for (let n = 0; ; n++) {
        try {
            return await ask(AbortSignal.timeout(ATTEMPT_MS));
        } catch (e) {
            failed?.(e);
            if (n + 1 >= tries) throw e;
            await pause(Math.min(1000 * 2 ** n, MAX_WAIT_MS));
        }
    }
}
