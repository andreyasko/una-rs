/**
 * When to ask una-rs again for what its settings decide (what the account may do,
 * the menus, what a list lets its viewer do): after `config.changed`, and each time
 * the change stream starts again, since a `config.changed` sent meanwhile isn't
 * repeated. The stream starts with its first `sync` frame, the one with `protocol`:
 * a socket the server opens only to close (one connection too many) never gets there.
 *
 * Every open app hears `config.changed` at once, and a server that stops closes every
 * socket at once, so each app asks at a moment of its own within `WITHIN_MS`, once for
 * everything changed before it.
 */
export const WITHIN_MS = 2000;
/** Not at once: the hint can come before una-rs has read again what was saved. */
export const AFTER_MS = 250;

type Options = {
    ask: () => void;
    random?: () => number;
};

/** Answers what takes each message of the socket. */
export function watchSettings({ ask, random = Math.random }: Options): (message: { type: string; protocol?: number }) => void {
    let timer: ReturnType<typeof setTimeout> | null = null;
    let started = false;
    return ({ type, protocol }) => {
        const starts = type === 'sync' && !!protocol;
        const again = starts && started;
        if (starts) started = true;
        if (!again && type !== 'config.changed') return;
        timer ??= setTimeout(() => {
            timer = null;
            ask();
        }, AFTER_MS + random() * WITHIN_MS);
    };
}

/** Lists the change stream keeps in step by itself (`live.ts`). */
const KEPT = /\/api\/v1\/(feeds\/|notifications(\?|$))/;

/**
 * Whether what is cached under `key` says what its viewer may do and isn't kept by the
 * change stream. Not what a form was filled in from: someone may be typing in it.
 */
export function saysWhatMayBeDone(key: readonly unknown[]): boolean {
    if (key[0] !== 'una-rs') return false;
    if (key[1] === 'list') return !KEPT.test(String(key[2] ?? ''));
    return key[1] === 'menu-items' || key[1] === 'choices' || key[1] === 'connections';
}
