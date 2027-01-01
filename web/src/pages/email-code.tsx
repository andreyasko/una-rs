/**
 * Signing in with a code sent by email (docs/workspaces.md, "Coming in
 * without a password"): the address, then the code, and for somebody new
 * their name. What `/sign-up?invite=ws_…` (pages/entry.tsx) and the sign-in
 * page's "Email me a code" share.
 *
 * `sendCode` answers a secret that works with the mailed code alone and is
 * kept in this component: a reload starts again with a new code. The
 * answer is the same whether or not the address has an account, so the
 * words are too. The name is asked only once una-rs says it needs one
 * (`422`, `display_name`), with the code proven and still good.
 */
import { createSignal, Match, Switch } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Problem } from '../app/api';
import { sendCode, signInWithCode, verifyTwoFactor } from '../app/auth';
import { t } from '../app/i18n';
import { fieldText } from '../app/problems';
import { swap } from '../app/transition';
import { Alert, CodeForm, focusSoon } from './sign-in-parts';

type Sent = { email: string; flow: string };
type View = { is: 'email' } | ({ is: 'code' } & Sent) | ({ is: 'name'; code: string } & Sent) | { is: 'two-factor'; challenge: string };

const WRONG = new Set(['invalid_code', 'invalid_token']);
/** A wrong or spent code is said about the mail: the codes' own words are of an authenticator app and of a link. */
const worded = (e: unknown) => (e instanceof Problem && WRONG.has(e.code) ? new Problem(e.status, 'invalid_email_code') : e);
const text = (form: EventTarget | null, name: string) => String(new FormData(form as HTMLFormElement).get(name) ?? '').trim();

export function EmailCode(props: {
    /** An invitation's code, which makes an account where there is none. */
    invite?: string;
    /** The one address the invitation is for. */
    only?: string | null;
    /** Signed in; whether the account was made by it, which takes the invitation with it. */
    done: (made: boolean) => Promise<void> | void;
}): JSX.Element {
    const [view, setView] = createSignal<View>({ is: 'email' });
    const [email, setEmail] = createSignal(props.only ?? '');
    const [error, setError] = createSignal<unknown>(null);
    const [busy, setBusy] = createSignal(false);
    const [again, setAgain] = createSignal(false);
    const at = <K extends View['is']>(is: K) => (view().is === is ? (view() as Extract<View, { is: K }>) : false);
    const show = (next: View, dir: 'forward' | 'back' = 'forward') => swap(() => setView(() => next), 'section', undefined, dir);

    const run = async (what: () => Promise<void>) => {
        if (busy()) return;
        setBusy(true);
        setError(null);
        setAgain(false);
        try {
            await what();
        } catch (err) {
            setError(worded(err));
        } finally {
            setBusy(false);
        }
    };
    const ask = async (to: string) => ({ email: to, flow: (await sendCode(to, props.invite)).flow });
    const send = (e: SubmitEvent) => {
        e.preventDefault();
        const to = text(e.currentTarget, 'email');
        void run(async () => {
            setEmail(to);
            await show({ is: 'code', ...(await ask(to)) });
        });
    };
    const resend = (to: string) =>
        void run(async () => {
            setView({ is: 'code', ...(await ask(to)) });
            setAgain(true);
        });
    const enter = (v: Sent, code: string, name?: string) =>
        void run(async () => {
            try {
                const step = await signInWithCode({ flow: v.flow, code, display_name: name, invite: props.invite });
                if (step.status === 'two_factor_required') await show({ is: 'two-factor', challenge: step.challenge });
                else await props.done(step.made);
            } catch (err) {
                const asksName = err instanceof Problem && err.errors.some((f) => f.field === 'display_name');
                if (!asksName || name !== undefined) throw err;
                await show({ is: 'name', code, email: v.email, flow: v.flow });
            }
        });
    const back = () => {
        setError(null);
        void show({ is: 'email' }, 'back');
    };

    const Press = (p: { children: JSX.Element }) => (
        <button type="submit" class="button primary wide" aria-disabled={busy() ? 'true' : undefined}>
            {p.children}
        </button>
    );

    return (
        <div data-ui="email-code" data-step={view().is}>
            <Switch>
                <Match when={at('email')}>
                    <form class="stack" onSubmit={send}>
                        <label class="ui-field">
                            <span class="ui-label">{t('form.identity.email')}</span>
                            <input
                                class="ui-input"
                                name="email"
                                type="email"
                                autocomplete="email"
                                placeholder={t('form.identity.email.placeholder')}
                                value={email()}
                                readonly={!!props.only}
                                required
                            />
                        </label>
                        <Alert error={error()} />
                        <Press>{t('web.email_code.send')}</Press>
                        <p class="muted small center">{t('web.email_code.no_password')}</p>
                    </form>
                </Match>
                <Match when={at('code')}>
                    {(v) => (
                        <form
                            class="stack"
                            onSubmit={(e: SubmitEvent) => {
                                e.preventDefault();
                                enter(v(), text(e.currentTarget, 'code'));
                            }}
                        >
                            <p class="say" role="status" data-ui="email-code-sent">
                                {t(again() ? 'web.email_code.sent_again' : props.invite ? 'web.email_code.sent' : 'web.email_code.sent_if', { email: v().email })}
                            </p>
                            <label class="ui-field">
                                <span class="ui-label">{t('web.email_code.code')}</span>
                                <input
                                    class="ui-input"
                                    data-ui="mailed-code"
                                    name="code"
                                    autocomplete="one-time-code"
                                    autocapitalize="characters"
                                    spellcheck={false}
                                    placeholder="ABCD-1234"
                                    maxlength={20}
                                    required
                                    ref={focusSoon}
                                />
                            </label>
                            <Alert error={error()} />
                            <Press>{t('web.email_code.enter')}</Press>
                            <p class="muted small center ways-back">
                                <button type="button" class="button link" onClick={() => resend(v().email)}>
                                    {t('web.email_code.again')}
                                </button>
                                <button type="button" class="button link" onClick={back}>
                                    {t('web.email_code.back')}
                                </button>
                            </p>
                        </form>
                    )}
                </Match>
                <Match when={at('name')}>
                    {(v) => (
                        <form
                            class="stack"
                            onSubmit={(e: SubmitEvent) => {
                                e.preventDefault();
                                enter(v(), v().code, text(e.currentTarget, 'display_name'));
                            }}
                        >
                            <p class="say">{t('web.email_code.name.text')}</p>
                            <label class="ui-field">
                                <span class="ui-label">{t('form.identity.display_name')}</span>
                                <input
                                    class="ui-input"
                                    name="display_name"
                                    autocomplete="name"
                                    placeholder={t('form.identity.display_name.placeholder')}
                                    maxlength={100}
                                    aria-invalid={fieldText(error(), 'display_name') ? 'true' : undefined}
                                    required
                                    ref={focusSoon}
                                />
                            </label>
                            <Alert error={error()} />
                            <Press>{t('web.email_code.name.enter')}</Press>
                        </form>
                    )}
                </Match>
                <Match when={at('two-factor')}>{(v) => <CodeForm challenge={v().challenge} verify={verifyTwoFactor} done={() => void run(async () => props.done(false))} />}</Match>
            </Switch>
        </div>
    );
}
