/**
 * The pages a mailed link leads to, and the one that has the mail sent:
 *
 * - `/forgot-password`: the account's email, and a reset link mailed to it
 *   (`POST /auth/password/forgot`, which answers the same whoever asks).
 *   Where passwords are off the same request mails a recovery instead, so
 *   the page is the recovery page's first step (pages/recover.tsx).
 * - `/reset-password?token=`: a new password (`POST /auth/password/reset`).
 *   It signs every session of the account out, this one too, so the page
 *   then leads to sign-in. A link that isn't good leads back to the first
 *   page for a new one.
 * - `/verify-email?token=`: confirms the address the link was mailed to
 *   (`POST /auth/email/verify`), after a press, as a mail scanner opening
 *   the link confirms nothing. A member signed in here whose link isn't
 *   good can have a new one sent.
 *
 * Lazy routes, one chunk.
 */
import { createSignal, Match, Show, Switch } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, Problem } from '../app/api';
import { forgot, resendVerification, resetPassword, verifyEmail } from '../app/auth';
import { t } from '../app/i18n';
import { useSearchParams } from '../app/router';
import { me } from '../app/session';
import { fieldText } from '../app/problems';
import { useTitle } from '../frame/title';
import { PasswordControl } from '../ui/form-controls';
import { PASSWORD_WORDS, passwordRules, propertyOf, type Form } from './form-fields';
import { Alert, Outcome } from './sign-in-parts';

/** Runs one request at a time, keeping its problem for the page to say. */
function useRun() {
    const [error, setError] = createSignal<unknown>(null);
    const [busy, setBusy] = createSignal(false);
    const run = async (what: () => Promise<void>) => {
        if (busy()) return;
        setBusy(true);
        setError(null);
        try {
            await what();
        } catch (err) {
            setError(err);
        } finally {
            setBusy(false);
        }
    };
    return { error, busy, run, waiting: () => (busy() ? 'true' : undefined) } as const;
}

const BackToSignIn = () => (
    <p class="muted small center">
        <a href="/sign-in">{t('web.external.back')}</a>
    </p>
);

const badLink = (error: unknown) => error instanceof Problem && (error.code === 'invalid_token' || error.status === 401);

export function ForgotPassword(): JSX.Element {
    const [sent, setSent] = createSignal<string | null>(null);
    const { error, run, waiting } = useRun();
    useTitle(() => (sent() ? t('web.recover.sent.title') : t('page.forgot_password')));
    const ask = (e: SubmitEvent) => {
        e.preventDefault();
        const email = String(new FormData(e.currentTarget as HTMLFormElement).get('email') ?? '').trim();
        void run(async () => {
            await forgot(email);
            setSent(email);
        });
    };
    return (
        <div class="page auth" data-ui="forgot-password" data-step={sent() ? 'sent' : 'ask'}>
            <div class="card stack">
                <Show
                    when={sent()}
                    fallback={
                        <form class="stack" onSubmit={ask}>
                            <h1>{t('page.forgot_password')}</h1>
                            <p class="say muted">{t('web.forgot.text')}</p>
                            <label class="ui-field">
                                <span class="ui-label">{t('form.identity.email')}</span>
                                <input class="ui-input" name="email" type="email" autocomplete="email" required autofocus />
                            </label>
                            <Alert error={error()} />
                            <button type="submit" class="button primary wide" aria-disabled={waiting()}>
                                {t('web.recover.send')}
                            </button>
                        </form>
                    }
                >
                    {(email) => (
                        <>
                            <Outcome>{t('web.recover.sent.title')}</Outcome>
                            <p class="say" role="status" data-ui="forgot-sent">
                                {t('web.recover.sent.text', { email: email() })}
                            </p>
                        </>
                    )}
                </Show>
                <BackToSignIn />
            </div>
        </div>
    );
}

export function ResetPassword(): JSX.Element {
    const [params] = useSearchParams();
    const token = params.token;
    const [done, setDone] = createSignal(false);
    const { error, run, waiting } = useRun();
    // The site's rule for a new password, from the form; without it the server still says what's wrong.
    const [rule, setRule] = createSignal<{ minLength?: number; maxLength?: number }>({});
    const [edited, setEdited] = createSignal<unknown>(null);
    if (token) get<Form>('/forms/identity.reset_password').then((f) => setRule(propertyOf(f, 'password')), () => undefined);
    useTitle(() => (done() ? t('web.reset.done') : t('page.reset_password')));
    const submit = (e: SubmitEvent) => {
        e.preventDefault();
        const password = String(new FormData(e.currentTarget as HTMLFormElement).get('password') ?? '');
        void run(async () => {
            await resetPassword(token!, password);
            setDone(true);
        });
    };
    const AskAgain = () => (
        <div class="actions">
            <a class="button primary wide" href="/forgot-password" data-ui="reset-again">
                {t('web.reset.again')}
            </a>
        </div>
    );
    return (
        <div class="page auth" data-ui="reset-password" data-step={done() ? 'done' : token ? 'ask' : 'no-token'}>
            <div class="card stack">
                <Switch>
                    <Match when={done()}>
                        <Outcome>{t('web.reset.done')}</Outcome>
                        <p class="say" role="status" data-ui="reset-done">
                            {t('web.reset.done.text')}
                        </p>
                        <div class="actions">
                            <a class="button primary wide" href="/sign-in" data-ui="reset-sign-in">
                                {t('menu.sign_in')}
                            </a>
                        </div>
                    </Match>
                    <Match when={!token}>
                        <h1>{t('page.reset_password')}</h1>
                        <p class="say form-error" role="alert" data-ui="form-error">
                            {t('problem.invalid_token')}
                        </p>
                        <AskAgain />
                    </Match>
                    <Match when={token}>
                        <form class="stack" onSubmit={submit}>
                            <h1>{t('page.reset_password')}</h1>
                            <PasswordControl
                                id="reset-password-field"
                                name="password"
                                label={t('form.identity.password.new_password')}
                                required
                                autocomplete="new-password"
                                minLength={rule().minLength}
                                maxLength={rule().maxLength}
                                rules={passwordRules(rule())}
                                problems={{ valueMissing: t('problem.required'), get tooShort() { return passwordRules(rule())[0]?.label; } }}
                                error={edited() === error() ? null : fieldText(error(), 'password')}
                                onEdit={() => setEdited(() => error())}
                                words={PASSWORD_WORDS()}
                            />
                            <Show when={!fieldText(error(), 'password')}>
                                <Alert error={error()} />
                            </Show>
                            <button type="submit" class="button primary wide" aria-disabled={waiting()}>
                                {t('web.reset.submit')}
                            </button>
                        </form>
                        <Show when={badLink(error())}>
                            <AskAgain />
                        </Show>
                        <BackToSignIn />
                    </Match>
                </Switch>
            </div>
        </div>
    );
}

export function VerifyEmail(): JSX.Element {
    const [params] = useSearchParams();
    const token = params.token;
    const [view, setView] = createSignal<'confirm' | 'done' | 'resent'>('confirm');
    const { error, run, waiting } = useRun();
    useTitle(() => (view() === 'done' ? t('web.verify.done') : t('page.verify_email')));
    const confirm = () =>
        void run(async () => {
            await verifyEmail(token!);
            setView('done');
        });
    const resend = () =>
        void run(async () => {
            await resendVerification();
            setView('resent');
        });
    const Home = () => (
        <div class="actions">
            <a class="button wide" href="/" data-ui="verify-home">
                {t('web.not_found.home')}
            </a>
        </div>
    );
    return (
        <div class="page auth" data-ui="verify-email" data-step={token ? view() : 'no-token'}>
            <div class="card stack">
                <Switch>
                    <Match when={view() === 'done'}>
                        <Outcome>{t('web.verify.done')}</Outcome>
                        <p class="say" role="status" data-ui="verify-done">
                            {t('web.verify.done.text')}
                        </p>
                        <Home />
                    </Match>
                    <Match when={view() === 'resent'}>
                        <Outcome>{t('web.recover.sent.title')}</Outcome>
                        <p class="say" role="status" data-ui="verify-resent">
                            {t('web.verify.resent.text')}
                        </p>
                        <Home />
                    </Match>
                    <Match when={true}>
                        <h1>{t('page.verify_email')}</h1>
                        <Show
                            when={token}
                            fallback={
                                <p class="say form-error" role="alert" data-ui="form-error">
                                    {t('problem.invalid_token')}
                                </p>
                            }
                        >
                            <p class="say muted">{t('web.verify.text')}</p>
                        </Show>
                        <Alert error={error()} />
                        <Show when={token && !badLink(error())}>
                            <div class="actions">
                                <button type="button" class="button primary wide" data-ui="verify-confirm" aria-disabled={waiting()} onClick={confirm}>
                                    {t('web.verify.confirm')}
                                </button>
                            </div>
                        </Show>
                        {/* A link that isn't good: a member signed in here can have a new one sent. */}
                        <Show when={me() && (!token || badLink(error()))}>
                            <div class="actions">
                                <button type="button" class="button primary wide" data-ui="verify-resend" aria-disabled={waiting()} onClick={resend}>
                                    {t('web.verify.resend')}
                                </button>
                            </div>
                        </Show>
                        <Show when={!me()}>
                            <BackToSignIn />
                        </Show>
                    </Match>
                </Switch>
            </div>
        </div>
    );
}
