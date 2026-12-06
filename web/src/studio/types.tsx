/**
 * Studio > Profile fields > Custom types tab (`listTypeManifests`,
 * `createTypeDraft`, `publishTypeManifest`, `discardTypeManifest`,
 * `setTypeDisabled`): zero-DDL runtime content types with fixed pre-indexed
 * slots, digest-bound publishing, additive schema versioning, and live item
 * preview.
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

type TypeManifest = Schemas['TypeManifestInfo'];
type TypeManifestStatus = Schemas['TypeManifestStatus'];
type TypeFieldKind = Schemas['TypeFieldKind'];
type TypeSlot = Schemas['TypeSlot'];
type TypeItemView = Schemas['TypeItemView'];
type Page = { items: TypeManifest[]; next_cursor?: string | null };
type ItemsPage = { items: TypeItemView[]; next_cursor?: string | null };

const STATUSES: readonly TypeManifestStatus[] = ['published', 'draft', 'superseded', 'discarded'];
const FIELD_KINDS: readonly TypeFieldKind[] = [
    'text',
    'long_text',
    'number',
    'boolean',
    'date_time',
    'select',
    'profile_ref',
];
const ALL_SLOTS: readonly TypeSlot[] = [
    'text_slot_1',
    'text_slot_2',
    'text_slot_3',
    'num_slot_1',
    'num_slot_2',
    'time_slot_1',
    'ref_slot_1',
];

type DraftField = {
    id: number;
    name: string;
    label_en: string;
    label_ru: string;
    kind: TypeFieldKind;
    slot: '' | TypeSlot;
    required: boolean;
    choices: string;
};

type ConfirmAction =
    | { kind: 'publish'; manifest: TypeManifest }
    | { kind: 'discard'; manifest: TypeManifest };

let nextFieldId = 1;

function emptyField(): DraftField {
    return {
        id: nextFieldId++,
        name: '',
        label_en: '',
        label_ru: '',
        kind: 'text',
        slot: '',
        required: false,
        choices: '',
    };
}

function statusChip(status: TypeManifestStatus): string {
    if (status === 'published') return 'chip accent';
    if (status === 'discarded') return 'chip warn';
    return 'chip';
}

function shortDigest(digest: string): string {
    return digest.length > 16 ? `${digest.slice(0, 12)}…` : digest;
}

export function CustomTypes(): JSX.Element {
    const [items, setItems] = createSignal<TypeManifest[]>([]);
    const [next, setNext] = createSignal<string | null>(null);
    const [busy, setBusy] = createSignal(false);
    const [loaded, setLoaded] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const [statusFilter, setStatusFilter] = createSignal<'' | TypeManifestStatus>('');
    const [confirming, setConfirming] = createSignal<ConfirmAction | null>(null);
    const [acting, setActing] = createSignal(false);
    const [dialogError, setDialogError] = createSignal<unknown>(null);
    const [localErrors, setLocalErrors] = createSignal<Record<string, string>>({});

    // New draft / new version modal state.
    const [creating, setCreating] = createSignal(false);
    const [draftBase, setDraftBase] = createSignal<TypeManifest | null>(null);
    const [draftFields, setDraftFields] = createSignal<DraftField[]>([emptyField()]);

    // Inline live items explorer for a published type.
    const [previewKey, setPreviewKey] = createSignal<string | null>(null);
    const [previewItems, setPreviewItems] = createSignal<TypeItemView[]>([]);
    const [previewBusy, setPreviewBusy] = createSignal(false);
    const [previewError, setPreviewError] = createSignal<unknown>(null);

    const locale = () => catalog()?.locale ?? 'en';
    const canDraft = () => may(me(), 'createTypeDraft');
    const canPublish = () => may(me(), 'publishTypeManifest');
    const canDiscard = () => may(me(), 'discardTypeDraft');
    const canToggle = () => may(me(), 'setTypeDisabled');

    let listSeq = 0;

    const statusLabel = (s: TypeManifestStatus) => t(`web.studio.types.status.${s}`);
    const kindLabel = (k: TypeFieldKind) => t(`web.studio.types.kind.${k}`);

    const fetchPage = async (status: '' | TypeManifestStatus, more: boolean) => {
        const ask = ++listSeq;
        setBusy(true);
        setError(null);
        try {
            const p = new URLSearchParams();
            p.set('limit', '50');
            if (status) p.set('status', status);
            if (more && next()) p.set('cursor', next()!);
            const page = await get<Page>(`/admin/types?${p}`);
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

    const stopRealtime = onFrame((frame) => {
        if (frame.type === 'config.changed') {
            void fetchPage(statusFilter(), false);
        }
    });
    onCleanup(stopRealtime);

    const openNewDraft = (base?: TypeManifest) => {
        setDialogError(null);
        setLocalErrors({});
        setDraftBase(base ?? null);
        if (base) {
            setDraftFields(
                base.fields.length > 0
                    ? base.fields.map((f) => ({
                          id: nextFieldId++,
                          name: f.name,
                          label_en: f.label_en,
                          label_ru: f.label_ru,
                          kind: f.kind,
                          slot: f.slot ?? '',
                          required: f.required ?? false,
                          choices: (f.choices ?? []).join(', '),
                      }))
                    : [emptyField()],
            );
        } else {
            setDraftFields([
                {
                    id: nextFieldId++,
                    name: 'location',
                    label_en: 'Location',
                    label_ru: 'Локация',
                    kind: 'text',
                    slot: 'text_slot_1',
                    required: true,
                    choices: '',
                },
            ]);
        }
        setCreating(true);
    };

    const updateField = (id: number, patch: Partial<DraftField>) => {
        setDraftFields((prev) => prev.map((f) => (f.id === id ? { ...f, ...patch } : f)));
    };

    const fieldError = (name: string) => localErrors()[name] ?? fieldText(dialogError(), name);

    const submitDraft = async (form: FormData) => {
        if (acting()) return;
        const str = (k: string) => String(form.get(k) ?? '').trim();
        const typeKey = str('type_key');
        const labelEn = str('label_en');
        const labelRu = str('label_ru');
        const pluralEn = str('plural_en');
        const pluralRu = str('plural_ru');
        const problems: Record<string, string> = {};
        if (!typeKey) problems.type_key = t('problem.required');
        if (!labelEn) problems.label_en = t('problem.required');
        if (!labelRu) problems.label_ru = t('problem.required');
        if (!pluralEn) problems.plural_en = t('problem.required');
        if (!pluralRu) problems.plural_ru = t('problem.required');
        setLocalErrors(problems);
        if (Object.keys(problems).length > 0) {
            setDialogError(null);
            focusInvalid('type-draft-dialog');
            return;
        }
        setActing(true);
        setDialogError(null);
        try {
            const fields = draftFields()
                .map((f) => {
                    const name = str(`f_${f.id}_name`) || f.name.trim();
                    const fEn = str(`f_${f.id}_en`) || name;
                    const fRu = str(`f_${f.id}_ru`) || fEn;
                    const rawChoices = str(`f_${f.id}_choices`);
                    return {
                        name,
                        label_en: fEn,
                        label_ru: fRu,
                        kind: f.kind,
                        required: f.required,
                        slot: f.slot || null,
                        choices:
                            f.kind === 'select'
                                ? rawChoices
                                      .split(',')
                                      .map((c) => c.trim())
                                      .filter(Boolean)
                                : [],
                    };
                })
                .filter((f) => f.name.length > 0);
            await send<TypeManifest>('POST', '/admin/types', {
                type_key: typeKey,
                label_en: labelEn,
                label_ru: labelRu,
                plural_en: pluralEn,
                plural_ru: pluralRu,
                description_en: '',
                description_ru: '',
                fields,
            });
            setCreating(false);
            notify({ title: t('web.studio.types.draft_created'), kind: 'success' });
            await fetchPage(statusFilter(), false);
        } catch (e) {
            setDialogError(e);
            focusInvalid('type-draft-dialog');
        } finally {
            setActing(false);
        }
    };

    const runConfirm = async () => {
        const action = confirming();
        if (!action || acting()) return;
        setActing(true);
        setDialogError(null);
        try {
            if (action.kind === 'publish') {
                await send<TypeManifest>(
                    'POST',
                    `/admin/types/${encodeURIComponent(action.manifest.id)}/publish`,
                    { digest: action.manifest.digest },
                );
                notify({ title: t('web.studio.types.published'), kind: 'success' });
            } else {
                await send<TypeManifest>(
                    'POST',
                    `/admin/types/${encodeURIComponent(action.manifest.id)}/discard`,
                    {},
                );
                notify({ title: t('web.studio.types.discarded'), kind: 'success' });
            }
            setConfirming(null);
            await fetchPage(statusFilter(), false);
        } catch (e) {
            setDialogError(e);
        } finally {
            setActing(false);
        }
    };

    const toggleDisabled = async (m: TypeManifest) => {
        if (acting()) return;
        setActing(true);
        try {
            await send<TypeManifest>(
                'PUT',
                `/admin/types/${encodeURIComponent(m.type_key)}/disabled`,
                { disabled: !m.disabled },
            );
            notify({
                title: m.disabled
                    ? t('web.studio.types.enabled_done')
                    : t('web.studio.types.disabled_done'),
                kind: 'success',
            });
            await fetchPage(statusFilter(), false);
        } catch (e) {
            const msg = problemText(e);
            if (msg) notify({ title: msg, kind: 'error' });
        } finally {
            setActing(false);
        }
    };

    const togglePreview = async (key: string) => {
        if (previewKey() === key) {
            setPreviewKey(null);
            return;
        }
        setPreviewKey(key);
        setPreviewBusy(true);
        setPreviewError(null);
        try {
            const page = await get<ItemsPage>(`/types/${encodeURIComponent(key)}/items?limit=10`);
            setPreviewItems(page.items);
        } catch (e) {
            setPreviewError(e);
        } finally {
            setPreviewBusy(false);
        }
    };

    return (
        <div class="stack" data-ui="studio-custom-types">
            <div class="row-between">
                <div>
                    <h2 class="card-title">{t('web.studio.types.title')}</h2>
                    <p class="muted">{t('web.studio.types.about')}</p>
                </div>
                <div class="actions">
                    <Show when={canDraft()}>
                        <button
                            type="button"
                            class="button primary small"
                            data-ui="type-new-draft"
                            onClick={() => openNewDraft()}
                        >
                            {t('web.studio.types.new_draft')}
                        </button>
                    </Show>
                    <button
                        type="button"
                        class="button small"
                        data-ui="types-refresh"
                        onClick={() => void fetchPage(statusFilter(), false)}
                    >
                        {t('web.studio.types.refresh')}
                    </button>
                </div>
            </div>

            <div class="jobs-filters">
                <ChoiceControl
                    id="types-status"
                    ui="types-status"
                    label={t('web.studio.types.filter_status')}
                    choices={[
                        { value: '', label: t('web.studio.types.all_statuses') },
                        ...STATUSES.map((s) => ({ value: s, label: statusLabel(s) })),
                    ]}
                    value={statusFilter()}
                    onChange={(v) => {
                        const nextStatus = (v || '') as '' | TypeManifestStatus;
                        setStatusFilter(nextStatus);
                        void fetchPage(nextStatus, false);
                    }}
                />
            </div>

            <ProblemNote error={error()} ui="types-error" />

            <Show
                when={!loaded() || items().length > 0}
                fallback={
                    <p class="muted" data-ui="types-empty">
                        {t('web.studio.types.empty')}
                    </p>
                }
            >
                <ul class="audit-list">
                    <For each={items()}>
                        {(m) => (
                            <li
                                class="audit-item"
                                data-ui="type-row"
                                data-type-key={m.type_key}
                                data-status={m.status}
                                data-disabled={m.disabled ? 'true' : 'false'}
                            >
                                <div class="row-between">
                                    <div class="stack">
                                        <div class="chips">
                                            <span class={statusChip(m.status)}>
                                                {m.version > 0
                                                    ? `v${m.version} · ${statusLabel(m.status)}`
                                                    : statusLabel(m.status)}
                                            </span>
                                            <Show when={m.disabled}>
                                                <span class="chip warn">
                                                    {t('web.studio.types.disabled_badge')}
                                                </span>
                                            </Show>
                                            <span class="chip">
                                                {t('web.studio.types.field_count', {
                                                    count: m.fields.length,
                                                })}
                                            </span>
                                            <code class="chip">{m.type_key}</code>
                                        </div>
                                        <strong>
                                            {locale() === 'ru' ? m.label_ru : m.label_en}
                                        </strong>
                                        <Show when={m.fields.length > 0}>
                                            <div class="chips">
                                                <For each={m.fields}>
                                                    {(f) => (
                                                        <span class="chip">
                                                            {f.name}: {kindLabel(f.kind)}
                                                            {f.slot ? ` [${f.slot}]` : ''}
                                                            {f.required ? ' *' : ''}
                                                        </span>
                                                    )}
                                                </For>
                                            </div>
                                        </Show>
                                        <span class="muted">
                                            {when(m.published_at ?? m.created_at, locale())} ·{' '}
                                            <code class="rev-digest" title={m.digest}>
                                                {shortDigest(m.digest)}
                                            </code>
                                        </span>
                                    </div>
                                    <div class="actions">
                                        <Show when={m.status === 'draft' && canPublish()}>
                                            <button
                                                type="button"
                                                class="button primary small"
                                                data-ui="type-publish"
                                                onClick={() => {
                                                    setDialogError(null);
                                                    setConfirming({ kind: 'publish', manifest: m });
                                                }}
                                            >
                                                {t('web.studio.types.publish')}
                                            </button>
                                        </Show>
                                        <Show when={m.status === 'draft' && canDiscard()}>
                                            <button
                                                type="button"
                                                class="button ghost small"
                                                data-ui="type-discard"
                                                onClick={() => {
                                                    setDialogError(null);
                                                    setConfirming({ kind: 'discard', manifest: m });
                                                }}
                                            >
                                                {t('web.studio.types.discard')}
                                            </button>
                                        </Show>
                                        <Show when={m.status === 'published' && canDraft()}>
                                            <button
                                                type="button"
                                                class="button small"
                                                data-ui="type-new-version"
                                                onClick={() => openNewDraft(m)}
                                            >
                                                {t('web.studio.types.new_version')}
                                            </button>
                                        </Show>
                                        <Show when={m.status === 'published' && canToggle()}>
                                            <button
                                                type="button"
                                                class="button ghost small"
                                                data-ui="type-toggle-disabled"
                                                disabled={acting()}
                                                onClick={() => void toggleDisabled(m)}
                                            >
                                                {m.disabled
                                                    ? t('web.studio.types.enable')
                                                    : t('web.studio.types.disable')}
                                            </button>
                                        </Show>
                                        <Show when={m.status === 'published'}>
                                            <button
                                                type="button"
                                                class="button ghost small"
                                                data-ui="type-preview-items"
                                                onClick={() => void togglePreview(m.type_key)}
                                            >
                                                {t('web.studio.types.items')}
                                            </button>
                                        </Show>
                                    </div>
                                </div>
                                <Show when={m.status === 'published' && previewKey() === m.type_key}>
                                    <div class="stack" data-ui="type-items-preview">
                                        <ProblemNote error={previewError()} />
                                        <Show
                                            when={!previewBusy()}
                                            fallback={<p class="muted">{t('web.pending')}</p>}
                                        >
                                            <Show
                                                when={previewItems().length > 0}
                                                fallback={
                                                    <p class="muted">
                                                        {t('web.studio.types.no_items')}
                                                    </p>
                                                }
                                            >
                                                <ul class="audit-list">
                                                    <For each={previewItems()}>
                                                        {(it) => (
                                                            <li class="audit-item">
                                                                <strong>{it.title}</strong>
                                                                <code class="wrap">{it.data_json}</code>
                                                            </li>
                                                        )}
                                                    </For>
                                                </ul>
                                            </Show>
                                        </Show>
                                    </div>
                                </Show>
                            </li>
                        )}
                    </For>
                </ul>
            </Show>

            <Show when={next()}>
                <button
                    type="button"
                    class="button small"
                    disabled={busy()}
                    onClick={() => void fetchPage(statusFilter(), true)}
                >
                    {busy() ? t('web.pending') : t('web.studio.types.more')}
                </button>
            </Show>

            <FormDialog
                open={creating()}
                ui="type-draft-dialog"
                title={t('web.studio.types.draft_title')}
                submit={t('web.studio.types.create_draft')}
                busy={acting()}
                error={dialogError()}
                noValidate
                onClose={() => setCreating(false)}
                onSubmit={(form) => void submitDraft(form)}
            >
                <div class="stack" data-ui="type-draft-form">
                    <TextField
                        name="type_key"
                        label={t('web.studio.types.key_label')}
                        help={t('web.studio.types.key_help')}
                        value={draftBase()?.type_key ?? ''}
                        error={fieldError('type_key')}
                        required
                    />
                    <div class="field-row">
                        <TextField
                            name="label_en"
                            label={t('web.studio.types.label_en')}
                            value={draftBase()?.label_en ?? ''}
                            error={fieldError('label_en')}
                            required
                        />
                        <TextField
                            name="label_ru"
                            label={t('web.studio.types.label_ru')}
                            value={draftBase()?.label_ru ?? ''}
                            error={fieldError('label_ru')}
                            required
                        />
                    </div>
                    <div class="field-row">
                        <TextField
                            name="plural_en"
                            label={t('web.studio.types.plural_en')}
                            value={draftBase()?.plural_en ?? ''}
                            error={fieldError('plural_en')}
                            required
                        />
                        <TextField
                            name="plural_ru"
                            label={t('web.studio.types.plural_ru')}
                            value={draftBase()?.plural_ru ?? ''}
                            error={fieldError('plural_ru')}
                            required
                        />
                    </div>

                    <div class="row-between">
                        <h3 class="type-section-title">{t('web.studio.types.fields_heading')}</h3>
                        <button
                            type="button"
                            class="button small"
                            data-ui="type-add-field"
                            onClick={() => setDraftFields((prev) => [...prev, emptyField()])}
                        >
                            {t('web.studio.types.add_field')}
                        </button>
                    </div>

                    <For each={draftFields()}>
                        {(field) => (
                            <div class="type-field-card stack" data-ui="type-draft-field">
                                <div class="field-row">
                                    <TextField
                                        name={`f_${field.id}_name`}
                                        label={t('web.studio.types.field_name')}
                                        value={field.name}
                                    />
                                    <ChoiceControl
                                        id={`tf-kind-${field.id}`}
                                        label={t('web.studio.types.field_kind')}
                                        choices={FIELD_KINDS.map((k) => ({
                                            value: k,
                                            label: kindLabel(k),
                                        }))}
                                        value={field.kind}
                                        onChange={(v) =>
                                            updateField(field.id, { kind: v as TypeFieldKind })
                                        }
                                    />
                                </div>
                                <div class="field-row">
                                    <TextField
                                        name={`f_${field.id}_en`}
                                        label={t('web.studio.types.label_en')}
                                        value={field.label_en}
                                    />
                                    <TextField
                                        name={`f_${field.id}_ru`}
                                        label={t('web.studio.types.label_ru')}
                                        value={field.label_ru}
                                    />
                                </div>
                                <div class="field-row">
                                    <ChoiceControl
                                        id={`tf-slot-${field.id}`}
                                        label={t('web.studio.types.field_slot')}
                                        choices={[
                                            { value: '', label: t('web.studio.types.slot_none') },
                                            ...ALL_SLOTS.map((s) => ({ value: s, label: s })),
                                        ]}
                                        value={field.slot}
                                        onChange={(v) =>
                                            updateField(field.id, {
                                                slot: (v || '') as '' | TypeSlot,
                                            })
                                        }
                                    />
                                    <ChoiceControl
                                        id={`tf-req-${field.id}`}
                                        label={t('web.studio.types.field_required')}
                                        choices={[
                                            {
                                                value: 'false',
                                                label: t('web.studio.types.required_no'),
                                            },
                                            {
                                                value: 'true',
                                                label: t('web.studio.types.required_yes'),
                                            },
                                        ]}
                                        value={field.required ? 'true' : 'false'}
                                        onChange={(v) =>
                                            updateField(field.id, { required: v === 'true' })
                                        }
                                    />
                                </div>
                                <Show when={field.kind === 'select'}>
                                    <TextField
                                        name={`f_${field.id}_choices`}
                                        label={t('web.studio.types.field_choices')}
                                        help={t('web.studio.types.field_choices_help')}
                                        value={field.choices}
                                    />
                                </Show>
                                <Show when={draftFields().length > 1}>
                                    <div class="actions">
                                        <button
                                            type="button"
                                            class="button ghost small"
                                            onClick={() =>
                                                setDraftFields((prev) =>
                                                    prev.filter((f) => f.id !== field.id),
                                                )
                                            }
                                        >
                                            {t('web.studio.types.remove_field')}
                                        </button>
                                    </div>
                                </Show>
                            </div>
                        )}
                    </For>
                </div>
            </FormDialog>

            <FormDialog
                open={!!confirming()}
                ui="type-confirm-dialog"
                title={
                    confirming()?.kind === 'publish'
                        ? t('web.studio.types.confirm_publish_title')
                        : t('web.studio.types.confirm_discard_title')
                }
                submit={
                    confirming()?.kind === 'publish'
                        ? t('web.studio.types.publish')
                        : t('web.studio.types.discard')
                }
                danger={confirming()?.kind === 'discard'}
                busy={acting()}
                error={dialogError()}
                onClose={() => setConfirming(null)}
                onSubmit={() => void runConfirm()}
            >
                <Show when={confirming()}>
                    {(act) => (
                        <div class="stack" data-ui="type-confirm-body">
                            <p>
                                {act().kind === 'publish'
                                    ? t('web.studio.types.confirm_publish_body', {
                                          key: act().manifest.type_key,
                                      })
                                    : t('web.studio.types.confirm_discard_body', {
                                          key: act().manifest.type_key,
                                      })}
                            </p>
                            <code class="wrap">{act().manifest.digest}</code>
                        </div>
                    )}
                </Show>
            </FormDialog>
        </div>
    );
}
