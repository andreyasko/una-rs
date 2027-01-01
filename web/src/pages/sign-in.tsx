/**
 * `/sign-in`: email and password, then the authenticator code when the
 * account has two-factor on; and a button for each provider the site
 * offers (`sign_in` of `GET /system/discovery`), which leaves for the
 * provider's page and comes back to `/auth/callback/{id}`
 * (pages/external.tsx). A site with no provider shows the password form
 * alone, as before there were any. Where passwords are off the page has
 * only the providers and the way back in by mail (pages/recover.tsx).
 * `?next=` is where to go afterwards, a path on this site only; `?invite=`
 * is an invitation's code, for a sign-up through a provider. Where the site
 * mails codes to sign in with, a button asks for one (pages/email-code.tsx).
 * A lazy route.
 */
import { createSignal, lazy, Loading, Show } from 'solid-js';
import { useNavigate, useSearchParams } from '../app/router';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { landing, signIn, verifyTwoFactor, ways, type Ways } from '../app/auth';
import { safeNext } from '../app/external';
import { me } from '../app/session';
import { swap } from '../app/transition';
import { useTitle } from '../frame/title';
import { Alert, CodeForm, Providers } from './sign-in-parts';

export { safeNext };

const EmailCode = lazy(() => import('./email-code').then((m) => ({ default: m.EmailCode })));

/** What discovery said last, shown at once on the next visit while it is asked again. */
let known: Ways | undefined;

export function SignIn(): JSX.Element {
    const waitingWrites = (() => {
        try {
            return localStorage.getItem('una.outbox') === '1';
        } catch {
            return false;
        }
    })();
    const navigate = useNavigate();
    const [params] = useSearchParams();
    const [challenge, setChallenge] = createSignal<string | null>(null);
    const [error, setError] = createSignal<unknown>(null);
    const [busy, setBusy] = createSignal(false);
    const [mailed, setMailed] = createSignal(false);
    const [how, setHow] = createSignal<Ways | undefined>(known);
    useTitle(() => t('page.sign_in'));
    void ways().then((w) => setHow((known = w)));

    const done = () => navigate(safeNext(params.next), { replace: true });
    /** By a mailed code, as a workspace's guest does, who has nothing at the site's home. */
    const back = async () => navigate(params.next ? safeNext(params.next) : await landing(), { replace: true });

    const submit = async (e: SubmitEvent) => {
        e.preventDefault();
        if (busy()) return;
        const form = new FormData(e.currentTarget as HTMLFormElement);
        setBusy(true);
        setError(null);
        try {
            const step = await signIn(String(form.get('email') ?? '').trim(), String(form.get('password') ?? ''));
            if (step.status === 'two_factor_required') setChallenge(step.challenge);
            else done();
        } catch (err) {
            setError(err);
        } finally {
            setBusy(false);
        }
    };

    const Heading = () => (
        <>
            <h1>{t('page.sign_in')}</h1>
            <Show when={me()}>
                <p class="muted">{t('web.sign_in.already')}</p>
            </Show>
            {/* The session ended with writes in this browser's outbox (app/outbox.ts's note): they go after a sign-in. */}
            <Show when={!me() && waitingWrites}>
                <p class="muted" role="status" data-ui="sign-in-outbox">
                    {t('web.outbox.sign_in_note')}
                </p>
            </Show>
        </>
    );
    const Services = (props: { ways: Ways; divider: boolean }) => (
        <Providers providers={props.ways.providers} next={safeNext(params.next)} invite={params.invite} divider={props.divider} failed={setError} />
    );

    const turn = (on: boolean) => {
        setError(null);
        void swap(() => setMailed(on), 'section', undefined, on ? 'forward' : 'back');
    };
    /** Between the two ways in: a mailed code and the page's first. */
    const MailedCode = () => (
        <Show when={how()?.email_code}>
            <button type="button" class="button wide" data-ui="email-code-start" onClick={() => turn(true)}>
                {t('web.email_code.start')}
            </button>
        </Show>
    );
    const ByCode = () => (
        <div class="card stack" data-ui="sign-in-code">
            <Heading />
            <Loading fallback={<p class="say muted" role="status">{t('web.pending')}</p>}>
                <EmailCode done={back} />
            </Loading>
            <p class="muted small center">
                <button type="button" class="button link" onClick={() => turn(false)}>
                    {t('web.email_code.other_way')}
                </button>
            </p>
        </div>
    );

    return (
        <div class="page auth" data-ui="sign-in" aria-busy={how() ? undefined : 'true'}>
            <Show
                when={challenge()}
                fallback={
                    <Show when={!mailed()} fallback={<ByCode />}>
                    <Show
                        when={how()?.password !== false}
                        fallback={
                            <div class="card stack" data-ui="sign-in-services">
                                <Heading />
                                <Alert error={error()} />
                                <Services ways={how()!} divider={false} />
                                <MailedCode />
                                <p class="muted small center">
                                    <a href="/recover-account" data-ui="recover-link">
                                        {t('web.sign_in.recover')}
                                    </a>
                                </p>
                            </div>
                        }
                    >
                        <form class="card stack" onSubmit={submit}>
                            <Heading />
                            <Show when={how()}>
                                {(w) => (
                                    <>
                                        <label class="ui-field">
                                            <span class="ui-label">{t('form.identity.email')}</span>
                                            <input class="ui-input" name="email" type="email" autocomplete="username" required autofocus />
                                        </label>
                                        <label class="ui-field">
                                            <span class="ui-label">{t('web.sign_in.password')}</span>
                                            <input class="ui-input" name="password" type="password" autocomplete="current-password" required />
                                        </label>
                                        <Alert error={error()} />
                                        <button type="submit" class="button primary wide" aria-disabled={busy() ? 'true' : undefined}>
                                            {t('menu.sign_in')}
                                        </button>
                                        <MailedCode />
                                        <Services ways={w()} divider={true} />
                                        <p class="muted small center">
                                            <a href="/forgot-password">{t('page.forgot_password')}</a> · <a href="/sign-up">{t('menu.sign_up')}</a>
                                        </p>
                                    </>
                                )}
                            </Show>
                        </form>
                    </Show>
                    </Show>
                }
            >
                {(c) => (
                    <div class="card stack">
                        <Heading />
                        <CodeForm challenge={c()} verify={verifyTwoFactor} done={done} />
                    </div>
                )}
            </Show>
        </div>
    );
}
