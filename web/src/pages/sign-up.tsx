/**
 * `/sign-up`: a new account with a password, from the form
 * `identity.register` (`GET /forms/…`): the name, a handle, the email and
 * the password, the site's own fields shown at sign-up, and the agreement
 * under them. `POST /auth/register` signs the new member in here and mails
 * a link to confirm the address (`/verify-email`, pages/account-mail.tsx);
 * a toast says so, and the page goes on to `?next=` (a path on this site
 * only). Under the form, the providers the site offers, as on sign-in, and
 * the way to sign in instead.
 *
 * Where the site takes no new accounts (`registration` of
 * `GET /system/discovery`) the page says so; where passwords are off it
 * offers only the providers. `?invite=` is an invitation's code, sent with
 * the sign-up and with a provider's; one to a workspace, where the site
 * signs people in with emailed codes, is pages/entry.tsx. A problem with a field is said under
 * it, and focus goes to the first such field. A lazy route.
 */
import { createSignal, flush, For, lazy, Loading, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get } from '../app/api';
import { register, toWorkspace, ways, type Ways } from '../app/auth';
import { registerBody, safeNext, signInPath, type Hint } from '../app/external';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { useNavigate, useSearchParams } from '../app/router';
import { me } from '../app/session';
import { useTitle } from '../frame/title';
import { FormField, FormNotice, Linked, propertyOf, requiredOf, unread, UNSHOWN, type Form } from './form-fields';
import { Alert, Providers } from './sign-in-parts';

const FORM = 'identity.register';
const Entry = lazy(() => import('./entry').then((m) => ({ default: m.Entry })));

/** An invitation to a workspace is taken without a password where the site allows it; anything else is the form. */
export function SignUp(): JSX.Element {
    const [params] = useSearchParams();
    const [how, setHow] = createSignal<Ways>();
    if (!toWorkspace(params.invite)) return <Register />;
    void ways().then(setHow);
    return (
        <Show when={how()} fallback={<div class="page auth" aria-busy="true" />}>
            {(w) => (
                <Show when={w().email_code} fallback={<Register />}>
                    <Loading fallback={<div class="page auth" aria-busy="true" />}>
                        <Entry invite={params.invite!} />
                    </Loading>
                </Show>
            )}
        </Show>
    );
}

function Register(): JSX.Element {
    const navigate = useNavigate();
    const [params] = useSearchParams();
    const next = safeNext(params.next);
    const [how, setHow] = createSignal<Ways>();
    const [form, setForm] = createSignal<Form>();
    const [loadError, setLoadError] = createSignal<unknown>(null);
    const [error, setError] = createSignal<unknown>(null);
    const [busy, setBusy] = createSignal(false);
    let root: HTMLFormElement | undefined;
    useTitle(() => t('page.sign_up'));
    void ways().then(setHow);
    const load = () => {
        setLoadError(null);
        get<Form>(`/forms/${FORM}`).then(setForm, setLoadError);
    };
    load();

    const hints = (): Hint[] => (form()?.fields ?? []).filter((h) => h.widget !== 'hidden' && !UNSHOWN.has(h.widget));
    const needed = () => {
        const f = form();
        return f ? requiredOf(f) : new Set<string>();
    };

    /** Focus goes to the first field refused, so its words are read; drawn now, so it is there to focus. */
    const refuse = (err: unknown) => {
        setError(err);
        flush();
        root?.querySelector<HTMLElement>('[aria-invalid="true"]')?.focus();
    };
    const submit = async (e: SubmitEvent) => {
        e.preventDefault();
        if (busy()) return;
        const of = e.currentTarget as HTMLFormElement;
        const values = new FormData(of);
        const held = unread(of, values, hints());
        if (held) return refuse(held);
        setBusy(true);
        setError(null);
        try {
            const body = registerBody(hints(), values, params.invite);
            // The language the person is reading the site in.
            if (document.documentElement.lang) body.locale = document.documentElement.lang;
            await register(body);
            notify({ title: t('web.sign_up.done'), description: t('web.sign_up.done.text', { email: String(body.email) }), kind: 'success' });
            navigate(next, { replace: true });
        } catch (err) {
            refuse(err);
        } finally {
            setBusy(false);
        }
    };

    const SignInInstead = () => (
        <Linked
            message="form.identity.register.switch"
            links={[{ name: 'sign_in', path: signInPath(next), label_key: 'form.identity.register.switch.sign_in' }]}
            ui="sign-in-instead"
            class="muted small center"
        />
    );
    const Services = (props: { ways: Ways; divider: boolean }) => (
        <Providers providers={props.ways.providers} next={next} invite={params.invite} divider={props.divider} failed={setError} />
    );
    const Heading = () => (
        <>
            <h1>{t('page.sign_up')}</h1>
            <Show when={me()}>
                <p class="muted">{t('web.sign_up.already')}</p>
            </Show>
        </>
    );

    return (
        <div class="page auth" data-ui="sign-up" aria-busy={how() && (form() || loadError()) ? undefined : 'true'}>
            <Show when={how()}>
                {(w) => (
                    <Show
                        when={w().registration}
                        fallback={
                            <div class="card stack" data-ui="sign-up-closed">
                                <Heading />
                                <p class="say" role="status">
                                    {t('problem.registration_closed')}
                                </p>
                                <SignInInstead />
                            </div>
                        }
                    >
                        <Show
                            when={w().password}
                            fallback={
                                <div class="card stack" data-ui="sign-up-services">
                                    <Heading />
                                    <Alert error={error()} />
                                    <Services ways={w()} divider={false} />
                                    <SignInInstead />
                                </div>
                            }
                        >
                            <Show
                                when={form()}
                                fallback={
                                    <div class="card stack">
                                        <Heading />
                                        <Show when={loadError()} fallback={<p class="say muted" role="status">{t('web.pending')}</p>}>
                                            <Alert error={loadError()} />
                                            <div class="actions">
                                                <button type="button" class="button primary wide" onClick={load}>
                                                    {t('web.retry')}
                                                </button>
                                            </div>
                                        </Show>
                                    </div>
                                }
                            >
                                {(f) => (
                                    <form class="card stack" onSubmit={submit} ref={root} data-ui="sign-up-form">
                                        <Heading />
                                        <For each={hints()}>{(h) => <FormField form={FORM} hint={h} error={error()} required={needed().has(h.field) || h.required === true} property={propertyOf(f(), h.field)} />}</For>
                                        <Alert error={error()} />
                                        <button type="submit" class="button primary wide" aria-disabled={busy() ? 'true' : undefined}>
                                            {t('menu.sign_up')}
                                        </button>
                                        <FormNotice form={f()} />
                                        <Services ways={w()} divider={true} />
                                        <SignInInstead />
                                    </form>
                                )}
                            </Show>
                        </Show>
                    </Show>
                )}
            </Show>
        </div>
    );
}
