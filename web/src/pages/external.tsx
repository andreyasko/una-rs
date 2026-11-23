/**
 * `/auth/callback/{provider}`: where a provider sends the browser back
 * (docs/sign-in-providers.md, O3). The page posts the `code` and `state`
 * it was given with the secret this tab kept when it started
 * (`sessionStorage`), says it is working, and then shows what the API
 * answered:
 *
 * - signed in: on to where the sign-in page was asked to lead (`?next=`,
 *   kept with the secret; a path on this site only);
 * - the account's second factor: its code, as after a password;
 * - a sign-up the provider gave too little for: the form
 *   `identity.external_signup` (`GET /forms/…`), with the agreement a
 *   password sign-up shows, sent to `POST /auth/external/complete`;
 * - an account that has the email but isn't this person's
 *   (`external_link_required`): the catalog's words for it, and the ways
 *   into that account;
 * - a refusal: the catalog's words for its code, and what can be done
 *   (app/external.ts, `remedy`). The callback spends the state whatever it
 *   answers, so only a request nothing answered is sent again as it was;
 *   everything else starts a new sign-in.
 *
 * - a confirmation (the confirm dialog, docs/web-member-settings.md): in a
 *   window of its own, which asks the tab that opened it for the flow over
 *   the `una.external` channel (its `sessionStorage` was copied before the
 *   secret existed), says "Confirmed", tells that tab and closes; in this
 *   tab, on to `?next=`, the page the dialog was on;
 * - a link (Sign-in and security): back to `?next=`, which says it was
 *   made, or why not.
 *
 * The provider's own refusal (`?error=`) and an address nothing here
 * started (another tab's, an old one) are said without asking the API. The
 * code leaves the address once it has been answered, and a step asked for
 * is kept with the secret, so a reload shows the step, not a spent
 * callback. A lazy route.
 */
import { createSignal, For, Match, onCleanup, Show, Switch } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, Problem, type Schemas } from '../app/api';
import { completeSignup, finishExternal, keep, keepLinked, pending, verifyExternal, ways, type External, type Ways } from '../app/auth';
import { arrival, callbackProvider, errorField, labelKeys, MARK, noticeParts, parseChannel, remedy, shown, signInPath, signupBody, unknownState, type ChannelMessage, type Hint, type Remedy, type Step } from '../app/external';
import { notify } from '../app/notify';
import { has, t } from '../app/i18n';
import { fieldText, problemText } from '../app/problems';
import { useLocation, useNavigate } from '../app/router';
import { useTitle } from '../frame/title';
import { Alert, CodeForm, Outcome, Providers } from './sign-in-parts';

type Signup = Extract<Step, { kind: 'signup' }>;
type View =
    | { is: 'working' }
    | { is: 'code'; challenge: string }
    | { is: 'signup'; step: Signup }
    | { is: 'failed'; error: unknown; remedy: Remedy }
    | { is: 'denied' }
    | { is: 'lost' }
    /** A confirmation in a window of its own, answered: the window says so and closes. */
    | { is: 'confirmed' };

const FORM = 'identity.external_signup';

export function ExternalCallback(): JSX.Element {
    const navigate = useNavigate();
    const location = useLocation();
    // Read once: the page takes the code out of the address itself.
    const path = location.pathname;
    const search = location.search;
    const provider = callbackProvider(path);
    const kept = pending();
    // A confirmation in a window of its own: the tab that opened it holds the flow, and is asked for it.
    const asking = unknownState(provider, search, kept);
    let mine = kept?.provider === provider ? kept : null;
    let next = mine?.next ?? '/';
    let first = arrival(provider, search, kept);
    const [view, setView] = createSignal<View>(asking ? { is: 'working' } : first.do === 'callback' ? { is: 'working' } : first.do === 'step' ? of(first.step) : { is: first.do });
    const [how, setHow] = createSignal<Ways>();
    void ways().then(setHow);
    const offered = () => how()?.providers.filter((p) => p.id === provider) ?? [];
    const [shownName, setShownName] = createSignal(mine?.name ?? '');
    const name = () => shownName() || offered()[0]?.name || '';
    const channel = typeof BroadcastChannel === 'function' ? new BroadcastChannel('una.external') : null;
    onCleanup(() => channel?.close());
    /** Tells the tab whose window this is how it ended, and closes the window; the page stays if it can't. */
    const tell = (message: ChannelMessage) => {
        channel?.postMessage(message);
        setTimeout(() => window.close(), 300);
    };

    /** The code is spent or was never ours: out of the address, and out of the history with it. */
    const strip = () => navigate(path, { replace: true, scroll: false });

    const settle = (r: External) => {
        strip();
        if (r.status === 'signed_in') navigate(next, { replace: true });
        else if (r.status === 'two_factor_required') setView({ is: 'code', challenge: r.challenge });
        else if (r.status === 'confirmed') {
            if (mine?.window) {
                setView({ is: 'confirmed' });
                tell({ type: 'done', state: mine.state, until: r.until });
            } else {
                notify({ title: t('web.external.confirmed.again'), kind: 'success' });
                navigate(next, { replace: true });
            }
        } else if (r.status === 'linked') {
            keepLinked({ provider, name: r.identity.name || name(), code: null });
            navigate(next, { replace: true });
        } else setView({ is: 'signup', step: r.step });
    };
    const fail = (error: unknown) => {
        const p = error instanceof Problem ? error : new Problem(500, 'client');
        const what = remedy(p.status, p.code);
        // A window's or a link's refusal is said where it was asked for: the dialog, or Sign-in and security.
        if (mine?.window) tell({ type: 'failed', state: mine.state, code: p.code });
        if (mine?.purpose === 'link') {
            keep(null);
            keepLinked({ provider, name: name(), code: p.code });
            strip();
            navigate(next, { replace: true });
            return;
        }
        // Sent again only as it was; anything else starts over, and nothing of this sign-in is worth keeping.
        if (what !== 'resend') {
            strip();
            keep(null);
        }
        setView({ is: 'failed', error, remedy: what });
    };
    const post = () => {
        const f = first;
        if (f.do !== 'callback') return;
        setView({ is: 'working' });
        finishExternal(provider, f.code, f.state, f.flow).then(settle, fail);
    };
    const begin = () => {
        if (first.do === 'callback') post();
        else if (first.do === 'denied') {
            strip();
            if (mine?.window) tell({ type: 'failed', state: mine.state, code: 'denied' });
            else if (mine?.purpose === 'link') {
                keepLinked({ provider, name: name(), code: 'denied' });
                keep(null);
                navigate(next, { replace: true });
                return;
            } else if (mine) keep(null);
            setView({ is: 'denied' });
        } else if (first.do === 'step') setView(of(first.step));
        else setView({ is: first.do });
    };
    // Once the page is made: neither writes to the page's state while it is being drawn.
    queueMicrotask(() => {
        if (!asking || !channel) return begin();
        const wait = setTimeout(() => {
            channel.onmessage = null;
            begin();
        }, 2000);
        channel.onmessage = (e: MessageEvent) => {
            const m = parseChannel(e.data);
            if (m?.type !== 'flow' || m.state !== asking) return;
            clearTimeout(wait);
            channel.onmessage = null;
            mine = m.pending;
            next = mine.next;
            setShownName(mine.name);
            first = arrival(provider, search, mine);
            begin();
        };
        channel.postMessage({ type: 'ask', state: asking } satisfies ChannelMessage);
    });
    /** A new sign-in that didn't start: said where its button is, whatever the page was showing. */
    const [startError, setStartError] = createSignal<unknown>(null);

    useTitle(() => {
        const v = view();
        return v.is === 'working' ? t('web.external.working.title') : v.is === 'confirmed' ? t('web.external.confirmed.title') : v.is === 'signup' ? t('web.external.signup.title') : v.is === 'code' ? t('page.sign_in') : heading(v);
    });

    const Again = (props: { children?: JSX.Element }) => (
        <>
            <Alert error={startError()} />
            <Providers providers={offered()} next={next} label={(n) => t('web.external.again', { name: n })} failed={setStartError} />
            <div class="actions">
                {props.children}
                <a class="button wide" href={signInPath(next)} data-ui="back-to-sign-in">
                    {t('web.external.back')}
                </a>
            </div>
        </>
    );

    return (
        <div class="page auth" data-ui="external" data-outcome={view().is}>
            <div class="card stack">
                <Switch>
                    <Match when={view().is === 'working'}>
                        <h1>{t('web.external.working.title')}</h1>
                        <p class="say muted" role="status" data-ui="external-working">
                            {name() ? t('web.external.working.text', { name: name() }) : t('web.pending')}
                        </p>
                    </Match>
                    <Match when={view().is === 'code' && (view() as Extract<View, { is: 'code' }>)}>
                        {(v) => (
                            <>
                                <h1>{t('page.sign_in')}</h1>
                                <CodeForm challenge={v().challenge} verify={verifyExternal} done={() => navigate(next, { replace: true })} />
                            </>
                        )}
                    </Match>
                    <Match when={view().is === 'signup' && (view() as Extract<View, { is: 'signup' }>)}>
                        {(v) => (
                            <>
                                <Outcome>{t('web.external.signup.title')}</Outcome>
                                <SignupForm step={v().step} name={name()} done={settle} expired={fail} />
                            </>
                        )}
                    </Match>
                    <Match when={view().is === 'failed' && (view() as Extract<View, { is: 'failed' }>)}>
                        {(v) => (
                            <>
                                <Outcome>{heading(v())}</Outcome>
                                <p class="say form-error" role="alert" data-ui="form-error" data-remedy={v().remedy}>
                                    {problemText(v().error)}
                                </p>
                                <Switch>
                                    <Match when={v().remedy === 'resend'}>
                                        <div class="actions">
                                            <button type="button" class="button primary wide" data-ui="external-resend" onClick={post}>
                                                {t('web.retry')}
                                            </button>
                                            <a class="button wide" href={signInPath(next)} data-ui="back-to-sign-in">
                                                {t('web.external.back')}
                                            </a>
                                        </div>
                                    </Match>
                                    <Match when={v().remedy === 'link'}>
                                        <div class="actions">
                                            <Show when={how()?.password !== false}>
                                                <a class="button primary wide" href={signInPath(next)} data-ui="link-sign-in">
                                                    {t('web.external.link.sign_in')}
                                                </a>
                                            </Show>
                                            <a class="button wide" href={how()?.password === false ? '/recover-account' : '/forgot-password'} data-ui="link-mail">
                                                {t('web.external.link.mail')}
                                            </a>
                                            <Show when={how()?.password === false}>
                                                <a class="button wide" href={signInPath(next)} data-ui="back-to-sign-in">
                                                    {t('web.external.back')}
                                                </a>
                                            </Show>
                                        </div>
                                    </Match>
                                    <Match when={mine?.purpose === 'confirm'}>
                                        <div class="actions">
                                            <a class="button wide" href={next} data-ui="external-back">
                                                {t('web.back')}
                                            </a>
                                        </div>
                                    </Match>
                                    <Match when={v().remedy === 'restart'}>
                                        <Again />
                                    </Match>
                                    <Match when={v().remedy === 'stop'}>
                                        <div class="actions">
                                            <a class="button wide" href={signInPath(next)} data-ui="back-to-sign-in">
                                                {t('web.external.back')}
                                            </a>
                                        </div>
                                    </Match>
                                </Switch>
                            </>
                        )}
                    </Match>
                    <Match when={view().is === 'confirmed'}>
                        <Outcome>{t('web.external.confirmed.title')}</Outcome>
                        <p class="say" role="status" data-ui="external-confirmed">
                            {t('web.external.confirmed.text')}
                        </p>
                    </Match>
                    <Match when={view().is === 'denied'}>
                        <Outcome>{t('web.external.denied.title')}</Outcome>
                        <p class="say" role="alert" data-ui="external-denied">
                            {name() ? t('web.external.denied.text', { name: name() }) : t('web.external.denied.text_unnamed')}
                        </p>
                        <Show
                            when={mine?.purpose !== 'confirm'}
                            fallback={
                                <div class="actions">
                                    <a class="button wide" href={next} data-ui="external-back">
                                        {t('web.back')}
                                    </a>
                                </div>
                            }
                        >
                            <Again />
                        </Show>
                    </Match>
                    <Match when={view().is === 'lost'}>
                        <Outcome>{t('web.external.failed.title')}</Outcome>
                        {/* Which it is waits for discovery: a provider this site doesn't have, or a sign-in that isn't this tab's. */}
                        <Show when={how()}>
                            <p class="say form-error" role="alert" data-ui="form-error" data-remedy={offered().length ? 'restart' : 'stop'}>
                                {t(offered().length ? 'problem.external_state_invalid' : 'problem.provider_unknown')}
                            </p>
                        </Show>
                        <Again />
                    </Match>
                </Switch>
            </div>
        </div>
    );
}

const of = (step: Step): View => (step.kind === 'code' ? { is: 'code', challenge: step.challenge } : { is: 'signup', step });

const heading = (v: View): string => (v.is === 'denied' ? t('web.external.denied.title') : v.is === 'failed' && v.remedy === 'link' ? t('web.external.link.title') : t('web.external.failed.title'));

type Form = Schemas['Form'];

/** The words of a field: its label, and its help line where the catalog has one. */
function wording(hint: Hint): { label: string; help: string | null } {
    const keys = labelKeys(FORM, hint);
    const label = keys.find(has);
    const help = keys.map((k) => `${k}.help`).find(has);
    return { label: label ? t(label) : hint.field, help: help ? t(help) : null };
}

/** The sign-up a provider gave too little for: the name, an email when it gave none, and what the site asks of a new member. */
function SignupForm(props: { step: Signup; name: string; done: (r: External) => void; expired: (error: unknown) => void }): JSX.Element {
    const [form, setForm] = createSignal<Form>();
    const [loadError, setLoadError] = createSignal<unknown>(null);
    const [error, setError] = createSignal<unknown>(null);
    const [busy, setBusy] = createSignal(false);
    const load = () => {
        setLoadError(null);
        get<Form>(`/forms/${FORM}`).then(setForm, setLoadError);
    };
    load();

    const hints = (): Hint[] =>
        (form()?.fields ?? []).filter((h) => h.widget !== 'hidden' && !UNSHOWN.has(h.widget) && (h.field !== 'email' || props.step.email_required));
    const required = (h: Hint) => h.field === 'display_name' || (h.field === 'email' && props.step.email_required) || h.required === true;

    const submit = async (e: SubmitEvent) => {
        e.preventDefault();
        if (busy()) return;
        const values = new FormData(e.currentTarget as HTMLFormElement);
        setBusy(true);
        setError(null);
        try {
            const body = signupBody(props.step.token, hints(), values, props.step.email_required);
            // The language the person is reading the site in.
            if (document.documentElement.lang) body.locale = document.documentElement.lang;
            props.done(await completeSignup(body));
        } catch (err) {
            // The token is spent or too old: nothing typed here can be sent; the sign-in starts over.
            if (err instanceof Problem && err.code === 'signup_token_invalid') props.expired(err);
            else setError(err);
        } finally {
            setBusy(false);
        }
    };

    const field = (h: Hint) => {
        const w = wording(h);
        const id = `signup-${h.field}`;
        const wrong = () => fieldText(error(), errorField(h));
        const described = () => [w.help ? `${id}-help` : '', wrong() ? `${id}-error` : ''].filter(Boolean).join(' ') || undefined;
        const invalid = () => (wrong() ? 'true' : undefined);
        const choices = h.choices ?? [];
        const notes = (
            <>
                <Show when={w.help}>
                    <span class="muted small" id={`${id}-help`}>
                        {w.help}
                    </span>
                </Show>
                <Show when={wrong()}>
                    {(m) => (
                        <span class="field-error" id={`${id}-error`} data-ui="field-error">
                            {m()}
                        </span>
                    )}
                </Show>
            </>
        );
        if (h.widget === 'radio' || h.widget === 'multi_select' || h.widget === 'checkboxes') {
            return (
                <fieldset class="ui-field" aria-describedby={described()}>
                    <legend class="ui-label">{w.label}</legend>
                    <For each={choices}>
                        {(c) => (
                            <label class="choice">
                                <input type={h.widget === 'radio' ? 'radio' : 'checkbox'} name={h.field} value={c.value} required={h.widget === 'radio' && required(h)} />
                                <span>{t(c.label_key)}</span>
                            </label>
                        )}
                    </For>
                    {notes}
                </fieldset>
            );
        }
        if (h.widget === 'toggle') {
            return (
                <div class="ui-field">
                    <label class="choice">
                        <input type="checkbox" id={id} name={h.field} required={required(h)} aria-describedby={described()} aria-invalid={invalid()} value="true" />
                        <span>{w.label}</span>
                    </label>
                    {notes}
                </div>
            );
        }
        if (h.widget === 'range') {
            return (
                <fieldset class="ui-field" aria-describedby={described()}>
                    <legend class="ui-label">{w.label}</legend>
                    <span class="ui-row">
                        <input class="ui-input" type="number" step="any" name={`${h.field}.min`} required={required(h)} aria-label={t('web.external.signup.from')} />
                        <span aria-hidden="true">–</span>
                        <input class="ui-input" type="number" step="any" name={`${h.field}.max`} required={required(h)} aria-label={t('web.external.signup.to')} />
                    </span>
                    {notes}
                </fieldset>
            );
        }
        return (
            <label class="ui-field">
                <span class="ui-label">{w.label}</span>
                <Switch
                    fallback={
                        <input
                            class="ui-input"
                            type={INPUTS[h.widget] ?? 'text'}
                            step={h.widget === 'number' ? 'any' : undefined}
                            autocomplete={AUTOCOMPLETE[h.field]}
                            id={id}
                            name={h.field}
                            required={required(h)}
                            aria-describedby={described()}
                            aria-invalid={invalid()}
                            // What the provider suggests, once: set as a property again it would replace what was typed.
                            ref={(el) => h.field === 'display_name' && (el.value = props.step.suggested.display_name ?? '')}
                        />
                    }
                >
                    <Match when={h.widget === 'textarea' || h.widget === 'rich_text'}>
                        <textarea class="ui-input" rows="3" id={id} name={h.field} required={required(h)} aria-describedby={described()} aria-invalid={invalid()} />
                    </Match>
                    <Match when={h.widget === 'select'}>
                        <select class="ui-input" id={id} name={h.field} required={required(h)} aria-describedby={described()} aria-invalid={invalid()}>
                            <option value="" />
                            <For each={choices}>{(c) => <option value={c.value}>{t(c.label_key)}</option>}</For>
                        </select>
                    </Match>
                </Switch>
                {notes}
            </label>
        );
    };

    return (
        <Show
            when={form()}
            fallback={
                <Show when={loadError()} fallback={<p class="say muted" role="status">{t('web.pending')}</p>}>
                    <Alert error={loadError()} />
                    <div class="actions">
                        <button type="button" class="button primary wide" onClick={load}>
                            {t('web.retry')}
                        </button>
                    </div>
                </Show>
            }
        >
            {(f) => (
                <form class="stack" onSubmit={submit} data-ui="external-signup">
                    <p class="say muted">{props.name ? t('web.external.signup.text', { name: props.name }) : t('web.external.signup.text_unnamed')}</p>
                    <Show when={!props.step.email_required && props.step.suggested.email}>
                        {(email) => (
                            <p class="say" data-ui="signup-email">
                                {t('web.external.signup.email', { email: email() })}
                            </p>
                        )}
                    </Show>
                    <For each={hints()}>{(h) => field(h)}</For>
                    <Alert error={error()} />
                    <button type="submit" class="button primary wide" aria-disabled={busy() ? 'true' : undefined}>
                        {t('web.external.signup.submit')}
                    </button>
                    <Show when={f().notice}>
                        {(n) => (
                            <p class="muted small center notice" data-ui="signup-notice">
                                <For each={noticeParts(t(n().key, Object.fromEntries(n().links.map((l) => [l.name, MARK + l.name + MARK]))))}>
                                    {(part) => {
                                        const to = n().links.find((l) => l.name === part.link);
                                        // A new tab: following it here would lose what was typed.
                                        return to ? (
                                            <a href={to.path} target="_blank" rel="noopener">
                                                {t(to.label_key)}
                                            </a>
                                        ) : (
                                            <>{part.text ?? ''}</>
                                        );
                                    }}
                                </For>
                            </p>
                        )}
                    </Show>
                </form>
            )}
        </Show>
    );
}

/** Widgets a sign-up never shows: they need pickers this page doesn't load. */
const UNSHOWN = new Set(['media', 'context', 'poll', 'password']);
const INPUTS: Record<string, string> = { email: 'email', number: 'number', date: 'date', date_time: 'datetime-local' };
const AUTOCOMPLETE: Record<string, string> = { display_name: 'name', handle: 'username', email: 'email' };
