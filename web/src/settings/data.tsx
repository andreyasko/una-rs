/**
 * Settings > Your data (docs/web-member-settings.md, "Sections in detail"):
 *
 * - Download your data: not yet (export is server slice S3); the card says
 *   so, and who can send a copy meanwhile.
 * - Delete your account, in a box of its own: what happens, said plainly as
 *   at once and for good (signed out everywhere, the profiles gone from the
 *   site, the address freed, no grace period); what stays, unless "Also
 *   delete what I wrote" (`delete_content`) is ticked; what may refuse it,
 *   before the button, for an administrator or a Studio owner; then the
 *   site's word for delete, typed, and the password where the account has
 *   one (without one, the confirm dialog asks, app/send.ts). Done, the app
 *   is signed out and says so on the home page.
 *
 * A lazy chunk.
 */
import { createSignal, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Problem, type Me } from '../app/api';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { fieldText, problemText } from '../app/problems';
import { useNavigate } from '../app/router';
import { send } from '../app/send';
import { signedOut } from '../app/session';
import { forgetDrafts } from '../compose/draft';
import { deletionHolds, ownProfiles, typedWord } from './rules';
import { FieldError, problemCode } from './parts';

export function DataSection(props: { me: Me }): JSX.Element {
    return (
        <div class="settings-body" data-ui="settings-data">
            <section class="card" aria-labelledby="export-heading" data-ui="settings-export">
                <h2 id="export-heading">{t('web.settings.data.export')}</h2>
                <p class="muted">{t('web.settings.data.export.soon')}</p>
            </section>
            <DeleteAccount me={props.me} />
        </div>
    );
}

function DeleteAccount(props: { me: Me }): JSX.Element {
    const navigate = useNavigate();
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const [wordWrong, setWordWrong] = createSignal(false);
    const word = () => t('web.settings.data.delete.word');
    const holds = () => deletionHolds(props.me);
    const names = () =>
        ownProfiles(props.me.profiles)
            .map((p) => p.display_name)
            .join(', ');
    let root: HTMLFormElement | undefined;

    const submit = async (e: SubmitEvent) => {
        e.preventDefault();
        if (busy() || !root) return;
        const form = new FormData(root);
        setError(null);
        if (!typedWord(String(form.get('word') ?? ''), word())) {
            setWordWrong(true);
            queueMicrotask(() => root?.querySelector<HTMLElement>('input[name=word]')?.focus());
            return;
        }
        setWordWrong(false);
        setBusy(true);
        try {
            await send('POST', '/me/delete', {
                delete_content: form.get('delete_content') === 'on',
                current_password: props.me.account.has_password ? String(form.get('current_password') ?? '') : null,
            });
            // The account is gone and so is the session: nothing of it stays in this browser.
            forgetDrafts();
            signedOut();
            navigate('/');
            notify({ title: t('web.settings.data.deleted'), kind: 'success' });
        } catch (err) {
            if (err instanceof Problem && err.dismissed) return;
            setError(err);
            queueMicrotask(() => (root?.querySelector<HTMLElement>('[aria-invalid="true"]') ?? root?.querySelector<HTMLElement>('[data-ui="delete-error"]'))?.focus());
        } finally {
            setBusy(false);
        }
    };
    const passwordError = () => (problemCode(error()) === 'invalid_credentials' ? problemText(error()) : fieldText(error(), 'current_password'));
    const other = () => (error() && !passwordError() ? problemText(error()) : '');

    return (
        <section class="card settings-danger" aria-labelledby="delete-heading" data-ui="settings-delete">
            <h2 id="delete-heading">{t('web.settings.data.delete')}</h2>
            <ul class="settings-facts">
                <li>{t('web.settings.data.delete.at_once')}</li>
                <li>{t('web.settings.data.delete.profiles', { names: names() })}</li>
                <li>{t('web.settings.data.delete.stays')}</li>
            </ul>
            <Show when={holds().admin || holds().owner}>
                <p class="settings-note warn" data-ui="delete-holds">
                    {holds().owner ? t('web.settings.data.delete.owner') : t('web.settings.data.delete.admin')}
                </p>
            </Show>
            <form class="stack settings-form" data-ui="delete-form" ref={(el: HTMLFormElement) => (root = el)} onSubmit={(e) => void submit(e)} novalidate>
                <div class="ui-field">
                    <label class="choice">
                        <input type="checkbox" name="delete_content" data-ui="delete-content" aria-describedby="delete-content-help" />
                        <span>{t('web.settings.data.delete.content')}</span>
                    </label>
                    <span class="muted small" id="delete-content-help">
                        {t('web.settings.data.delete.content.help')}
                    </span>
                </div>
                <label class="ui-field">
                    <span class="ui-label">{t('web.settings.data.delete.type', { word: word() })}</span>
                    <input class="ui-input" name="word" autocomplete="off" autocapitalize="characters" spellcheck={false} required data-ui="delete-word" aria-invalid={wordWrong() ? 'true' : undefined} aria-describedby={wordWrong() ? 'delete-word-error' : undefined} />
                    <FieldError id="delete-word-error" text={wordWrong() ? t('web.settings.data.delete.type_wrong', { word: word() }) : null} />
                </label>
                <Show when={props.me.account.has_password}>
                    <label class="ui-field">
                        <span class="ui-label">{t('form.identity.current_password')}</span>
                        <input class="ui-input" name="current_password" type="password" autocomplete="current-password" required data-ui="delete-password" aria-invalid={passwordError() ? 'true' : undefined} aria-describedby={passwordError() ? 'delete-password-error' : undefined} />
                        <FieldError id="delete-password-error" text={passwordError()} />
                    </label>
                </Show>
                <Show when={other()}>
                    <p class="form-error" role="alert" tabindex="-1" data-ui="delete-error">
                        {other()}
                    </p>
                </Show>
                <div class="actions start">
                    <button type="submit" class="button danger" data-ui="delete-account" aria-disabled={busy() ? 'true' : undefined}>
                        {t('web.settings.data.delete.button')}
                    </button>
                </div>
            </form>
        </section>
    );
}
