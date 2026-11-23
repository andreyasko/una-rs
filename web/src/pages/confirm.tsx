/**
 * `/confirm?token=`: the link a mailed confirmation carries
 * (docs/web-member-settings.md, "By mail"). It says what pressing does and
 * waits for the press, so a mail scanner opening the link confirms nothing;
 * asks the authenticator's code with two-factor on; posts `confirmIdentity`
 * with `email_token` (no Idempotency-Key: app/send.ts, `UNKEYED`); and,
 * confirmed, tells the tab whose dialog waits over `una.confirm`, which
 * then sends its write. A link opened in another browser is another
 * session's: `invalid_token`, said as "open it where you asked for it".
 * Reached through the member's page; a lazy chunk.
 */
import { createSignal, Match, Show, Switch } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Problem } from '../app/api';
import { t } from '../app/i18n';
import { fieldText, problemText } from '../app/problems';
import { send } from '../app/send';
import { loadMe, me } from '../app/session';
import { useTitle } from '../frame/title';
import type { ConfirmMessage } from '../settings/model';
import { Outcome } from './sign-in-parts';
import './sign-in.css';

export function ConfirmPage(props: { token: string }): JSX.Element {
    useTitle(() => t('web.confirm.title'));
    const [done, setDone] = createSignal(false);
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const twoFactor = () => me()?.account.two_factor ?? false;
    const submit = async (e: SubmitEvent) => {
        e.preventDefault();
        if (busy() || !props.token) return;
        const form = new FormData(e.currentTarget as HTMLFormElement);
        setBusy(true);
        setError(null);
        try {
            const r = await send<{ until: string }>('POST', '/me/confirm', { email_token: props.token, code: twoFactor() ? String(form.get('code') ?? '').trim() : null });
            if (typeof BroadcastChannel === 'function') {
                const channel = new BroadcastChannel('una.confirm');
                channel.postMessage({ type: 'confirmed', until: r.until } satisfies ConfirmMessage);
                channel.close();
            }
            setDone(true);
            void loadMe().catch(() => {});
        } catch (err) {
            setError(err);
        } finally {
            setBusy(false);
        }
    };
    const words = (err: unknown) => (err instanceof Problem && err.code === 'invalid_token' ? t('web.confirm.link.elsewhere') : problemText(err));
    return (
        <div class="page auth" data-ui="confirm-page" data-outcome={done() ? 'confirmed' : props.token ? 'ask' : 'lost'}>
            <div class="card stack">
                <Switch>
                    <Match when={done()}>
                        <Outcome>{t('web.external.confirmed.title')}</Outcome>
                        <p class="say" role="status" data-ui="confirm-page-done">
                            {t('web.confirm.link.done')}
                        </p>
                        <div class="actions">
                            <a class="button wide" href="/settings">
                                {t('web.settings.title')}
                            </a>
                        </div>
                    </Match>
                    <Match when={!props.token}>
                        <Outcome>{t('web.confirm.title')}</Outcome>
                        <p class="say form-error" role="alert">
                            {t('problem.invalid_token')}
                        </p>
                    </Match>
                    <Match when={true}>
                        <h1>{t('web.confirm.title')}</h1>
                        <form class="stack" onSubmit={submit} data-ui="confirm-page-form">
                            <p class="say muted">{t('web.confirm.link.text')}</p>
                            <Show when={twoFactor()}>
                                <label class="ui-field">
                                    <span class="ui-label">{t('web.sign_in.code')}</span>
                                    <input class="ui-input" name="code" inputmode="numeric" autocomplete="one-time-code" required aria-invalid={fieldText(error(), 'code') ? 'true' : undefined} />
                                    <Show when={fieldText(error(), 'code')}>{(m) => <span class="field-error">{m()}</span>}</Show>
                                </label>
                            </Show>
                            <Show when={error() && !fieldText(error(), 'code')}>
                                <p class="say form-error" role="alert" data-ui="form-error">
                                    {words(error())}
                                </p>
                            </Show>
                            <button type="submit" class="button primary wide" data-ui="confirm-page-submit" aria-disabled={busy() ? 'true' : undefined}>
                                {t('web.confirm.submit')}
                            </button>
                        </form>
                    </Match>
                </Switch>
            </div>
        </div>
    );
}
