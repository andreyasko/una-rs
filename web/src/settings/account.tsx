/**
 * Settings > Account (docs/web-member-settings.md, "Sections in detail"):
 * the address with whether it's confirmed, Resend, and a change waiting on
 * the new address's link with Cancel; Change as a form in place (the new
 * address, and the password when the account has one; without one the
 * change asks for a confirmation first, app/send.ts); the language, saved
 * to the account as the display popover saves it; the theme, for this
 * browser. Choices save as they change; what is typed is a form with its
 * own button. A lazy chunk.
 */
import { createSignal, For, lazy, Loading, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Me } from '../app/api';
import { applyLocale, catalog, languages, t } from '../app/i18n';
import { notify } from '../app/notify';
import { fieldText, problemText } from '../app/problems';
import { send } from '../app/send';
import { loadMe } from '../app/session';
import { density, setDensity, setTheme, theme, type Density, type Theme } from '../app/theme';
import { loadEmail, type AccountEmail } from './api';
import { ChoiceControl } from '../ui/form-controls';
import { Failed, problemCode } from './parts';

const AccessChoices = lazy(() => import('../frame/access').then((m) => ({ default: m.AccessChoices })));
const THEMES: Theme[] = ['light', 'dark', 'system'];
const DENSITIES: Density[] = ['standard', 'compact'];

export function AccountSection(props: { me: Me }): JSX.Element {
    return (
        <div class="settings-body" data-ui="settings-account">
            <Email me={props.me} />
            <section class="card" aria-labelledby="language-heading">
                <h2 id="language-heading">{t('web.display.language')}</h2>
                <Language me={props.me} />
            </section>
            <section class="card" aria-labelledby="theme-heading">
                <h2 id="theme-heading">{t('web.settings.appearance')}</h2>
                <fieldset class="choices" aria-describedby="theme-note">
                    <legend class="visually-hidden">{t('web.display.theme')}</legend>
                    <For each={THEMES}>
                        {(value) => (
                            <label class="choice">
                                <input type="radio" name="settings-theme" value={value} data-ui="settings-theme" checked={theme() === value} onChange={() => setTheme(value)} />
                                {t(`web.display.theme.${value}`)}
                            </label>
                        )}
                    </For>
                </fieldset>
                <p class="muted small" id="theme-note">
                    {t('web.settings.appearance.note')}
                </p>
                <fieldset class="choices" aria-describedby="density-note">
                    <legend>{t('web.display.density')}</legend>
                    <For each={DENSITIES}>
                        {(value) => (
                            <label class="choice">
                                <input type="radio" name="settings-density" value={value} data-ui="settings-density" checked={density() === value} onChange={() => setDensity(value)} />
                                {t(`web.display.density.${value}`)}
                            </label>
                        )}
                    </For>
                </fieldset>
                <p class="muted small" id="density-note">
                    {t('web.display.density.note')}
                </p>
                <Loading>
                    <AccessChoices name="settings" />
                </Loading>
            </section>
        </div>
    );
}

function Language(props: { me: Me }): JSX.Element {
    const [busy, setBusy] = createSignal(false);
    // The pick while it is saved; after, the language the account reads in, which a failed save leaves as it was.
    const [picked, setPicked] = createSignal<string | null>(null);
    const current = () => catalog()?.locale ?? props.me.account.locale;
    const change = async (locale: string) => {
        if (!locale || locale === current() || busy()) return;
        setPicked(locale);
        setBusy(true);
        try {
            await send('PATCH', '/me', { locale });
            await loadMe();
            await applyLocale(locale);
            notify({ title: t('web.settings.saved'), kind: 'success' });
        } catch (e) {
            notify({ title: problemText(e), kind: 'error' });
        } finally {
            setPicked(null);
            setBusy(false);
        }
    };
    return (
        <ChoiceControl
            id="settings-language"
            label={t('web.display.language')}
            hideLabel
            ui="settings-language"
            required
            choices={(languages()?.languages ?? []).map((l) => ({ value: l.locale, label: l.title }))}
            value={picked() ?? current()}
            busy={busy()}
            onChange={(v) => void change(v)}
        />
    );
}

function Email(props: { me: Me }): JSX.Element {
    const [email, setEmail] = createSignal<AccountEmail | null>(null);
    const [failure, setFailure] = createSignal<unknown>(null);
    const [changing, setChanging] = createSignal(false);
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const [said, setSaid] = createSignal('');
    let changeButton: HTMLButtonElement | undefined;
    const load = () => {
        setFailure(null);
        return loadEmail().then(setEmail, setFailure);
    };
    queueMicrotask(() => void load());

    const resend = async () => {
        if (busy()) return;
        setBusy(true);
        try {
            await send('POST', '/auth/email/resend');
            setSaid(t('web.settings.email.resent', { email: email()?.pending ?? email()?.email ?? '' }));
        } catch (e) {
            notify({ title: problemText(e), kind: 'error' });
        } finally {
            setBusy(false);
        }
    };
    const cancel = async () => {
        if (busy()) return;
        setBusy(true);
        try {
            await send('DELETE', '/me/email/pending');
            await load();
            setSaid(t('web.settings.email.cancelled'));
        } catch (e) {
            notify({ title: problemText(e), kind: 'error' });
        } finally {
            setBusy(false);
        }
    };
    const submit = async (e: SubmitEvent) => {
        e.preventDefault();
        if (busy()) return;
        const form = new FormData(e.currentTarget as HTMLFormElement);
        const to = String(form.get('email') ?? '').trim();
        setBusy(true);
        setError(null);
        try {
            await send('POST', '/me/email', { email: to, current_password: props.me.account.has_password ? String(form.get('current_password') ?? '') : null });
            await Promise.all([load(), loadMe()]);
            setChanging(false);
            setSaid(t('web.settings.email.sent', { email: to }));
            queueMicrotask(() => changeButton?.focus());
        } catch (err) {
            setError(err);
        } finally {
            setBusy(false);
        }
    };
    const emailError = () => fieldText(error(), 'email') ?? (problemCode(error()) === 'email_taken' ? problemText(error()) : null);
    const passwordError = () => (problemCode(error()) === 'invalid_credentials' ? problemText(error()) : fieldText(error(), 'current_password'));
    const otherError = () => (error() && !emailError() && !passwordError() ? problemText(error()) : '');

    return (
        <section class="card" id="email" aria-labelledby="email-heading" data-ui="settings-email">
            <h2 id="email-heading">{t('form.identity.email')}</h2>
            <Show when={email()} fallback={<Show when={failure()} fallback={<p aria-busy="true" />}>{(f) => <Failed error={f()} retry={load} />}</Show>}>
                {(m) => (
                    <>
                        <p class="settings-line">
                            <span class="settings-value" data-ui="settings-email-address">
                                {m().email}
                            </span>
                            <span class={`chip${m().email_verified ? ' accent' : ''}`} data-ui="settings-email-state">
                                {m().email_verified ? t('web.settings.email.confirmed') : t('web.settings.email.unconfirmed')}
                            </span>
                        </p>
                        <Show when={m().pending}>
                            {(p) => (
                                <p class="settings-note" data-ui="settings-email-pending">
                                    {t('web.settings.email.pending', { email: p() })}
                                </p>
                            )}
                        </Show>
                        <p class="muted small" role="status" data-ui="settings-email-said">
                            {said()}
                        </p>
                        <Show
                            when={changing()}
                            fallback={
                                <div class="actions start">
                                    <button type="button" class="button small" data-ui="settings-email-change" ref={(el: HTMLButtonElement) => (changeButton = el)} onClick={() => (setError(null), setChanging(true))}>
                                        {t('web.settings.email.change')}
                                    </button>
                                    <Show when={!m().email_verified || m().pending}>
                                        <button type="button" class="button small" data-ui="settings-email-resend" aria-disabled={busy() ? 'true' : undefined} onClick={() => void resend()}>
                                            {t('web.settings.email.resend')}
                                        </button>
                                    </Show>
                                    <Show when={m().pending}>
                                        <button type="button" class="button small" data-ui="settings-email-cancel" aria-disabled={busy() ? 'true' : undefined} onClick={() => void cancel()}>
                                            {t('web.settings.email.cancel')}
                                        </button>
                                    </Show>
                                </div>
                            }
                        >
                            <form class="stack" data-ui="settings-email-form" onSubmit={submit}>
                                <label class="ui-field">
                                    <span class="ui-label">{t('web.settings.email.new')}</span>
                                    <input
                                        class="ui-input"
                                        name="email"
                                        type="email"
                                        autocomplete="email"
                                        required
                                        ref={(el: HTMLInputElement) => queueMicrotask(() => el.focus())}
                                        aria-invalid={emailError() ? 'true' : undefined}
                                        aria-describedby={emailError() ? 'settings-email-error' : 'settings-email-help'}
                                    />
                                    <span class="muted small" id="settings-email-help">
                                        {t('form.identity.email.email.help')}
                                    </span>
                                    <Show when={emailError()}>
                                        {(w) => (
                                            <span class="field-error" id="settings-email-error" data-ui="field-error">
                                                {w()}
                                            </span>
                                        )}
                                    </Show>
                                </label>
                                <Show when={props.me.account.has_password}>
                                    <label class="ui-field">
                                        <span class="ui-label">{t('form.identity.current_password')}</span>
                                        <input
                                            class="ui-input"
                                            name="current_password"
                                            type="password"
                                            autocomplete="current-password"
                                            required
                                            aria-invalid={passwordError() ? 'true' : undefined}
                                            aria-describedby={passwordError() ? 'settings-email-password-error' : undefined}
                                        />
                                        <Show when={passwordError()}>
                                            {(w) => (
                                                <span class="field-error" id="settings-email-password-error" data-ui="field-error">
                                                    {w()}
                                                </span>
                                            )}
                                        </Show>
                                    </label>
                                </Show>
                                <Show when={otherError()}>
                                    <p class="form-error" role="alert" data-ui="form-error">
                                        {otherError()}
                                    </p>
                                </Show>
                                <div class="actions start">
                                    <button type="submit" class="button primary small" data-ui="settings-email-save" aria-disabled={busy() ? 'true' : undefined}>
                                        {t('web.settings.email.save')}
                                    </button>
                                    <button type="button" class="button small" onClick={() => (setChanging(false), queueMicrotask(() => changeButton?.focus()))}>
                                        {t('web.cancel')}
                                    </button>
                                </div>
                            </form>
                        </Show>
                    </>
                )}
            </Show>
        </section>
    );
}
