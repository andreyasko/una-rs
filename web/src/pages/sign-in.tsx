/**
 * `/sign-in`: email and password, then the authenticator code when the
 * account has two-factor on. `?next=` is where to go afterwards, a path on
 * this site only. A lazy route.
 */
import { createSignal, Show } from 'solid-js';
import { useNavigate, useSearchParams } from '@solidjs/router';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { problemText } from '../app/problems';
import { signIn, verifyTwoFactor, type SignIn as Step } from '../app/auth';
import { me } from '../app/session';
import { useTitle } from '../frame/title';

/** A path on this site, never another origin (`//evil.example`, `/\evil`). */
export function safeNext(next: unknown): string {
    const path = typeof next === 'string' ? next : '';
    return path.startsWith('/') && !path.startsWith('//') && !path.startsWith('/\\') ? path : '/';
}

export function SignIn(): JSX.Element {
    const navigate = useNavigate();
    const [params] = useSearchParams();
    const [challenge, setChallenge] = createSignal<string | null>(null);
    const [error, setError] = createSignal<unknown>(null);
    const [busy, setBusy] = createSignal(false);
    useTitle(() => t('page.sign_in'));

    const after = (step: Step) => {
        if (step.status === 'two_factor_required') {
            setChallenge(step.challenge);
            queueMicrotask(() => document.querySelector<HTMLInputElement>('input[name=code]')?.focus());
            return;
        }
        navigate(safeNext(params.next), { replace: true });
    };

    const submit = async (e: SubmitEvent) => {
        e.preventDefault();
        if (busy()) return;
        const form = new FormData(e.currentTarget as HTMLFormElement);
        setBusy(true);
        setError(null);
        try {
            const c = challenge();
            after(
                c
                    ? await verifyTwoFactor(c, String(form.get('code') ?? '').trim())
                    : await signIn(String(form.get('email') ?? '').trim(), String(form.get('password') ?? '')),
            );
        } catch (err) {
            setError(err);
        } finally {
            setBusy(false);
        }
    };

    return (
        <div class="page auth" data-ui="sign-in">
            <form class="card stack" onSubmit={submit}>
                <h1>{t('page.sign_in')}</h1>
                <Show when={me()}>
                    <p class="muted">{t('web.sign_in.already')}</p>
                </Show>
                <Show
                    when={challenge()}
                    fallback={
                        <>
                            <label class="ui-field">
                                <span class="ui-label">{t('form.identity.email')}</span>
                                <input class="ui-input" name="email" type="email" autocomplete="username" required autofocus />
                            </label>
                            <label class="ui-field">
                                <span class="ui-label">{t('web.sign_in.password')}</span>
                                <input class="ui-input" name="password" type="password" autocomplete="current-password" required />
                            </label>
                        </>
                    }
                >
                    <p class="muted">{t('web.sign_in.code_help')}</p>
                    <label class="ui-field">
                        <span class="ui-label">{t('web.sign_in.code')}</span>
                        <input class="ui-input" name="code" inputmode="numeric" autocomplete="one-time-code" required />
                    </label>
                </Show>
                <Show when={error()}>
                    {(e) => (
                        <p class="form-error" role="alert" data-ui="form-error">
                            {problemText(e())}
                        </p>
                    )}
                </Show>
                <button type="submit" class="button primary wide" aria-disabled={busy() ? "true" : undefined}>
                    {challenge() ? t('web.sign_in.verify') : t('menu.sign_in')}
                </button>
                <p class="muted small center">
                    <a href="/forgot-password">{t('page.forgot_password')}</a> · <a href="/sign-up">{t('menu.sign_up')}</a>
                </p>
            </form>
        </div>
    );
}
