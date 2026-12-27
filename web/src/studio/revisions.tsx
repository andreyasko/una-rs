/**
 * Studio > Settings > Revisions tab (`getConfigRevisionsOverview`,
 * `listConfigRevisions`, `getConfigRevision`, `createConfigRevision`,
 * `publishConfigRevision`, `rollbackConfigRevision`, `discardConfigRevision`):
 * stage typed configuration drafts, inspect field-level before/after diffs and
 * live rehearsal state, publish atomically by SHA-256 digest (broadcasting
 * `config.changed`), discard stale drafts, and roll back published revisions
 * with one click.
 */
import { createEffect, createSignal, For, onCleanup, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, type Schemas, type SettingsGroupInfo } from '../app/api';
import { catalog, t } from '../app/i18n';
import { reloadNavigation } from '../app/navigation';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { onFrame, publishes } from '../app/realtime';
import { send } from '../app/send';
import { me } from '../app/session';
import { loadBranding } from '../app/site';
import { ChoiceControl } from '../ui/form-controls';
import { may } from './access';
import { FormDialog, TextField } from './dialogs';
import { load, ProblemNote, Waiting, when } from './load';
import { Busy } from '../ui/wait';

type RevisionSummary = Schemas['ConfigRevisionSummary'];
type RevisionDetail = Schemas['ConfigRevisionDetail'];
type RevisionStatus = Schemas['ConfigRevisionStatus'];
type RevisionsOverview = Schemas['ConfigRevisionsOverview'];
type ModuleState = Schemas['ModuleState'];
type Page = { items: RevisionSummary[]; next_cursor?: string | null };

const STATUSES: readonly RevisionStatus[] = ['draft', 'published', 'discarded'];

const FEATURE_SWITCH_KEYS = [
    'comments_enabled',
    'reactions_enabled',
    'uploads_enabled',
    'reports_enabled',
] as const;

type DetailState = { loading: true } | { detail: RevisionDetail } | { error: unknown };
type ConfirmAction =
    | { kind: 'publish'; rev: RevisionSummary }
    | { kind: 'discard'; rev: RevisionSummary }
    | { kind: 'rollback'; rev: RevisionSummary };

function statusChip(status: RevisionStatus): string {
    if (status === 'draft') return 'chip accent';
    if (status === 'discarded') return 'chip warn';
    return 'chip';
}

function shortDigest(digest: string): string {
    return digest.length > 16 ? `${digest.slice(0, 12)}…` : digest;
}

export function Revisions(props: {
    refreshToken?: number;
    onApplied?: () => void;
}): JSX.Element {
    const overview = load(() => get<RevisionsOverview>('/admin/revisions/overview'));
    const [items, setItems] = createSignal<RevisionSummary[]>([]);
    const [next, setNext] = createSignal<string | null>(null);
    const [busy, setBusy] = createSignal(false);
    const [loaded, setLoaded] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const [statusFilter, setStatusFilter] = createSignal<'' | RevisionStatus>('');
    const [open, setOpen] = createSignal<string | null>(null);
    const [details, setDetails] = createSignal<Record<string, DetailState>>({});
    const [confirming, setConfirming] = createSignal<ConfirmAction | null>(null);
    const [acting, setActing] = createSignal(false);
    const [dialogError, setDialogError] = createSignal<unknown>(null);
    const [creating, setCreating] = createSignal(false);
    const [draftKind, setDraftKind] = createSignal<'feature_switch' | 'module'>('feature_switch');
    const [draftSwitch, setDraftSwitch] = createSignal<string>(FEATURE_SWITCH_KEYS[0]);
    const [draftModule, setDraftModule] = createSignal('');
    const [draftEnabled, setDraftEnabled] = createSignal<'true' | 'false'>('true');
    const [optionalModules, setOptionalModules] = createSignal<ModuleState[]>([]);

    const locale = () => catalog()?.locale ?? 'en';
    const formatNum = (n: number) => new Intl.NumberFormat(locale()).format(n);
    const canCreate = () => may(me(), 'createConfigRevision');
    const canPublish = () => may(me(), 'publishConfigRevision');
    const canDiscard = () => may(me(), 'discardConfigRevision');
    const canRollback = () => may(me(), 'rollbackConfigRevision');
    const canToggleModules = () => may(me(), 'setModule');

    let listSeq = 0;
    const detailSeqs = new Map<string, number>();

    const fetchPage = async (status: '' | RevisionStatus, more: boolean) => {
        const ask = ++listSeq;
        setBusy(true);
        setError(null);
        try {
            const p = new URLSearchParams();
            p.set('limit', '50');
            if (status) p.set('status', status);
            if (more && next()) p.set('cursor', next()!);
            const page = await get<Page>(`/admin/revisions?${p}`);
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

    queueMicrotask(() => void fetchPage(statusFilter(), false));

    const refreshAll = async () => {
        // What is on its way was asked before what changed.
        for (const [id, seq] of detailSeqs) detailSeqs.set(id, seq + 1);
        setDetails({});
        setOpen(null);
        await Promise.all([overview.reload(), fetchPage(statusFilter(), false)]);
    };

    createEffect(
        () => props.refreshToken,
        (token, prev) => {
            if (prev !== undefined && token !== prev) void refreshAll();
        },
    );

    const stopRealtime = onFrame((frame) => {
        if (frame.type !== 'config.changed') return;
        if (publishes(frame)) void refreshAll();
        else {
            // Settings saved on their own change no revision, only what one would change: the list stays as it was
            // read, and so does the one that is open, with its differences read again.
            const id = open();
            const detail = id === null ? undefined : details()[id];
            setDetails(id !== null && detail ? { [id]: detail } : {});
            if (id !== null) readDetail(id);
            void overview.reload();
        }
        props.onApplied?.();
    });
    onCleanup(stopRealtime);

    const readDetail = (id: string) => {
        const seq = (detailSeqs.get(id) ?? 0) + 1;
        detailSeqs.set(id, seq);
        void get<RevisionDetail>(`/admin/revisions/${encodeURIComponent(id)}`).then(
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

    const toggleDetail = (id: string) => {
        if (open() === id) {
            setOpen(null);
            return;
        }
        setOpen(id);
        const existing = details()[id];
        if (existing && ('detail' in existing || 'loading' in existing)) return;
        setDetails((prev) => ({ ...prev, [id]: { loading: true } }));
        readDetail(id);
    };

    const openNewDraft = async () => {
        setDialogError(null);
        setDraftKind('feature_switch');
        setDraftSwitch(FEATURE_SWITCH_KEYS[0]);
        setDraftEnabled('true');
        setCreating(true);
        if (canToggleModules() && optionalModules().length === 0) {
            try {
                const list = await get<ModuleState[]>('/admin/modules');
                const opt = list.filter((m) => !m.core);
                setOptionalModules(opt);
                if (opt[0]) setDraftModule(opt[0].name);
            } catch {
                // Non-fatal: feature switch drafting still works.
            }
        }
    };

    const submitNewDraft = async (form: FormData) => {
        if (acting()) return;
        const title = String(form.get('title') ?? '').trim();
        const summary = String(form.get('summary') ?? '').trim();
        if (!title) return;
        setActing(true);
        setDialogError(null);
        try {
            const enabled = draftEnabled() === 'true';
            let operations: Schemas['ConfigOperation'][];
            if (draftKind() === 'module' && draftModule()) {
                operations = [{ kind: 'set_module', name: draftModule(), enabled }];
            } else {
                const all = await get<SettingsGroupInfo[]>('/admin/settings');
                const current = (all.find((g) => g.key === 'feature_switches')?.value ?? {}) as Record<string, unknown>;
                const updated = { ...current, [draftSwitch()]: enabled };
                operations = [{ kind: 'set_setting', group: 'feature_switches', value_json: JSON.stringify(updated) }];
            }
            const created = await send<RevisionDetail>('POST', '/admin/revisions', {
                title,
                summary,
                operations,
            });
            setCreating(false);
            notify({ title: t('web.studio.revisions.created'), kind: 'success' });
            await refreshAll();
            setDetails((prev) => ({ ...prev, [created.id]: { detail: created } }));
            setOpen(created.id);
        } catch (e) {
            setDialogError(e);
            const msg = problemText(e);
            if (msg) notify({ title: msg, kind: 'error' });
        } finally {
            setActing(false);
        }
    };

    const submitConfirm = async () => {
        const target = confirming();
        if (!target || acting()) return;
        setActing(true);
        setDialogError(null);
        try {
            if (target.kind === 'publish') {
                const published = await send<RevisionDetail>(
                    'POST',
                    `/admin/revisions/${encodeURIComponent(target.rev.id)}/publish`,
                    { digest: target.rev.digest, expected_revision: target.rev.base_revision },
                );
                setConfirming(null);
                notify({
                    title: t('web.studio.revisions.publish_done', { revision: published.revision ?? 0 }),
                    kind: 'success',
                });
                void loadBranding().catch(() => {});
                void reloadNavigation();
                props.onApplied?.();
                await refreshAll();
            } else if (target.kind === 'discard') {
                await send('POST', `/admin/revisions/${encodeURIComponent(target.rev.id)}/discard`, {});
                setConfirming(null);
                notify({ title: t('web.studio.revisions.discard_done'), kind: 'success' });
                await refreshAll();
            } else {
                const rolled = await send<RevisionDetail>(
                    'POST',
                    `/admin/revisions/${encodeURIComponent(target.rev.id)}/rollback`,
                    {},
                );
                setConfirming(null);
                notify({
                    title: t('web.studio.revisions.rollback_done', {
                        from: target.rev.revision ?? 0,
                        revision: rolled.revision ?? 0,
                    }),
                    kind: 'success',
                });
                void loadBranding().catch(() => {});
                void reloadNavigation();
                props.onApplied?.();
                await refreshAll();
            }
        } catch (e) {
            setDialogError(e);
            const msg = problemText(e);
            if (msg) notify({ title: msg, kind: 'error' });
        } finally {
            setActing(false);
        }
    };

    const statusLabel = (s: RevisionStatus) => t(`web.studio.revisions.status.${s}`);

    return (
        <div class="stack" data-ui="revisions">
            <Waiting loaded={overview}>
                <Show when={overview.data()}>
                    {(o) => (
                        <section class="card stack" data-ui="revisions-overview">
                            <div class="row-between">
                                <div>
                                    <h2 class="card-title">{t('web.studio.revisions.title')}</h2>
                                    <p class="muted">{t('web.studio.revisions.about')}</p>
                                </div>
                                <div class="actions">
                                    <Show when={canCreate()}>
                                        <button
                                            type="button"
                                            class="button primary small"
                                            data-ui="revision-new"
                                            onClick={() => void openNewDraft()}
                                        >
                                            {t('web.studio.revisions.new_draft')}
                                        </button>
                                    </Show>
                                    <button
                                        type="button"
                                        class="button small"
                                        data-ui="revisions-refresh"
                                        onClick={() => void refreshAll()}
                                    >
                                        {t('web.studio.revisions.refresh')}
                                    </button>
                                </div>
                            </div>
                            <div class="chips" role="list">
                                <span class="chip accent" role="listitem" data-ui="revisions-current">
                                    {t('web.studio.revisions.current', { revision: o().current_revision })}
                                </span>
                                <span class="chip" role="listitem">
                                    {t('web.studio.revisions.drafts', { count: formatNum(o().drafts) })}
                                </span>
                                <span class="chip" role="listitem">
                                    {t('web.studio.revisions.published', { count: formatNum(o().published) })}
                                </span>
                                <span class="chip" role="listitem">
                                    {t('web.studio.revisions.discarded', { count: formatNum(o().discarded) })}
                                </span>
                            </div>
                        </section>
                    )}
                </Show>
            </Waiting>

            <section class="card stack" data-ui="revisions-list">
                <div class="jobs-filters">
                    <ChoiceControl
                        id="rev-status"
                        ui="revisions-status"
                        label={t('web.studio.revisions.filter_status')}
                        size="small"
                        choices={[
                            { value: '', label: t('web.studio.revisions.all_statuses') },
                            ...STATUSES.map((s) => ({ value: s, label: statusLabel(s) })),
                        ]}
                        value={statusFilter()}
                        onChange={(v) => {
                            const nextStatus = (v || '') as '' | RevisionStatus;
                            setStatusFilter(nextStatus);
                            setOpen(null);
                            void fetchPage(nextStatus, false);
                        }}
                    />
                </div>

                <ProblemNote error={error()} ui="revisions-error" />

                <Show
                    when={!loaded() || items().length > 0}
                    fallback={
                        <p class="muted" data-ui="revisions-empty">
                            {statusFilter()
                                ? t('web.studio.revisions.empty_filtered')
                                : t('web.studio.revisions.empty')}
                        </p>
                    }
                >
                    <ul class="audit-list">
                        <For each={items()}>
                            {(rev) => {
                                const isOpen = () => open() === rev.id;
                                const state = () => details()[rev.id];
                                return (
                                    <li class="audit-item" data-ui="revision-row" data-status={rev.status}>
                                        <div class="row-between">
                                            <div class="stack">
                                                <div class="chips">
                                                    <span class={statusChip(rev.status)}>
                                                        {rev.revision !== null
                                                            ? `r${rev.revision} · ${statusLabel(rev.status)}`
                                                            : statusLabel(rev.status)}
                                                    </span>
                                                    <span class="chip">
                                                        {t('web.studio.revisions.ops_count', {
                                                            count: rev.operation_count,
                                                        })}
                                                    </span>
                                                    <span class="chip">
                                                        {t('web.studio.revisions.base_rev', {
                                                            revision: rev.base_revision,
                                                        })}
                                                    </span>
                                                    <Show when={rev.rolled_back_from !== null}>
                                                        <span class="chip">
                                                            {t('web.studio.revisions.rolled_back_from', {
                                                                revision: rev.rolled_back_from!,
                                                            })}
                                                        </span>
                                                    </Show>
                                                </div>
                                                <strong>{rev.title}</strong>
                                                <Show when={rev.summary}>
                                                    <span class="muted">{rev.summary}</span>
                                                </Show>
                                                <span class="muted">
                                                    {when(rev.published_at ?? rev.created_at, locale())} ·{' '}
                                                    <code class="rev-digest" title={rev.digest}>
                                                        {shortDigest(rev.digest)}
                                                    </code>
                                                </span>
                                            </div>
                                            <div class="actions">
                                                <button
                                                    type="button"
                                                    class="button small"
                                                    data-ui="revision-inspect"
                                                    onClick={() => toggleDetail(rev.id)}
                                                >
                                                    {isOpen()
                                                        ? t('web.studio.revisions.hide')
                                                        : t('web.studio.revisions.inspect')}
                                                </button>
                                                <Show when={rev.status === 'draft' && canPublish()}>
                                                    <button
                                                        type="button"
                                                        class="button primary small"
                                                        data-ui="revision-publish"
                                                        onClick={() => {
                                                            setDialogError(null);
                                                            setConfirming({ kind: 'publish', rev });
                                                        }}
                                                    >
                                                        {t('web.studio.revisions.publish')}
                                                    </button>
                                                </Show>
                                                <Show when={rev.status === 'draft' && canDiscard()}>
                                                    <button
                                                        type="button"
                                                        class="button danger small"
                                                        data-ui="revision-discard"
                                                        onClick={() => {
                                                            setDialogError(null);
                                                            setConfirming({ kind: 'discard', rev });
                                                        }}
                                                    >
                                                        {t('web.studio.revisions.discard')}
                                                    </button>
                                                </Show>
                                                <Show when={rev.status === 'published' && canRollback()}>
                                                    <button
                                                        type="button"
                                                        class="button small"
                                                        data-ui="revision-rollback"
                                                        onClick={() => {
                                                            setDialogError(null);
                                                            setConfirming({ kind: 'rollback', rev });
                                                        }}
                                                    >
                                                        {t('web.studio.revisions.rollback')}
                                                    </button>
                                                </Show>
                                            </div>
                                        </div>

                                        <Show when={isOpen()}>
                                            <div class="job-detail stack" data-ui="revision-detail">
                                                <Show when={state() && 'loading' in state()!}>
                                                    <p class="muted" aria-busy="true">
                                                        <Busy>{t('web.pending')}</Busy>
                                                    </p>
                                                </Show>
                                                <Show when={state() && 'error' in state()!}>
                                                    <ProblemNote
                                                        error={(state() as { error: unknown }).error}
                                                        ui="revision-detail-error"
                                                    />
                                                </Show>
                                                <Show
                                                    when={(() => {
                                                        const s = state();
                                                        return s && 'detail' in s ? s.detail : undefined;
                                                    })()}
                                                >
                                                    {(d) => {
                                                        // Read where it is drawn: it may be read again while it is open.
                                                        const detail = d;
                                                        return (
                                                            <div class="stack">
                                                                <div class="chips">
                                                                    <Show when={detail().status === 'draft'}>
                                                                        <span
                                                                            class={
                                                                                detail().rehearsal.valid
                                                                                    ? 'chip accent'
                                                                                    : 'chip warn'
                                                                            }
                                                                            data-ui="revision-rehearsal"
                                                                        >
                                                                            {detail().rehearsal.stale
                                                                                ? t('web.studio.revisions.rehearsal_stale', {
                                                                                      revision:
                                                                                          detail().rehearsal
                                                                                              .current_revision,
                                                                                  })
                                                                                : t('web.studio.revisions.rehearsal_ok')}
                                                                        </span>
                                                                    </Show>
                                                                    <span class="muted">
                                                                        {t('web.studio.revisions.digest')}:{' '}
                                                                        <code class="rev-digest">{detail().digest}</code>
                                                                    </span>
                                                                </div>
                                                                <Show when={detail().rehearsal.issues.length > 0}>
                                                                    <div class="notice warn" role="note">
                                                                        <strong>
                                                                            {t('web.studio.revisions.rehearsal_issues')}
                                                                        </strong>
                                                                        <ul>
                                                                            <For each={detail().rehearsal.issues}>
                                                                                {(issue) => <li>{issue}</li>}
                                                                            </For>
                                                                        </ul>
                                                                    </div>
                                                                </Show>
                                                                <h3>{t('web.studio.revisions.diff_heading')}</h3>
                                                                <Show
                                                                    when={detail().diff.length > 0}
                                                                    fallback={
                                                                        <p class="muted">
                                                                            {t('web.studio.revisions.diff_empty')}
                                                                        </p>
                                                                    }
                                                                >
                                                                    <table class="rev-diff-table" data-ui="revision-diff">
                                                                        <thead>
                                                                            <tr>
                                                                                <th>{t('web.studio.revisions.diff_target')}</th>
                                                                                <th>{t('web.studio.revisions.diff_before')}</th>
                                                                                <th>{t('web.studio.revisions.diff_after')}</th>
                                                                            </tr>
                                                                        </thead>
                                                                        <tbody>
                                                                            <For each={detail().diff}>
                                                                                {(d) => (
                                                                                    <tr>
                                                                                        <td>
                                                                                            <code>
                                                                                                {d.target}
                                                                                                {d.field ? `.${d.field}` : ''}
                                                                                            </code>
                                                                                        </td>
                                                                                        <td class="rev-before">
                                                                                            <code>{d.before_json}</code>
                                                                                        </td>
                                                                                        <td class="rev-after">
                                                                                            <code>{d.after_json}</code>
                                                                                        </td>
                                                                                    </tr>
                                                                                )}
                                                                            </For>
                                                                        </tbody>
                                                                    </table>
                                                                </Show>
                                                            </div>
                                                        );
                                                    }}
                                                </Show>
                                            </div>
                                        </Show>
                                    </li>
                                );
                            }}
                        </For>
                    </ul>
                </Show>

                <Show when={next()}>
                    <div class="actions start">
                        <button
                            type="button"
                            class="button"
                            aria-disabled={busy() ? 'true' : undefined}
                            data-ui="revisions-more"
                            onClick={() => !busy() && void fetchPage(statusFilter(), true)}
                        >
                            {t('web.studio.revisions.load_more')}
                        </button>
                    </div>
                </Show>
            </section>

            <FormDialog
                open={creating()}
                title={t('web.studio.revisions.new_title')}
                submit={t('web.studio.revisions.create_submit')}
                busy={acting()}
                error={dialogError()}
                ui="revision-create-dialog"
                onClose={() => !acting() && setCreating(false)}
                onSubmit={submitNewDraft}
            >
                <p class="muted">{t('web.studio.revisions.new_about')}</p>
                <TextField
                    name="title"
                    label={t('web.studio.revisions.field_title')}
                    help={t('web.studio.revisions.field_title_placeholder')}
                    required
                    maxlength={120}
                />
                <TextField
                    name="summary"
                    label={t('web.studio.revisions.field_summary')}
                    help={t('web.studio.revisions.field_summary_placeholder')}
                    maxlength={500}
                />
                <Show when={canToggleModules() && optionalModules().length > 0}>
                    <ChoiceControl
                        id="rev-draft-kind"
                        ui="revision-draft-kind"
                        label={t('web.studio.revisions.field_kind')}
                        required
                        choices={[
                            { value: 'feature_switch', label: t('web.studio.revisions.kind.feature_switch') },
                            { value: 'module', label: t('web.studio.revisions.kind.module') },
                        ]}
                        value={draftKind()}
                        onChange={(v) => setDraftKind(v === 'module' ? 'module' : 'feature_switch')}
                    />
                </Show>
                <Show
                    when={draftKind() === 'module' && optionalModules().length > 0}
                    fallback={
                        <ChoiceControl
                            id="rev-draft-switch"
                            ui="revision-draft-switch"
                            label={t('web.studio.revisions.field_switch')}
                            required
                            choices={FEATURE_SWITCH_KEYS.map((k) => ({
                                value: k,
                                label: t(`form.feature_switches.${k}`),
                            }))}
                            value={draftSwitch()}
                            onChange={(v) => setDraftSwitch(v)}
                        />
                    }
                >
                    <ChoiceControl
                        id="rev-draft-module"
                        ui="revision-draft-module"
                        label={t('web.studio.revisions.field_module')}
                        required
                        choices={optionalModules().map((m) => ({ value: m.name, label: m.name }))}
                        value={draftModule()}
                        onChange={(v) => setDraftModule(v)}
                    />
                </Show>
                <ChoiceControl
                    id="rev-draft-enabled"
                    ui="revision-draft-enabled"
                    label={t('web.studio.revisions.field_enabled')}
                    required
                    choices={[
                        { value: 'true', label: t('web.studio.revisions.enabled_on') },
                        { value: 'false', label: t('web.studio.revisions.enabled_off') },
                    ]}
                    value={draftEnabled()}
                    onChange={(v) => setDraftEnabled(v === 'false' ? 'false' : 'true')}
                />
            </FormDialog>

            <FormDialog
                open={!!confirming()}
                title={(() => {
                    const a = confirming();
                    if (!a) return '';
                    if (a.kind === 'publish') return t('web.studio.revisions.publish_title');
                    if (a.kind === 'discard') return t('web.studio.revisions.discard_title');
                    return t('web.studio.revisions.rollback_title', { revision: a.rev.revision ?? 0 });
                })()}
                submit={(() => {
                    const a = confirming();
                    if (!a) return '';
                    if (a.kind === 'publish') return t('web.studio.revisions.publish');
                    if (a.kind === 'discard') return t('web.studio.revisions.discard');
                    return t('web.studio.revisions.rollback');
                })()}
                danger={confirming()?.kind === 'discard'}
                busy={acting()}
                error={dialogError()}
                ui="revision-confirm-dialog"
                onClose={() => !acting() && setConfirming(null)}
                onSubmit={() => void submitConfirm()}
            >
                <Show when={confirming()}>
                    {(action) => {
                        const a = action();
                        const body =
                            a.kind === 'publish'
                                ? t('web.studio.revisions.publish_text')
                                : a.kind === 'discard'
                                  ? t('web.studio.revisions.discard_text')
                                  : t('web.studio.revisions.rollback_text', { revision: a.rev.revision ?? 0 });
                        return (
                            <>
                                <p>{body}</p>
                                <p class="muted">
                                    <strong>{a.rev.title}</strong>
                                </p>
                                <Show when={a.kind === 'publish'}>
                                    <p class="muted">
                                        {t('web.studio.revisions.digest')}:{' '}
                                        <code class="rev-digest">{a.rev.digest}</code>
                                    </p>
                                </Show>
                            </>
                        );
                    }}
                </Show>
            </FormDialog>
        </div>
    );
}
