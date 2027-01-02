/**
 * Settings (docs/web-member-settings.md): the app's own screen at
 * `/settings` and its sections, filling the main column beside the rail.
 * Its own width decides the layout (a container query, settings.css): from
 * 720 px the list of sections beside the open one, `/settings` itself the
 * checkup; below, one at a time, the list a page (the checkup above it)
 * and each section a page with Back. The phone bar stays.
 *
 * The list has two groups: the account's sections, and the acting
 * profile's under its name and picture, with Switch when the account has
 * more than one, so nobody changes an organization's settings thinking
 * they are their own. After them, the items of the site's `settings` menu
 * that aren't the app's (a module's page), as links. A section is listed
 * where the gate answers its address, and Payments only where the site sells
 * something or the member has orders; until that is known its row's room is
 * kept, so nothing moves. Each section is a chunk of its own.
 */
import { createEffect, createMemo, createSignal, For, lazy, Loading, Match, Show, Switch, untrack } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Me } from '../app/api';
import { switchProfile, ways, type Ways } from '../app/auth';
import { pause } from '../app/boot';
import { patient } from '../app/chunks';
import { gate } from '../app/embedded';
import { answers } from '../app/gate';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { useNavigate } from '../app/router';
import { send } from '../app/send';
import { activeProfile, me } from '../app/session';
import { askOffered, offered, offeredBefore } from '../payments/api';
import { hrefOf, labelOf } from '../frame/links';
import { Icon } from '../frame/icon';
import type { NavLink } from '../app/navigation';
import { useTitle } from '../frame/title';
import { NotFound } from '../pages/not-found';
import { links, loadLinks, loadMenu } from './api';
import { attentionSection, checkup, type Attention } from './model';
import { known, SECTIONS, sectionOf, type Screen, type Section, type SectionId } from './routes';
import { ScrollBar } from '../ui/scrollbar';
import { Wait } from '../ui/wait';
import './settings.css';

const Account = lazy(patient(() => import('./account').then((m) => ({ default: m.AccountSection }))));
const Security = lazy(patient(() => import('./security').then((m) => ({ default: m.SecuritySection }))));
const Notifications = lazy(patient(() => import('./notifications').then((m) => ({ default: m.NotificationSettings }))));
const Profiles = lazy(patient(() => import('./profiles').then((m) => ({ default: m.ProfilesSection }))));
const NewProfile = lazy(patient(() => import('./new-profile').then((m) => ({ default: m.NewProfile }))));
const Data = lazy(patient(() => import('./data').then((m) => ({ default: m.DataSection }))));
const Payments = lazy(patient(() => import('./payments').then((m) => ({ default: m.PaymentsSection }))));
const Privacy = lazy(patient(() => import('./privacy').then((m) => ({ default: m.PrivacySection }))));
const Blocked = lazy(patient(() => import('./blocked').then((m) => ({ default: m.BlockedSection }))));

/** A section's chunk on intent: the pointer or focus on its link in the list. */
const warm: Record<SectionId, () => void> = {
    account: () => void import('./account').catch(() => {}),
    security: () => void import('./security').catch(() => {}),
    profiles: () => void import('./profiles').catch(() => {}),
    data: () => void import('./data').catch(() => {}),
    payments: () => void import('./payments').catch(() => {}),
    privacy: () => void import('./privacy').catch(() => {}),
    notifications: () => void import('./notifications').catch(() => {}),
    blocked: () => void import('./blocked').catch(() => {}),
};

/** Where the gate answers a path: a site that sends members elsewhere for a section has no row for it here. */
const here = (path: string) => {
    const g = gate();
    return !g || answers(g.member_routes, path);
};

/** How long the screen waits, the first time in a browser, to know whether Payments is in its list; a quick answer comes with the chunk. */
const KNOW_MS = 200;
/** Asked with the screen's chunk (member/page.tsx). What the browser was told before is drawn at once, and asked about behind it. */
export const prepare = (): Promise<unknown> => {
    const account = me()?.account.id;
    if (!account || !here(sectionOf('payments').path)) return Promise.resolve();
    const known = offeredBefore(account) !== null;
    const asked = askOffered(account);
    return known ? Promise.resolve() : Promise.race([asked, pause(KNOW_MS)]);
};

export function SettingsScreen(props: { screen: Exclude<Screen, { kind: 'confirm' }>; me: Me }): JSX.Element {
    const navigate = useNavigate();
    const open = (): SectionId | null => (props.screen.kind === 'section' ? props.screen.id : null);
    // The new profile's form, a page of Your profiles: its own heading, and Back to the profiles.
    const making = () => props.screen.kind === 'section' && !!props.screen.new;
    // NEO's addresses for a section's job take the section's own.
    createEffect(
        () => (props.screen.kind === 'section' && props.screen.moved ? props.screen.id : null),
        (id) => {
            if (id) navigate(sectionOf(id).path, { replace: true });
        },
    );
    useTitle(() => (making() ? t('page.new_profile') : open() ? t(sectionOf(open()!).label) : t('web.settings.title')));

    // Payments' own address on a site without them (or for a member with nothing there): no such page.
    const missing = () => open() === 'payments' && offered(props.me.account.id) === false;

    const [how, setHow] = createSignal<Ways | null>(null);
    queueMicrotask(() => {
        void ways().then(setHow);
        void loadLinks(props.me.account.id).catch(() => {});
        void askOffered(props.me.account.id);
    });
    const attention = createMemo(() => checkup(props.me, links(), how()));
    const marked = (id: SectionId) => attention().some((a) => attentionSection(a) === id);

    return (
        <Show when={!missing()} fallback={<NotFound />}>
        <div class="settings-room">
            <div class="settings" data-ui="settings" data-pane={open() ?? 'index'}>
                <List me={props.me} open={open()} marked={marked} />
                <section class="settings-pane" aria-labelledby="settings-heading">
                    <Show when={open()} keyed fallback={<Checkup me={props.me} attention={attention()} ways={how()} />}>
                        {(id) => (
                            <>
                                <a class={`settings-back${making() ? ' always' : ''}`} href={making() ? sectionOf('profiles').path : '/settings'} data-ui="settings-back">
                                    <span aria-hidden="true">‹ </span>
                                    {making() ? t(sectionOf('profiles').label) : t('web.settings.title')}
                                </a>
                                <h1 id="settings-heading" tabindex="-1">
                                    {making() ? t('page.new_profile') : t(sectionOf(id).label)}
                                </h1>
                                <Loading fallback={<Wait class="card" />}>
                                    <Switch>
                                        <Match when={id === 'account'}>
                                            <Account me={props.me} />
                                        </Match>
                                        <Match when={id === 'security'}>
                                            <Security me={props.me} />
                                        </Match>
                                        <Match when={id === 'profiles' && making()}>
                                            <NewProfile me={props.me} />
                                        </Match>
                                        <Match when={id === 'profiles'}>
                                            <Profiles me={props.me} />
                                        </Match>
                                        <Match when={id === 'data'}>
                                            <Data me={props.me} />
                                        </Match>
                                        <Match when={id === 'payments'}>
                                            <Payments me={props.me} />
                                        </Match>
                                        <Match when={id === 'privacy'}>
                                            <Privacy me={props.me} />
                                        </Match>
                                        <Match when={id === 'notifications'}>
                                            <Notifications />
                                        </Match>
                                        <Match when={id === 'blocked'}>
                                            <Blocked me={props.me} />
                                        </Match>
                                    </Switch>
                                </Loading>
                            </>
                        )}
                    </Show>
                </section>
            </div>
        </div>
        </Show>
    );
}

function List(props: { me: Me; open: SectionId | null; marked: (id: SectionId) => boolean }): JSX.Element {
    const payments = () => offered(props.me.account.id);
    /**
     * Payments' row has its place in the list as it is drawn, unless there was known to be nothing there: then the row
     * comes the next time. A place with nothing to link to stays empty rather than pull up the rows under it. Who came
     * to Payments itself is asking again, whatever was known.
     */
    const before = untrack(() => {
        const heard = offeredBefore(props.me.account.id);
        return payments() ?? (heard === false && props.open === 'payments' ? null : heard);
    });
    const shown = (group: Section['group']) => SECTIONS.filter((s) => s.group === group && here(s.path) && (s.id !== 'payments' || before !== false));
    const linked = (s: Section) => s.id !== 'payments' || (payments() ?? before) === true;
    const profile = () => activeProfile(props.me);
    // The site's own settings pages the app doesn't have: a module's, listed after the sections.
    const [more, setMore] = createSignal<NavLink[]>([]);
    void loadMenu().then(
        (m) => setMore((m.items as NavLink[]).filter((l) => hrefOf(l) !== null && !known(hrefOf(l)!))),
        () => {},
    );
    const row = (s: Section) => (
        <Show
            when={linked(s)}
            fallback={
                <li aria-hidden="true" data-ui="settings-room">
                    <span class="settings-link" />
                </li>
            }
        >
            <li>
                <a
                    class="settings-link"
                    href={s.path}
                    data-ui="settings-section"
                    data-section={s.id}
                    aria-current={props.open === s.id ? 'page' : undefined}
                    onPointerEnter={warm[s.id]}
                    onFocus={warm[s.id]}
                >
                    <Icon name={s.icon} />
                    <span class="grow">{t(s.label)}</span>
                    <Show when={props.marked(s.id)}>
                        <span class="settings-mark" data-ui="settings-mark" aria-hidden="true">
                            !
                        </span>
                        <span class="visually-hidden">{t('web.settings.attention')}</span>
                    </Show>
                </a>
            </li>
        </Show>
    );
    return (
        <nav
            class="settings-list"
            aria-label={t('web.settings.title')}
            data-ui="settings-list"
            data-vt-nav
        >
            <p class="settings-list-title" aria-hidden="true">
                {t('web.settings.title')}
            </p>
            <Show when={shown('account').length}>
                <h2 class="eyebrow settings-group" id="settings-group-account">
                    {t('web.settings.group.account')}
                </h2>
                <ul class="settings-links" aria-labelledby="settings-group-account">
                    <For each={shown('account')}>{row}</For>
                </ul>
            </Show>
            <Show when={shown('profile').length}>
                <div class="settings-group settings-whose">
                    <span class="avatar" aria-hidden="true">
                        <Show when={profile()?.avatar} fallback={(profile()?.display_name ?? '?').slice(0, 1).toUpperCase()}>
                            {(src) => <img src={`${src()}?size=thumb`} alt="" />}
                        </Show>
                    </span>
                    <h2 class="eyebrow grow" id="settings-group-profile" data-ui="settings-whose">
                        {profile()?.display_name ?? ''}
                    </h2>
                    <Show when={props.me.profiles.length > 1}>
                        <Switcher me={props.me} />
                    </Show>
                </div>
                <ul class="settings-links" aria-labelledby="settings-group-profile">
                    <For each={shown('profile')}>{row}</For>
                </ul>
            </Show>
            <Show when={more().length}>
                <h2 class="eyebrow settings-group" id="settings-group-more">
                    {t('web.settings.group.more')}
                </h2>
                <ul class="settings-links" aria-labelledby="settings-group-more">
                    <For each={more()}>
                        {(l) => (
                            <li>
                                <a class="settings-link" href={hrefOf(l)!} data-ui="settings-more">
                                    <Icon name={l.icon ?? ''} />
                                    <span class="grow">{labelOf(l)}</span>
                                </a>
                            </li>
                        )}
                    </For>
                </ul>
            </Show>
        </nav>
    );
}

/** Switch: the account's other profiles, the group's pages then the chosen one's. */
function Switcher(props: { me: Me }): JSX.Element {
    const [open, setOpen] = createSignal(false);
    const [busy, setBusy] = createSignal(false);
    let button: HTMLButtonElement | undefined;
    const others = () => props.me.profiles.filter((p) => p.id !== props.me.active_profile_id);
    const choose = async (id: string) => {
        if (busy()) return;
        setBusy(true);
        try {
            await switchProfile(id);
            setOpen(false);
            notify({ title: t('web.account.switched'), kind: 'success' });
            button?.focus();
        } catch (e) {
            notify({ title: problemText(e), kind: 'error' });
        } finally {
            setBusy(false);
        }
    };
    const close = (e: KeyboardEvent) => {
        if (e.key !== 'Escape' || !open()) return;
        e.stopPropagation();
        setOpen(false);
        button?.focus();
    };
    return (
        <div class="settings-switch" onKeyDown={close}>
            <button
                type="button"
                class="button small"
                data-ui="settings-switch"
                aria-expanded={open() ? 'true' : 'false'}
                aria-controls="settings-switch-list"
                ref={(el: HTMLButtonElement) => (button = el)}
                onClick={() => setOpen(!open())}
            >
                {t('web.settings.switch')}
            </button>
            <Show when={open()}>
                <div
                    class="settings-switch-list ui-popup u-menu"
                    id="settings-switch-list"
                    aria-label={t('web.account.act_as')}
                >
                    <ul class="settings-switch-links">
                        <For each={others()}>
                            {(p) => (
                                <li>
                                    <button type="button" class="settings-link" data-ui="settings-switch-to" data-profile={p.id} aria-disabled={busy() ? 'true' : undefined} onClick={() => void choose(p.id)}>
                                        <span class="grow">{p.display_name}</span>
                                        <Show when={p.handle}>
                                            <span class="muted small">@{p.handle}</span>
                                        </Show>
                                    </button>
                                </li>
                            )}
                        </For>
                    </ul>
                    <ScrollBar />
                </div>
            </Show>
        </div>
    );
}

/** What `/settings` says: the few things that put the account at risk, each with what settles it; else that nothing does. */
function Checkup(props: { me: Me; attention: Attention[]; ways: Ways | null }): JSX.Element {
    const security = here('/settings/security');
    const account = here('/settings/account');
    const [resent, setResent] = createSignal(false);
    const [busy, setBusy] = createSignal(false);
    const resend = async () => {
        if (busy()) return;
        setBusy(true);
        try {
            await send('POST', '/auth/email/resend');
            setResent(true);
        } catch (e) {
            const text = problemText(e);
            if (text) notify({ title: text, kind: 'error' });
        } finally {
            setBusy(false);
        }
    };
    const a = () => props.me.account;
    const item = (x: Attention) => {
        const link = (href: string, words: string, ui: string) => (
            <a class="button small" href={href} data-ui={ui}>
                {words}
            </a>
        );
        return (
            <li class="checkup-item" data-ui="checkup-item" data-kind={x.kind}>
                <Switch>
                    <Match when={x.kind === 'email' && x}>
                        {(e) => (
                            <>
                                <p>
                                    <strong>{t('web.settings.checkup.email')}</strong> <span class="muted">{e().email}</span>
                                </p>
                                <Show when={resent()}>
                                    <p class="muted small" role="status" data-ui="checkup-resent">
                                        {t('web.settings.email.resent', { email: e().email })}
                                    </p>
                                </Show>
                                <div class="actions start">
                                    <button type="button" class="button small primary" data-ui="checkup-resend" aria-disabled={busy() ? 'true' : undefined} onClick={() => void resend()}>
                                        {t('web.settings.email.resend')}
                                    </button>
                                    <Show when={account}>{link('/settings/account#email', t('web.settings.email.change'), 'checkup-change-email')}</Show>
                                </div>
                            </>
                        )}
                    </Match>
                    <Match when={x.kind === 'studio_two_factor'}>
                        <p>{t('web.settings.checkup.studio')}</p>
                        <Show when={security}>
                            <div class="actions start">{link('/settings/security#two-factor', t('web.settings.two_factor.set_up'), 'checkup-two-factor')}</div>
                        </Show>
                    </Match>
                    <Match when={x.kind === 'vouch' && x}>
                        {(v) => (
                            <>
                                <p>{t('web.settings.checkup.vouch', { name: v().name })}</p>
                                <Show when={security}>
                                    <div class="actions start">{link(`/settings/security#provider-${v().provider}`, t('web.settings.providers.vouch.more'), 'checkup-vouch')}</div>
                                </Show>
                            </>
                        )}
                    </Match>
                    <Match when={x.kind === 'one_way' && x}>
                        {(o) => (
                            <>
                                <p>{t('web.settings.checkup.one_way')}</p>
                                <Show when={security}>
                                    <div class="actions start">
                                        <Show when={o().password}>{link('/settings/security#password', t('web.settings.password.add'), 'checkup-add-password')}</Show>
                                        <Show when={o().another}>{link('/settings/security#providers', t('web.settings.providers.link_another'), 'checkup-link')}</Show>
                                    </div>
                                </Show>
                            </>
                        )}
                    </Match>
                    <Match when={x.kind === 'gone' && x}>
                        {(g) => (
                            <>
                                <p>{t('web.settings.providers.gone', { name: g().name })}</p>
                                <Show when={security}>
                                    <div class="actions start">{link(`/settings/security#provider-${g().provider}`, t('web.settings.providers.remove'), 'checkup-gone')}</div>
                                </Show>
                            </>
                        )}
                    </Match>
                </Switch>
            </li>
        );
    };
    return (
        <div class="settings-body" data-ui="checkup">
            <h1 id="settings-heading" tabindex="-1">
                {t('web.settings.title')}
            </h1>
            <Show
                when={props.attention.length}
                fallback={
                    <div class="card" data-ui="checkup-fine">
                        <p role="status">{t('web.settings.checkup.fine')}</p>
                        <dl class="facts">
                            <dt>{t('form.identity.email')}</dt>
                            <dd>{a().email}</dd>
                            <dt>{t('web.settings.two_factor.title')}</dt>
                            <dd>{a().two_factor ? t('web.settings.two_factor.on') : t('web.settings.two_factor.off')}</dd>
                        </dl>
                    </div>
                }
            >
                <section class="card checkup" aria-labelledby="checkup-heading">
                    <h2 id="checkup-heading">{t('web.settings.checkup.title')}</h2>
                    <ul class="rows checkup-list">
                        <For each={props.attention}>{item}</For>
                    </ul>
                </section>
            </Show>
        </div>
    );
}
