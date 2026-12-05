/**
 * Studio, a section of the app under `/studio` with the same session
 * (review.md, stage 2, "One app, one session"). The rail lists the areas
 * the viewer's Studio permissions open (areas.ts, access.ts), each a lazy
 * chunk of its own; an area they can't open says so and loads nothing.
 * Everything here is a lazy chunk the member entry never imports
 * (scripts/check-build.mjs). docs/web-studio.md describes each screen.
 */
import { createMemo, For, lazy, Loading, Match, Show, Switch } from 'solid-js';
import { patient } from '../app/chunks';
import { useLocation } from '../app/router';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { me } from '../app/session';
import { gate } from '../app/embedded';
import { answers } from '../app/gate';
import { NotFound } from '../pages/not-found';
import { useTitle } from '../frame/title';
import { opens } from './access';
import { AREAS, areaPath } from './areas';
import { useLeaveGuard } from './unsaved';
import './studio.css';

const Home = lazy(patient(() => import('./home').then((m) => ({ default: m.Home }))));
const Settings = lazy(patient(() => import('./settings').then((m) => ({ default: m.Settings }))));
const Permissions = lazy(patient(() => import('./permissions').then((m) => ({ default: m.Permissions }))));
const Roles = lazy(patient(() => import('./roles').then((m) => ({ default: m.Roles }))));
const Accounts = lazy(patient(() => import('./accounts').then((m) => ({ default: m.Accounts }))));
const Audit = lazy(patient(() => import('./audit').then((m) => ({ default: m.Audit }))));
const Jobs = lazy(patient(() => import('./jobs').then((m) => ({ default: m.Jobs }))));
const Languages = lazy(patient(() => import('./languages').then((m) => ({ default: m.Languages }))));
const Pages = lazy(patient(() => import('./pages').then((m) => ({ default: m.Pages }))));
const Fields = lazy(patient(() => import('./fields').then((m) => ({ default: m.Fields }))));
const Modules = lazy(patient(() => import('./modules').then((m) => ({ default: m.Modules }))));
const Agents = lazy(patient(() => import('./agents').then((m) => ({ default: m.Agents }))));
const Moderation = lazy(patient(() => import('./moderation').then((m) => ({ default: m.Moderation }))));
const LeaveDialog = lazy(patient(() => import('./leave').then((m) => ({ default: m.LeaveDialog }))));

export function Studio(): JSX.Element {
    const location = useLocation();
    const parts = createMemo(() => location.pathname.replace(/^\/studio\/?/, '').split('/'));
    const slug = () => parts()[0] || 'home';
    const area = () => AREAS.find((a) => a.slug === slug());
    const shown = () => AREAS.filter(opens);
    // An unknown area is the not-found page, which names itself.
    useTitle(() => (area() ? t(`web.studio.area.${slug()}`) : null));
    // Unsaved changes in an editor are asked about before a navigation takes them away (unsaved.ts).
    const guard = useLeaveGuard();
    return (
        <div class="studio" data-ui="studio">
            <nav class="studio-rail" aria-label={t('menu.studio')} data-vt-nav>
                <p class="studio-rail-title">{t('menu.studio')}</p>
                <ul>
                    <For each={shown()}>
                        {(a) => (
                            <li>
                                <a href={areaPath(a.slug)} aria-current={slug() === a.slug ? 'page' : undefined} data-ui="studio-area" data-area={a.slug}>
                                    {t(`web.studio.area.${a.slug}`)}
                                </a>
                            </li>
                        )}
                    </For>
                </ul>
            </nav>
            <div class="studio-main" data-ui="studio-main">
                <Show when={area()} fallback={<NotFound />}>
                    {(a) => (
                        <>
                            <header class="studio-head">
                                <h1>{t(`web.studio.area.${a().slug}`)}</h1>
                                <p class="muted">{t(`web.studio.area.${a().slug}.about`)}</p>
                            </header>
                            <Show when={me() && !me()!.account.two_factor}>
                                <p class="notice warn" role="note" data-ui="two-factor-notice">
                                    {t('problem.two_factor_required')}{' '}
                                    <Show when={!gate() || answers(gate()!.member_routes, '/settings/security')}>
                                        <a href="/settings/security#two-factor" data-ui="two-factor-set-up">
                                            {t('web.settings.two_factor.set_up')}
                                        </a>
                                    </Show>
                                </p>
                            </Show>
                            <Show when={opens(a())} fallback={<Closed />}>
                                <Loading fallback={<div class="card" aria-busy="true" />}>
                                    <Switch fallback={<Placeholder api={a().api ?? []} />}>
                                        <Match when={a().slug === 'home'}>
                                            <Home />
                                        </Match>
                                        <Match when={a().slug === 'settings'}>
                                            <Settings group={parts()[1]} />
                                        </Match>
                                        <Match when={a().slug === 'permissions'}>
                                            <Permissions />
                                        </Match>
                                        <Match when={a().slug === 'roles'}>
                                            <Roles />
                                        </Match>
                                        <Match when={a().slug === 'accounts'}>
                                            <Accounts />
                                        </Match>
                                        <Match when={a().slug === 'audit'}>
                                            <Audit />
                                        </Match>
                                        <Match when={a().slug === 'jobs'}>
                                            <Jobs />
                                        </Match>
                                        <Match when={a().slug === 'languages'}>
                                            <Languages locale={parts()[1]} />
                                        </Match>
                                        <Match when={a().slug === 'pages'}>
                                            <Pages parts={parts()} />
                                        </Match>
                                        <Match when={a().slug === 'fields'}>
                                            <Fields />
                                        </Match>
                                        <Match when={a().slug === 'modules'}>
                                            <Modules />
                                        </Match>
                                        <Match when={a().slug === 'agents'}>
                                            <Agents />
                                        </Match>
                                        <Match when={a().slug === 'moderation'}>
                                            <Moderation />
                                        </Match>
                                    </Switch>
                                </Loading>
                            </Show>
                        </>
                    )}
                </Show>
            </div>
            <Show when={guard.held()}>
                <Loading fallback={null}>
                    <LeaveDialog onLeave={guard.leave} onStay={guard.stay} />
                </Loading>
            </Show>
        </div>
    );
}

/** An area the viewer's Studio roles don't open: said, and nothing of it loaded. */
function Closed(): JSX.Element {
    return (
        <section class="card" data-ui="area-closed">
            <p>{t('web.studio.closed')}</p>
        </section>
    );
}

export function Placeholder(props: { api: string[] }): JSX.Element {
    return (
        <section class="card placeholder" data-ui="placeholder">
            <p>
                <span class="chip">{t('web.studio.placeholder')}</span>
            </p>
            <p class="muted">{t('web.studio.placeholder.api')}</p>
            <ul class="api-list">
                <For each={props.api}>
                    {(route) => (
                        <li>
                            <code>{route}</code>
                        </li>
                    )}
                </For>
            </ul>
        </section>
    );
}
