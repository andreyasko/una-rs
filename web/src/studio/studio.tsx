/**
 * Studio's standalone OS shell under `/studio` (same session, lazy chunk,
 * completely detached from the member site's top bar and rail). Renders the
 * dedicated StudioBar (Breadcrumb + Launcher search + Dock + Studio notices +
 * Back to site) above the full-width app workspace, so every app has at most
 * one level of inner navigation.
 */
import { createEffect, createMemo, For, lazy, Loading, Match, onSettled, Show, Switch } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { patient } from '../app/chunks';
import { gate } from '../app/embedded';
import { answers } from '../app/gate';
import { t } from '../app/i18n';
import { useLocation } from '../app/router';
import { me } from '../app/session';
import { installShortcut } from '../frame/shortcut';
import { useTitle } from '../frame/title';
import { NotFound } from '../pages/not-found';
import { createAgent, registerTools } from '../ui/agent';
import { opens } from './access';
import { areaBySlug } from './areas';
import { StudioBar } from './bar';
import { AppBadge } from './icons';
import { createStudioShell } from './launcher';
import { useLeaveGuard } from './unsaved';
import { Wait } from '../ui/wait';
import './studio.css';

const Home = lazy(patient(() => import('./home').then((m) => ({ default: m.Home }))));
const Settings = lazy(patient(() => import('./settings').then((m) => ({ default: m.Settings }))));
const Permissions = lazy(patient(() => import('./permissions').then((m) => ({ default: m.Permissions }))));
const Roles = lazy(patient(() => import('./roles').then((m) => ({ default: m.Roles }))));
const Accounts = lazy(patient(() => import('./accounts').then((m) => ({ default: m.Accounts }))));
const Payments = lazy(patient(() => import('./payments').then((m) => ({ default: m.Payments }))));
const Audit = lazy(patient(() => import('./audit').then((m) => ({ default: m.Audit }))));
const Jobs = lazy(patient(() => import('./jobs').then((m) => ({ default: m.Jobs }))));
const Languages = lazy(patient(() => import('./languages').then((m) => ({ default: m.Languages }))));
const Pages = lazy(patient(() => import('./pages').then((m) => ({ default: m.Pages }))));
const Fields = lazy(patient(() => import('./fields').then((m) => ({ default: m.Fields }))));
const Modules = lazy(patient(() => import('./modules').then((m) => ({ default: m.Modules }))));
const Agents = lazy(patient(() => import('./agents').then((m) => ({ default: m.Agents }))));
const Moderation = lazy(patient(() => import('./moderation').then((m) => ({ default: m.Moderation }))));
const ContentCategories = lazy(patient(() => import('./categories').then((m) => ({ default: m.ContentCategories }))));
const LeaveDialog = lazy(patient(() => import('./leave').then((m) => ({ default: m.LeaveDialog }))));

export function Studio(): JSX.Element {
    installShortcut();
    const location = useLocation();
    const shell = createStudioShell();
    const parts = createMemo(() => location.pathname.replace(/^\/studio\/?/, '').split('/'));
    const slug = () => parts()[0] || 'home';
    const area = () => areaBySlug(slug());

    // Record every opened app so the Dock's recent strip reflects the operator's active workflow.
    createEffect(
        () => area()?.app,
        (app) => {
            if (app && app !== 'dashboard') shell.recordVisit(app);
        },
    );

    // An unknown area is the not-found page, which names itself.
    useTitle(() => (area() ? t(`web.studio.area.${slug()}`) : null));
    // Unsaved changes in an editor are asked about before a navigation takes them away (unsaved.ts).
    const guard = useLeaveGuard();

    // Register Studio's UI SDK controls with the WebMCP / agent bridge (docs/web-ui-sdk.md).
    const agent = createAgent({
        allow: (step) => !step.confirm,
    });
    onSettled(() => {
        Object.assign(window, { unaAgent: agent });
        const unregister = registerTools(agent, { allow: (step) => !step.confirm });
        return () => unregister();
    });

    return (
        <div class="studio-os" data-ui="studio">
            <StudioBar shell={shell} slug={slug()} area={area()} />
            <div class="studio-workspace" data-ui="studio-main">
                <Show when={area()} fallback={<NotFound />}>
                    {(a) => (
                        <>
                            <Show when={a().slug !== 'home'}>
                                <header class="studio-head">
                                    <div class="studio-head-row">
                                        <AppBadge icon={a().icon} category={a().category} />
                                        <div class="studio-head-words">
                                            <h1>{t(`web.studio.area.${a().slug}`)}</h1>
                                            <p class="muted">{t(`web.studio.area.${a().slug}.about`)}</p>
                                        </div>
                                    </div>
                                </header>
                            </Show>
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
                                <Loading fallback={<Wait class="card" />}>
                                    <Switch fallback={<Placeholder api={a().api ?? []} />}>
                                        <Match when={a().slug === 'home'}>
                                            <Home shell={shell} />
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
                                        <Match when={a().slug === 'payments'}>
                                            <Payments order={parts()[1]} />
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
                                        <Match when={a().slug === 'categories'}>
                                            <ContentCategories />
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
