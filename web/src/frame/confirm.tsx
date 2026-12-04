/**
 * "Confirm it's you": what a write answered `403 confirmation_required`
 * opens (docs/web-member-settings.md, "Confirming it's you"). It offers
 * whatever the account confirms with, best first (settings/model.ts,
 * `confirmOffer`):
 *
 * - a password (and the authenticator's code with two-factor on), posted
 *   to `POST /me/confirm` with no Idempotency-Key (app/send.ts, `UNKEYED`),
 *   with "Use {provider} instead" under it for each linked provider;
 * - without one, "Continue with {provider}": a window of its own, opened in
 *   the press, sent to the provider once `start` answered; the callback
 *   page there asks this tab for the flow over the `una.external` channel,
 *   and says over it how it ended. A blocked window, or the person's
 *   choice, is "Continue in this tab": a plain redirect that comes back to
 *   this page, where the change is pressed again;
 * - "Email me a link": `POST /me/confirm/email`, then the mail's code typed
 *   here, or its link opened in this browser (pages/confirm.tsx, which says
 *   so over `una.confirm`);
 * - when none of these can work: "Confirm your email address first".
 *
 * Confirmed, the write is sent again with its key (app/send.ts). Closing it
 * (Escape, the close icon, Cancel) gives up the write. A press outside does
 * nothing, so a stray click doesn't lose what was typed. Loaded when first
 * needed, with UI SDK's dialog.
 */
import { createSignal, For, Match, onCleanup, Show, Switch } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Prompt } from '../ui/dialog';
import { Problem } from '../app/api';
import { leaveFor, startFor } from '../app/auth';
import { parseChannel, type ChannelMessage, type Pending } from '../app/external';
import { send } from '../app/send';
import { t } from '../app/i18n';
import { fieldText, problemText } from '../app/problems';
import { loadMe, me } from '../app/session';
import { links, loadLinks } from '../settings/api';
import { confirmOffer, parseConfirmMessage } from '../settings/model';
import { confirmDone, confirmOpen, confirming, setConfirming } from './frame';

/** The dialog as the frame asks for it (frame.tsx's `confirming`): unmounted once it has animated out. */
export function ConfirmHost(): JSX.Element {
    return <ConfirmDialog open={confirmOpen()} finalFocus={confirming()!.opener} done={confirmDone} settled={(isOpen) => isOpen || setConfirming(null)} />;
}

type View =
    | { is: 'ask' }
    /** Waiting on the provider's window. */
    | { is: 'window'; id: string; name: string }
    /** The window couldn't open: this tab instead. */
    | { is: 'blocked'; id: string; name: string }
    /** The mail is out: its code, or its link opened here. */
    | { is: 'mail' };

const channelOf = (name: string) => (typeof BroadcastChannel === 'function' ? new BroadcastChannel(name) : null);

export function ConfirmDialog(props: { open: boolean; finalFocus: HTMLElement | null; done: (confirmed: boolean) => void; settled: (open: boolean) => void }): JSX.Element {
    const [error, setError] = createSignal<unknown>(null);
    const [busy, setBusy] = createSignal(false);
    const [view, setView] = createSignal<View>({ is: 'ask' });
    const [mailed, setMailed] = createSignal(false);
    // The account's two-factor as /me said, or as una-rs says now: turned on in another tab since /me was read,
    // the confirmation answers 422 code_required on `code`, and the field must show to be filled in.
    const [askedCode, setAskedCode] = createSignal(false);
    const account = () => me()?.account;
    const offer = () => {
        const a = account();
        return a ? confirmOffer({ ...a, two_factor: a.two_factor || askedCode() }, links()) : null;
    };
    const me0 = me();
    if (me0) queueMicrotask(() => void loadLinks(me0.account.id).catch(() => {}));

    let finished = false;
    const finish = (ok: boolean) => {
        if (finished) return;
        finished = true;
        if (ok) void loadMe().catch(() => {});
        props.done(ok);
    };

    // What the provider's window and the mailed link's page say.
    let flow: Pending | null = null;
    let win: Window | null = null;
    let watch: ReturnType<typeof setInterval> | undefined;
    const external = channelOf('una.external');
    const mail = channelOf('una.confirm');
    onCleanup(() => {
        external?.close();
        mail?.close();
        clearInterval(watch);
    });
    if (external)
        external.onmessage = (e: MessageEvent) => {
            const m = parseChannel(e.data);
            if (!m || !flow || m.state !== flow.state) return;
            if (m.type === 'ask') external.postMessage({ type: 'flow', state: flow.state, pending: flow } satisfies ChannelMessage);
            else if (m.type === 'done') {
                // The window closes itself; where it can't, this tab, which opened it, can.
                setTimeout(() => win?.close(), 500);
                finish(true);
            }
            else if (m.type === 'failed') {
                clearInterval(watch);
                flow = null;
                setView({ is: 'ask' });
                if (m.code !== 'denied') setError(new Problem(400, m.code));
            }
        };
    if (mail) mail.onmessage = (e: MessageEvent) => parseConfirmMessage(e.data) && finish(true);

    const refused = (err: unknown) => {
        if (err instanceof Problem && (err.code === 'code_required' || err.errors.some((x) => x.field === 'code')) && !offer()?.code) {
            setAskedCode(true);
            queueMicrotask(() => document.querySelector<HTMLInputElement>('[data-ui="prompt"] input[name=code]')?.focus());
        }
        setError(err);
    };

    const withPassword = async (e: SubmitEvent) => {
        e.preventDefault();
        if (busy()) return;
        const form = new FormData(e.currentTarget as HTMLFormElement);
        setBusy(true);
        setError(null);
        try {
            const code = String(form.get('code') ?? '').trim();
            await send('POST', '/me/confirm', { password: String(form.get('password') ?? ''), code: offer()?.code ? code : null });
            finish(true);
        } catch (err) {
            refused(err);
        } finally {
            setBusy(false);
        }
    };

    /** The code field, when two-factor asks for one, read before going to a provider: `start` takes it. */
    const codeFirst = (): string | null | false => {
        const field = document.querySelector<HTMLInputElement>('[data-ui="prompt"] input[name=code]');
        if (!offer()?.code) return null;
        const code = field?.value.trim() ?? '';
        if (!code) {
            setError(new Problem(422, 'code_required', [{ field: 'code', code: 'code_required', message: '' }]));
            field?.focus();
            return false;
        }
        return code;
    };

    /** Continue with a provider, in a window of its own opened in the press. */
    const withProvider = async (p: { id: string; name: string }) => {
        if (busy()) return;
        const code = codeFirst();
        if (code === false) return;
        setError(null);
        win = window.open('', 'una-confirm', 'popup=yes,width=520,height=680');
        if (!win) return setView({ is: 'blocked', id: p.id, name: p.name });
        setBusy(true);
        try {
            const s = await startFor('confirm', p.id, code);
            flow = { provider: p.id, name: p.name, flow: s.flow, state: s.state, next: location.pathname + location.search, purpose: 'confirm', window: true };
            setView({ is: 'window', id: p.id, name: p.name });
            win.location.href = s.to;
            // Closed without an answer: the buttons come back, nothing said.
            clearInterval(watch);
            watch = setInterval(() => {
                if (!win?.closed) return;
                clearInterval(watch);
                setTimeout(() => {
                    if (finished || view().is !== 'window') return;
                    flow = null;
                    setView({ is: 'ask' });
                }, 600);
            }, 500);
        } catch (err) {
            win.close();
            refused(err);
        } finally {
            setBusy(false);
        }
    };

    /** This tab instead: the write is given up, and pressed again on coming back, confirmed. */
    const inThisTab = async (p: { id: string; name: string }) => {
        if (busy()) return;
        const code = codeFirst();
        if (code === false) return;
        win?.close();
        setBusy(true);
        setError(null);
        try {
            const going = leaveFor('confirm', p, location.pathname + location.search, code);
            await going;
        } catch (err) {
            refused(err);
            setBusy(false);
        }
    };

    const sendMail = async () => {
        if (busy()) return;
        setBusy(true);
        setError(null);
        try {
            await send('POST', '/me/confirm/email');
            setMailed(true);
            setView({ is: 'mail' });
            queueMicrotask(() => document.querySelector<HTMLInputElement>('[data-ui="prompt"] input[name=email_code]')?.focus());
        } catch (err) {
            setError(err);
        } finally {
            setBusy(false);
        }
    };
    const withMailedCode = async (e: SubmitEvent) => {
        e.preventDefault();
        if (busy()) return;
        const form = new FormData(e.currentTarget as HTMLFormElement);
        setBusy(true);
        setError(null);
        try {
            await send('POST', '/me/confirm', { email_code: String(form.get('email_code') ?? '').trim(), code: offer()?.code ? String(form.get('code') ?? '').trim() : null });
            finish(true);
        } catch (err) {
            refused(err);
        } finally {
            setBusy(false);
        }
    };
    const resend = async () => {
        if (busy()) return;
        setBusy(true);
        setError(null);
        try {
            await send('POST', '/auth/email/resend');
            setMailed(true);
        } catch (err) {
            setError(err);
        } finally {
            setBusy(false);
        }
    };

    const CodeField = () => (
        <Show when={offer()?.code}>
            <label class="ui-field">
                <span class="ui-label">{t('web.sign_in.code')}</span>
                <input class="ui-input" name="code" inputmode="numeric" autocomplete="one-time-code" aria-invalid={fieldText(error(), 'code') ? 'true' : undefined} aria-describedby={fieldText(error(), 'code') ? 'confirm-code-error' : undefined} />
                <Show when={fieldText(error(), 'code')}>
                    {(m) => (
                        <span class="field-error" id="confirm-code-error">
                            {m()}
                        </span>
                    )}
                </Show>
            </label>
        </Show>
    );
    const Alert = () => (
        <Show when={error() && !fieldText(error(), 'code') && !fieldText(error(), 'email_code')}>
            <p class="form-error" role="alert" data-ui="confirm-error">
                {problemText(error())}
            </p>
        </Show>
    );
    const Cancel = () => (
        <button type="button" class="button" data-ui="confirm-cancel" onClick={() => finish(false)}>
            {t('web.cancel')}
        </button>
    );
    const busyAttr = () => (busy() ? 'true' : undefined);

    return (
        <Prompt
            open={props.open}
            title={t('web.confirm.title')}
            description={view().is === 'mail' ? t('web.confirm.mail.description', { email: account()?.email ?? '' }) : t('web.confirm.description')}
            closeLabel={t('web.close')}
            finalFocus={props.finalFocus}
            onDismiss={() => finish(false)}
            onSettled={props.settled}
        >
            <div data-ui="confirm" data-view={view().is}>
                <Switch>
                    <Match when={view().is === 'ask' && offer()?.password}>
                        <form class="stack" onSubmit={withPassword} data-ui="confirm-form">
                            <label class="ui-field">
                                <span class="ui-label">{t('form.identity.current_password')}</span>
                                <input class="ui-input" name="password" type="password" autocomplete="current-password" required />
                            </label>
                            <CodeField />
                            <Alert />
                            <div class="actions">
                                <Cancel />
                                <button type="submit" class="button primary" aria-disabled={busyAttr()}>
                                    {t('web.confirm.submit')}
                                </button>
                            </div>
                            <For each={offer()?.providers ?? []}>
                                {(p) => (
                                    <button type="button" class="button wide" data-ui="confirm-provider" data-provider={p.id} aria-disabled={busyAttr()} onClick={() => void withProvider(p)}>
                                        {t('web.confirm.instead', { name: p.name })}
                                    </button>
                                )}
                            </For>
                        </form>
                    </Match>
                    <Match when={view().is === 'ask' && offer() && !offer()!.none}>
                        <form class="stack" data-ui="confirm-form" onSubmit={(e) => e.preventDefault()}>
                            <CodeField />
                            <For each={offer()?.providers ?? []}>
                                {(p) => (
                                    <button type="button" class="button primary wide" data-ui="confirm-provider" data-provider={p.id} aria-disabled={busyAttr()} onClick={() => void withProvider(p)}>
                                        {t('web.sign_in.with', { name: p.name })}
                                    </button>
                                )}
                            </For>
                            <Show when={offer()?.mail}>
                                <button type="button" class={`button wide${offer()?.providers.length ? '' : ' primary'}`} data-ui="confirm-mail" aria-disabled={busyAttr()} onClick={() => void sendMail()}>
                                    {offer()?.providers.length ? t('web.confirm.mail.instead') : t('web.confirm.mail')}
                                </button>
                            </Show>
                            <Alert />
                            <div class="actions"><Cancel /></div>
                        </form>
                    </Match>
                    <Match when={view().is === 'ask' && offer()?.none}>
                        <div class="stack" data-ui="confirm-none">
                            <p role="status">{mailed() ? t('web.settings.email.resent', { email: account()?.email ?? '' }) : t('problem.email_unverified')}</p>
                            <Alert />
                            <div class="actions">
                                <Cancel />
                                <button type="button" class="button primary" data-ui="confirm-resend" aria-disabled={busyAttr()} onClick={() => void resend()}>
                                    {t('web.settings.email.resend')}
                                </button>
                            </div>
                        </div>
                    </Match>
                    <Match when={(view().is === 'window' || view().is === 'blocked') && (view() as Extract<View, { is: 'window' | 'blocked' }>)}>
                        {(v) => (
                            <form class="stack" data-ui="confirm-window" onSubmit={(e) => e.preventDefault()}>
                                <p role="status">{v().is === 'window' ? t('web.confirm.window', { name: v().name }) : t('web.confirm.blocked', { name: v().name })}</p>
                                <Show when={v().is === 'blocked'}><CodeField /></Show>
                                <p class="muted small">{t('web.confirm.this_tab.note')}</p>
                                <Alert />
                                <div class="actions">
                                    <Cancel />
                                    <button type="button" class={`button${v().is === 'blocked' ? ' primary' : ''}`} data-ui="confirm-this-tab" aria-disabled={busyAttr()} onClick={() => void inThisTab(v())}>
                                        {t('web.confirm.this_tab')}
                                    </button>
                                </div>
                            </form>
                        )}
                    </Match>
                    <Match when={view().is === 'mail'}>
                        <form class="stack" onSubmit={withMailedCode} data-ui="confirm-mail-form">
                            <label class="ui-field">
                                <span class="ui-label">{t('web.confirm.mail.code')}</span>
                                <input
                                    class="ui-input"
                                    name="email_code"
                                    autocomplete="one-time-code"
                                    autocapitalize="characters"
                                    spellcheck={false}
                                    required
                                    aria-invalid={fieldText(error(), 'email_code') || (error() instanceof Problem && (error() as Problem).code === 'invalid_email_code') ? 'true' : undefined}
                                />
                            </label>
                            <CodeField />
                            <Show when={error()}>
                                <p class="form-error" role="alert" data-ui="confirm-error">
                                    {problemText(error())}
                                </p>
                            </Show>
                            <button type="button" class="button small" data-ui="confirm-mail-again" aria-disabled={busyAttr()} onClick={() => void sendMail()}>
                                {t('web.confirm.mail.again')}
                            </button>
                            <div class="actions">
                                <Cancel />
                                <button type="submit" class="button primary" aria-disabled={busyAttr()}>
                                    {t('web.confirm.submit')}
                                </button>
                            </div>
                        </form>
                    </Match>
                    <Match when={true}>
                        <div class="stack" aria-busy="true">
                            <div class="actions"><Cancel /></div>
                        </div>
                    </Match>
                </Switch>
            </div>
        </Prompt>
    );
}
