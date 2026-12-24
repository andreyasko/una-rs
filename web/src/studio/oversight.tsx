/**
 * Studio > Agents > Oversight tab (`getAgentsOversight`, `setAgentsEmergencyStop`,
 * `listAgentApprovals`, `decideAgentApproval`, `listAgentRules`, `createAgentRule`,
 * `deleteAgentRule`): Global Emergency Stop, live token & high-severity budget
 * telemetry, digest-bound tool approvals queue with dry-run rehearsal, and
 * compiled `enforced` vs `advisory` governance rules.
 */
import { createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, type Schemas } from '../app/api';
import { catalog, t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { send } from '../app/send';
import { me } from '../app/session';
import { ChoiceControl } from '../ui/form-controls';
import { may } from './access';
import { FormDialog, TextField } from './dialogs';
import { load, ProblemNote, Waiting, when } from './load';

type OversightData = Schemas['AgentsOversight'];
type Approval = Schemas['AgentApprovalInfo'];
type ApprovalStatus = Schemas['AgentApprovalStatus'];
type Rule = Schemas['AgentRuleInfo'];
type RuleMode = Schemas['AgentRuleMode'];
type ApprovalPage = { items: Approval[]; next_cursor?: string | null };
type RulePage = { items: Rule[]; next_cursor?: string | null };

const APPROVAL_STATUSES: readonly ApprovalStatus[] = ['pending', 'running', 'approved', 'rejected', 'cancelled'];
const ENFORCED_KINDS = ['deny_tool', 'max_severity', 'deny_pattern', 'require_approval_tool'] as const;
const SEVERITIES = ['read', 'low', 'medium', 'high', 'critical'] as const;

type DecideModal = { approval: Approval; approved: boolean };

function statusChip(status: ApprovalStatus): string {
    if (status === 'pending' || status === 'running') return 'chip accent';
    if (status === 'rejected' || status === 'cancelled') return 'chip warn';
    return 'chip';
}

function severityChip(sev: string): string {
    if (sev === 'high' || sev === 'critical') return 'chip warn';
    if (sev === 'medium') return 'chip accent';
    return 'chip';
}

function shortDigest(digest: string): string {
    return digest.length > 16 ? `${digest.slice(0, 12)}…` : digest;
}

export function AgentsOversight(): JSX.Element {
    const overview = load(() => get<OversightData>('/admin/agents/oversight'));
    const [approvals, setApprovals] = createSignal<Approval[]>([]);
    const [approvalsNext, setApprovalsNext] = createSignal<string | null>(null);
    const [approvalFilter, setApprovalFilter] = createSignal<'' | ApprovalStatus>('pending');
    const [approvalsLoaded, setApprovalsLoaded] = createSignal(false);
    const [approvalsError, setApprovalsError] = createSignal<unknown>(null);

    const [rules, setRules] = createSignal<Rule[]>([]);
    const [rulesLoaded, setRulesLoaded] = createSignal(false);
    const [rulesError, setRulesError] = createSignal<unknown>(null);

    const [stopModal, setStopModal] = createSignal<boolean | null>(null);
    const [decideModal, setDecideModal] = createSignal<DecideModal | null>(null);
    const [ruleModal, setRuleModal] = createSignal(false);
    const [ruleMode, setRuleMode] = createSignal<RuleMode>('enforced');
    const [ruleKind, setRuleKind] = createSignal<string>('deny_tool');
    const [ruleMaxSev, setRuleMaxSev] = createSignal<string>('medium');
    const [deletingRule, setDeletingRule] = createSignal<Rule | null>(null);
    const [acting, setActing] = createSignal(false);
    const [dialogError, setDialogError] = createSignal<unknown>(null);

    const locale = () => catalog()?.locale ?? 'en';
    const formatNum = (n: number) => new Intl.NumberFormat(locale()).format(n);

    const fetchApprovals = async (status: '' | ApprovalStatus, more: boolean) => {
        setApprovalsError(null);
        try {
            const p = new URLSearchParams();
            p.set('limit', '20');
            if (status) p.set('status', status);
            if (more && approvalsNext()) p.set('cursor', approvalsNext()!);
            const page = await get<ApprovalPage>(`/admin/agents/approvals?${p}`);
            setApprovals(more ? [...approvals(), ...page.items] : page.items);
            setApprovalsNext(page.next_cursor ?? null);
            setApprovalsLoaded(true);
        } catch (e) {
            setApprovalsError(e);
        }
    };

    const fetchRules = async () => {
        setRulesError(null);
        try {
            const page = await get<RulePage>('/admin/agents/rules?limit=50');
            setRules(page.items);
            setRulesLoaded(true);
        } catch (e) {
            setRulesError(e);
        }
    };

    queueMicrotask(() => {
        void fetchApprovals(approvalFilter(), false);
        void fetchRules();
    });

    const refreshAll = async () => {
        await Promise.all([overview.reload(), fetchApprovals(approvalFilter(), false), fetchRules()]);
    };

    const submitEmergencyStop = async (form: FormData) => {
        const stopped = stopModal();
        if (stopped === null || acting()) return;
        setActing(true);
        setDialogError(null);
        try {
            const reason = String(form.get('reason') ?? '').trim() || null;
            await send('POST', '/admin/agents/emergency-stop', { stopped, reason });
            setStopModal(null);
            notify({
                title: stopped
                    ? t('web.studio.oversight.stop_engaged_done')
                    : t('web.studio.oversight.stop_released_done'),
                kind: 'success',
            });
            await refreshAll();
        } catch (e) {
            setDialogError(e);
            const msg = problemText(e);
            if (msg) notify({ title: msg, kind: 'error' });
        } finally {
            setActing(false);
        }
    };

    const submitDecide = async (form: FormData) => {
        const target = decideModal();
        if (!target || acting()) return;
        setActing(true);
        setDialogError(null);
        try {
            const note = String(form.get('note') ?? '').trim() || null;
            const decided = await send<Approval>('POST', `/admin/agents/approvals/${encodeURIComponent(target.approval.id)}/decide`, {
                digest: target.approval.digest,
                approved: target.approved,
                note,
            });
            setDecideModal(null);
            const failed = target.approved && !!decided?.run_error;
            notify({
                title: failed
                    ? t('web.studio.oversight.approved_failed')
                    : target.approved
                      ? t('web.studio.oversight.approved_done')
                      : t('web.studio.oversight.rejected_done'),
                kind: failed ? 'error' : 'success',
            });
            await refreshAll();
        } catch (e) {
            setDialogError(e);
            const msg = problemText(e);
            if (msg) notify({ title: msg, kind: 'error' });
        } finally {
            setActing(false);
        }
    };

    const submitNewRule = async (form: FormData) => {
        if (acting()) return;
        const name = String(form.get('name') ?? '').trim();
        if (!name) return;
        setActing(true);
        setDialogError(null);
        try {
            const mode = ruleMode();
            let kind = 'advisory';
            let configObj: Record<string, string> = {};
            let guidance = '';
            if (mode === 'advisory') {
                guidance = String(form.get('guidance') ?? '').trim();
            } else {
                kind = ruleKind();
                const param = String(form.get('param') ?? '').trim();
                if (kind === 'deny_tool' || kind === 'require_approval_tool') configObj = { tool: param };
                else if (kind === 'deny_pattern') configObj = { substring: param };
                else if (kind === 'max_severity') configObj = { max: ruleMaxSev() };
            }
            await send('POST', '/admin/agents/rules', {
                name,
                mode,
                kind,
                config_json: JSON.stringify(configObj),
                guidance,
                enabled: true,
            });
            setRuleModal(false);
            notify({ title: t('web.studio.oversight.rule_created'), kind: 'success' });
            await refreshAll();
        } catch (e) {
            setDialogError(e);
            const msg = problemText(e);
            if (msg) notify({ title: msg, kind: 'error' });
        } finally {
            setActing(false);
        }
    };

    const submitDeleteRule = async () => {
        const target = deletingRule();
        if (!target || acting()) return;
        setActing(true);
        setDialogError(null);
        try {
            await send('DELETE', `/admin/agents/rules/${encodeURIComponent(target.id)}`);
            setDeletingRule(null);
            notify({ title: t('web.studio.oversight.rule_deleted'), kind: 'success' });
            await refreshAll();
        } catch (e) {
            setDialogError(e);
        } finally {
            setActing(false);
        }
    };

    return (
        <div class="stack" data-ui="agents-oversight">
            <Waiting loaded={overview}>
                <Show when={overview.data()}>
                    {(o) => (
                        <section class="stack" data-ui="oversight-summary">
                            <Show when={o().emergency_stop}>
                                <div class="notice warn row-between" role="alert" data-ui="emergency-stop-banner">
                                    <div>
                                        <strong>{t('web.studio.oversight.stopped_banner_title')}</strong>
                                        <p>{t('web.studio.oversight.stopped_banner_text')}</p>
                                    </div>
                                    <Show when={may(me(), 'setAgentsEmergencyStop')}>
                                        <button
                                            type="button"
                                            class="button primary small"
                                            data-ui="emergency-resume"
                                            onClick={() => {
                                                setDialogError(null);
                                                setStopModal(false);
                                            }}
                                        >
                                            {t('web.studio.oversight.resume_agents')}
                                        </button>
                                    </Show>
                                </div>
                            </Show>

                            <div class="row-between">
                                <div>
                                    <h2 class="card-title">{t('web.studio.oversight.title')}</h2>
                                    <p class="muted">{t('web.studio.oversight.about')}</p>
                                </div>
                                <div class="actions">
                                    <Show when={!o().emergency_stop && may(me(), 'setAgentsEmergencyStop')}>
                                        <button
                                            type="button"
                                            class="button danger small"
                                            data-ui="emergency-stop"
                                            onClick={() => {
                                                setDialogError(null);
                                                setStopModal(true);
                                            }}
                                        >
                                            {t('web.studio.oversight.emergency_stop')}
                                        </button>
                                    </Show>
                                    <button
                                        type="button"
                                        class="button small"
                                        data-ui="oversight-refresh"
                                        onClick={() => void refreshAll()}
                                    >
                                        {t('web.studio.revisions.refresh')}
                                    </button>
                                </div>
                            </div>

                            <div class="chips" role="list">
                                <span class="chip accent" role="listitem" data-ui="oversight-tokens">
                                    {t('web.studio.oversight.tokens_today', {
                                        used: formatNum(o().used_tokens_today),
                                        budget: formatNum(o().daily_token_budget),
                                    })}
                                </span>
                                <span class="chip" role="listitem">
                                    {t('web.studio.oversight.high_severity_today', {
                                        used: formatNum(o().high_severity_today),
                                        limit: formatNum(o().daily_high_severity_limit),
                                    })}
                                </span>
                                <span class={o().pending_approvals > 0 ? 'chip warn' : 'chip'} role="listitem" data-ui="oversight-pending">
                                    {t('web.studio.oversight.pending_approvals', {
                                        count: formatNum(o().pending_approvals),
                                    })}
                                </span>
                                <span class="chip" role="listitem">
                                    {t('web.studio.oversight.active_agents', {
                                        count: formatNum(o().active_agents),
                                    })}
                                </span>
                                <span class="chip" role="listitem">
                                    {t('web.studio.oversight.rules_counts', {
                                        enforced: formatNum(o().enforced_rules),
                                        advisory: formatNum(o().advisory_rules),
                                    })}
                                </span>
                            </div>
                        </section>
                    )}
                </Show>
            </Waiting>

            <section class="stack" data-ui="oversight-approvals">
                <div class="row-between">
                    <h3>{t('web.studio.oversight.approvals_heading')}</h3>
                    <ChoiceControl
                        id="oversight-approval-status"
                        ui="oversight-approval-filter"
                        label={t('web.studio.revisions.filter_status')}
                        choices={[
                            { value: '', label: t('web.studio.revisions.all_statuses') },
                            ...APPROVAL_STATUSES.map((s) => ({
                                value: s,
                                label: t(`web.studio.oversight.approval_status.${s}`),
                            })),
                        ]}
                        value={approvalFilter()}
                        onChange={(v) => {
                            const next = (v || '') as '' | ApprovalStatus;
                            setApprovalFilter(next);
                            void fetchApprovals(next, false);
                        }}
                    />
                </div>
                <ProblemNote error={approvalsError()} ui="oversight-approvals-error" />
                <Show
                    when={!approvalsLoaded() || approvals().length > 0}
                    fallback={
                        <p class="muted" data-ui="oversight-approvals-empty">
                            {t('web.studio.oversight.approvals_empty')}
                        </p>
                    }
                >
                    <ul class="audit-list">
                        <For each={approvals()}>
                            {(ap) => (
                                <li class="audit-item" data-ui="agent-approval-row" data-status={ap.status}>
                                    <div class="row-between">
                                        <div class="stack">
                                            <div class="chips">
                                                <span class={statusChip(ap.status)}>
                                                    {t(`web.studio.oversight.approval_status.${ap.status}`)}
                                                </span>
                                                <span class={severityChip(ap.severity)}>
                                                    {t(`web.studio.oversight.severity.${ap.severity}`)}
                                                </span>
                                                <span class="chip">
                                                    <code>{ap.tool_name}</code>
                                                </span>
                                            </div>
                                            <strong>{ap.agent_name}</strong>
                                            <Show when={ap.rehearsal_summary}>
                                                <span class="muted">{ap.rehearsal_summary}</span>
                                            </Show>
                                            <Show when={ap.status === 'approved' && ap.run_error}>
                                                <span data-ui="agent-approval-error">{ap.run_error}</span>
                                            </Show>
                                            <span class="muted">
                                                {when(ap.created_at, locale())} ·{' '}
                                                <code class="rev-digest" title={ap.digest}>
                                                    {shortDigest(ap.digest)}
                                                </code>
                                            </span>
                                            <pre class="job-payload">{ap.input_json}</pre>
                                        </div>
                                        <Show when={ap.status === 'pending' && may(me(), 'decideAgentApproval')}>
                                            <div class="actions">
                                                <button
                                                    type="button"
                                                    class="button primary small"
                                                    data-ui="approval-approve"
                                                    onClick={() => {
                                                        setDialogError(null);
                                                        setDecideModal({ approval: ap, approved: true });
                                                    }}
                                                >
                                                    {t('web.studio.oversight.approve')}
                                                </button>
                                                <button
                                                    type="button"
                                                    class="button danger small"
                                                    data-ui="approval-reject"
                                                    onClick={() => {
                                                        setDialogError(null);
                                                        setDecideModal({ approval: ap, approved: false });
                                                    }}
                                                >
                                                    {t('web.studio.oversight.reject')}
                                                </button>
                                            </div>
                                        </Show>
                                    </div>
                                </li>
                            )}
                        </For>
                    </ul>
                </Show>
            </section>

            <section class="stack" data-ui="oversight-rules">
                <div class="row-between">
                    <div>
                        <h3>{t('web.studio.oversight.rules_heading')}</h3>
                        <p class="muted">{t('web.studio.oversight.rules_about')}</p>
                    </div>
                    <Show when={may(me(), 'createAgentRule')}>
                        <button
                            type="button"
                            class="button primary small"
                            data-ui="rule-new"
                            onClick={() => {
                                setDialogError(null);
                                setRuleMode('enforced');
                                setRuleKind('deny_tool');
                                setRuleMaxSev('medium');
                                setRuleModal(true);
                            }}
                        >
                            {t('web.studio.oversight.new_rule')}
                        </button>
                    </Show>
                </div>
                <ProblemNote error={rulesError()} ui="oversight-rules-error" />
                <Show
                    when={!rulesLoaded() || rules().length > 0}
                    fallback={
                        <p class="muted" data-ui="oversight-rules-empty">
                            {t('web.studio.oversight.rules_empty')}
                        </p>
                    }
                >
                    <ul class="audit-list">
                        <For each={rules()}>
                            {(r) => (
                                <li class="audit-item" data-ui="agent-rule-row" data-mode={r.mode}>
                                    <div class="row-between">
                                        <div class="stack">
                                            <div class="chips">
                                                <span class={r.mode === 'enforced' ? 'chip accent' : 'chip'}>
                                                    {t(`web.studio.oversight.rule_mode.${r.mode}`)}
                                                </span>
                                                <span class="chip">
                                                    <code>{r.kind}</code>
                                                </span>
                                            </div>
                                            <strong>{r.name}</strong>
                                            <Show when={r.mode === 'enforced'}>
                                                <code class="muted">{r.config_json}</code>
                                            </Show>
                                            <Show when={r.mode === 'advisory' && r.guidance}>
                                                <span class="muted">{r.guidance}</span>
                                            </Show>
                                        </div>
                                        <Show when={may(me(), 'deleteAgentRule')}>
                                            <button
                                                type="button"
                                                class="button danger small"
                                                data-ui="rule-delete"
                                                onClick={() => {
                                                    setDialogError(null);
                                                    setDeletingRule(r);
                                                }}
                                            >
                                                {t('web.studio.roles.delete')}
                                            </button>
                                        </Show>
                                    </div>
                                </li>
                            )}
                        </For>
                    </ul>
                </Show>
            </section>

            <FormDialog
                open={stopModal() !== null}
                title={
                    stopModal()
                        ? t('web.studio.oversight.stop_confirm_title')
                        : t('web.studio.oversight.resume_confirm_title')
                }
                submit={
                    stopModal()
                        ? t('web.studio.oversight.emergency_stop')
                        : t('web.studio.oversight.resume_agents')
                }
                danger={stopModal() === true}
                busy={acting()}
                error={dialogError()}
                ui="emergency-stop-dialog"
                onClose={() => !acting() && setStopModal(null)}
                onSubmit={submitEmergencyStop}
            >
                <p>
                    {stopModal()
                        ? t('web.studio.oversight.stop_confirm_text')
                        : t('web.studio.oversight.resume_confirm_text')}
                </p>
                <TextField
                    name="reason"
                    label={t('web.studio.oversight.reason_label')}
                    maxlength={500}
                />
            </FormDialog>

            <FormDialog
                open={decideModal() !== null}
                title={
                    decideModal()?.approved
                        ? t('web.studio.oversight.approve_title')
                        : t('web.studio.oversight.reject_title')
                }
                submit={
                    decideModal()?.approved
                        ? t('web.studio.oversight.approve')
                        : t('web.studio.oversight.reject')
                }
                danger={decideModal()?.approved === false}
                busy={acting()}
                error={dialogError()}
                ui="approval-decide-dialog"
                onClose={() => !acting() && setDecideModal(null)}
                onSubmit={submitDecide}
            >
                <Show when={decideModal()}>
                    {(m) => (
                        <>
                            <p class="muted">
                                <code>{m().approval.tool_name}</code> · {m().approval.rehearsal_summary}
                            </p>
                            <Show when={m().approved}>
                                <p data-ui="approval-as-you">{t('web.studio.oversight.approve_about')}</p>
                            </Show>
                            <p class="muted">
                                {t('web.studio.revisions.digest')}:{' '}
                                <code class="rev-digest">{m().approval.digest}</code>
                            </p>
                            <TextField
                                name="note"
                                label={t('web.studio.oversight.note_label')}
                                maxlength={500}
                            />
                        </>
                    )}
                </Show>
            </FormDialog>

            <FormDialog
                open={ruleModal()}
                title={t('web.studio.oversight.new_rule_title')}
                submit={t('web.studio.roles.create')}
                busy={acting()}
                error={dialogError()}
                ui="rule-create-dialog"
                onClose={() => !acting() && setRuleModal(false)}
                onSubmit={submitNewRule}
            >
                <TextField
                    name="name"
                    label={t('web.studio.agents.name')}
                    required
                    maxlength={120}
                />
                <ChoiceControl
                    id="rule-mode"
                    ui="rule-mode"
                    label={t('web.studio.oversight.rule_mode_label')}
                    required
                    choices={[
                        { value: 'enforced', label: t('web.studio.oversight.rule_mode.enforced') },
                        { value: 'advisory', label: t('web.studio.oversight.rule_mode.advisory') },
                    ]}
                    value={ruleMode()}
                    onChange={(v) => setRuleMode(v === 'advisory' ? 'advisory' : 'enforced')}
                />
                <Show
                    when={ruleMode() === 'enforced'}
                    fallback={
                        <TextField
                            name="guidance"
                            label={t('web.studio.oversight.guidance_label')}
                            help={t('web.studio.oversight.guidance_help')}
                            required
                            maxlength={1000}
                        />
                    }
                >
                    <ChoiceControl
                        id="rule-kind"
                        ui="rule-kind"
                        label={t('web.studio.oversight.rule_kind_label')}
                        required
                        choices={ENFORCED_KINDS.map((k) => ({
                            value: k,
                            label: t(`web.studio.oversight.rule_kind.${k}`),
                        }))}
                        value={ruleKind()}
                        onChange={setRuleKind}
                    />
                    <Show
                        when={ruleKind() === 'max_severity'}
                        fallback={
                            <TextField
                                name="param"
                                label={
                                    ruleKind() === 'deny_pattern'
                                        ? t('web.studio.oversight.param_pattern')
                                        : t('web.studio.oversight.param_tool')
                                }
                                required
                                maxlength={120}
                            />
                        }
                    >
                        <ChoiceControl
                            id="rule-max-sev"
                            ui="rule-max-sev"
                            label={t('web.studio.oversight.param_max_severity')}
                            required
                            choices={SEVERITIES.map((s) => ({
                                value: s,
                                label: t(`web.studio.oversight.severity.${s}`),
                            }))}
                            value={ruleMaxSev()}
                            onChange={setRuleMaxSev}
                        />
                    </Show>
                </Show>
            </FormDialog>

            <FormDialog
                open={deletingRule() !== null}
                title={t('web.studio.oversight.delete_rule_title')}
                submit={t('web.studio.roles.delete')}
                danger
                busy={acting()}
                error={dialogError()}
                ui="rule-delete-dialog"
                onClose={() => !acting() && setDeletingRule(null)}
                onSubmit={() => void submitDeleteRule()}
            >
                <p>{t('web.studio.oversight.delete_rule_text', { name: deletingRule()?.name ?? '' })}</p>
            </FormDialog>
        </div>
    );
}
