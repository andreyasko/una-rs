/**
 * "Confirm it's you": what an admin's write answered `403
 * confirmation_required` opens. The password, and the authenticator code
 * when the account has two-factor on (or una-rs asks for one), go to
 * `POST /me/confirm`, with no Idempotency-Key (app/send.ts, `UNKEYED`); una-rs then
 * allows sensitive changes from this session for ten minutes, and the write
 * is sent again (app/send.ts). Closing it (Escape, the close icon, Cancel)
 * gives up the write. A press outside does nothing, so a stray click doesn't
 * lose what was typed. Loaded when first needed, with UI SDK's dialog.
 */
import { createSignal, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Prompt } from '../ui/dialog';
import { Problem } from '../app/api';
import { send } from '../app/send';
import { t } from '../app/i18n';
import { fieldText, problemText } from '../app/problems';
import { me } from '../app/session';
import { confirmDone, confirmOpen, confirming, setConfirming } from './frame';

/** The dialog as the frame asks for it (frame.tsx's `confirming`): unmounted once it has animated out. */
export function ConfirmHost(): JSX.Element {
    return <ConfirmDialog open={confirmOpen()} finalFocus={confirming()!.opener} done={confirmDone} settled={(isOpen) => isOpen || setConfirming(null)} />;
}

export function ConfirmDialog(props: { open: boolean; finalFocus: HTMLElement | null; done: (confirmed: boolean) => void; settled: (open: boolean) => void }): JSX.Element {
    const [error, setError] = createSignal<unknown>(null);
    const [busy, setBusy] = createSignal(false);
    // The account's two-factor as /me said, or as una-rs says now: turned on in another tab since /me was read,
    // the confirmation answers 422 code_required on `code`, and the field must show to be filled in.
    const [askedCode, setAskedCode] = createSignal(false);
    const twoFactor = () => askedCode() || (me()?.account.two_factor ?? false);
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
            if (err instanceof Problem && (err.code === 'code_required' || err.errors.some((x) => x.field === 'code')) && !twoFactor()) {
                setAskedCode(true);
                queueMicrotask(() => document.querySelector<HTMLInputElement>('[data-ui="confirm-form"] input[name=code]')?.focus());
            }
            setError(err);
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
