/**
 * Studio > Jobs (`listJobs`, `getJobsOverview`, `getJob`, `retryJob`,
 * `retryDeadJobs`, `forgetJob`, `forgetDeadJobs`, `pauseJobKind`,
 * `resumeJobKind`): inspect queued, running and dead background jobs,
 * expand any job's full error and JSON payload, retry or forget dead
 * jobs individually or in bulk, and pause or resume registered kinds.
 *
 * Filters live in the URL query string (`?status=dead&kind=mail.send`)
 * so links from Studio's Overview jump directly to failed jobs.
 */
import { createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, type Schemas } from '../app/api';
import { send } from '../app/send';
import { catalog, t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { me } from '../app/session';
import { ChoiceControl } from '../ui/form-controls';
import { Tabs } from '../ui/tabs';
import { may } from './access';
import { FormDialog } from './dialogs';
import { load, ProblemNote, Waiting, when } from './load';
import { Workflows } from './workflows';

type Job = Schemas['AdminJob'];
type JobDetail = Schemas['AdminJobDetail'];
type JobStatus = Schemas['JobStatus'];
type Overview = Schemas['JobsOverview'];
type BulkRetry = Schemas['BulkRetryResponse'];
type BulkForget = Schemas['BulkForgetResponse'];
type Page = { items: Job[]; next_cursor?: string | null };

const STATUSES: readonly JobStatus[] = ['queued', 'running', 'dead'];

type Filters = { status: '' | JobStatus; kind: string };

type DetailState = { loading: true } | { detail: JobDetail } | { error: unknown };

type ConfirmTarget =
    | { scope: 'one'; job: Job }
    | { scope: 'dead'; kind: string };

function isStatus(value: string): value is JobStatus {
    return (STATUSES as readonly string[]).includes(value);
}

function readFilters(): Filters {
    const q = new URLSearchParams(location.search);
    const rawStatus = q.get('status') ?? '';
    return {
        status: isStatus(rawStatus) ? rawStatus : '',
        kind: q.get('kind') ?? '',
    };
}

function queryParams(f: Filters): URLSearchParams {
    const p = new URLSearchParams();
    if (f.status) p.set('status', f.status);
    if (f.kind) p.set('kind', f.kind);
    return p;
}

function statusChip(status: JobStatus): string {
    if (status === 'dead') return 'chip warn';
    if (status === 'running') return 'chip accent';
    return 'chip';
}

function formatPayload(raw: string): string {
    try {
        return JSON.stringify(JSON.parse(raw), null, 2);
    } catch {
        return raw;
    }
}

export function Jobs(): JSX.Element {
    const tabs = [
        { value: 'queue', label: t('web.studio.jobs.summary'), panel: () => <JobQueue /> },
        ...(may(me(), 'listWorkflows')
            ? [{ value: 'workflows', label: t('web.studio.workflows.title'), panel: () => <Workflows /> }]
            : []),
    ];
    return (
        <Show when={tabs.length > 1} fallback={<JobQueue />}>
            <Tabs label={t('web.studio.area.jobs')} tabs={tabs} />
        </Show>
    );
}

function JobQueue(): JSX.Element {
    const overview = load(() => get<Overview>('/admin/jobs/overview'));
    const [items, setItems] = createSignal<Job[]>([]);
    const [next, setNext] = createSignal<string | null>(null);
    const [busy, setBusy] = createSignal(false);
    const [loaded, setLoaded] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const [actionError, setActionError] = createSignal<unknown>(null);
    const [acting, setActing] = createSignal(false);
    const [filters, setFilters] = createSignal<Filters>(readFilters());
    const [pausePick, setPausePick] = createSignal('');
    const [open, setOpen] = createSignal<string | null>(null);
    const [details, setDetails] = createSignal<Record<string, DetailState>>({});
    const [confirming, setConfirming] = createSignal<ConfirmTarget | null>(null);
    const [confirmError, setConfirmError] = createSignal<unknown>(null);

    const locale = () => catalog()?.locale ?? 'en';
    const formatNum = (n: number) => new Intl.NumberFormat(locale()).format(n);

    let listSeq = 0;
    const detailSeqs = new Map<string, number>();

    const fetchPage = async (f: Filters, more: boolean) => {
        const ask = ++listSeq;
        setBusy(true);
        setError(null);
        try {
            const p = queryParams(f);
            p.set('limit', '50');
            if (more && next()) p.set('cursor', next()!);
            const page = await get<Page>(`/admin/jobs?${p}`);
            if (ask !== listSeq) return;
            setItems(more ? [...items(), ...page.items] : page.items);
            setNext(page.next_cursor ?? null);
            setLoaded(true);
        } catch (e) {
            if (ask === listSeq) setError(e);
        } finally {
            if (ask === listSeq) setBusy(false);
        }
    };

    queueMicrotask(() => void fetchPage(filters(), false));

    const refreshAll = async () => {
        setDetails({});
        setOpen(null);
        await Promise.all([overview.reload(), fetchPage(filters(), false)]);
    };

    const changeFilters = (patch: Partial<Filters>) => {
        const f: Filters = { ...filters(), ...patch };
        setFilters(f);
        const search = queryParams(f).toString();
        history.replaceState(history.state, '', `${location.pathname}${search ? `?${search}` : ''}`);
        setOpen(null);
        void fetchPage(f, false);
    };

    const toggleDetail = (id: string) => {
        if (open() === id) {
            setOpen(null);
            return;
        }
        setOpen(id);
        const existing = details()[id];
        if (existing && ('detail' in existing || 'loading' in existing)) return;
        const seq = (detailSeqs.get(id) ?? 0) + 1;
        detailSeqs.set(id, seq);
        setDetails((prev) => ({ ...prev, [id]: { loading: true } }));
        void get<JobDetail>(`/admin/jobs/${encodeURIComponent(id)}`).then(
            (detail) => {
                if (detailSeqs.get(id) === seq) {
                    setDetails((prev) => ({ ...prev, [id]: { detail } }));
                }
            },
            (e) => {
                if (detailSeqs.get(id) === seq) {
                    setDetails((prev) => ({ ...prev, [id]: { error: e } }));
                }
            },
        );
    };

    const runAction = async (work: () => Promise<void>) => {
        if (acting()) return;
        setActing(true);
        setActionError(null);
        try {
            await work();
            await refreshAll();
        } catch (e) {
            setActionError(e);
            const msg = problemText(e);
            if (msg) notify({ title: msg, kind: 'error' });
        } finally {
            setActing(false);
        }
    };

    const retryOne = (job: Job) =>
        void runAction(async () => {
            await send('POST', `/admin/jobs/${encodeURIComponent(job.id)}/retry`);
            notify({ title: t('web.studio.jobs.retry_done'), kind: 'success' });
        });

    const retryDead = () =>
        void runAction(async () => {
            const kind = filters().kind || undefined;
            const res = await send<BulkRetry>('POST', '/admin/jobs/retry-dead', kind ? { kind } : {});
            const main = t('web.studio.jobs.retry_dead_done', { count: res.retried });
            const title =
                res.skipped_conflict > 0
                    ? `${main} ${t('web.studio.jobs.retry_dead_skipped', { count: res.skipped_conflict })}`
                    : main;
            notify({ title, kind: 'success' });
        });

    const pauseKind = () => {
        const kind = pausePick();
        if (!kind) return;
        void runAction(async () => {
            await send('PUT', `/admin/jobs/paused/${encodeURIComponent(kind)}`);
            setPausePick('');
            notify({ title: t('web.studio.jobs.pause_done', { kind }), kind: 'success' });
        });
    };

    const resumeKind = (kind: string) =>
        void runAction(async () => {
            await send('DELETE', `/admin/jobs/paused/${encodeURIComponent(kind)}`);
            notify({ title: t('web.studio.jobs.resume_done', { kind }), kind: 'success' });
        });

    const submitConfirm = async () => {
        const target = confirming();
        if (!target || acting()) return;
        setActing(true);
        setConfirmError(null);
        try {
            if (target.scope === 'one') {
                await send('DELETE', `/admin/jobs/${encodeURIComponent(target.job.id)}`);
                notify({ title: t('web.studio.jobs.forget_done'), kind: 'success' });
            } else {
                const res = await send<BulkForget>(
                    'POST',
                    '/admin/jobs/forget-dead',
                    target.kind ? { kind: target.kind } : {},
                );
                notify({ title: t('web.studio.jobs.forget_dead_done', { count: res.deleted }), kind: 'success' });
            }
            setConfirming(null);
            await refreshAll();
        } catch (e) {
            setConfirmError(e);
        } finally {
            setActing(false);
        }
    };

    const pausedSet = () => new Set((overview.data()?.paused_kinds ?? []).map((p) => p.kind));

    const kindChoices = () => {
        const names = new Set(overview.data()?.registered_kinds ?? []);
        if (filters().kind) names.add(filters().kind);
        return [...names].sort().map((k) => ({ value: k, label: k }));
    };

    const pausableChoices = () => {
        const paused = pausedSet();
        return (overview.data()?.registered_kinds ?? [])
            .filter((k) => !paused.has(k))
            .map((k) => ({ value: k, label: k }));
    };

    const narrowed = () => !!(filters().status || filters().kind);

    return (
        <>
            <Waiting loaded={overview}>
                <Show when={overview.data()}>
                    {(ov) => (
                        <>
                            <section class="card" data-ui="jobs-overview">
                                <div class="toolbar">
                                    <h2 class="card-title grow">{t('web.studio.jobs.summary')}</h2>
                                    <button
                                        type="button"
                                        class="button small"
                                        aria-disabled={busy() || acting() ? 'true' : undefined}
                                        data-ui="jobs-refresh"
                                        onClick={() => !busy() && !acting() && void refreshAll()}
                                    >
                                        {t('web.studio.jobs.refresh')}
                                    </button>
                                </div>
                                <dl class="figures job-figures">
                                    <div>
                                        <dt class="muted">{t('web.studio.jobs.status.queued')}</dt>
                                        <dd data-ui="jobs-count-queued">{formatNum(ov().queued)}</dd>
                                    </div>
                                    <div>
                                        <dt class="muted">{t('web.studio.jobs.status.running')}</dt>
                                        <dd data-ui="jobs-count-running">{formatNum(ov().running)}</dd>
                                    </div>
                                    <div>
                                        <dt class="muted">{t('web.studio.jobs.status.dead')}</dt>
                                        <dd data-ui="jobs-count-dead">{formatNum(ov().dead)}</dd>
                                    </div>
                                </dl>
                                <Show when={ov().dead > 0}>
                                    <div class="actions">
                                        <button
                                            type="button"
                                            class="button primary small"
                                            aria-disabled={acting() ? 'true' : undefined}
                                            data-ui="jobs-retry-dead"
                                            onClick={retryDead}
                                        >
                                            {t('web.studio.jobs.retry_dead')}
                                        </button>
                                        <button
                                            type="button"
                                            class="button danger small"
                                            aria-disabled={acting() ? 'true' : undefined}
                                            data-ui="jobs-forget-dead"
                                            onClick={() => {
                                                setConfirmError(null);
                                                setConfirming({ scope: 'dead', kind: filters().kind });
                                            }}
                                        >
                                            {t('web.studio.jobs.forget_dead')}
                                        </button>
                                    </div>
                                </Show>
                            </section>

                            <section class="card" data-ui="jobs-paused">
                                <h2 class="card-title">{t('web.studio.jobs.paused')}</h2>
                                <p class="muted">{t('web.studio.jobs.paused_help')}</p>
                                <Show
                                    when={ov().paused_kinds.length > 0}
                                    fallback={
                                        <p class="muted" data-ui="jobs-paused-empty">
                                            {t('web.studio.jobs.none_paused')}
                                        </p>
                                    }
                                >
                                    <ul class="paused-list" data-ui="jobs-paused-list">
                                        <For each={ov().paused_kinds}>
                                            {(p) => (
                                                <li class="paused-row" data-ui="jobs-paused-item" data-kind={p.kind}>
                                                    <code>{p.kind}</code>
                                                    <span class="muted">
                                                        {t('web.studio.jobs.paused_since', { when: when(p.paused_at, locale()) })}
                                                    </span>
                                                    <button
                                                        type="button"
                                                        class="button small grow-start"
                                                        aria-disabled={acting() ? 'true' : undefined}
                                                        data-ui="jobs-resume"
                                                        onClick={() => resumeKind(p.kind)}
                                                    >
                                                        {t('web.studio.jobs.resume')}
                                                    </button>
                                                </li>
                                            )}
                                        </For>
                                    </ul>
                                </Show>
                                <Show when={pausableChoices().length > 0}>
                                    <div class="filters" data-ui="jobs-pause-form">
                                        <ChoiceControl
                                            id="jobs-pause-kind"
                                            ui="jobs-pause-select"
                                            label={t('web.studio.jobs.kind')}
                                            none={t('web.studio.jobs.pause_choose')}
                                            choices={pausableChoices()}
                                            value={pausePick()}
                                            onChange={setPausePick}
                                        />
                                        <button
                                            type="button"
                                            class="button"
                                            aria-disabled={acting() || !pausePick() ? 'true' : undefined}
                                            data-ui="jobs-pause"
                                            onClick={pauseKind}
                                        >
                                            {t('web.studio.jobs.pause')}
                                        </button>
                                    </div>
                                </Show>
                            </section>
                        </>
                    )}
                </Show>
            </Waiting>

            <ProblemNote error={actionError()} ui="jobs-action-error" />

            <section class="card">
                <div class="filters" role="search" data-ui="jobs-filter">
                    <ChoiceControl
                        id="jobs-status"
                        ui="jobs-status"
                        label={t('web.studio.jobs.status')}
                        none={t('web.studio.jobs.every_status')}
                        choices={STATUSES.map((s) => ({ value: s, label: t(`web.studio.jobs.status.${s}`) }))}
                        value={filters().status}
                        onChange={(v) => changeFilters({ status: isStatus(v) ? v : '' })}
                    />
                    <ChoiceControl
                        id="jobs-kind"
                        ui="jobs-kind"
                        label={t('web.studio.jobs.kind')}
                        none={t('web.studio.jobs.every_kind')}
                        choices={kindChoices()}
                        value={filters().kind}
                        onChange={(kind) => changeFilters({ kind })}
                    />
                </div>
                <p class="muted" role="status" data-ui="jobs-count">
                    {t('web.studio.jobs.loaded', { count: items().length })}
                    <Show when={narrowed()}>
                        {' '}
                        <button
                            type="button"
                            class="button link"
                            data-ui="jobs-reset"
                            onClick={() => changeFilters({ status: '', kind: '' })}
                        >
                            {t('web.studio.jobs.reset')}
                        </button>
                    </Show>
                </p>
            </section>

            <ProblemNote error={error()} ui="jobs-error" />

            <Show when={loaded()} fallback={<div class="card" aria-busy="true">{t('web.pending')}</div>}>
                <Show when={items().length > 0} fallback={<p class="card muted" data-ui="jobs-empty">{t('web.studio.jobs.empty')}</p>}>
                    <div class="table-scroll card flush" aria-busy={busy() ? 'true' : undefined}>
                        <table class="table" data-ui="jobs">
                            <thead>
                                <tr>
                                    <th scope="col">{t('web.studio.jobs.kind')}</th>
                                    <th scope="col">{t('web.studio.jobs.status')}</th>
                                    <th scope="col" class="num">{t('web.studio.jobs.attempts')}</th>
                                    <th scope="col">{t('web.studio.jobs.run_at')}</th>
                                    <th scope="col">{t('web.studio.jobs.error')}</th>
                                    <th scope="col" class="end">{t('web.studio.jobs.actions')}</th>
                                </tr>
                            </thead>
                            <For each={items()}>
                                {(job) => {
                                    const state = () => details()[job.id];
                                    const isOpen = () => open() === job.id;
                                    return (
                                        <tbody>
                                            <tr data-ui="job-row" data-status={job.status} data-kind={job.kind}>
                                                <td>
                                                    <button
                                                        type="button"
                                                        class="button link"
                                                        aria-expanded={isOpen() ? 'true' : 'false'}
                                                        aria-controls={`job-${job.id}`}
                                                        data-ui="job-inspect"
                                                        onClick={() => toggleDetail(job.id)}
                                                    >
                                                        <code>{job.kind}</code>
                                                    </button>
                                                    <div class="muted">
                                                        <code>{job.id}</code>
                                                    </div>
                                                </td>
                                                <td class="nowrap">
                                                    <span class={statusChip(job.status)}>{t(`web.studio.jobs.status.${job.status}`)}</span>
                                                </td>
                                                <td class="num nowrap">
                                                    {job.attempts}/{job.max_attempts}
                                                </td>
                                                <td class="nowrap muted">{when(job.run_at, locale())}</td>
                                                <td>
                                                    <Show when={job.last_error} fallback={<span class="muted">{t('web.studio.jobs.no_error')}</span>}>
                                                        <span class="job-error">{job.last_error}</span>
                                                    </Show>
                                                </td>
                                                <td class="end row-actions">
                                                    <Show when={job.status !== 'running'}>
                                                        <button
                                                            type="button"
                                                            class="button small"
                                                            aria-disabled={acting() ? 'true' : undefined}
                                                            data-ui="job-retry"
                                                            onClick={() => retryOne(job)}
                                                        >
                                                            {t('web.studio.jobs.retry')}
                                                        </button>
                                                        <button
                                                            type="button"
                                                            class="button danger small"
                                                            aria-disabled={acting() ? 'true' : undefined}
                                                            data-ui="job-forget"
                                                            onClick={() => {
                                                                setConfirmError(null);
                                                                setConfirming({ scope: 'one', job });
                                                            }}
                                                        >
                                                            {t('web.studio.jobs.forget')}
                                                        </button>
                                                    </Show>
                                                </td>
                                            </tr>
                                            <tr id={`job-${job.id}`} hidden={!isOpen()} class="audit-detail">
                                                <td colspan={6}>
                                                    <Show when={isOpen()}>
                                                        <JobDetailView state={state()} locale={locale()} />
                                                    </Show>
                                                </td>
                                            </tr>
                                        </tbody>
                                    );
                                }}
                            </For>
                        </table>
                    </div>
                </Show>
            </Show>

            <Show when={next()}>
                <div>
                    <button
                        type="button"
                        class="button"
                        aria-disabled={busy() ? 'true' : undefined}
                        data-ui="jobs-more"
                        onClick={() => !busy() && void fetchPage(filters(), true)}
                    >
                        {t('web.studio.jobs.more')}
                    </button>
                </div>
            </Show>

            <FormDialog
                open={confirming() !== null}
                title={confirming()?.scope === 'one' ? t('web.studio.jobs.forget_one_title') : t('web.studio.jobs.forget_dead_title')}
                description={(() => {
                    const target = confirming();
                    if (!target) return undefined;
                    if (target.scope === 'one') {
                        return t('web.studio.jobs.forget_one_sure', { id: target.job.id, kind: target.job.kind });
                    }
                    return target.kind
                        ? t('web.studio.jobs.forget_dead_kind_sure', { kind: target.kind })
                        : t('web.studio.jobs.forget_dead_all_sure');
                })()}
                submit={t('web.studio.jobs.forget')}
                busy={acting()}
                error={confirmError()}
                danger
                ui="jobs-forget-confirm"
                onSubmit={() => void submitConfirm()}
                onClose={() => !acting() && setConfirming(null)}
            >
                <span />
            </FormDialog>
        </>
    );
}

function JobDetailView(props: { state: DetailState | undefined; locale: string }): JSX.Element {
    return (
        <Show when={props.state} fallback={<p class="muted">{t('web.studio.jobs.detail_loading')}</p>}>
            {(st) => {
                const current = st();
                if ('loading' in current) {
                    return <p class="muted">{t('web.studio.jobs.detail_loading')}</p>;
                }
                if ('error' in current) {
                    return <ProblemNote error={current.error} ui="job-detail-error" />;
                }
                const d = current.detail;
                return (
                    <dl class="details" data-ui="job-detail">
                        <div>
                            <dt>{t('web.studio.jobs.id')}</dt>
                            <dd><code>{d.id}</code></dd>
                        </div>
                        <Show when={d.unique_key}>
                            <div>
                                <dt>{t('web.studio.jobs.unique_key')}</dt>
                                <dd><code class="wrap">{d.unique_key}</code></dd>
                            </div>
                        </Show>
                        <Show when={d.locked_by}>
                            <div>
                                <dt>{t('web.studio.jobs.locked_by')}</dt>
                                <dd><code class="wrap">{d.locked_by}</code></dd>
                            </div>
                        </Show>
                        <Show when={d.locked_until}>
                            <div>
                                <dt>{t('web.studio.jobs.locked_until')}</dt>
                                <dd>{when(d.locked_until, props.locale)}</dd>
                            </div>
                        </Show>
                        <Show when={d.debounce_run_at}>
                            <div>
                                <dt>{t('web.studio.jobs.debounce_until')}</dt>
                                <dd>{when(d.debounce_run_at, props.locale)}</dd>
                            </div>
                        </Show>
                        <div>
                            <dt>{t('web.studio.jobs.created')}</dt>
                            <dd>{when(d.created_at, props.locale)}</dd>
                        </div>
                        <div>
                            <dt>{t('web.studio.jobs.updated')}</dt>
                            <dd>{when(d.updated_at, props.locale)}</dd>
                        </div>
                        <Show when={d.last_error}>
                            <div>
                                <dt>{t('web.studio.jobs.error')}</dt>
                                <dd><pre class="job-payload">{d.last_error}</pre></dd>
                            </div>
                        </Show>
                        <div>
                            <dt>{t('web.studio.jobs.payload')}</dt>
                            <dd><pre class="job-payload"><code>{formatPayload(d.payload_json)}</code></pre></dd>
                        </div>
                    </dl>
                );
            }}
        </Show>
    );
}
