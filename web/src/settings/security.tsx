/**
 * Settings > Sign-in and security (docs/web-member-settings.md, "Sections
 * in detail" and "The providers"):
 *
 * - Ways to sign in: the password (Set where the account has none, Change;
 *   absent where passwords are off), then a row per provider the site
 *   offers, linked or not, then links to providers it no longer offers.
 *   Link leaves for the provider (`purpose: link`, a recent confirmation
 *   first) and comes back here, which says it was made or why not. Remove
 *   asks first, and isn't offered for the last way in, with what settles
 *   that. A link that doesn't vouch for the address says what that costs,
 *   on its row, for as long as it doesn't.
 * - Two-factor: Set up (two-factor.tsx, its own chunk with the QR code), or
 *   On with the recovery codes left, New recovery codes and Turn off.
 * - Where you're signed in (sessions.tsx).
 *
 * How long this session may still make changes without confirming is said
 * at the top while it can. A lazy chunk.
 */
import { createEffect, createSignal, For, lazy, Loading, Match, onCleanup, Show, Switch } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Problem, type Me } from '../app/api';
import { leaveFor, takeLinked, ways, type Linked, type Ways } from '../app/auth';
import { patient } from '../app/chunks';
import { t } from '../app/i18n';
import { fieldText, problemText } from '../app/problems';
import { useLocation } from '../app/router';
import { askConfirmation, send } from '../app/send';
import { loadMe } from '../app/session';
import { When } from '../member/parts';
import { links, loadLinks } from './api';
import { lastWayOut, minutesLeft, passwordRow, providerRows, studioRole, type ProviderRow } from './model';
import { FieldError, Failed, problemCode } from './parts';
import { Sessions } from './sessions';
import { Wait } from '../ui/wait';

const Setup = lazy(patient(() => import('./two-factor').then((m) => ({ default: m.Setup }))));
const Codes = lazy(patient(() => import('./two-factor').then((m) => ({ default: m.Codes }))));

/** Focus on what an address's fragment names, once it is drawn (`#two-factor`, `#provider-e2e`): what took it, or null. */
function focusHash(hash: string): HTMLElement | null {
    const id = hash.slice(1);
    const el = id ? document.getElementById(id) : null;
    if (!el) return null;
    if (!el.hasAttribute('tabindex')) el.tabIndex = -1;
    el.scrollIntoView({ block: 'start' });
    el.focus({ preventScroll: true });
    return el;
}

export function SecuritySection(props: { me: Me }): JSX.Element {
    const location = useLocation();
    const [how, setHow] = createSignal<Ways | null>(null);
    const [failure, setFailure] = createSignal<unknown>(null);
    const [now, setNow] = createSignal(Date.now());
    const tick = setInterval(() => setNow(Date.now()), 15_000);
    onCleanup(() => clearInterval(tick));
    // What the callback page left: a link made, or refused.
    const linked = takeLinked();
    const load = () => {
        setFailure(null);
        return Promise.all([ways().then(setHow), loadLinks(props.me.account.id, true)]).catch(setFailure);
    };
    // Focus goes to the row of the link just made, or to what the address names, once: as soon as the ways in are
    // drawn. They may be drawn from the links the screen asked for (settings.tsx) while this section asks again, and
    // focus that waited for that answer would be taken from whatever the reader had gone on to. What isn't there
    // until the answer comes gets it then, and so does a row the answer drew anew (unlinked elsewhere meanwhile),
    // when the focus went with the old one.
    const aim = () => (linked && !linked.code ? `#provider-${linked.provider}` : location.hash);
    let landed: HTMLElement | null = null;
    const land = () =>
        queueMicrotask(() => {
            if (!landed || (!landed.isConnected && document.activeElement === document.body)) landed = focusHash(aim());
        });
    createEffect(
        () => !!(how() && links()),
        (drawn) => {
            if (drawn) land();
        },
    );
    queueMicrotask(() => void load().then(land));
    // Sessions end with a new password or a link removed: the list is asked again.
    const [ended, setEnded] = createSignal(0);
    const left = () => minutesLeft(props.me.confirmed_until, now());
    return (
        <div class="settings-body" data-ui="settings-security">
            <Show when={left() > 0}>
                <p class="settings-note" role="status" data-ui="confirmed-left">
                    {t('web.settings.confirmed_left', { count: left() })}
                </p>
            </Show>
            <Show when={failure()}>{(f) => <Failed error={f()} retry={load} />}</Show>
            <Show when={how() && links()}>
                <WaysIn me={props.me} ways={how()!} linked={linked} ended={() => setEnded(ended() + 1)} />
            </Show>
            <TwoFactor me={props.me} />
            <Sessions me={props.me} ended={ended()} />
        </div>
    );
}

function WaysIn(props: { me: Me; ways: Ways; linked: Linked | null; ended: () => void }): JSX.Element {
    const account = () => props.me.account;
    const rows = () => providerRows(props.ways, links() ?? [], account());
    const [asking, setAsking] = createSignal<string | null>(null);
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const [explained, setExplained] = createSignal<string | null>(null);
    const [said, setSaid] = createSignal(props.linked && !props.linked.code ? t('web.settings.providers.linked', { name: props.linked.name }) : '');
    const refusedAtLink = props.linked?.code ? (props.linked.code === 'denied' ? t('web.external.denied.text', { name: props.linked.name }) : problemText(new Problem(0, props.linked.code))) : '';
    const out = () => lastWayOut(props.ways, links() ?? [], account());

    const link = async (r: Extract<ProviderRow, { kind: 'available' }>) => {
        if (busy()) return;
        setBusy(true);
        setError(null);
        try {
            await leaveFor('link', { id: r.provider, name: r.name }, '/settings/security');
        } catch (e) {
            setError(e);
            setBusy(false);
        }
    };
    const remove = async (provider: string, name: string) => {
        if (busy()) return;
        setBusy(true);
        setError(null);
        try {
            await send('DELETE', `/me/external-identities/${encodeURIComponent(provider)}`);
            setAsking(null);
            await loadLinks(account().id, true);
            await loadMe().catch(() => null);
            props.ended();
            setSaid(t('web.settings.providers.removed', { name }));
            queueMicrotask(() => document.querySelector<HTMLElement>(`#provider-${CSS.escape(provider)} button`)?.focus());
        } catch (e) {
            if (!(e instanceof Problem && e.dismissed)) setError(e);
        } finally {
            setBusy(false);
        }
    };

    return (
        <section class="card" id="providers" aria-labelledby="ways-heading" data-ui="settings-ways">
            <h2 id="ways-heading">{t('web.settings.ways.title')}</h2>
            <p class="muted small" role="status" data-ui="settings-ways-said">
                {said()}
            </p>
            <Show when={refusedAtLink}>
                <p class="form-error" role="alert" data-ui="settings-link-refused">
                    {refusedAtLink}
                </p>
            </Show>
            <ul class="rows settings-rows">
                <Show when={passwordRow(props.ways, account()) !== 'off'} fallback={<li class="settings-row muted">{t('web.settings.password.off')}</li>}>
                    <PasswordRow me={props.me} ended={props.ended} />
                </Show>
                <For each={rows()} keyed={(r) => `${r.kind}:${r.provider}`}>
                    {(r) => (
                        <li class="settings-row" id={`provider-${r().provider}`} data-ui="settings-provider" data-provider={r().provider} data-state={r().kind} tabindex="-1">
                            <div class="settings-row-head">
                                <div class="grow">
                                    <strong>{r().name}</strong>
                                    <Switch>
                                        <Match when={r().kind === 'linked' && (r() as Extract<ProviderRow, { kind: 'linked' }>)}>
                                            {(l) => (
                                                <p class="muted small">
                                                    <Show when={l().email}>
                                                        <span data-ui="settings-provider-email">{t('web.settings.providers.email', { email: l().email! })}</span>
                                                        {' · '}
                                                    </Show>
                                                    {t('web.settings.providers.linked_at')} <When at={l().linked} /> {' · '}
                                                    {t('web.settings.providers.used_at')} <When at={l().used} />
                                                </p>
                                            )}
                                        </Match>
                                        <Match when={r().kind === 'gone'}>
                                            <p class="muted small">{t('web.settings.providers.gone', { name: r().name })}</p>
                                        </Match>
                                        <Match when={r().kind === 'available' && (r() as Extract<ProviderRow, { kind: 'available' }>).keepSafe}>
                                            <p class="muted small" data-ui="settings-keep-safe">
                                                {t('web.settings.providers.keep_safe', { email: account().email })}
                                            </p>
                                        </Match>
                                    </Switch>
                                </div>
                                <Switch>
                                    <Match when={r().kind === 'available' && (r() as Extract<ProviderRow, { kind: 'available' }>)}>
                                        {(a) => (
                                            <button type="button" class="button small" data-ui="settings-link" aria-disabled={busy() ? 'true' : undefined} onClick={() => void link(a())}>
                                                {t('web.settings.providers.link')}
                                            </button>
                                        )}
                                    </Match>
                                    <Match when={r().kind !== 'available'}>
                                        {(() => {
                                            const allowed = () => r().kind === 'gone' || (r() as Extract<ProviderRow, { kind: 'linked' }>).canRemove;
                                            return (
                                                <button
                                                    type="button"
                                                    class="button small"
                                                    data-ui="settings-remove"
                                                    aria-disabled={!allowed() || busy() ? 'true' : undefined}
                                                    aria-describedby={allowed() ? undefined : `provider-${r().provider}-last`}
                                                    aria-expanded={asking() === r().provider ? 'true' : 'false'}
                                                    onClick={() => allowed() && setAsking(asking() === r().provider ? null : r().provider)}
                                                >
                                                    {t('web.settings.providers.remove')}
                                                </button>
                                            );
                                        })()}
                                    </Match>
                                </Switch>
                            </div>
                            <Show when={r().kind === 'linked' && !(r() as Extract<ProviderRow, { kind: 'linked' }>).canRemove}>
                                <p class="muted small" id={`provider-${r().provider}-last`} data-ui="settings-last-way">
                                    {t('web.settings.providers.last')}{' '}
                                    <Show when={out().password}>
                                        <a href="#password" onClick={(e) => (e.preventDefault(), focusHash('#password'))}>
                                            {t('web.settings.password.add')}
                                        </a>{' '}
                                    </Show>
                                    <Show when={out().link}>
                                        <a href="#providers" onClick={(e) => (e.preventDefault(), document.querySelector<HTMLElement>('[data-ui="settings-link"]')?.focus())}>
                                            {t('web.settings.providers.link_another')}
                                        </a>
                                    </Show>
                                </p>
                            </Show>
                            <Show when={r().kind === 'linked' && !(r() as Extract<ProviderRow, { kind: 'linked' }>).vouches}>
                                <div class="settings-note warn" data-ui="settings-vouch">
                                    <p>{t('web.settings.providers.vouch', { name: r().name, email: account().email })}</p>
                                    <button type="button" class="button small" data-ui="settings-vouch-more" aria-expanded={explained() === r().provider ? 'true' : 'false'} onClick={() => setExplained(explained() === r().provider ? null : r().provider)}>
                                        {t('web.settings.providers.vouch.more')}
                                    </button>
                                    <Show when={explained() === r().provider}>
                                        <p data-ui="settings-vouch-explained">{t('web.settings.providers.vouch.explain', { name: r().name, email: account().email })}</p>
                                    </Show>
                                </div>
                            </Show>
                            <Show when={asking() === r().provider}>
                                <div class="settings-ask" role="group" aria-label={t('web.settings.providers.remove_title', { name: r().name })} data-ui="settings-remove-ask">
                                    <p>{t('web.settings.providers.remove_text', { name: r().name })}</p>
                                    <div class="actions start">
                                        <button type="button" class="button small primary" data-ui="settings-remove-confirm" aria-disabled={busy() ? 'true' : undefined} ref={(el: HTMLButtonElement) => queueMicrotask(() => el.focus())} onClick={() => void remove(r().provider, r().name)}>
                                            {t('web.settings.providers.remove')}
                                        </button>
                                        <button type="button" class="button small" onClick={() => setAsking(null)}>
                                            {t('web.cancel')}
                                        </button>
                                    </div>
                                </div>
                            </Show>
                        </li>
                    )}
                </For>
            </ul>
            <Show when={error()}>
                <p class="form-error" role="alert" data-ui="form-error">
                    {problemText(error())}
                </p>
            </Show>
        </section>
    );
}

/** The password's row: Set a first one (within a confirmation), or Change it (with the current one). */
function PasswordRow(props: { me: Me; ended: () => void }): JSX.Element {
    const [open, setOpen] = createSignal(false);
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const [said, setSaid] = createSignal('');
    let opener: HTMLButtonElement | undefined;
    const first = () => !props.me.account.has_password;
    const submit = async (e: SubmitEvent) => {
        e.preventDefault();
        if (busy()) return;
        const form = new FormData(e.currentTarget as HTMLFormElement);
        const wasFirst = first();
        setBusy(true);
        setError(null);
        try {
            await send('POST', '/me/password', { new_password: String(form.get('new_password') ?? ''), current_password: wasFirst ? null : String(form.get('current_password') ?? '') });
            await loadMe();
            void loadLinks(props.me.account.id, true).catch(() => {});
            props.ended();
            setOpen(false);
            setSaid(wasFirst ? t('web.settings.password.set_done') : t('web.settings.password.changed'));
            queueMicrotask(() => opener?.focus());
        } catch (err) {
            if (!(err instanceof Problem && err.dismissed)) setError(err);
        } finally {
            setBusy(false);
        }
    };
    const currentError = () => (problemCode(error()) === 'invalid_credentials' ? problemText(error()) : fieldText(error(), 'current_password'));
    const newError = () => fieldText(error(), 'new_password');
    const other = () => (error() && !currentError() && !newError() ? problemText(error()) : '');
    return (
        <li class="settings-row" id="password" tabindex="-1" data-ui="settings-password" data-state={first() ? 'none' : 'set'}>
            <div class="settings-row-head">
                <div class="grow">
                    <strong>{t('web.settings.password.title')}</strong>
                    <p class="muted small">{first() ? t('web.settings.password.none') : t('web.settings.password.has')}</p>
                </div>
                <button type="button" class="button small" data-ui="settings-password-open" aria-expanded={open() ? 'true' : 'false'} ref={(el: HTMLButtonElement) => (opener = el)} onClick={() => (setError(null), setOpen(!open()))}>
                    {first() ? t('web.settings.password.set') : t('web.settings.password.change')}
                </button>
            </div>
            <p class="muted small" role="status" data-ui="settings-password-said">
                {said()}
            </p>
            <Show when={open()}>
                <form class="stack settings-form" data-ui="settings-password-form" onSubmit={submit}>
                    <Show when={!first()}>
                        <label class="ui-field">
                            <span class="ui-label">{t('form.identity.current_password')}</span>
                            <input class="ui-input" name="current_password" type="password" autocomplete="current-password" required ref={(el: HTMLInputElement) => queueMicrotask(() => el.focus())} aria-invalid={currentError() ? 'true' : undefined} aria-describedby={currentError() ? 'password-current-error' : undefined} />
                            <FieldError id="password-current-error" text={currentError()} />
                        </label>
                    </Show>
                    <label class="ui-field">
                        <span class="ui-label">{t('form.identity.password.new_password')}</span>
                        <input
                            class="ui-input"
                            name="new_password"
                            type="password"
                            autocomplete="new-password"
                            required
                            ref={(el: HTMLInputElement) => first() && queueMicrotask(() => el.focus())}
                            aria-invalid={newError() ? 'true' : undefined}
                            aria-describedby={newError() ? 'password-new-error' : 'password-new-help'}
                        />
                        <span class="muted small" id="password-new-help">
                            {first() ? t('web.settings.password.set_help') : t('web.settings.password.change_help')}
                        </span>
                        <FieldError id="password-new-error" text={newError()} />
                    </label>
                    <Show when={other()}>
                        <p class="form-error" role="alert" data-ui="form-error">
                            {other()}
                        </p>
                    </Show>
                    <div class="actions start">
                        <button type="submit" class="button primary small" data-ui="settings-password-save" aria-disabled={busy() ? 'true' : undefined}>
                            {first() ? t('web.settings.password.set') : t('web.settings.password.change')}
                        </button>
                        <button type="button" class="button small" onClick={() => (setOpen(false), queueMicrotask(() => opener?.focus()))}>
                            {t('web.cancel')}
                        </button>
                    </div>
                </form>
            </Show>
        </li>
    );
}

type Mode = 'shown' | 'setup' | 'codes' | 'off';

function TwoFactor(props: { me: Me }): JSX.Element {
    const [mode, setMode] = createSignal<Mode>('shown');
    const [codes, setCodes] = createSignal<string[]>([]);
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const [said, setSaid] = createSignal('');
    let opener: HTMLButtonElement | undefined;
    const a = () => props.me.account;
    const back = (words = '') => {
        setMode('shown');
        setError(null);
        setSaid(words);
        queueMicrotask(() => (opener?.isConnected ? opener : document.querySelector<HTMLElement>('[data-ui="settings-two-factor"] button'))?.focus());
    };
    // Turned on or off in another tab: what is shown follows the account.
    createEffect(
        () => a().two_factor,
        () => {
            if (mode() === 'off') setMode('shown');
        },
    );
    const renew = async () => {
        if (busy()) return;
        setBusy(true);
        setError(null);
        try {
            const r = await send<{ codes: string[] }>('POST', '/me/2fa/recovery-codes');
            setCodes(r.codes);
            setMode('codes');
            void loadMe().catch(() => {});
        } catch (e) {
            if (!(e instanceof Problem && e.dismissed)) setError(e);
        } finally {
            setBusy(false);
        }
    };
    // Turning it off takes a code: an account the dialog confirms with that same code confirms first.
    const askOff = async () => {
        if (busy()) return;
        if (!a().has_password && minutesLeft(props.me.confirmed_until, Date.now()) === 0) {
            if (!(await askConfirmation(opener ?? null))) return;
        }
        setError(null);
        setMode('off');
    };
    const turnOff = async (e: SubmitEvent) => {
        e.preventDefault();
        if (busy()) return;
        const form = new FormData(e.currentTarget as HTMLFormElement);
        setBusy(true);
        setError(null);
        try {
            const password = form.get('password');
            await send('POST', '/me/2fa/totp/disable', { code: String(form.get('code') ?? '').trim(), password: typeof password === 'string' ? password : null });
            await loadMe();
            back(t('web.settings.two_factor.turned_off'));
        } catch (err) {
            if (!(err instanceof Problem && err.dismissed)) setError(err);
        } finally {
            setBusy(false);
        }
    };
    const needsPassword = () => a().has_password && minutesLeft(props.me.confirmed_until, Date.now()) === 0;
    const codeError = () => (problemCode(error()) === 'invalid_code' ? problemText(error()) : fieldText(error(), 'code'));
    const passwordError = () => (problemCode(error()) === 'invalid_credentials' ? problemText(error()) : null);
    return (
        <section class="card" id="two-factor" tabindex="-1" aria-labelledby="two-factor-heading" data-ui="settings-two-factor" data-on={a().two_factor ? 'true' : 'false'}>
            <h2 id="two-factor-heading">{t('web.settings.two_factor.title')}</h2>
            <p class="muted small" role="status" data-ui="settings-two-factor-said">
                {said()}
            </p>
            <Switch>
                <Match when={mode() === 'setup'}>
                    <Loading fallback={<Wait part />}>
                        <Setup done={(words) => back(words)} />
                    </Loading>
                </Match>
                <Match when={mode() === 'codes'}>
                    <Loading fallback={<Wait part />}>
                        <Codes codes={codes()} me={props.me} done={() => back(t('web.settings.recovery.saved'))} />
                    </Loading>
                </Match>
                <Match when={mode() === 'off'}>
                    <form class="stack settings-form" data-ui="settings-two-factor-off" onSubmit={turnOff}>
                        <label class="ui-field">
                            <span class="ui-label">{t('web.settings.two_factor.code')}</span>
                            <input class="ui-input" name="code" autocomplete="one-time-code" required ref={(el: HTMLInputElement) => queueMicrotask(() => el.focus())} aria-invalid={codeError() ? 'true' : undefined} aria-describedby={codeError() ? 'two-factor-off-error' : 'two-factor-off-help'} />
                            <span class="muted small" id="two-factor-off-help">
                                {t('web.settings.two_factor.code_help')}
                            </span>
                            <FieldError id="two-factor-off-error" text={codeError()} />
                        </label>
                        <Show when={needsPassword()}>
                            <label class="ui-field">
                                <span class="ui-label">{t('form.identity.current_password')}</span>
                                <input class="ui-input" name="password" type="password" autocomplete="current-password" required aria-invalid={passwordError() ? 'true' : undefined} aria-describedby={passwordError() ? 'two-factor-password-error' : undefined} />
                                <FieldError id="two-factor-password-error" text={passwordError()} />
                            </label>
                        </Show>
                        <Show when={error() && !codeError() && !passwordError()}>
                            <p class="form-error" role="alert" data-ui="form-error">
                                {problemText(error())}
                            </p>
                        </Show>
                        <div class="actions start">
                            <button type="submit" class="button primary small" data-ui="settings-two-factor-off-confirm" aria-disabled={busy() ? 'true' : undefined}>
                                {t('web.settings.two_factor.turn_off')}
                            </button>
                            <button type="button" class="button small" onClick={() => back()}>
                                {t('web.cancel')}
                            </button>
                        </div>
                    </form>
                </Match>
                <Match when={a().two_factor}>
                    <p class="settings-line">
                        <span class="chip accent">{t('web.settings.two_factor.on')}</span>
                        <Show when={a().recovery_codes_left != null}>
                            <span class={a().recovery_codes_left! <= 2 ? 'field-error' : 'muted small'} data-ui="settings-recovery-left">
                                {t('web.settings.recovery.left', { count: a().recovery_codes_left! })}
                            </span>
                        </Show>
                    </p>
                    <div class="actions start">
                        <button type="button" class="button small" data-ui="settings-recovery-new" aria-disabled={busy() ? 'true' : undefined} ref={(el: HTMLButtonElement) => (opener = el)} onClick={() => void renew()}>
                            {t('web.settings.recovery.new')}
                        </button>
                        <button type="button" class="button small" data-ui="settings-two-factor-turn-off" aria-disabled={busy() ? 'true' : undefined} onClick={(e) => ((opener = e.currentTarget), void askOff())}>
                            {t('web.settings.two_factor.turn_off')}
                        </button>
                    </div>
                </Match>
                <Match when={true}>
                    <p class="settings-line">
                        <span class="chip">{t('web.settings.two_factor.off')}</span>
                        <span class="muted small">{t('web.settings.two_factor.about')}</span>
                    </p>
                    <Show when={studioRole(props.me)}>
                        <p class="settings-note warn" data-ui="settings-two-factor-studio">
                            {t('web.settings.checkup.studio')}
                        </p>
                    </Show>
                    <div class="actions start">
                        <button type="button" class="button small primary" data-ui="settings-two-factor-set-up" ref={(el: HTMLButtonElement) => (opener = el)} onClick={() => (setSaid(''), setMode('setup'))}>
                            {t('web.settings.two_factor.set_up')}
                        </button>
                    </div>
                </Match>
            </Switch>
            <Show when={mode() === 'shown' && error()}>
                <p class="form-error" role="alert" data-ui="form-error">
                    {problemText(error())}
                </p>
            </Show>
        </section>
    );
}

