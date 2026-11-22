/**
 * What the sign-in page, the page a provider sends the browser back to and
 * the recovery page share: the providers' buttons, the second step's code,
 * an outcome's heading, which takes focus when it appears, and a problem
 * said in a live region. Loaded with those pages, never on the first load.
 */
import { createSignal, For, onCleanup, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { problemText } from '../app/problems';
import { startExternal, type Provider, type SignIn as Step } from '../app/auth';
import './sign-in.css';

/** Focuses `el` once it is in the page: a `ref` runs before its element is put there. */
export const focusSoon = (el: HTMLElement) => queueMicrotask(() => (el.isConnected ? el.focus() : requestAnimationFrame(() => el.focus())));

/**
 * The heading of what a step came to. Focus moves to it when it appears, so a screen reader reads the outcome
 * and the next Tab starts from it.
 */
export function Outcome(props: { children: JSX.Element }): JSX.Element {
    return (
        <h1 tabindex="-1" ref={focusSoon} data-ui="outcome">
            {props.children}
        </h1>
    );
}

/** A problem in the catalog's words, announced when it appears. */
export function Alert(props: { error: unknown }): JSX.Element {
    return (
        <Show when={props.error && problemText(props.error)}>
            {(words) => (
                <p class="form-error" role="alert" data-ui="form-error">
                    {words()}
                </p>
            )}
        </Show>
    );
}

/** A button per provider offered, by the name the site gives it: no logo, since the page loads nothing from elsewhere. */
export function Providers(props: { providers: Provider[]; next: string; invite?: string; divider?: boolean; label?: (name: string) => string; failed: (error: unknown) => void }): JSX.Element {
    const [leaving, setLeaving] = createSignal<string | null>(null);
    // Back from the provider's page may restore this one as it was left: its buttons work again.
    const back = (e: PageTransitionEvent) => e.persisted && setLeaving(null);
    window.addEventListener('pageshow', back);
    onCleanup(() => window.removeEventListener('pageshow', back));
    const go = (p: Provider) => {
        if (leaving()) return;
        setLeaving(p.id);
        props.failed(null);
        startExternal(p, props.next, props.invite).catch((e: unknown) => {
            setLeaving(null);
            props.failed(e);
        });
    };
    return (
        <Show when={props.providers.length}>
            <Show when={props.divider}>
                <p class="or" data-ui="or">
                    {t('web.sign_in.or')}
                </p>
            </Show>
            <ul class="ways" aria-label={t('web.sign_in.services')} data-ui="providers">
                <For each={props.providers}>
                    {(p) => (
                        <li>
                            <button
                                type="button"
                                class="button wide"
                                data-ui="provider"
                                data-provider={p.id}
                                aria-disabled={leaving() ? 'true' : undefined}
                                aria-busy={leaving() === p.id ? 'true' : undefined}
                                onClick={() => go(p)}
                            >
                                {(props.label ?? ((name: string) => t('web.sign_in.with', { name })))(p.name)}
                            </button>
                        </li>
                    )}
                </For>
            </ul>
        </Show>
    );
}

/** The authenticator code of a sign-in's second step, whichever way the first was made. */
export function CodeForm(props: { challenge: string; verify: (challenge: string, code: string) => Promise<Step>; done: () => void }): JSX.Element {
    const [error, setError] = createSignal<unknown>(null);
    const [busy, setBusy] = createSignal(false);
    const submit = async (e: SubmitEvent) => {
        e.preventDefault();
        if (busy()) return;
        const form = new FormData(e.currentTarget as HTMLFormElement);
        setBusy(true);
        setError(null);
        try {
            const step = await props.verify(props.challenge, String(form.get('code') ?? '').trim());
            if (step.status === 'signed_in') props.done();
        } catch (err) {
            setError(err);
        } finally {
            setBusy(false);
        }
    };
    return (
        <form class="stack" onSubmit={submit} data-ui="code-form">
            <p class="muted">{t('web.sign_in.code_help')}</p>
            <label class="ui-field">
                <span class="ui-label">{t('web.sign_in.code')}</span>
                <input class="ui-input" name="code" inputmode="numeric" autocomplete="one-time-code" required ref={focusSoon} />
            </label>
            <Alert error={error()} />
            <button type="submit" class="button primary wide" aria-disabled={busy() ? 'true' : undefined}>
                {t('web.sign_in.verify')}
            </button>
        </form>
    );
}
