/**
 * Studio > Jobs > Workflows tab (`getWorkflowsOverview`, `listWorkflows`,
 * `getWorkflow`, `cancelWorkflow`, `approveWorkflow`): inspect durable
 * multi-step workflows, expand their checkpointed step timeline and payloads,
 * decide pending digest-bound approvals, and cancel active workflows.
 */
import { createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, type Schemas } from '../app/api';
import { catalog, t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { send } from '../app/send';
import { ChoiceControl } from '../ui/form-controls';
import { FormDialog, TextField } from './dialogs';
import { load, ProblemNote, Waiting, when } from './load';
import { ManageActions, ManageThumb, type ManageAction } from './manage';

type Workflow = Schemas['AdminWorkflow'];
type WorkflowDetail = Schemas['AdminWorkflowDetail'];
type WorkflowStatus = Schemas['WorkflowStatus'];
type WorkflowsOverview = Schemas['AdminWorkflowsOverview'];
type Page = { items: Workflow[]; next_cursor?: string | null };

const STATUSES: readonly WorkflowStatus[] = ['running', 'waiting', 'completed', 'failed', 'cancelled'];
const WAIT_KINDS = ['sleep', 'event', 'approval'] as const;

type Filters = { status: '' | WorkflowStatus; wait_kind: string; kind: string };
type DetailState = { loading: true } | { detail: WorkflowDetail } | { error: unknown };
type ApprovalModal = { wf: Workflow; approve: boolean };

function statusChip(status: WorkflowStatus): string {
    if (status === 'failed') return 'u-pill danger';
    if (status === 'completed') return 'u-pill ok';
    if (status === 'running') return 'u-pill accent';
    if (status === 'waiting') return 'u-pill warn';
    return 'u-pill';
}

function formatJson(raw: string | null | undefined): string {
    if (!raw) return '';
    try {
        return JSON.stringify(JSON.parse(raw), null, 2);
    } catch {
        return raw;
    }
}

export function Workflows(): JSX.Element {
    const overview = load(() => get<WorkflowsOverview>('/admin/workflows/overview'));
    const [items, setItems] = createSignal<Workflow[]>([]);
    const [next, setNext] = createSignal<string | null>(null);
    const [busy, setBusy] = createSignal(false);
    const [loaded, setLoaded] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const [filters, setFilters] = createSignal<Filters>({ status: '', wait_kind: '', kind: '' });
    const [open, setOpen] = createSignal<string | null>(null);
    const [details, setDetails] = createSignal<Record<string, DetailState>>({});
    const [cancelling, setCancelling] = createSignal<Workflow | null>(null);
    const [reviewing, setReviewing] = createSignal<ApprovalModal | null>(null);
    const [acting, setActing] = createSignal(false);
    const [dialogError, setDialogError] = createSignal<unknown>(null);

    const locale = () => catalog()?.locale ?? 'en';
    const formatNum = (n: number) => new Intl.NumberFormat(locale()).format(n);

    let listSeq = 0;
    const detailSeqs = new Map<string, number>();

    const fetchPage = async (f: Filters, more: boolean) => {
        const ask = ++listSeq;
        setBusy(true);
        setError(null);
        try {
            const p = new URLSearchParams();
            p.set('limit', '50');
            if (f.status) p.set('status', f.status);
            if (f.wait_kind) p.set('wait_kind', f.wait_kind);
            if (f.kind) p.set('kind', f.kind);
            if (more && next()) p.set('cursor', next()!);
            const page = await get<Page>(`/admin/workflows?${p}`);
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
        void get<WorkflowDetail>(`/admin/workflows/${encodeURIComponent(id)}`).then(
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

    const submitCancel = async () => {
        const target = cancelling();
        if (!target || acting()) return;
        setActing(true);
        setDialogError(null);
        try {
            await send('POST', `/admin/workflows/${encodeURIComponent(target.id)}/cancel`);
            setCancelling(null);
            notify({ title: t('web.studio.workflows.cancel_done'), kind: 'success' });
            await refreshAll();
        } catch (e) {
            setDialogError(e);
            const msg = problemText(e);
            if (msg) notify({ title: msg, kind: 'error' });
        } finally {
            setActing(false);
        }
    };

    const submitApproval = async (form: FormData) => {
        const modal = reviewing();
        if (!modal || acting() || !modal.wf.wait_step || !modal.wf.wait_digest) return;
        setActing(true);
        setDialogError(null);
        try {
            const note = String(form.get('note') ?? '').trim() || null;
            await send('POST', `/admin/workflows/${encodeURIComponent(modal.wf.id)}/approve`, {
                step: modal.wf.wait_step,
                digest: modal.wf.wait_digest,
                approved: modal.approve,
                note,
            });
            setReviewing(null);
            notify({
                title: t(modal.approve ? 'web.studio.workflows.approved_done' : 'web.studio.workflows.rejected_done'),
                kind: 'success',
            });
            await refreshAll();
        } catch (e) {
            setDialogError(e);
        } finally {
            setActing(false);
        }
    };

    const kindChoices = () => {
        const names = new Set(overview.data()?.registered_kinds ?? []);
        if (filters().kind) names.add(filters().kind);
        return [...names].sort().map((k) => ({ value: k, label: k }));
    };

    const narrowed = () => !!(filters().status || filters().wait_kind || filters().kind);

    return (
        <div class="stack" data-ui="workflows-tab">
            <Waiting loaded={overview}>
                <Show when={overview.data()}>
                    {(ov) => (
                        <section class="card" data-ui="workflows-overview">
                            <div class="toolbar">
                                <h2 class="card-title grow">{t('web.studio.workflows.summary')}</h2>
                                <button
                                    type="button"
                                    class="button small"
                                    aria-disabled={busy() || acting() ? 'true' : undefined}
                                    data-ui="workflows-refresh"
                                    onClick={() => void refreshAll()}
                                >
                                    {t('web.studio.jobs.refresh')}
                                </button>
                            </div>
                            <dl class="figures job-figures">
                                <div>
                                    <dt class="muted">{t('web.studio.workflows.status.running')}</dt>
                                    <dd>{formatNum(ov().running)}</dd>
                                </div>
                                <div>
                                    <dt class="muted">{t('web.studio.workflows.status.waiting')}</dt>
                                    <dd>{formatNum(ov().waiting)}</dd>
                                </div>
                                <div>
                                    <dt class="muted">{t('web.studio.workflows.pending_approvals')}</dt>
                                    <dd>{formatNum(ov().pending_approvals)}</dd>
                                </div>
                                <div>
                                    <dt class="muted">{t('web.studio.workflows.status.completed')}</dt>
                                    <dd>{formatNum(ov().completed)}</dd>
                                </div>
                                <div>
                                    <dt class="muted">{t('web.studio.workflows.status.failed')}</dt>
                                    <dd>{formatNum(ov().failed)}</dd>
                                </div>
                                <div>
                                    <dt class="muted">{t('web.studio.workflows.status.cancelled')}</dt>
                                    <dd>{formatNum(ov().cancelled)}</dd>
                                </div>
                            </dl>
                        </section>
                    )}
                </Show>
            </Waiting>

            <section class="card" data-ui="workflows-list">
                <div class="filters">
                    <ChoiceControl
                        id="workflows-status"
                        ui="workflows-status"
                        label={t('web.studio.jobs.status')}
                        none={t('web.studio.jobs.every_status')}
                        size="small"
                        choices={STATUSES.map((s) => ({ value: s, label: t(`web.studio.workflows.status.${s}`) }))}
                        value={filters().status}
                        onChange={(v) => changeFilters({ status: v as '' | WorkflowStatus })}
                    />
                    <ChoiceControl
                        id="workflows-wait-kind"
                        ui="workflows-wait-kind"
                        label={t('web.studio.workflows.wait_kind')}
                        none={t('web.studio.jobs.every_status')}
                        size="small"
                        choices={WAIT_KINDS.map((k) => ({ value: k, label: t(`web.studio.workflows.wait.${k}`) }))}
                        value={filters().wait_kind}
                        onChange={(v) => changeFilters({ wait_kind: v })}
                    />
                    <Show when={kindChoices().length > 0}>
                        <ChoiceControl
                            id="workflows-kind"
                            ui="workflows-kind"
                            label={t('web.studio.jobs.kind')}
                            none={t('web.studio.jobs.every_kind')}
                            size="small"
                            choices={kindChoices()}
                            value={filters().kind}
                            onChange={(v) => changeFilters({ kind: v })}
                        />
                    </Show>
                    <Show when={narrowed()}>
                        <button
                            type="button"
                            class="button small"
                            onClick={() => changeFilters({ status: '', wait_kind: '', kind: '' })}
                        >
                            {t('web.studio.jobs.reset')}
                        </button>
                    </Show>
                </div>

                <ProblemNote error={error()} ui="workflows-error" />

                <Show
                    when={!busy() || loaded()}
                    fallback={<p class="muted">{t('web.studio.workflows.loading')}</p>}
                >
                    <Show
                        when={items().length > 0}
                        fallback={<p class="muted" data-ui="workflows-empty">{t('web.studio.workflows.empty')}</p>}
                    >
                        <div class="manage-wrap">
                            <div class="table-scroll">
                                <table class="table manage-table">
                                    <thead>
                                        <tr>
                                            <th scope="col">{t('web.studio.jobs.kind')}</th>
                                            <th scope="col">{t('web.studio.jobs.status')}</th>
                                            <th scope="col">{t('web.studio.workflows.state')}</th>
                                            <th scope="col">{t('web.studio.jobs.updated')}</th>
                                            <th scope="col" class="end">
                                                <span class="visually-hidden">{t('web.studio.roles.actions')}</span>
                                            </th>
                                        </tr>
                                    </thead>
                                    <tbody>
                                        <For each={items()}>
                                            {(wf) => {
                                                const active = () => wf.status === 'running' || wf.status === 'waiting';
                                                const waitingApproval = () =>
                                                    wf.status === 'waiting' && wf.wait_kind === 'approval' && !!wf.wait_step && !!wf.wait_digest;
                                                const expanded = () => open() === wf.id;
                                                const actions = (): ManageAction[] => {
                                                    const out: ManageAction[] = [
                                                        {
                                                            id: 'details',
                                                            label: t(expanded() ? 'web.studio.jobs.hide' : 'web.studio.jobs.details'),
                                                            icon: 'view',
                                                            expanded: expanded(),
                                                            ui: 'workflow-detail-toggle',
                                                            onClick: () => toggleDetail(wf.id),
                                                        },
                                                    ];
                                                    if (waitingApproval()) {
                                                        out.push({
                                                            id: 'approve',
                                                            label: t('web.studio.workflows.approve'),
                                                            icon: 'check',
                                                            ui: 'workflow-approve',
                                                            onClick: () => {
                                                                setDialogError(null);
                                                                setReviewing({ wf, approve: true });
                                                            },
                                                        });
                                                        out.push({
                                                            id: 'reject',
                                                            label: t('web.studio.workflows.reject'),
                                                            icon: 'x',
                                                            danger: true,
                                                            ui: 'workflow-reject',
                                                            onClick: () => {
                                                                setDialogError(null);
                                                                setReviewing({ wf, approve: false });
                                                            },
                                                        });
                                                    }
                                                    if (active()) {
                                                        out.push({
                                                            id: 'cancel',
                                                            label: t('web.studio.workflows.cancel'),
                                                            icon: 'delete',
                                                            danger: true,
                                                            ui: 'workflow-cancel',
                                                            onClick: () => {
                                                                setDialogError(null);
                                                                setCancelling(wf);
                                                            },
                                                        });
                                                    }
                                                    return out;
                                                };
                                                return (
                                                    <>
                                                        <tr data-ui="workflow-row" data-workflow={wf.id}>
                                                            <th scope="row" class="manage-primary-cell">
                                                                <div class="manage-cell-main">
                                                                    <ManageThumb name={wf.kind} category="extensions" />
                                                                    <div class="manage-copy">
                                                                        <div class="manage-title">
                                                                            <code class="wrap">{wf.kind}</code>
                                                                        </div>
                                                                        <Show when={wf.unique_key}>
                                                                            <div class="manage-sub">{wf.unique_key}</div>
                                                                        </Show>
                                                                    </div>
                                                                </div>
                                                            </th>
                                                            <td data-label={t('web.studio.jobs.status')}>
                                                                <span class="chips">
                                                                    <span class={statusChip(wf.status)}>
                                                                        {t(`web.studio.workflows.status.${wf.status}`)}
                                                                    </span>
                                                                    <Show when={wf.wait_kind}>
                                                                        {(wk) => (
                                                                            <span class="u-pill">
                                                                                {t(`web.studio.workflows.wait.${wk()}`)}
                                                                            </span>
                                                                        )}
                                                                    </Show>
                                                                </span>
                                                            </td>
                                                            <td data-label={t('web.studio.workflows.state')}>
                                                                <Show when={wf.error}>
                                                                    <span class="job-error muted">{wf.error}</span>
                                                                </Show>
                                                                <Show when={!wf.error && wf.wait_step}>
                                                                    <span class="muted">
                                                                        <code>{wf.wait_step}</code>
                                                                        <Show when={wf.wait_key}> · <code>{wf.wait_key}</code></Show>
                                                                        <Show when={wf.wake_at}> · {when(wf.wake_at, locale())}</Show>
                                                                    </span>
                                                                </Show>
                                                            </td>
                                                            <td class="nowrap muted" data-label={t('web.studio.jobs.updated')}>{when(wf.updated_at, locale())}</td>
                                                            <td class="end manage-actions-cell">
                                                                <ManageActions actions={actions()} subject={wf.kind} />
                                                            </td>
                                                        </tr>
                                                        <Show when={expanded()}>
                                                            <tr class="audit-detail">
                                                                <td colspan={5}>
                                                                    <WorkflowDetailView state={details()[wf.id]} locale={locale()} />
                                                                </td>
                                                            </tr>
                                                        </Show>
                                                    </>
                                                );
                                            }}
                                        </For>
                                    </tbody>
                                </table>
                            </div>
                        </div>
                        <Show when={next()}>
                            <div class="actions start">
                                <button
                                    type="button"
                                    class="button small"
                                    aria-disabled={busy() ? 'true' : undefined}
                                    onClick={() => void fetchPage(filters(), true)}
                                >
                                    {t('web.studio.workflows.more')}
                                </button>
                            </div>
                        </Show>
                    </Show>
                </Show>
            </section>

            <FormDialog
                open={cancelling() !== null}
                title={t('web.studio.workflows.cancel_title')}
                description={t('web.studio.workflows.cancel_text', { kind: cancelling()?.kind ?? '' })}
                submit={t('web.studio.workflows.cancel')}
                busy={acting()}
                error={dialogError()}
                danger
                ui="workflow-cancel-confirm"
                onSubmit={() => void submitCancel()}
                onClose={() => !acting() && setCancelling(null)}
            >
                <span />
            </FormDialog>

            <FormDialog
                open={reviewing() !== null}
                title={t(
                    reviewing()?.approve ? 'web.studio.workflows.approve_title' : 'web.studio.workflows.reject_title',
                    { kind: reviewing()?.wf.kind ?? '' },
                )}
                description={t('web.studio.workflows.digest_note', { digest: reviewing()?.wf.wait_digest ?? '' })}
                submit={t(reviewing()?.approve ? 'web.studio.workflows.approve' : 'web.studio.workflows.reject')}
                busy={acting()}
                error={dialogError()}
                danger={!reviewing()?.approve}
                ui="workflow-approval-form"
                onSubmit={(form) => void submitApproval(form)}
                onClose={() => !acting() && setReviewing(null)}
            >
                <Show when={reviewing()}>
                    <TextField
                        name="note"
                        label={t('web.studio.workflows.note')}
                        help={t('web.studio.workflows.note_help')}
                        maxlength={1000}
                    />
                </Show>
            </FormDialog>
        </div>
    );
}

function WorkflowDetailView(props: { state: DetailState | undefined; locale: string }): JSX.Element {
    return (
        <Show when={props.state} fallback={<p class="muted">{t('web.studio.jobs.detail_loading')}</p>}>
            {(st) => {
                const current = st();
                if ('loading' in current) return <p class="muted">{t('web.studio.jobs.detail_loading')}</p>;
                if ('error' in current) return <ProblemNote error={current.error} ui="workflow-detail-error" />;
                const d = current.detail;
                return (
                    <dl class="details" data-ui="workflow-detail">
                        <div>
                            <dt>{t('web.studio.jobs.id')}</dt>
                            <dd><code>{d.id}</code></dd>
                        </div>
                        <Show when={d.wait_digest}>
                            <div>
                                <dt>{t('web.studio.workflows.digest')}</dt>
                                <dd><code class="wrap">{d.wait_digest}</code></dd>
                            </div>
                        </Show>
                        <Show when={d.wait_payload_json}>
                            <div>
                                <dt>{t('web.studio.workflows.wait_payload')}</dt>
                                <dd><pre class="job-payload"><code>{formatJson(d.wait_payload_json)}</code></pre></dd>
                            </div>
                        </Show>
                        <div>
                            <dt>{t('web.studio.workflows.input')}</dt>
                            <dd><pre class="job-payload"><code>{formatJson(d.input_json)}</code></pre></dd>
                        </div>
                        <Show when={d.output_json}>
                            <div>
                                <dt>{t('web.studio.workflows.output')}</dt>
                                <dd><pre class="job-payload"><code>{formatJson(d.output_json)}</code></pre></dd>
                            </div>
                        </Show>
                        <Show when={d.error}>
                            <div>
                                <dt>{t('web.studio.jobs.error')}</dt>
                                <dd><pre class="job-payload">{d.error}</pre></dd>
                            </div>
                        </Show>
                        <div>
                            <dt>{t('web.studio.workflows.steps')}</dt>
                            <dd>
                                <Show when={d.steps.length > 0} fallback={<span class="muted">{t('web.studio.workflows.no_steps')}</span>}>
                                    <ul class="paused-list">
                                        <For each={d.steps}>
                                            {(step) => (
                                                <li class="paused-row" data-ui="workflow-step" data-step={step.step_key}>
                                                    <code>{step.step_key}</code>
                                                    <span class={step.status === 'failed' ? 'chip warn' : 'chip'}>
                                                        {t(`web.studio.workflows.step.${step.status}`)}
                                                    </span>
                                                    <span class="muted">×{step.attempts}</span>
                                                    <Show when={step.finished_at}>
                                                        <span class="muted">{when(step.finished_at, props.locale)}</span>
                                                    </Show>
                                                    <Show when={step.error}>
                                                        <span class="muted">{step.error}</span>
                                                    </Show>
                                                </li>
                                            )}
                                        </For>
                                    </ul>
                                </Show>
                            </dd>
                        </div>
                    </dl>
                );
            }}
        </Show>
    );
}
