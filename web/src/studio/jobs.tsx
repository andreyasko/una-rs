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
import { createMemo, createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, Problem, type Schemas } from '../app/api';
import { send } from '../app/send';
import { catalog, t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { me } from '../app/session';
import { ChoiceControl } from '../ui/form-controls';
import { Tabs } from '../ui/tabs';
import { may } from './access';
import { sendEach } from './bulk';
import { FormDialog } from './dialogs';
import { load, ProblemNote, Waiting, when } from './load';
import { ManageActions, ManageBulkBar, ManageThumb, type ManageAction } from './manage';
import { Workflows } from './workflows';
import { Busy } from '../ui/wait';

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
    | { scope: 'selected'; ids: readonly string[]; workflows: boolean; failed: boolean }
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
    if (status === 'dead') return 'u-pill danger';
    if (status === 'running') return 'u-pill accent';
    return 'u-pill';
}

function formatPayload(raw: string): string {
    try {
        return JSON.stringify(JSON.parse(raw), null, 2);
    } catch {
        return raw;
    }
}

/** A write for each job picked, and how many went through: one that fails leaves the others done. */
async function writeEach(ids: readonly string[], write: (id: string) => Promise<unknown>) {
    let written = 0;
    const failure = await sendEach(ids, (id) => write(id).then(() => written++));
    return { written, failure };
}

/** What the confirm dialog asks: which jobs go. */
function forgetTitle(target: ConfirmTarget | null): string {
    if (target?.scope === 'one') return t('web.studio.jobs.forget_one_title');
    if (target?.scope === 'selected') return t('web.studio.jobs.forget_selected_title');
    return t('web.studio.jobs.forget_dead_title');
}

const WORKFLOW = 'kernel.workflow_run';

/** Whether a workflow may go on with this job, and is then cancelled when it is forgotten. */
const drivesWorkflow = (job: Job): boolean => job.kind === WORKFLOW && job.status === 'queued';

/** Whether this is the job of a workflow that failed with it: retrying the job is the one way to set that going again. */
const failedWorkflow = (job: Job): boolean => job.kind === WORKFLOW && job.status === 'dead';

function forgetSure(target: ConfirmTarget | null): string | undefined {
    if (!target) return undefined;
    if (target.scope === 'one') {
        const sure = t('web.studio.jobs.forget_one_sure', { id: target.job.id, kind: target.job.kind });
        if (drivesWorkflow(target.job)) return `${sure} ${t('web.studio.jobs.forget_one_workflow')}`;
        return failedWorkflow(target.job) ? `${sure} ${t('web.studio.jobs.forget_failed_workflow')}` : sure;
    }
    if (target.scope === 'selected') {
        const said = [t('web.studio.jobs.forget_selected_sure', { count: target.ids.length })];
        if (target.workflows) said.push(t(target.ids.length === 1 ? 'web.studio.jobs.forget_one_workflow' : 'web.studio.jobs.forget_selected_workflows'));
        if (target.failed) said.push(t('web.studio.jobs.forget_failed_workflow'));
        return said.join(' ');
    }
    const sure = target.kind ? t('web.studio.jobs.forget_dead_kind_sure', { kind: target.kind }) : t('web.studio.jobs.forget_dead_all_sure');
    // Which jobs those are isn't known here: they may be workflows' unless the kind says otherwise.
    return target.kind && target.kind !== WORKFLOW ? sure : `${sure} ${t('web.studio.jobs.forget_failed_workflow')}`;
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
    // What the dialog says stays while it fades out.
    const asked = createMemo<ConfirmTarget | null>((was) => confirming() ?? was ?? null);
    const [confirmError, setConfirmError] = createSignal<unknown>(null);
    const [selected, setSelected] = createSignal<Set<string>>(new Set());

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
            // The rows picked may not be in this list, also one picked while it was on its way.
            if (!more) setSelected(new Set<string>());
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
        setSelected(new Set<string>());
        await Promise.all([overview.reload(), fetchPage(filters(), false)]);
    };

    const changeFilters = (patch: Partial<Filters>) => {
        const f: Filters = { ...filters(), ...patch };
        setFilters(f);
        setSelected(new Set<string>());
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
        setActionError(null);
        try {
            if (target.scope === 'one') {
                await send('DELETE', `/admin/jobs/${encodeURIComponent(target.job.id)}`);
                notify({ title: t('web.studio.jobs.forget_done'), kind: 'success' });
            } else if (target.scope === 'selected') {
                const { written, failure } = await writeEach(target.ids, (id) => send('DELETE', `/admin/jobs/${encodeURIComponent(id)}`));
                if (failure) {
                    // None went through: the question stays, with what went wrong. Else it would ask again for jobs that are gone.
                    if (!written) throw failure.error;
                    setConfirming(null);
                    await refreshAll();
                    setActionError(failure.error);
                    return;
                }
                notify({ title: t('web.studio.jobs.forget_selected_done', { count: written }), kind: 'success' });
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

    const selectable = () => items().filter((j) => j.status !== 'running');
    const toggleOne = (id: string) =>
        setSelected((prev) => {
            const next = new Set(prev);
            if (next.has(id)) next.delete(id);
            else next.add(id);
            return next;
        });
    const toggleAll = () => {
        const all = selectable();
        setSelected(selected().size === all.length && all.length > 0 ? new Set<string>() : new Set(all.map((j) => j.id)));
    };
    const retrySelected = () => {
        const ids = [...selected()];
        if (ids.length === 0) return;
        void runAction(async () => {
            const { written, failure } = await writeEach(ids, (id) => send('POST', `/admin/jobs/${encodeURIComponent(id)}/retry`));
            if (failure) {
                // The confirm dialog closed before any went through: nothing changed, and the rows stay picked.
                if (written || !(failure.error instanceof Problem && failure.error.dismissed)) await refreshAll();
                throw failure.error;
            }
            notify({ title: t('web.studio.jobs.retry_done'), kind: 'success' });
        });
    };
    /** Asks first, about the rows picked now: a list that comes meanwhile clears the picks. */
    const forgetSelected = () => {
        const ids = [...selected()];
        if (ids.length === 0 || acting()) return;
        setConfirmError(null);
        const jobs = items().filter((job) => ids.includes(job.id));
        setConfirming({ scope: 'selected', ids, workflows: jobs.some(drivesWorkflow), failed: jobs.some(failedWorkflow) });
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
                                            size="small"
                                            choices={pausableChoices()}
                                            value={pausePick()}
                                            onChange={setPausePick}
                                        />
                                        <button
                                            type="button"
                                            class="button small"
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
                        size="small"
                        choices={STATUSES.map((s) => ({ value: s, label: t(`web.studio.jobs.status.${s}`) }))}
                        value={filters().status}
                        onChange={(v) => changeFilters({ status: isStatus(v) ? v : '' })}
                    />
                    <ChoiceControl
                        id="jobs-kind"
                        ui="jobs-kind"
                        label={t('web.studio.jobs.kind')}
                        none={t('web.studio.jobs.every_kind')}
                        size="small"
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

            <Show when={loaded()} fallback={<div class="card" aria-busy="true"><Busy>{t('web.pending')}</Busy></div>}>
                <Show when={items().length > 0} fallback={<p class="card muted" data-ui="jobs-empty">{t('web.studio.jobs.empty')}</p>}>
                    <ManageBulkBar count={selected().size} onClear={() => setSelected(new Set<string>())}>
                        <button type="button" class="button primary small" data-ui="jobs-bulk-retry" aria-disabled={acting() ? 'true' : undefined} onClick={retrySelected}>
                            {t('web.studio.jobs.retry_selected')}
                        </button>
                        <button type="button" class="button danger small" data-ui="jobs-bulk-forget" aria-disabled={acting() ? 'true' : undefined} onClick={forgetSelected}>
                            {t('web.studio.jobs.forget_selected')}
                        </button>
                    </ManageBulkBar>
                    <div class="manage-wrap card flush" aria-busy={busy() ? 'true' : undefined}>
                        <div class="table-scroll">
                            <table class="table manage-table" data-ui="jobs">
                                <thead>
                                    <tr>
                                        <th scope="col">
                                            <input
                                                type="checkbox"
                                                class="manage-check"
                                                aria-label={t('web.manage.select_all')}
                                                checked={selectable().length > 0 && selected().size === selectable().length}
                                                disabled={selectable().length === 0}
                                                onChange={toggleAll}
                                            />
                                        </th>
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
                                        const isSel = () => selected().has(job.id);
                                        const actions = (): ManageAction[] =>
                                            job.status === 'running'
                                                ? []
                                                : [
                                                      { id: 'retry', label: t('web.studio.jobs.retry'), icon: 'retry', disabled: acting(), ui: 'job-retry', onClick: () => retryOne(job) },
                                                      {
                                                          id: 'forget',
                                                          label: t('web.studio.jobs.forget'),
                                                          icon: 'delete',
                                                          danger: true,
                                                          disabled: acting(),
                                                          ui: 'job-forget',
                                                          onClick: () => {
                                                              setConfirmError(null);
                                                              setConfirming({ scope: 'one', job });
                                                          },
                                                      },
                                                  ];
                                        return (
                                            <tbody>
                                                <tr data-ui="job-row" data-status={job.status} data-kind={job.kind} data-selected={isSel() ? 'true' : undefined}>
                                                    <td>
                                                        <Show when={job.status !== 'running'}>
                                                            <input
                                                                type="checkbox"
                                                                class="manage-check"
                                                                aria-label={t('web.manage.select_row', { name: job.kind })}
                                                                checked={isSel()}
                                                                onChange={() => toggleOne(job.id)}
                                                            />
                                                        </Show>
                                                    </td>
                                                    <td class="manage-primary-cell">
                                                        <div class="manage-cell-main">
                                                            <ManageThumb name={job.kind} category="system" />
                                                            <div class="manage-copy">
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
                                                                <div class="manage-sub">
                                                                    <code>{job.id}</code>
                                                                </div>
                                                            </div>
                                                        </div>
                                                    </td>
                                                    <td class="nowrap" data-label={t('web.studio.jobs.status')}>
                                                        <span class={statusChip(job.status)}>{t(`web.studio.jobs.status.${job.status}`)}</span>
                                                    </td>
                                                    <td class="num nowrap" data-label={t('web.studio.jobs.attempts')}>
                                                        {job.attempts}/{job.max_attempts}
                                                    </td>
                                                    <td class="nowrap muted" data-label={t('web.studio.jobs.run_at')}>{when(job.run_at, locale())}</td>
                                                    <td data-label={t('web.studio.jobs.error')}>
                                                        <Show when={job.last_error} fallback={<span class="muted">{t('web.studio.jobs.no_error')}</span>}>
                                                            <span class="job-error">{job.last_error}</span>
                                                        </Show>
                                                    </td>
                                                    <td class="end manage-actions-cell">
                                                        <ManageActions actions={actions()} subject={job.kind} />
                                                    </td>
                                                </tr>
                                                <tr id={`job-${job.id}`} hidden={!isOpen()} class="audit-detail">
                                                    <td colspan={7}>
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
                title={forgetTitle(asked())}
                description={forgetSure(asked())}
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
