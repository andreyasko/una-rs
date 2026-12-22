/**
 * What Studio's screens share: loading a route's answer into a signal
 * (`load`), so a screen keeps what it shows while it asks again after a
 * write, and the words for a problem in place (`ProblemNote`). A problem
 * the confirm dialog's Cancel produced (`dismissed`) shows nothing.
 */
import { createSignal, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { problemText } from '../app/problems';
import { t } from '../app/i18n';
import { Busy } from '../ui/wait';

export type Loaded<T> = {
    data: () => T | undefined;
    error: () => unknown;
    busy: () => boolean;
    /** Asks again; what is shown stays until the answer. */
    reload: () => Promise<void>;
    /** Replaces what is shown, as a write's answer says it is now. */
    set: (value: T) => void;
};

export function load<T>(fetch: () => Promise<T>): Loaded<T> {
    const [data, setData] = createSignal<{ value: T } | undefined>(undefined);
    const [error, setError] = createSignal<unknown>(null);
    const [busy, setBusy] = createSignal(true);
    let seq = 0;
    const reload = async () => {
        const mine = ++seq;
        setBusy(true);
        try {
            const value = await fetch();
            if (mine !== seq) return;
            setData({ value });
            setError(null);
        } catch (e) {
            if (mine === seq) setError(e);
        } finally {
            if (mine === seq) setBusy(false);
        }
    };
    queueMicrotask(() => void reload());
    return { data: () => data()?.value, error, busy, reload, set: (value: T) => setData({ value }) };
}

/** A problem's words, in place; nothing when there is none or it was dismissed. */
export function ProblemNote(props: { error: unknown; ui?: string }): JSX.Element {
    return (
        <Show when={props.error ? problemText(props.error) : ''}>
            {(text) => (
                <p class="form-error" role="alert" data-ui={props.ui ?? 'problem'}>
                    {text()}
                </p>
            )}
        </Show>
    );
}

/** While a screen's first answer is on its way, or it failed. */
export function Waiting(props: { loaded: Pick<Loaded<unknown>, "data" | "error" | "reload">; children: JSX.Element }): JSX.Element {
    return (
        <Show
            when={props.loaded.data() !== undefined}
            fallback={
                <Show when={props.loaded.error()} fallback={<div class="card" aria-busy="true"><Busy>{t('web.pending')}</Busy></div>}>
                    <section class="card">
                        <ProblemNote error={props.loaded.error()} ui="load-error" />
                        <button type="button" class="button" onClick={() => void props.loaded.reload()}>
                            {t('web.retry')}
                        </button>
                    </section>
                </Show>
            }
        >
            {props.children}
        </Show>
    );
}

/** A date and time in the catalog's language. */
export function when(iso: string | null | undefined, locale: string): string {
    if (!iso) return '';
    try {
        return new Intl.DateTimeFormat(locale, { dateStyle: 'medium', timeStyle: 'short' }).format(new Date(iso));
    } catch {
        return iso;
    }
}

/** A key read as words when the catalog has none: `max_per_upload` as "Max per upload". */
export function humanize(name: string): string {
    const text = name.replace(/[_.-]+/g, ' ').trim();
    return text.charAt(0).toUpperCase() + text.slice(1);
}
