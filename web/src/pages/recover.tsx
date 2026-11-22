/**
 * `/recover-account`: the way back in by mail where passwords are off
 * (docs/sign-in-providers.md, "Recovery where passwords are off").
 *
 * Without a token it asks for the account's email and has the mail sent
 * (`POST /auth/password/forgot`, which answers the same whoever asks). The
 * mail holds a link back here with `?token=`, or, for an account whose
 * provider vouches for its address, names the provider to sign in through
 * and holds no link.
 *
 * With a token it says what recovering does and waits for a press: a link
 * a mail scanner opens recovers nothing. The press posts the token with no
 * password (`POST /auth/password/reset`), which signs the mailbox's holder
 * in, or asks the second factor the account keeps. A lazy route.
 */
import { createSignal, Match, Switch } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { forgot, recover, verifyTwoFactor } from '../app/auth';
import { t } from '../app/i18n';
import { useNavigate, useSearchParams } from '../app/router';
import { useTitle } from '../frame/title';
import { Alert, CodeForm, Outcome } from './sign-in-parts';

export function Recover(): JSX.Element {
    const navigate = useNavigate();
    const [params] = useSearchParams();
    const token = params.token;
    const [view, setView] = createSignal<{ is: 'ask' | 'confirm' } | { is: 'sent'; email: string } | { is: 'code'; challenge: string }>({ is: token ? 'confirm' : 'ask' });
    const [error, setError] = createSignal<unknown>(null);
    const [busy, setBusy] = createSignal(false);
    useTitle(() => (view().is === 'sent' ? t('web.recover.sent.title') : t('web.recover.title')));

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
    const done = () => navigate('/', { replace: true });
    const ask = (e: SubmitEvent) => {
        e.preventDefault();
        const email = String(new FormData(e.currentTarget as HTMLFormElement).get('email') ?? '').trim();
        void run(async () => {
            await forgot(email);
            setView({ is: 'sent', email });
        });
    };
    const confirm = () =>
        void run(async () => {
            const step = await recover(token!);
            if (step.status === 'two_factor_required') setView({ is: 'code', challenge: step.challenge });
            else done();
        });
    const back = (
        <p class="muted small center">
            <a href="/sign-in">{t('web.external.back')}</a>
        </p>
    );

    return (
        <div class="page auth" data-ui="recover" data-step={view().is}>
            <div class="card stack">
                <Switch>
                    <Match when={view().is === 'ask'}>
                        <form class="stack" onSubmit={ask}>
                            <h1>{t('web.recover.title')}</h1>
                            <p class="say muted">{t('web.recover.text')}</p>
                            <label class="ui-field">
                                <span class="ui-label">{t('form.identity.email')}</span>
                                <input class="ui-input" name="email" type="email" autocomplete="email" required autofocus />
                            </label>
                            <Alert error={error()} />
                            <button type="submit" class="button primary wide" aria-disabled={busy() ? 'true' : undefined}>
                                {t('web.recover.send')}
                            </button>
                        </form>
                        {back}
                    </Match>
                    <Match when={view().is === 'sent' && (view() as { is: 'sent'; email: string })}>
                        {(v) => (
                            <>
                                <Outcome>{t('web.recover.sent.title')}</Outcome>
                                <p class="say" role="status" data-ui="recover-sent">
                                    {t('web.recover.sent.text', { email: v().email })}
                                </p>
                                {back}
                            </>
                        )}
                    </Match>
                    <Match when={view().is === 'confirm'}>
                        <h1>{t('web.recover.title')}</h1>
                        <p class="say muted">{t('web.recover.confirm.text')}</p>
                        <Alert error={error()} />
                        <div class="actions">
                            <button type="button" class="button primary wide" data-ui="recover-confirm" aria-disabled={busy() ? 'true' : undefined} onClick={confirm}>
                                {t('web.recover.confirm')}
                            </button>
                        </div>
                        {back}
                    </Match>
                    <Match when={view().is === 'code' && (view() as { is: 'code'; challenge: string })}>
                        {(v) => (
                            <>
                                <h1>{t('web.recover.title')}</h1>
                                <CodeForm challenge={v().challenge} verify={verifyTwoFactor} done={done} />
                            </>
                        )}
                    </Match>
                </Switch>
            </div>
        </div>
    );
}
