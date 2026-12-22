/**
 * Setting up two-factor, and showing new recovery codes
 * (docs/web-member-settings.md, "Sign-in and security"): a step list in
 * place. `POST /me/2fa/totp` (a recent confirmation first: app/send.ts
 * opens the dialog) answers the secret and its `otpauth://` address, drawn
 * here as a QR code (qr.ts) beside the secret to type; the first code from
 * the app goes to `POST /me/2fa/totp/confirm`, which answers the ten
 * recovery codes once: shown with Copy and Download (a text file made in
 * the page), and a box to tick that they're kept before Done. Its own
 * chunk, with the QR encoder, loaded only when setting up or renewing.
 */
import { createSignal, For, Match, Show, Switch } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Problem, type Me } from '../app/api';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { fieldText, problemText } from '../app/problems';
import { send } from '../app/send';
import { loadMe, me } from '../app/session';
import { branding } from '../app/site';
import { grouped, recoveryFile } from './model';
import { FieldError, problemCode } from './parts';
import { qrMatrix, qrPath } from './qr';
import { Busy } from '../ui/wait';

type Started = { secret: string; otpauth_uri: string };

export function Setup(props: { done: (said: string) => void }): JSX.Element {
    const [started, setStarted] = createSignal<Started | null>(null);
    const [codes, setCodes] = createSignal<string[] | null>(null);
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const start = async () => {
        setBusy(true);
        setError(null);
        try {
            setStarted(await send<Started>('POST', '/me/2fa/totp'));
        } catch (e) {
            if (e instanceof Problem && e.dismissed) props.done('');
            else setError(e);
        } finally {
            setBusy(false);
        }
    };
    queueMicrotask(() => void start());
    const confirm = async (e: SubmitEvent) => {
        e.preventDefault();
        if (busy()) return;
        const form = new FormData(e.currentTarget as HTMLFormElement);
        setBusy(true);
        setError(null);
        try {
            const r = await send<{ codes: string[] }>('POST', '/me/2fa/totp/confirm', { code: String(form.get('code') ?? '').trim() });
            setCodes(r.codes);
            void loadMe().catch(() => {});
        } catch (err) {
            setError(err);
        } finally {
            setBusy(false);
        }
    };
    const codeError = () => (problemCode(error()) === 'invalid_code' ? problemText(error()) : fieldText(error(), 'code'));
    return (
        <div class="settings-steps" data-ui="two-factor-setup" data-step={codes() ? 'codes' : started() ? 'scan' : 'start'}>
            <Switch>
                <Match when={codes()}>{(c) => <CodesOf codes={c()} done={() => props.done(t('web.settings.two_factor.turned_on'))} />}</Match>
                <Match when={started()}>
                    {(s) => (
                        <form class="stack" onSubmit={confirm} data-ui="two-factor-scan">
                            <ol class="settings-step-list">
                                <li>
                                    <p>{t('web.settings.two_factor.scan')}</p>
                                    <Qr text={s().otpauth_uri} />
                                    <p class="muted small">{t('web.settings.two_factor.type')}</p>
                                    <p>
                                        <code class="settings-secret" data-ui="two-factor-secret">
                                            {grouped(s().secret)}
                                        </code>
                                    </p>
                                </li>
                                <li>
                                    <label class="ui-field">
                                        <span class="ui-label">{t('web.settings.two_factor.first_code')}</span>
                                        <input class="ui-input" name="code" inputmode="numeric" autocomplete="one-time-code" required aria-invalid={codeError() ? 'true' : undefined} aria-describedby={codeError() ? 'two-factor-code-error' : undefined} />
                                        <FieldError id="two-factor-code-error" text={codeError()} />
                                    </label>
                                </li>
                            </ol>
                            <Show when={error() && !codeError()}>
                                <p class="form-error" role="alert">
                                    {problemText(error())}
                                </p>
                            </Show>
                            <div class="actions start">
                                <button type="submit" class="button primary small" data-ui="two-factor-confirm" aria-disabled={busy() ? 'true' : undefined}>
                                    {t('web.settings.two_factor.turn_on')}
                                </button>
                                <button type="button" class="button small" onClick={() => props.done('')}>
                                    {t('web.cancel')}
                                </button>
                            </div>
                        </form>
                    )}
                </Match>
                <Match when={error()}>
                    <p class="form-error" role="alert">
                        {problemText(error())}
                    </p>
                    <div class="actions start">
                        <button type="button" class="button small" onClick={() => void start()}>
                            {t('web.retry')}
                        </button>
                        <button type="button" class="button small" onClick={() => props.done('')}>
                            {t('web.cancel')}
                        </button>
                    </div>
                </Match>
                <Match when={true}>
                    <p aria-busy="true"><Busy>{t('web.pending')}</Busy></p>
                </Match>
            </Switch>
        </div>
    );
}

/** The QR code of an `otpauth://` address, dark on light whatever the theme, as scanners need it. */
function Qr(props: { text: string }): JSX.Element {
    const m = qrMatrix(props.text);
    const size = m.length + 8;
    return (
        <svg class="settings-qr" data-ui="two-factor-qr" viewBox={`0 0 ${size} ${size}`} width="200" height="200" role="img" aria-label={t('web.settings.two_factor.qr')} shape-rendering="crispEdges">
            <rect width={size} height={size} fill="#fff" />
            <path d={qrPath(m)} fill="#000" />
        </svg>
    );
}

/** New recovery codes, from Sign-in and security's New recovery codes. */
export function Codes(props: { codes: string[]; me: Me; done: () => void }): JSX.Element {
    return <CodesOf codes={props.codes} done={props.done} />;
}

function CodesOf(props: { codes: string[]; done: () => void }): JSX.Element {
    const [kept, setKept] = createSignal(false);
    const file = () =>
        recoveryFile(props.codes, { title: t('web.settings.recovery.file_title'), note: t('web.settings.recovery.file_note') }, branding()?.name ?? location.host, me()?.account.email ?? '', new Date());
    const copy = async () => {
        try {
            await navigator.clipboard.writeText(props.codes.join('\n'));
            notify({ title: t('web.settings.recovery.copied'), kind: 'success' });
        } catch {
            notify({ title: t('web.settings.recovery.copy_failed'), kind: 'error' });
        }
    };
    const download = () => {
        const url = URL.createObjectURL(new Blob([file()], { type: 'text/plain;charset=utf-8' }));
        const a = document.createElement('a');
        a.href = url;
        a.download = `${(branding()?.name ?? 'site').replace(/[^\p{L}\p{N}._-]+/gu, '-')}-recovery-codes.txt`;
        document.body.append(a);
        a.click();
        a.remove();
        setTimeout(() => URL.revokeObjectURL(url), 1000);
    };
    return (
        <div class="stack" data-ui="recovery-codes">
            <p role="status" tabindex="-1" ref={(el: HTMLParagraphElement) => queueMicrotask(() => el.focus())}>
                {t('web.settings.recovery.shown_once')}
            </p>
            <ol class="settings-codes" data-ui="recovery-code-list">
                <For each={props.codes}>{(c) => <li><code>{c}</code></li>}</For>
            </ol>
            <div class="actions start">
                <button type="button" class="button small" data-ui="recovery-copy" onClick={() => void copy()}>
                    {t('web.settings.recovery.copy')}
                </button>
                <button type="button" class="button small" data-ui="recovery-download" onClick={download}>
                    {t('web.settings.recovery.download')}
                </button>
            </div>
            <label class="choice">
                <input type="checkbox" data-ui="recovery-kept" checked={kept()} onChange={(e) => setKept(e.currentTarget.checked)} />
                {t('web.settings.recovery.kept')}
            </label>
            <div class="actions start">
                <button type="button" class="button primary small" data-ui="recovery-done" aria-disabled={kept() ? undefined : 'true'} aria-describedby={kept() ? undefined : 'recovery-done-why'} onClick={() => kept() && props.done()}>
                    {t('web.settings.recovery.done')}
                </button>
                <Show when={!kept()}>
                    <span class="muted small" id="recovery-done-why">
                        {t('web.settings.recovery.tick_first')}
                    </span>
                </Show>
            </div>
        </div>
    );
}
