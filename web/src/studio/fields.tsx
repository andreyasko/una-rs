/**
 * Studio > Profile fields (`listAdminFields`, `createField`, `updateField`,
 * `deleteField`, `reorderFields`, plus `FieldLists`): manage custom and
 * standard profile fields for People and Organizations, reorder them by
 * drag, keyboard or touch (`MoveHandle`), configure displays, audiences and
 * type-appropriate validation rules, and manage the choice lists they draw
 * from.
 */
import { createEffect, createMemo, createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, type Schemas } from '../app/api';
import { send } from '../app/send';
import { me } from '../app/session';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { fieldText, problemText } from '../app/problems';
import { ChoiceControl } from '../ui/form-controls';
import { Tabs } from '../ui/tabs';
import { may } from './access';
import { focusInvalid, FormDialog, TextField } from './dialogs';
import { FieldLists, pickLabel } from './field-lists';
import { load, ProblemNote, Waiting } from './load';
import { ManageActions, ManageThumb, type ManageAction } from './manage';
import { parseOptional } from './numbers';
import { afterHalf, announce, dragged, MoveHandle, MoveHow, refocus, type Direction } from './reorder';
import { CustomTypes } from './types';

type AdminField = Schemas['AdminField'];
type AdminFields = Schemas['AdminFields'];
type AdminLists = Schemas['AdminLists'];
type FieldAudience = Schemas['FieldAudience'];
type FieldDisplay = Schemas['FieldDisplay'];
type FieldForm = Schemas['FieldForm'];
type FieldRules = Schemas['FieldRules'];
type FieldType = Schemas['FieldType'];

const ALL_TYPES: readonly FieldType[] = [
    'text',
    'textarea',
    'rich_text',
    'number',
    'date',
    'datetime',
    'boolean',
    'select',
    'radio',
    'multi_select',
    'checkboxes',
    'range',
];

const ALL_DISPLAYS: readonly FieldDisplay[] = ['signup', 'edit', 'info', 'card'];
const ALL_AUDIENCES: readonly FieldAudience[] = ['public', 'members', 'followers', 'friends', 'private'];

const isChoice = (ft: FieldType) => ft === 'select' || ft === 'radio' || ft === 'multi_select' || ft === 'checkboxes';
const isMulti = (ft: FieldType) => ft === 'multi_select' || ft === 'checkboxes';
const isText = (ft: FieldType) => ft === 'text' || ft === 'textarea' || ft === 'rich_text';
const isNumeric = (ft: FieldType) => ft === 'number' || ft === 'range';
const canBeUnique = (ft: FieldType) =>
    ft === 'text' || ft === 'number' || ft === 'date' || ft === 'select' || ft === 'radio';

export function Fields(): JSX.Element {
    const lists = load(() => get<AdminLists>('/admin/fields/lists'));
    const tabs = [
        {
            value: 'person',
            label: t('web.studio.fields.tab.person'),
            panel: () => <FieldsForm form="person" lists={lists} />,
        },
        {
            value: 'organization',
            label: t('web.studio.fields.tab.organization'),
            panel: () => <FieldsForm form="organization" lists={lists} />,
        },
        {
            value: 'lists',
            label: t('web.studio.fields.tab.lists'),
            panel: () => <FieldLists onChanged={() => void lists.reload()} />,
        },
        ...(may(me(), 'listTypeManifests')
            ? [
                  {
                      value: 'types',
                      label: t('web.studio.fields.tab.types'),
                      panel: () => <CustomTypes />,
                  },
              ]
            : []),
    ];
    return (
        <div class="card" data-ui="studio-fields">
            <Tabs label={t('web.studio.area.fields')} tabs={tabs} />
        </div>
    );
}

function FieldsForm(props: { form: FieldForm; lists: ReturnType<typeof load<AdminLists>> }): JSX.Element {
    const fields = load(() => get<AdminFields>(`/admin/fields?form=${props.form}`));
    const [moving, setMoving] = createSignal<string | null>(null);
    const [editing, setEditing] = createSignal<AdminField | 'new' | null>(null);
    const editingTarget = createMemo(() => (editing() === 'new' ? null : (editing() as AdminField | null)));
    const [deleting, setDeleting] = createSignal<AdminField | null>(null);
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const [reorderError, setReorderError] = createSignal<unknown>(null);

    const placeName = () => t(`web.studio.fields.tab.${props.form}`);
    const locales = () => fields.data()?.locales ?? ['en'];

    const applyReorder = async (nextFields: AdminField[], movedId: string) => {
        if (busy()) return;
        setBusy(true);
        setReorderError(null);
        try {
            const updated = await send<AdminFields>('PUT', '/admin/fields/order', {
                form: props.form,
                fields: nextFields.map((f) => f.id),
            });
            fields.set(updated);
            const idx = updated.fields.findIndex((f) => f.id === movedId);
            if (idx >= 0) {
                announce(t('web.studio.move.moved', { position: idx + 1, count: updated.fields.length, place: placeName() }));
                refocus(`f:${props.form}:${movedId}`);
            }
            notify({ title: t('web.studio.fields.reordered'), kind: 'success' });
        } catch (e) {
            setReorderError(e);
            const msg = problemText(e);
            if (msg) notify({ title: msg, kind: 'error' });
        } finally {
            setBusy(false);
        }
    };

    const moveByDirection = (id: string, d: Direction) => {
        const list = fields.data()?.fields ?? [];
        const at = list.findIndex((f) => f.id === id);
        if (at < 0) return;
        const to = d === 'up' ? at - 1 : d === 'down' ? at + 1 : -1;
        if (to < 0 || to >= list.length) {
            announce(t('web.studio.move.edge'));
            return;
        }
        const next = [...list];
        const [item] = next.splice(at, 1);
        next.splice(to, 0, item!);
        void applyReorder(next, id);
    };

    const dropOnto = (targetId: string, after: boolean) => {
        const raw = dragged();
        const prefix = `f:${props.form}:`;
        if (!raw || !raw.startsWith(prefix)) return;
        const sourceId = raw.slice(prefix.length);
        if (sourceId === targetId) return;
        const list = fields.data()?.fields ?? [];
        const from = list.findIndex((f) => f.id === sourceId);
        if (from < 0) return;
        const next = [...list];
        const [item] = next.splice(from, 1);
        const dest = next.findIndex((f) => f.id === targetId);
        if (dest < 0) return;
        next.splice(after ? dest + 1 : dest, 0, item!);
        void applyReorder(next, sourceId);
    };

    const deleteField = async () => {
        const target = deleting();
        if (!target || busy()) return;
        setBusy(true);
        setError(null);
        try {
            await send('DELETE', `/admin/fields/${encodeURIComponent(target.id)}`);
            await fields.reload();
            void props.lists.reload();
            setDeleting(null);
            notify({ title: t('web.studio.fields.deleted'), kind: 'success' });
        } catch (e) {
            setError(e);
        } finally {
            setBusy(false);
        }
    };

    return (
        <Waiting loaded={fields}>
            <Show when={fields.data()}>
                {(data) => (
                    <div class="stack" data-ui="fields-list" data-form={props.form}>
                        <div class="toolbar">
                            <p class="muted grow" role="status">
                                {t('web.studio.fields.count', { count: data().fields.length })}
                            </p>
                            <button
                                type="button"
                                class="button primary small"
                                data-ui="field-new"
                                onClick={() => setEditing('new')}
                            >
                                {t('web.studio.fields.new')}
                            </button>
                        </div>

                        <ProblemNote error={reorderError()} ui="fields-reorder-error" />
                        <MoveHow />

                        <Show
                            when={data().fields.length > 0}
                            fallback={<p class="muted">{t('web.studio.fields.empty')}</p>}
                        >
                            <div class="manage-wrap">
                                <div class="table-scroll">
                                    <table class="table manage-table" data-ui="fields-table">
                                        <thead>
                                            <tr>
                                                <Show when={data().fields.length > 1}>
                                                    <th scope="col">{t('web.studio.fields.order')}</th>
                                                </Show>
                                                <th scope="col">{t('web.studio.fields.field')}</th>
                                                <th scope="col">{t('web.studio.fields.type')}</th>
                                                <th scope="col">{t('web.studio.fields.shown_in')}</th>
                                                <th scope="col">{t('web.studio.fields.privacy')}</th>
                                                <th scope="col" class="end">{t('web.studio.fields.actions')}</th>
                                            </tr>
                                        </thead>
                                        <tbody>
                                            <For each={data().fields}>
                                                {(f) => {
                                                    const label = () => pickLabel(f.labels, locales(), f.name);
                                                    const actions = (): ManageAction[] => {
                                                        const list: ManageAction[] = [
                                                            { id: 'edit', label: t('web.studio.fields.edit'), icon: 'edit', ui: 'field-edit', onClick: () => setEditing(f) },
                                                        ];
                                                        if (!f.standard) {
                                                            list.push({
                                                                id: 'delete',
                                                                label: t('web.studio.fields.delete'),
                                                                icon: 'delete',
                                                                danger: true,
                                                                ui: 'field-delete',
                                                                onClick: () => {
                                                                    setError(null);
                                                                    setDeleting(f);
                                                                },
                                                            });
                                                        }
                                                        return list;
                                                    };
                                                    return (
                                                        <tr
                                                            data-ui="field-row"
                                                            data-name={f.name}
                                                            data-item={f.id}
                                                            onDragOver={(e) => {
                                                                if (dragged()?.startsWith(`f:${props.form}:`)) e.preventDefault();
                                                            }}
                                                            onDrop={(e) => {
                                                                e.preventDefault();
                                                                dropOnto(f.id, afterHalf(e, e.currentTarget));
                                                            }}
                                                        >
                                                            <Show when={data().fields.length > 1}>
                                                                <td class="nowrap" data-label={t('web.studio.fields.order')}>
                                                                    <MoveHandle
                                                                        id={`f:${props.form}:${f.id}`}
                                                                        label={t('web.studio.move.named', { name: label() })}
                                                                        moving={moving() === f.id}
                                                                        onPick={(on) => setMoving(on ? f.id : null)}
                                                                        onMove={(dir) => moveByDirection(f.id, dir)}
                                                                    />
                                                                </td>
                                                            </Show>
                                                            <td class="manage-primary-cell">
                                                                <div class="manage-cell-main">
                                                                    <ManageThumb name={label()} category="structure" />
                                                                    <div class="manage-copy">
                                                                        <div class="manage-title">{label()}</div>
                                                                        <div class="manage-sub">
                                                                            <code>{f.name}</code>{' '}
                                                                            <span class="chips">
                                                                                <Show when={f.standard}>
                                                                                    <span class="u-pill">{t('web.studio.fields.standard')}</span>
                                                                                </Show>
                                                                                <Show when={f.required}>
                                                                                    <span class="u-pill accent">{t('web.studio.fields.required')}</span>
                                                                                </Show>
                                                                                <Show when={f.unique}>
                                                                                    <span class="u-pill">{t('web.studio.fields.unique')}</span>
                                                                                </Show>
                                                                                <Show when={f.searchable}>
                                                                                    <span class="u-pill">{t('web.studio.fields.searchable')}</span>
                                                                                </Show>
                                                                                <Show when={f.rules_invalid}>
                                                                                    <span class="u-pill warn">{t('web.studio.fields.rules_invalid')}</span>
                                                                                </Show>
                                                                            </span>
                                                                        </div>
                                                                    </div>
                                                                </div>
                                                            </td>
                                                            <td data-label={t('web.studio.fields.type')}>
                                                                <div>{t(`web.studio.fields.type.${f.type}`)}</div>
                                                                <Show when={f.list}>
                                                                    <div class="muted">
                                                                        <code>{f.list}</code>
                                                                    </div>
                                                                </Show>
                                                            </td>
                                                            <td data-label={t('web.studio.fields.shown_in')}>
                                                                <Show
                                                                    when={f.displays.length > 0}
                                                                    fallback={<span class="u-pill">{t('web.studio.fields.hidden')}</span>}
                                                                >
                                                                    <ul class="chips">
                                                                        <For each={f.displays}>
                                                                            {(d) => <li class="u-pill">{t(`web.studio.fields.display.${d}`)}</li>}
                                                                        </For>
                                                                    </ul>
                                                                </Show>
                                                            </td>
                                                            <td data-label={t('web.studio.fields.privacy')}>
                                                                <div>{t(`web.studio.fields.audience.${f.audience_default}`)}</div>
                                                                <Show when={f.audience_choosable}>
                                                                    <div class="muted">{t('web.studio.fields.audience_member')}</div>
                                                                </Show>
                                                            </td>
                                                            <td class="end manage-actions-cell">
                                                                <ManageActions actions={actions()} subject={label()} />
                                                            </td>
                                                        </tr>
                                                    );
                                                }}
                                            </For>
                                        </tbody>
                                    </table>
                                </div>
                            </div>
                        </Show>

                        <FieldEditorDialog
                            open={editing() !== null}
                            form={props.form}
                            target={editingTarget()}
                            locales={locales()}
                            lists={props.lists.data()?.lists ?? []}
                            onSaved={() => {
                                setEditing(null);
                                void fields.reload();
                                void props.lists.reload();
                            }}
                            onClose={() => setEditing(null)}
                        />

                        <FormDialog
                            open={deleting() !== null}
                            title={t('web.studio.fields.delete_title')}
                            description={deleting() ? t('web.studio.fields.delete_sure', { name: deleting()!.name }) : undefined}
                            submit={t('web.studio.fields.delete')}
                            busy={busy()}
                            error={error()}
                            danger
                            ui="field-delete-confirm"
                            onSubmit={() => void deleteField()}
                            onClose={() => !busy() && setDeleting(null)}
                        >
                            <span />
                        </FormDialog>
                    </div>
                )}
            </Show>
        </Waiting>
    );
}

function FieldEditorDialog(props: {
    open: boolean;
    form: FieldForm;
    target: AdminField | null;
    locales: string[];
    lists: Schemas['AdminList'][];
    onSaved: () => void;
    onClose: () => void;
}): JSX.Element {
    const existing = () => props.target;
    const [fieldType, setFieldType] = createSignal<FieldType>('text');
    const [listKey, setListKey] = createSignal<string>('');
    const [audience, setAudience] = createSignal<FieldAudience>('public');
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const [local, setLocal] = createSignal<Record<string, string>>({});

    createEffect(
        () => [props.open, props.target] as const,
        ([isOpen, target]) => {
            if (!isOpen) return;
            setFieldType(target?.type ?? 'text');
            setListKey(target?.list ?? '');
            setAudience(target?.audience_default ?? 'public');
            setError(null);
            setLocal({});
        },
    );

    const typeChoices = () =>
        (existing() ? existing()!.types : ALL_TYPES).map((ft) => ({
            value: ft,
            label: t(`web.studio.fields.type.${ft}`),
        }));

    const listChoices = () =>
        props.lists.map((l) => ({
            value: l.key,
            label: `${pickLabel(l.labels, props.locales, l.key)} (${l.key})`,
        }));

    const audienceChoices = () =>
        ALL_AUDIENCES.map((a) => ({
            value: a,
            label: t(`web.studio.fields.audience.${a}`),
        }));

    const fieldError = (name: string) => local()[name] ?? fieldText(error(), name);

    const submit = async (form: FormData) => {
        if (busy()) return;
        const ft = fieldType();
        const text = (name: string) => String(form.get(name) ?? '').trim();
        const problems: Record<string, string> = {};

        const optNum = (name: string, opts: { integer?: boolean; min?: number; max?: number }): number | null => {
            const parsed = parseOptional(text(name), { integer: opts.integer, min: opts.min });
            if (parsed.error) {
                problems[name] = t(parsed.error);
                return null;
            }
            if (parsed.value != null && opts.max != null && parsed.value > opts.max) {
                problems[name] = t('problem.out_of_range');
                return null;
            }
            return parsed.value ?? null;
        };

        const rules: FieldRules = {
            min_length: isText(ft) ? optNum('min_length', { integer: true, min: 0, max: 2000 }) : null,
            max_length: isText(ft) ? optNum('max_length', { integer: true, min: 0, max: 2000 }) : null,
            pattern: ft === 'text' ? (text('pattern') || null) : null,
            min: isNumeric(ft) ? optNum('min', {}) : null,
            max: isNumeric(ft) ? optNum('max', {}) : null,
            integer: isNumeric(ft) ? form.get('integer') === 'on' : false,
            min_age: ft === 'date' ? optNum('min_age', { integer: true, min: 0 }) : null,
            max_age: ft === 'date' ? optNum('max_age', { integer: true, min: 0 }) : null,
            min_choices: isMulti(ft) ? optNum('min_choices', { integer: true, min: 0, max: 200 }) : null,
            max_choices: isMulti(ft) ? optNum('max_choices', { integer: true, min: 0, max: 200 }) : null,
        };

        if (isChoice(ft) && !listKey()) {
            problems.list = t('problem.required');
        }

        setLocal(problems);
        if (Object.keys(problems).length > 0) {
            setError(null);
            focusInvalid('field-form');
            return;
        }

        const displays = ALL_DISPLAYS.filter((d) => form.get(`display:${d}`) === 'on');
        const required = form.get('required') === 'on';
        const searchable = form.get('searchable') === 'on';
        const audience_choosable = form.get('audience_choosable') === 'on';

        const target = existing();
        setBusy(true);
        setError(null);
        try {
            if (!target) {
                const labels: Record<string, string> = {};
                const help: Record<string, string> = {};
                for (const loc of props.locales) {
                    const lv = text(`label:${loc}`);
                    const hv = text(`help:${loc}`);
                    if (lv) labels[loc] = lv;
                    if (hv) help[loc] = hv;
                }
                await send<AdminField>('POST', '/admin/fields', {
                    form: props.form,
                    name: text('name'),
                    type: ft,
                    list: isChoice(ft) ? listKey() : null,
                    rules,
                    required,
                    unique: canBeUnique(ft) && form.get('unique') === 'on',
                    displays,
                    visible_to: [],
                    audience_default: audience(),
                    audience_choosable,
                    searchable,
                    labels,
                    help,
                });
                notify({ title: t('web.studio.fields.created'), kind: 'success' });
            } else {
                const labels: Record<string, string | null> = {};
                const help: Record<string, string | null> = {};
                for (const loc of props.locales) {
                    const lv = text(`label:${loc}`);
                    if (lv !== (target.labels[loc] ?? '')) labels[loc] = lv || null;
                    const hv = text(`help:${loc}`);
                    if (hv !== (target.help[loc] ?? '')) help[loc] = hv || null;
                }
                const body: Record<string, unknown> = {
                    rules,
                    required,
                    displays,
                    audience_default: audience(),
                    audience_choosable,
                    searchable,
                };
                if (ft !== target.type) body.type = ft;
                if (isChoice(ft) && listKey() && listKey() !== target.list) body.list = listKey();
                if (Object.keys(labels).length > 0) body.labels = labels;
                if (Object.keys(help).length > 0) body.help = help;
                await send<AdminField>('PATCH', `/admin/fields/${encodeURIComponent(target.id)}`, body);
                notify({ title: t('web.studio.fields.saved'), kind: 'success' });
            }
            props.onSaved();
        } catch (e) {
            setError(e);
            focusInvalid('field-form');
        } finally {
            setBusy(false);
        }
    };

    const initialDisplays = () => existing()?.displays ?? (['edit', 'info'] as FieldDisplay[]);

    return (
        <FormDialog
            open={props.open}
            title={existing() ? t('web.studio.fields.edit_field', { name: existing()!.name }) : t('web.studio.fields.new')}
            submit={existing() ? t('web.studio.fields.save') : t('web.studio.fields.create')}
            busy={busy()}
            error={error()}
            ui="field-form"
            onSubmit={(form) => void submit(form)}
            onClose={() => !busy() && props.onClose()}
        >
            <Show
                when={!existing()}
                fallback={
                    <p class="muted">
                        <code>{existing()?.name ?? ''}</code> · {existing() ? t(`web.studio.fields.type.${existing()!.type}`) : ''}
                    </p>
                }
            >
                <TextField
                    name="name"
                    label={t('web.studio.fields.name')}
                    help={t('web.studio.fields.name_help')}
                    value=""
                    required
                    maxlength={32}
                    pattern="[a-z][a-z0-9_]{0,31}"
                    error={fieldError('name')}
                />
            </Show>

            <Show when={!existing() || existing()!.types.length > 1}>
                <ChoiceControl
                    id="field-type"
                    ui="field-type"
                    label={t('web.studio.fields.type')}
                    required
                    choices={typeChoices()}
                    value={fieldType()}
                    error={fieldError('type')}
                    onChange={(v) => setFieldType(v as FieldType)}
                />
            </Show>

            <Show when={isChoice(fieldType())}>
                <ChoiceControl
                    id="field-list"
                    ui="field-list"
                    label={t('web.studio.fields.list')}
                    none={t('web.studio.fields.list_choose')}
                    choices={listChoices()}
                    value={listKey()}
                    error={fieldError('list')}
                    onChange={setListKey}
                />
            </Show>

            <fieldset class="setting-group">
                <legend>{t('web.studio.fields.wording')}</legend>
                <For each={props.locales}>
                    {(loc) => (
                        <>
                            <TextField
                                name={`label:${loc}`}
                                label={t('web.studio.fields.label_locale', { locale: loc })}
                                value={existing()?.labels[loc] ?? ''}
                                maxlength={200}
                                error={fieldError(`labels.${loc}`)}
                            />
                            <TextField
                                name={`help:${loc}`}
                                label={t('web.studio.fields.help_locale', { locale: loc })}
                                value={existing()?.help[loc] ?? ''}
                                maxlength={1000}
                                error={fieldError(`help.${loc}`)}
                            />
                        </>
                    )}
                </For>
            </fieldset>

            <fieldset class="setting-group">
                <legend>{t('web.studio.fields.displays')}</legend>
                <p class="ui-help">{t('web.studio.fields.displays_help')}</p>
                <div class="field-checks">
                    <For each={ALL_DISPLAYS}>
                        {(d) => (
                            <label class="ui-field inline">
                                <input
                                    type="checkbox"
                                    name={`display:${d}`}
                                    checked={initialDisplays().includes(d)}
                                />
                                <span>{t(`web.studio.fields.display.${d}`)}</span>
                            </label>
                        )}
                    </For>
                </div>
            </fieldset>

            <div class="field-checks">
                <label class="ui-field inline">
                    <input type="checkbox" name="required" checked={existing()?.required ?? false} />
                    <span>{t('web.studio.fields.required')}</span>
                </label>
                <Show when={!existing() && canBeUnique(fieldType())}>
                    <label class="ui-field inline">
                        <input type="checkbox" name="unique" checked={false} />
                        <span>{t('web.studio.fields.unique')}</span>
                    </label>
                </Show>
                <label class="ui-field inline">
                    <input type="checkbox" name="searchable" checked={existing()?.searchable ?? false} />
                    <span>{t('web.studio.fields.searchable')}</span>
                </label>
                <label class="ui-field inline">
                    <input
                        type="checkbox"
                        name="audience_choosable"
                        checked={existing()?.audience_choosable ?? false}
                    />
                    <span>{t('web.studio.fields.audience_choosable')}</span>
                </label>
            </div>

            <ChoiceControl
                id="field-audience"
                ui="field-audience"
                label={t('web.studio.fields.audience')}
                required
                choices={audienceChoices()}
                value={audience()}
                onChange={(v) => setAudience(v as FieldAudience)}
            />

            <Show when={isText(fieldType()) || isNumeric(fieldType()) || fieldType() === 'date' || isMulti(fieldType())}>
                <fieldset class="setting-group">
                    <legend>{t('web.studio.fields.rules')}</legend>
                    <Show when={fieldError('rules')}>
                        <p class="field-error" data-ui="field-error">{fieldError('rules')}</p>
                    </Show>
                    <Show when={isText(fieldType())}>
                        <div class="field-row">
                            <TextField
                                name="min_length"
                                label={t('web.studio.fields.rule.min_length')}
                                inputmode="numeric"
                                value={existing()?.rules.min_length != null ? String(existing()!.rules.min_length) : ''}
                                error={fieldError('min_length')}
                            />
                            <TextField
                                name="max_length"
                                label={t('web.studio.fields.rule.max_length')}
                                inputmode="numeric"
                                value={existing()?.rules.max_length != null ? String(existing()!.rules.max_length) : ''}
                                error={fieldError('max_length')}
                            />
                        </div>
                        <Show when={fieldType() === 'text'}>
                            <TextField
                                name="pattern"
                                label={t('web.studio.fields.rule.pattern')}
                                maxlength={200}
                                value={existing()?.rules.pattern ?? ''}
                                error={fieldError('pattern')}
                            />
                        </Show>
                    </Show>
                    <Show when={isNumeric(fieldType())}>
                        <div class="field-row">
                            <TextField
                                name="min"
                                label={t('web.studio.fields.rule.min')}
                                inputmode="decimal"
                                value={existing()?.rules.min != null ? String(existing()!.rules.min) : ''}
                                error={fieldError('min')}
                            />
                            <TextField
                                name="max"
                                label={t('web.studio.fields.rule.max')}
                                inputmode="decimal"
                                value={existing()?.rules.max != null ? String(existing()!.rules.max) : ''}
                                error={fieldError('max')}
                            />
                        </div>
                        <label class="ui-field inline">
                            <input
                                type="checkbox"
                                name="integer"
                                checked={existing()?.rules.integer ?? false}
                            />
                            <span>{t('web.studio.fields.rule.integer')}</span>
                        </label>
                    </Show>
                    <Show when={fieldType() === 'date'}>
                        <div class="field-row">
                            <TextField
                                name="min_age"
                                label={t('web.studio.fields.rule.min_age')}
                                inputmode="numeric"
                                value={existing()?.rules.min_age != null ? String(existing()!.rules.min_age) : ''}
                                error={fieldError('min_age')}
                            />
                            <TextField
                                name="max_age"
                                label={t('web.studio.fields.rule.max_age')}
                                inputmode="numeric"
                                value={existing()?.rules.max_age != null ? String(existing()!.rules.max_age) : ''}
                                error={fieldError('max_age')}
                            />
                        </div>
                    </Show>
                    <Show when={isMulti(fieldType())}>
                        <div class="field-row">
                            <TextField
                                name="min_choices"
                                label={t('web.studio.fields.rule.min_choices')}
                                inputmode="numeric"
                                value={existing()?.rules.min_choices != null ? String(existing()!.rules.min_choices) : ''}
                                error={fieldError('min_choices')}
                            />
                            <TextField
                                name="max_choices"
                                label={t('web.studio.fields.rule.max_choices')}
                                inputmode="numeric"
                                value={existing()?.rules.max_choices != null ? String(existing()!.rules.max_choices) : ''}
                                error={fieldError('max_choices')}
                            />
                        </div>
                    </Show>
                </fieldset>
            </Show>
        </FormDialog>
    );
}
