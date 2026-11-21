/**
 * "Confirm it's you": what an admin's write answered `403
 * confirmation_required` opens. The password, and the authenticator code
 * when the account has two-factor on, go to `POST /me/confirm`; una-rs then
 * allows sensitive changes from this session for ten minutes, and the write
 * is sent again (app/api.ts). Closing it (Escape, the close icon, Cancel)
 * gives up the write. A press outside does nothing, so a stray click doesn't
 * lose what was typed. Loaded when first needed, with UI SDK's dialog.
 */
import { createSignal, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Prompt } from '../ui/dialog';
import { send, type Problem } from '../app/api';
import { t } from '../app/i18n';
import { fieldText, problemText } from '../app/problems';
import { me } from '../app/session';

export function ConfirmDialog(props: { open: boolean; finalFocus: HTMLElement | null; done: (confirmed: boolean) => void; settled: (open: boolean) => void }): JSX.Element {
    const [error, setError] = createSignal<unknown>(null);
    const [busy, setBusy] = createSignal(false);
    const twoFactor = () => me()?.account.two_factor ?? false;
    const submit = async (e: SubmitEvent) => {
        e.preventDefault();
        if (busy()) return;
        const form = new FormData(e.currentTarget as HTMLFormElement);
        setBusy(true);
        setError(null);
        try {
            const code = String(form.get('code') ?? '').trim();
            await send('POST', '/me/confirm', { password: String(form.get('password') ?? ''), code: twoFactor() ? code : null });
            props.done(true);
        } catch (err) {
            setError(err as Problem);
        } finally {
            setBusy(false);
        }
    };
    return (
        <Prompt
            open={props.open}
            title={t('web.confirm.title')}
            description={t('web.confirm.description')}
            closeLabel={t('web.close')}
            finalFocus={props.finalFocus}
            onDismiss={() => props.done(false)}
            onSettled={props.settled}
        >
            <form class="stack" onSubmit={submit} data-ui="confirm-form">
                <label class="ui-field">
                    <span class="ui-label">{t('form.identity.current_password')}</span>
                    <input class="ui-input" name="password" type="password" autocomplete="current-password" required />
                </label>
                <Show when={twoFactor()}>
                    <label class="ui-field">
                        <span class="ui-label">{t('web.sign_in.code')}</span>
                        <input class="ui-input" name="code" inputmode="numeric" autocomplete="one-time-code" required />
                        <Show when={fieldText(error(), 'code')}>{(m) => <span class="field-error">{m()}</span>}</Show>
                    </label>
                </Show>
                <Show when={error()}>
                    {(e) => (
                        <p class="form-error" role="alert">
                            {problemText(e())}
                        </p>
                    )}
                </Show>
                <div class="actions">
                    <button type="button" class="button" onClick={() => props.done(false)}>
                        {t('web.cancel')}
                    </button>
                    <button type="submit" class="button primary" aria-disabled={busy() ? "true" : undefined}>
                        {t('web.confirm.submit')}
                    </button>
                </div>
            </form>
        </Prompt>
    );
}
