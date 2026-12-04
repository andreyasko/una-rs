/**
 * Studio's home: what needs an admin (`getStudioNotices`, counts), the
 * areas this viewer may open with the ones they pinned first
 * (`getLauncher`'s bookmarks, `bookmarkApp` and `unbookmarkApp`, shared
 * with the Next Studio's dock), in the site's launcher order, with the
 * apps featured for every admin first, and the site at a glance
 * (`getDashboard`). Each part shows only when the viewer holds what its
 * route names. Arranging the launcher and featuring apps
 * (`setLauncherOrder`, `featureApp`) are the Next Studio's still
 * (docs/web-studio.md, "Not done").
 */
import { createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get } from '../app/api';
import { send } from '../app/send';
import type { Schemas } from '../app/api';
import { catalog, has, t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { me } from '../app/session';
import { may, opens } from './access';
import { AREAS, areaPath, type Area } from './areas';
import { load, ProblemNote, Waiting } from './load';

type Launcher = Schemas['Launcher'];
type Notices = Schemas['Notices'];
type Dashboard = Schemas['Dashboard'];

export function Home(): JSX.Element {
    const launcher = may(me(), 'getLauncher') ? load(() => get<Launcher>('/admin/studio/launcher')) : null;
    const notices = may(me(), 'getStudioNotices') ? load(() => get<Notices>('/admin/studio/notices')) : null;
    const dashboard = may(me(), 'getDashboard') ? load(() => get<Dashboard>('/admin/dashboard')) : null;
    return (
        <>
            <Show when={notices}>{(n) => <Waiting loaded={n()}><Attention notices={n().data()!} /></Waiting>}</Show>
            <Show when={launcher}>{(l) => <Waiting loaded={l()}><Launch launcher={l()} /></Waiting>}</Show>
            <Show when={dashboard}>{(d) => <Waiting loaded={d()}><Glance dashboard={d().data()!} /></Waiting>}</Show>
        </>
    );
}

function Attention(props: { notices: Notices }): JSX.Element {
    const items = () =>
        (
            [
                ['moderation', props.notices.moderation],
                ['invite_requests', props.notices.invite_requests],
                ['failed_jobs', props.notices.failed_jobs],
            ] as const
        ).filter(([, n]) => n > 0);
    return (
        <section class="card" aria-labelledby="attention-title" data-ui="notices">
            <h2 id="attention-title" class="card-title">{t('web.studio.home.attention')}</h2>
            <Show when={items().length > 0} fallback={<p class="muted" data-ui="notices-none">{t('web.studio.home.nothing_waiting')}</p>}>
                <ul class="stat-row">
                    <For each={items()}>
                        {([name, n]) => (
                            <li class="stat" data-ui="notice" data-notice={name}>
                                <Show
                                    when={name === 'failed_jobs' && may(me(), 'listJobs')}
                                    fallback={
                                        <>
                                            <span class="stat-figure">{n >= 100 ? '99+' : n}</span>
                                            <span class="stat-label">{t(`web.studio.home.notice.${name}`, { count: n })}</span>
                                        </>
                                    }
                                >
                                    <a class="stat-link" href="/studio/jobs?status=dead">
                                        <span class="stat-figure">{n >= 100 ? '99+' : n}</span>
                                        <span class="stat-label">{t(`web.studio.home.notice.${name}`, { count: n })}</span>
                                    </a>
                                </Show>
                            </li>
                        )}
                    </For>
                </ul>
            </Show>
        </section>
    );
}

function Launch(props: { launcher: ReturnType<typeof load<Launcher>> }): JSX.Element {
    const [error, setError] = createSignal<unknown>(null);
    const [busy, setBusy] = createSignal<string | null>(null);
    const bookmarks = () => props.launcher.data()?.bookmarks ?? [];
    const featured = () => props.launcher.data()?.featured ?? [];
    /** The site's order (`order`), then Studio's own for the apps it doesn't list. */
    const rank = (a: Area) => {
        const at = (props.launcher.data()?.order ?? []).indexOf(a.app);
        return at < 0 ? Number.MAX_SAFE_INTEGER : at;
    };
    const areas = () =>
        AREAS.filter((a) => a.slug !== 'home' && opens(a))
            .map((a, i) => ({ a, i }))
            .sort((x, y) => rank(x.a) - rank(y.a) || x.i - y.i)
            .map(({ a }) => a);
    const first = (a: Area) => featured().includes(a.app) || bookmarks().includes(a.app);
    // Featured for everyone first, then the viewer's own pins, each in the launcher's order.
    const pinned = () => [...areas().filter((a) => featured().includes(a.app)), ...areas().filter((a) => !featured().includes(a.app) && bookmarks().includes(a.app))];
    const rest = () => areas().filter((a) => !first(a));
    const toggle = async (area: Area) => {
        if (busy()) return;
        const on = !bookmarks().includes(area.app);
        setBusy(area.app);
        setError(null);
        try {
            await send(on ? 'PUT' : 'DELETE', `/admin/studio/bookmarks/${encodeURIComponent(area.app)}`);
            await props.launcher.reload();
            notify({ title: t(on ? 'web.studio.home.pinned_note' : 'web.studio.home.unpinned_note', { area: t(`web.studio.area.${area.slug}`) }), kind: 'success' });
        } catch (e) {
            setError(e);
            notify({ title: problemText(e), kind: 'error' });
        } finally {
            setBusy(null);
        }
    };
    const Tile = (p: { area: Area }) => {
        const name = () => t(`web.studio.area.${p.area.slug}`);
        const on = () => bookmarks().includes(p.area.app);
        return (
            <li class="tile" data-ui="tile" data-area={p.area.slug}>
                <a class="tile-link" href={areaPath(p.area.slug)}>
                    <span class="tile-name">{name()}</span>
                    <span class="tile-about muted">{t(`web.studio.area.${p.area.slug}.about`)}</span>
                    <Show when={!p.area.built}>
                        <span class="chip">{t('web.studio.placeholder')}</span>
                    </Show>
                    <Show when={featured().includes(p.area.app)}>
                        <span class="chip accent" data-ui="featured">{t('web.studio.home.featured')}</span>
                    </Show>
                </a>
                <Show when={may(me(), 'bookmarkApp')}>
                    <button
                        type="button"
                        class="button ghost icon small tile-pin"
                        aria-pressed={on() ? 'true' : 'false'}
                        aria-label={t('web.studio.home.pin', { area: name() })}
                        aria-disabled={busy() ? 'true' : undefined}
                        data-ui="pin"
                        onClick={() => void toggle(p.area)}
                    >
                        <svg viewBox="0 0 24 24" width="16" height="16" fill={on() ? 'currentColor' : 'none'} stroke="currentColor" stroke-width="2" aria-hidden="true">
                            <path d="M19 21 12 16 5 21V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2z" />
                        </svg>
                    </button>
                </Show>
            </li>
        );
    };
    return (
        <section class="card" aria-labelledby="areas-title" data-ui="launcher">
            <h2 id="areas-title" class="card-title">{t('web.studio.home.areas')}</h2>
            <Show when={pinned().length > 0}>
                <h3 class="eyebrow">{t('web.studio.home.pinned')}</h3>
                <ul class="tiles" data-ui="pinned">
                    <For each={pinned()}>{(a) => <Tile area={a} />}</For>
                </ul>
            </Show>
            <Show when={pinned().length > 0 && rest().length > 0}>
                <h3 class="eyebrow">{t('web.studio.home.other')}</h3>
            </Show>
            <ul class="tiles" data-ui="unpinned">
                <For each={rest()}>{(a) => <Tile area={a} />}</For>
            </ul>
            <ProblemNote error={error()} />
        </section>
    );
}

function Glance(props: { dashboard: Dashboard }): JSX.Element {
    const locale = () => catalog()?.locale ?? 'en';
    const n = (x: number) => new Intl.NumberFormat(locale()).format(x);
    const bytes = (x: number) => {
        const units = ['B', 'KB', 'MB', 'GB', 'TB'];
        let v = x;
        let u = 0;
        while (v >= 1024 && u < units.length - 1) {
            v /= 1024;
            u += 1;
        }
        return `${new Intl.NumberFormat(locale(), { maximumFractionDigits: v < 10 && u > 0 ? 1 : 0 }).format(v)} ${t(`web.studio.unit.${units[u]}`)}`;
    };
    const d = () => props.dashboard;
    const Figures = (p: { title: string; ui: string; items: [string, string][] }) => (
        <section class="card" data-ui={p.ui}>
            <h2 class="card-title">{p.title}</h2>
            <dl class="figures">
                <For each={p.items}>
                    {([label, value]) => (
                        <div>
                            <dt class="muted">{label}</dt>
                            <dd>{value}</dd>
                        </div>
                    )}
                </For>
            </dl>
        </section>
    );
    return (
        <div class="glance" data-ui="dashboard">
            <Figures
                title={t('web.studio.home.people')}
                ui="dashboard-people"
                items={[
                    [t('web.studio.home.accounts'), n(d().users.accounts)],
                    [t('web.studio.home.new_this_week'), n(d().users.new_this_week)],
                    [t('web.studio.home.online'), n(d().users.online)],
                    [t('web.studio.home.active_today'), n(d().users.active_today)],
                ]}
            />
            <Figures
                title={t('web.studio.home.queues')}
                ui="dashboard-queues"
                items={[
                    [t('web.studio.home.jobs_waiting'), n(d().queues.jobs_waiting)],
                    [t('web.studio.home.jobs_running'), n(d().queues.jobs_running)],
                    [t('web.studio.home.jobs_failed'), n(d().queues.jobs_failed)],
                    [t('web.studio.home.events_waiting'), n(d().queues.events_waiting)],
                ]}
            />
            <section class="card" data-ui="dashboard-content">
                <h2 class="card-title">{t('web.studio.home.content')}</h2>
                <Show when={d().content.length > 0} fallback={<p class="muted">{t('web.studio.home.no_content')}</p>}>
                    <ul class="rows">
                        <For each={d().content}>
                            {(c) => (
                                <li class="row">
                                    <span class="grow">{has(`web.studio.kind.${c.kind}`) ? t(`web.studio.kind.${c.kind}`) : c.kind.replace(/_/g, ' ')}</span>
                                    <strong class="num">{n(c.count)}</strong>
                                </li>
                            )}
                        </For>
                    </ul>
                </Show>
            </section>
            <Figures
                title={t('web.studio.home.storage')}
                ui="dashboard-storage"
                items={[
                    [t('web.studio.home.files_bytes'), bytes(d().storage.files_bytes)],
                    [t('web.studio.home.files'), n(d().storage.files)],
                    [t('web.studio.home.database'), bytes(d().storage.database_bytes)],
                ]}
            />
            <Figures
                title={t('web.studio.home.server')}
                ui="dashboard-server"
                items={[
                    [t('web.studio.home.version'), `una-rs ${d().server.version}`],
                    [t('web.studio.home.database'), d().server.database],
                    [t('web.studio.home.migrations'), n(d().server.migrations)],
                ]}
            />
        </div>
    );
}
