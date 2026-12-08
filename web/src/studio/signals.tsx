/**
 * Studio > Modules > Signals tab (`listDeclaredSignals`,
 * `createDeclaredSignal`, `setDeclaredSignalEnabled`, `deleteDeclaredSignal`):
 * budgeted, allowlisted event reactions with strict per-day execution ceilings.
 */
import { createSignal, For, onCleanup, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, type Schemas } from '../app/api';
import { catalog, t } from '../app/i18n';
import { notify } from '../app/notify';
import { fieldText, problemText } from '../app/problems';
import { onFrame } from '../app/realtime';
import { send } from '../app/send';
import { me } from '../app/session';
import { ChoiceControl } from '../ui/form-controls';
import { may } from './access';
import { focusInvalid, FormDialog, TextField } from './dialogs';
import { ProblemNote, when } from './load';

type DeclaredSignalInfo = Schemas['DeclaredSignalInfo'];
type Page = { items: DeclaredSignalInfo[]; next_cursor?: string | null };

const EVENT_TYPES = ['types.item_created', 'config.changed'] as const;
const ACTION_KINDS = ['audit_event', 'log_metric'] as const;

export function DeclaredSignals(): JSX.Element {
    const [items, setItems] = createSignal<DeclaredSignalInfo[]>([]);
    const [next, setNext] = createSignal<string | null>(null);
    const [busy, setBusy] = createSignal(false);
    const [loaded, setLoaded] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const [eventFilter, setEventFilter] = createSignal('');
    const [creating, setCreating] = createSignal(false);
    const [deleting, setDeleting] = createSignal<DeclaredSignalInfo | null>(null);
    const [acting, setActing] = createSignal(false);
    const [dialogError, setDialogError] = createSignal<unknown>(null);
    const [localErrors, setLocalErrors] = createSignal<Record<string, string>>({});
    const [eventType, setEventType] = createSignal<string>(EVENT_TYPES[0]);
    const [actionKind, setActionKind] = createSignal<string>(ACTION_KINDS[0]);
    const [formEpoch, setFormEpoch] = createSignal(0);

    const locale = () => catalog()?.locale ?? 'en';
    const canCreate = () => may(me(), 'createDeclaredSignal');
    const canToggle = () => may(me(), 'setDeclaredSignalEnabled');
    const canDelete = () => may(me(), 'deleteDeclaredSignal');

    let listSeq = 0;

    const eventLabel = (ev: string) =>
        EVENT_TYPES.includes(ev as (typeof EVENT_TYPES)[number])
            ? t(`web.studio.signals.event.${ev.replace('.', '_')}`)
            : ev;
    const actionLabel = (kind: string) =>
        ACTION_KINDS.includes(kind as (typeof ACTION_KINDS)[number])
            ? t(`web.studio.signals.action.${kind}`)
            : kind;

    const fetchPage = async (ev: string, more: boolean) => {
        const ask = ++listSeq;
        setBusy(true);
        setError(null);
        try {
            const p = new URLSearchParams();
            p.set('limit', '50');
            if (ev) p.set('event_type', ev);
            if (more && next()) p.set('cursor', next()!);
            const page = await get<Page>(`/admin/signals?${p}`);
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

    queueMicrotask(() => void fetchPage(eventFilter(), false));

    const stopRealtime = onFrame((frame) => {
        if (frame.type === 'config.changed') {
            void fetchPage(eventFilter(), false);
        }
    });
    onCleanup(stopRealtime);

    const openCreate = () => {
        setDialogError(null);
        setLocalErrors({});
        setEventType(EVENT_TYPES[0]);
        setActionKind(ACTION_KINDS[0]);
        setFormEpoch((n) => n + 1);
        setCreating(true);
    };

    const fieldError = (name: string) => localErrors()[name] ?? fieldText(dialogError(), name);

    const submitCreate = async (form: FormData) => {
        if (acting()) return;
        const str = (k: string) => String(form.get(k) ?? '').trim();
        const signalKey = str('signal_key');
        const labelEn = str('label_en');
        const labelRu = str('label_ru');
        const filterKey = str('filter_type_key');
        const rawBudget = str('daily_budget');
        const budget = Number.parseInt(rawBudget, 10);
        const problems: Record<string, string> = {};
        if (!signalKey) problems.signal_key = t('problem.required');
        if (!labelEn) problems.label_en = t('problem.required');
        if (!labelRu) problems.label_ru = t('problem.required');
        if (!Number.isInteger(budget) || budget < 1 || budget > 10000) {
            problems.daily_budget = t('web.studio.signals.budget_help');
        }
        setLocalErrors(problems);
        if (Object.keys(problems).length > 0) {
            setDialogError(null);
            focusInvalid('signal-create-dialog');
            return;
        }
        setActing(true);
        setDialogError(null);
        try {
            await send<DeclaredSignalInfo>('POST', '/admin/signals', {
                signal_key: signalKey,
                label_en: labelEn,
                label_ru: labelRu,
                event_type: eventType(),
                filter_type_key: filterKey || null,
                action_kind: actionKind(),
                action_config_json: '{}',
                daily_budget: budget,
            });
            setCreating(false);
            notify({ title: t('web.studio.signals.created'), kind: 'success' });
            await fetchPage(eventFilter(), false);
        } catch (e) {
            setDialogError(e);
            focusInvalid('signal-create-dialog');
        } finally {
            setActing(false);
        }
    };

    const toggleEnabled = async (sig: DeclaredSignalInfo) => {
        if (acting()) return;
        setActing(true);
        try {
            await send<DeclaredSignalInfo>(
                'PUT',
                `/admin/signals/${encodeURIComponent(sig.id)}/enabled`,
                { enabled: !sig.enabled },
            );
            notify({
                title: sig.enabled
                    ? t('web.studio.signals.paused_done')
                    : t('web.studio.signals.resumed_done'),
                kind: 'success',
            });
            await fetchPage(eventFilter(), false);
        } catch (e) {
            const msg = problemText(e);
            if (msg) notify({ title: msg, kind: 'error' });
        } finally {
            setActing(false);
        }
    };

    const confirmDelete = async () => {
        const target = deleting();
        if (!target || acting()) return;
        setActing(true);
        setDialogError(null);
        try {
            await send<void>('DELETE', `/admin/signals/${encodeURIComponent(target.id)}`);
            setDeleting(null);
            notify({ title: t('web.studio.signals.deleted'), kind: 'success' });
            await fetchPage(eventFilter(), false);
        } catch (e) {
            setDialogError(e);
        } finally {
            setActing(false);
        }
    };

    return (
        <div class="stack" data-ui="studio-signals">
            <div class="row-between">
                <div>
                    <h2 class="card-title">{t('web.studio.signals.title')}</h2>
                    <p class="muted">{t('web.studio.signals.about')}</p>
                </div>
                <div class="actions">
                    <Show when={canCreate()}>
                        <button
                            type="button"
                            class="button primary small"
                            data-ui="signal-new"
                            onClick={openCreate}
                        >
                            {t('web.studio.signals.new')}
                        </button>
                    </Show>
                    <button
                        type="button"
                        class="button small"
                        data-ui="signals-refresh"
                        onClick={() => void fetchPage(eventFilter(), false)}
                    >
                        {t('web.studio.signals.refresh')}
                    </button>
                </div>
            </div>

            <div class="jobs-filters">
                <ChoiceControl
                    id="signals-event-filter"
                    ui="signals-event-filter"
                    label={t('web.studio.signals.filter_event')}
                    size="small"
                    choices={[
                        { value: '', label: t('web.studio.signals.all_events') },
                        ...EVENT_TYPES.map((ev) => ({ value: ev, label: eventLabel(ev) })),
                    ]}
                    value={eventFilter()}
                    onChange={(v) => {
                        setEventFilter(v);
                        void fetchPage(v, false);
                    }}
                />
            </div>

            <ProblemNote error={error()} ui="signals-error" />

            <Show
                when={!loaded() || items().length > 0}
                fallback={
                    <p class="muted" data-ui="signals-empty">
                        {t('web.studio.signals.empty')}
                    </p>
                }
            >
                <ul class="audit-list">
                    <For each={items()}>
                        {(s) => (
                            <li
                                class="audit-item"
                                data-ui="signal-row"
                                data-signal-key={s.signal_key}
                                data-enabled={s.enabled ? 'true' : 'false'}
                            >
                                <div class="row-between">
                                    <div class="stack">
                                        <div class="chips">
                                            <span class={s.enabled ? 'chip accent' : 'chip warn'}>
                                                {s.enabled
                                                    ? t('web.studio.signals.active')
                                                    : t('web.studio.signals.paused')}
                                            </span>
                                            <code class="chip">{s.signal_key}</code>
                                            <span class="chip">{eventLabel(s.event_type)}</span>
                                            <Show when={s.filter_type_key}>
                                                <code class="chip">{s.filter_type_key}</code>
                                            </Show>
                                            <span class="chip">{actionLabel(s.action_kind)}</span>
                                            <span class="chip num">
                                                {t('web.studio.signals.budget_usage', {
                                                    used: s.fired_today,
                                                    limit: s.daily_budget,
                                                })}
                                            </span>
                                            <Show when={s.pack_key}>
                                                <span class="chip">
                                                    {t('web.studio.signals.from_pack', {
                                                        pack: s.pack_key!,
                                                    })}
                                                </span>
                                            </Show>
                                        </div>
                                        <strong>
                                            {locale() === 'ru' ? s.label_ru : s.label_en}
                                        </strong>
                                        <span class="muted">
                                            {when(s.updated_at, locale())}
                                        </span>
                                    </div>
                                    <div class="actions">
                                        <Show when={canToggle()}>
                                            <button
                                                type="button"
                                                class="button small"
                                                data-ui="signal-toggle"
                                                aria-disabled={acting() ? 'true' : undefined}
                                                onClick={() => void toggleEnabled(s)}
                                            >
                                                {s.enabled
                                                    ? t('web.studio.signals.pause')
                                                    : t('web.studio.signals.resume')}
                                            </button>
                                        </Show>
                                        <Show when={canDelete()}>
                                            <button
                                                type="button"
                                                class="button small"
                                                data-ui="signal-delete"
                                                onClick={() => {
                                                    setDialogError(null);
                                                    setDeleting(s);
                                                }}
                                            >
                                                {t('web.studio.signals.delete')}
                                            </button>
                                        </Show>
                                    </div>
                                </div>
                            </li>
                        )}
                    </For>
                </ul>
            </Show>

            <Show when={next() !== null}>
                <div class="actions">
                    <button
                        type="button"
                        class="button small"
                        data-ui="signals-more"
                        aria-disabled={busy() ? 'true' : undefined}
                        onClick={() => void fetchPage(eventFilter(), true)}
                    >
                        {t('web.studio.signals.more')}
                    </button>
                </div>
            </Show>

            <FormDialog
                open={creating()}
                title={t('web.studio.signals.new_title')}
                description={t('web.studio.signals.new_about')}
                submit={t('web.studio.signals.create')}
                busy={acting()}
                error={dialogError()}
                noValidate
                ui="signal-create-dialog"
                onClose={() => setCreating(false)}
                onSubmit={(f) => void submitCreate(f)}
            >
                <Show when={formEpoch() > 0}>
                    <div class="stack">
                        <TextField
                            name="signal_key"
                            label={t('web.studio.signals.field_key')}
                            help={t('web.studio.signals.field_key_help')}
                            required
                            maxlength={48}
                            error={fieldError('signal_key')}
                        />
                        <div class="two-col">
                            <TextField
                                name="label_en"
                                label={t('web.studio.signals.label_en')}
                                required
                                maxlength={80}
                                error={fieldError('label_en')}
                            />
                            <TextField
                                name="label_ru"
                                label={t('web.studio.signals.label_ru')}
                                required
                                maxlength={80}
                                error={fieldError('label_ru')}
                            />
                        </div>
                        <div class="two-col">
                            <ChoiceControl
                                id="signal-event-type"
                                ui="signal-event-type"
                                label={t('web.studio.signals.event_type')}
                                choices={EVENT_TYPES.map((ev) => ({
                                    value: ev,
                                    label: eventLabel(ev),
                                }))}
                                value={eventType()}
                                onChange={setEventType}
                            />
                            <ChoiceControl
                                id="signal-action-kind"
                                ui="signal-action-kind"
                                label={t('web.studio.signals.action_kind')}
                                choices={ACTION_KINDS.map((kind) => ({
                                    value: kind,
                                    label: actionLabel(kind),
                                }))}
                                value={actionKind()}
                                onChange={setActionKind}
                            />
                        </div>
                        <div class="two-col">
                            <TextField
                                name="filter_type_key"
                                label={t('web.studio.signals.filter_type_key')}
                                help={t('web.studio.signals.filter_type_key_help')}
                                maxlength={48}
                                error={fieldError('filter_type_key')}
                            />
                            <TextField
                                name="daily_budget"
                                label={t('web.studio.signals.daily_budget')}
                                value="100"
                                help={t('web.studio.signals.budget_help')}
                                inputmode="numeric"
                                required
                                error={fieldError('daily_budget')}
                            />
                        </div>
                    </div>
                </Show>
            </FormDialog>

            <FormDialog
                open={deleting() !== null}
                title={t('web.studio.signals.delete_title')}
                description={t('web.studio.signals.delete_confirm', {
                    key: deleting()?.signal_key ?? '',
                })}
                submit={t('web.studio.signals.delete')}
                danger
                busy={acting()}
                error={dialogError()}
                ui="signal-delete-dialog"
                onClose={() => setDeleting(null)}
                onSubmit={() => void confirmDelete()}
            >
                <span />
            </FormDialog>
        </div>
    );
}
