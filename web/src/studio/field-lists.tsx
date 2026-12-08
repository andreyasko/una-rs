/**
 * Studio > Profile fields > Lists: the site's choice lists (`listFieldLists`,
 * `getFieldList`, `createFieldList`, `updateFieldList`, `deleteFieldList`,
 * `addFieldListValue`, `updateFieldListValue`, `deleteFieldListValue`,
 * `reorderFieldListValues`).
 */
import { createMemo, createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, type Schemas } from '../app/api';
import { send } from '../app/send';
import { catalog, t } from '../app/i18n';
import { notify } from '../app/notify';
import { fieldText, problemText } from '../app/problems';
import { focusInvalid, FormDialog, TextField } from './dialogs';
import { load, ProblemNote, Waiting } from './load';
import { ManageActions, ManageThumb, type ManageAction } from './manage';
import { afterHalf, announce, dragged, MoveHandle, MoveHow, refocus, type Direction } from './reorder';

type AdminList = Schemas['AdminList'];
type AdminLists = Schemas['AdminLists'];
type AdminListDetail = Schemas['AdminListDetail'];
type AdminListValue = Schemas['AdminListValue'];

const MAX_LIST_VALUES = 200;

export function pickLabel(labels: Record<string, string>, locales: string[], fallback: string): string {
    const active = catalog()?.locale;
    if (active && labels[active]) return labels[active];
    for (const loc of locales) {
        if (labels[loc]) return labels[loc];
    }
    const first = Object.values(labels).find(Boolean);
    return first || fallback;
}

function collectLabels(form: FormData, locales: string[], existing?: Record<string, string>): Record<string, string | null> {
    const out: Record<string, string | null> = {};
    for (const loc of locales) {
        const val = String(form.get(`label:${loc}`) ?? '').trim();
        if (existing) {
            const prev = existing[loc] ?? '';
            if (val !== prev) out[loc] = val || null;
        } else if (val) {
            out[loc] = val;
        }
    }
    return out;
}

export function FieldLists(props: { onChanged?: () => void }): JSX.Element {
    const lists = load(() => get<AdminLists>('/admin/fields/lists'));
    const [selectedKey, setSelectedKey] = createSignal<string | null>(null);
    const [creating, setCreating] = createSignal(false);
    const [editing, setEditing] = createSignal<AdminList | null>(null);
    const [deleting, setDeleting] = createSignal<AdminList | null>(null);
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);

    const locales = () => lists.data()?.locales ?? ['en'];

    const closeDialogs = () => {
        setCreating(false);
        setEditing(null);
        setDeleting(null);
        setError(null);
    };

    const reloadAll = async () => {
        await lists.reload();
        props.onChanged?.();
    };

    const createList = async (form: FormData) => {
        if (busy()) return;
        const key = String(form.get('key') ?? '').trim();
        const labels: Record<string, string> = {};
        for (const loc of locales()) {
            const v = String(form.get(`label:${loc}`) ?? '').trim();
            if (v) labels[loc] = v;
        }
        setBusy(true);
        setError(null);
        try {
            const created = await send<AdminListDetail>('POST', '/admin/fields/lists', { key, labels, values: [] });
            await reloadAll();
            closeDialogs();
            setSelectedKey(created.key);
            notify({ title: t('web.studio.fields.list_created'), kind: 'success' });
        } catch (e) {
            setError(e);
            focusInvalid('field-list-form');
        } finally {
            setBusy(false);
        }
    };

    const saveList = async (form: FormData) => {
        const target = editing();
        if (!target || busy()) return;
        const labels = collectLabels(form, locales(), target.labels);
        setBusy(true);
        setError(null);
        try {
            await send<AdminListDetail>('PATCH', `/admin/fields/lists/${encodeURIComponent(target.key)}`, { labels });
            await reloadAll();
            closeDialogs();
            notify({ title: t('web.studio.fields.list_saved'), kind: 'success' });
        } catch (e) {
            setError(e);
            focusInvalid('field-list-form');
        } finally {
            setBusy(false);
        }
    };

    const deleteList = async () => {
        const target = deleting();
        if (!target || busy()) return;
        setBusy(true);
        setError(null);
        try {
            await send('DELETE', `/admin/fields/lists/${encodeURIComponent(target.key)}`);
            await reloadAll();
            closeDialogs();
            notify({ title: t('web.studio.fields.list_deleted'), kind: 'success' });
        } catch (e) {
            setError(e);
        } finally {
            setBusy(false);
        }
    };

    return (
        <Show
            when={selectedKey()}
            fallback={
                <Waiting loaded={lists}>
                    <Show when={lists.data()}>
                        {(data) => (
                            <div class="stack" data-ui="field-lists">
                                <div class="toolbar">
                                    <p class="muted grow" role="status">
                                        {t('web.studio.fields.lists_count', { count: data().lists.length })}
                                    </p>
                                    <button
                                        type="button"
                                        class="button primary small"
                                        data-ui="field-list-new"
                                        onClick={() => {
                                            setError(null);
                                            setCreating(true);
                                        }}
                                    >
                                        {t('web.studio.fields.new_list')}
                                    </button>
                                </div>
                                <Show
                                    when={data().lists.length > 0}
                                    fallback={<p class="muted">{t('web.studio.fields.list_empty')}</p>}
                                >
                                    <div class="manage-wrap">
                                        <div class="table-scroll">
                                            <table class="table manage-table" data-ui="field-lists-table">
                                                <thead>
                                                    <tr>
                                                        <th scope="col">{t('web.studio.fields.list')}</th>
                                                        <th scope="col" class="num">{t('web.studio.fields.values')}</th>
                                                        <th scope="col">{t('web.studio.fields.used_by')}</th>
                                                        <th scope="col" class="end">{t('web.studio.fields.actions')}</th>
                                                    </tr>
                                                </thead>
                                                <tbody>
                                                    <For each={data().lists}>
                                                        {(list) => {
                                                            const clearing = new Set(list.being_deleted);
                                                            const label = () => pickLabel(list.labels, locales(), list.key);
                                                            const actions = (): ManageAction[] => {
                                                                const out: ManageAction[] = [
                                                                    { id: 'manage', label: t('web.studio.fields.manage'), icon: 'manage', ui: 'field-list-manage', onClick: () => setSelectedKey(list.key) },
                                                                    {
                                                                        id: 'edit',
                                                                        label: t('web.studio.fields.edit'),
                                                                        icon: 'edit',
                                                                        ui: 'field-list-edit',
                                                                        onClick: () => {
                                                                            setError(null);
                                                                            setEditing(list);
                                                                        },
                                                                    },
                                                                ];
                                                                if (!list.standard && list.used_by.length === 0) {
                                                                    out.push({
                                                                        id: 'delete',
                                                                        label: t('web.studio.fields.delete'),
                                                                        icon: 'delete',
                                                                        danger: true,
                                                                        ui: 'field-list-delete',
                                                                        onClick: () => {
                                                                            setError(null);
                                                                            setDeleting(list);
                                                                        },
                                                                    });
                                                                }
                                                                return out;
                                                            };
                                                            return (
                                                                <tr data-ui="field-list-row" data-key={list.key}>
                                                                    <td class="manage-primary-cell">
                                                                        <div class="manage-cell-main">
                                                                            <ManageThumb name={label()} category="structure" />
                                                                            <div class="manage-copy">
                                                                                <div class="manage-title">{label()}</div>
                                                                                <div class="manage-sub">
                                                                                    <code>{list.key}</code>
                                                                                    <Show when={list.standard}>
                                                                                        {' '}
                                                                                        <span class="u-pill">{t('web.studio.fields.standard')}</span>
                                                                                    </Show>
                                                                                </div>
                                                                            </div>
                                                                        </div>
                                                                    </td>
                                                                    <td class="num nowrap" data-label={t('web.studio.fields.values')}>{list.size}</td>
                                                                    <td data-label={t('web.studio.fields.used_by')}>
                                                                        <Show
                                                                            when={list.used_by.length > 0}
                                                                            fallback={<span class="muted">{t('web.studio.fields.unused')}</span>}
                                                                        >
                                                                            <ul class="chips">
                                                                                <For each={list.used_by}>
                                                                                    {(name) => (
                                                                                        <li class="u-pill">
                                                                                            <code>{name}</code>
                                                                                            <Show when={clearing.has(name)}>
                                                                                                {' '}
                                                                                                ({t('web.studio.fields.being_deleted')})
                                                                                            </Show>
                                                                                        </li>
                                                                                    )}
                                                                                </For>
                                                                            </ul>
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

                                <FormDialog
                                    open={creating() || editing() !== null}
                                    title={editing() ? t('web.studio.fields.edit_list', { key: editing()!.key }) : t('web.studio.fields.new_list')}
                                    submit={editing() ? t('web.studio.fields.save') : t('web.studio.fields.create_list')}
                                    busy={busy()}
                                    error={error()}
                                    ui="field-list-form"
                                    onSubmit={(form) => void (editing() ? saveList(form) : createList(form))}
                                    onClose={() => !busy() && closeDialogs()}
                                >
                                    <Show when={!editing()}>
                                        <TextField
                                            name="key"
                                            label={t('web.studio.fields.key')}
                                            help={t('web.studio.fields.key_help')}
                                            required
                                            maxlength={64}
                                            pattern="[A-Za-z][A-Za-z0-9_]{0,63}"
                                            error={fieldText(error(), 'key')}
                                        />
                                    </Show>
                                    <For each={locales()}>
                                        {(loc) => (
                                            <TextField
                                                name={`label:${loc}`}
                                                label={t('web.studio.fields.label_locale', { locale: loc })}
                                                value={editing()?.labels[loc] ?? ''}
                                                maxlength={200}
                                                error={fieldText(error(), `labels.${loc}`)}
                                            />
                                        )}
                                    </For>
                                </FormDialog>

                                <FormDialog
                                    open={deleting() !== null}
                                    title={t('web.studio.fields.delete_list_title')}
                                    description={deleting() ? t('web.studio.fields.delete_list_sure', { key: deleting()!.key }) : undefined}
                                    submit={t('web.studio.fields.delete')}
                                    busy={busy()}
                                    error={error()}
                                    danger
                                    ui="field-list-delete-confirm"
                                    onSubmit={() => void deleteList()}
                                    onClose={() => !busy() && closeDialogs()}
                                >
                                    <span />
                                </FormDialog>
                            </div>
                        )}
                    </Show>
                </Waiting>
            }
        >
            {(key) => (
                <ListDetail
                    listKey={key()}
                    locales={locales()}
                    onBack={() => {
                        setSelectedKey(null);
                        void reloadAll();
                    }}
                    onChanged={() => void reloadAll()}
                />
            )}
        </Show>
    );
}

function ListDetail(props: {
    listKey: string;
    locales: string[];
    onBack: () => void;
    onChanged: () => void;
}): JSX.Element {
    const detail = load(() => get<AdminListDetail>(`/admin/fields/lists/${encodeURIComponent(props.listKey)}`));
    const [filter, setFilter] = createSignal('');
    const [moving, setMoving] = createSignal<string | null>(null);
    const [adding, setAdding] = createSignal(false);
    const [editing, setEditing] = createSignal<AdminListValue | null>(null);
    const [deleting, setDeleting] = createSignal<AdminListValue | null>(null);
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const [reorderError, setReorderError] = createSignal<unknown>(null);

    const visibleValues = createMemo(() => {
        const list = detail.data()?.values ?? [];
        const q = filter().trim().toLowerCase();
        if (!q) return list;
        return list.filter(
            (v) =>
                v.value.toLowerCase().includes(q) ||
                Object.values(v.labels).some((l) => l.toLowerCase().includes(q)),
        );
    });

    const closeDialogs = () => {
        setAdding(false);
        setEditing(null);
        setDeleting(null);
        setError(null);
    };

    const applyReorder = async (nextValues: AdminListValue[], movedKey: string, placeName: string) => {
        if (busy()) return;
        setBusy(true);
        setReorderError(null);
        try {
            const updated = await send<AdminListDetail>(
                'PUT',
                `/admin/fields/lists/${encodeURIComponent(props.listKey)}/order`,
                { values: nextValues.map((v) => v.value) },
            );
            detail.set(updated);
            const idx = updated.values.findIndex((v) => v.value === movedKey);
            if (idx >= 0) {
                announce(t('web.studio.move.moved', { position: idx + 1, count: updated.values.length, place: placeName }));
                refocus(`lv:${movedKey}`);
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

    const moveByDirection = (valueKey: string, d: Direction, placeName: string) => {
        const list = detail.data()?.values ?? [];
        const at = list.findIndex((v) => v.value === valueKey);
        if (at < 0) return;
        const to = d === 'up' ? at - 1 : d === 'down' ? at + 1 : -1;
        if (to < 0 || to >= list.length) {
            announce(t('web.studio.move.edge'));
            return;
        }
        const next = [...list];
        const [item] = next.splice(at, 1);
        next.splice(to, 0, item!);
        void applyReorder(next, valueKey, placeName);
    };

    const dropOnto = (targetKey: string, after: boolean, placeName: string) => {
        const raw = dragged();
        if (!raw || !raw.startsWith('lv:')) return;
        const sourceKey = raw.slice(3);
        if (sourceKey === targetKey) return;
        const list = detail.data()?.values ?? [];
        const from = list.findIndex((v) => v.value === sourceKey);
        if (from < 0) return;
        const next = [...list];
        const [item] = next.splice(from, 1);
        const dest = next.findIndex((v) => v.value === targetKey);
        if (dest < 0) return;
        next.splice(after ? dest + 1 : dest, 0, item!);
        void applyReorder(next, sourceKey, placeName);
    };

    const addValue = async (form: FormData) => {
        if (busy()) return;
        const value = String(form.get('value') ?? '').trim();
        const labels: Record<string, string> = {};
        for (const loc of props.locales) {
            const v = String(form.get(`label:${loc}`) ?? '').trim();
            if (v) labels[loc] = v;
        }
        setBusy(true);
        setError(null);
        try {
            const updated = await send<AdminListDetail>(
                'POST',
                `/admin/fields/lists/${encodeURIComponent(props.listKey)}/values`,
                { value, labels },
            );
            detail.set(updated);
            props.onChanged();
            closeDialogs();
            notify({ title: t('web.studio.fields.value_added'), kind: 'success' });
        } catch (e) {
            setError(e);
            focusInvalid('field-value-form');
        } finally {
            setBusy(false);
        }
    };

    const saveValue = async (form: FormData) => {
        const target = editing();
        if (!target || busy()) return;
        const labels = collectLabels(form, props.locales, target.labels);
        setBusy(true);
        setError(null);
        try {
            const updated = await send<AdminListDetail>(
                'PATCH',
                `/admin/fields/lists/${encodeURIComponent(props.listKey)}/values/${encodeURIComponent(target.value)}`,
                { labels },
            );
            detail.set(updated);
            closeDialogs();
            notify({ title: t('web.studio.fields.value_saved'), kind: 'success' });
        } catch (e) {
            setError(e);
            focusInvalid('field-value-form');
        } finally {
            setBusy(false);
        }
    };

    const deleteValue = async () => {
        const target = deleting();
        if (!target || busy()) return;
        setBusy(true);
        setError(null);
        try {
            await send(
                'DELETE',
                `/admin/fields/lists/${encodeURIComponent(props.listKey)}/values/${encodeURIComponent(target.value)}`,
            );
            await detail.reload();
            props.onChanged();
            closeDialogs();
            notify({ title: t('web.studio.fields.value_deleted'), kind: 'success' });
        } catch (e) {
            setError(e);
        } finally {
            setBusy(false);
        }
    };

    return (
        <Waiting loaded={detail}>
            <Show when={detail.data()}>
                {(d) => {
                    const listName = () => pickLabel(d().labels, props.locales, d().key);
                    const full = () => d().values.length >= MAX_LIST_VALUES;
                    const canReorder = () => filter().trim().length === 0 && d().values.length > 1;
                    return (
                        <div class="stack" data-ui="field-list-detail" data-key={d().key}>
                            <div class="toolbar">
                                <button type="button" class="button small" data-ui="field-list-back" onClick={props.onBack}>
                                    {t('web.studio.fields.back_lists')}
                                </button>
                                <div class="grow">
                                    <strong>{listName()}</strong> <code>{d().key}</code>{' '}
                                    <span class="muted">
                                        {t('web.studio.fields.values_count', { count: d().values.length })}
                                    </span>
                                </div>
                                <Show when={!full()}>
                                    <button
                                        type="button"
                                        class="button primary small"
                                        data-ui="field-value-add"
                                        onClick={() => {
                                            setError(null);
                                            setAdding(true);
                                        }}
                                    >
                                        {t('web.studio.fields.add_value')}
                                    </button>
                                </Show>
                            </div>

                            <Show when={full()}>
                                <p class="muted">{t('web.studio.fields.list_full')}</p>
                            </Show>

                            <Show when={d().values.length > 10}>
                                <div class="filters">
                                    <label class="ui-field grow">
                                        <span class="ui-label">{t('web.studio.fields.filter_values')}</span>
                                        <input
                                            class="ui-input small"
                                            type="search"
                                            value={filter()}
                                            onInput={(e) => setFilter(e.currentTarget.value)}
                                            data-ui="field-values-filter"
                                        />
                                    </label>
                                </div>
                            </Show>

                            <ProblemNote error={reorderError()} ui="field-values-reorder-error" />
                            <MoveHow />

                            <Show
                                when={d().values.length > 0}
                                fallback={<p class="muted">{t('web.studio.fields.values_empty')}</p>}
                            >
                                <Show
                                    when={visibleValues().length > 0}
                                    fallback={<p class="muted">{t('web.studio.fields.no_matches')}</p>}
                                >
                                    <div class="table-scroll">
                                        <table class="table" data-ui="field-values-table">
                                            <thead>
                                                <tr>
                                                    <Show when={canReorder()}>
                                                        <th scope="col">{t('web.studio.fields.order')}</th>
                                                    </Show>
                                                    <th scope="col">{t('web.studio.fields.value')}</th>
                                                    <th scope="col">{t('web.studio.fields.wording')}</th>
                                                    <th scope="col" class="end">{t('web.studio.fields.actions')}</th>
                                                </tr>
                                            </thead>
                                            <tbody>
                                                <For each={visibleValues()}>
                                                    {(v) => (
                                                        <tr
                                                            data-ui="field-value-row"
                                                            data-item={v.value}
                                                            onDragOver={(e) => {
                                                                if (canReorder() && dragged()?.startsWith('lv:')) e.preventDefault();
                                                            }}
                                                            onDrop={(e) => {
                                                                if (!canReorder()) return;
                                                                e.preventDefault();
                                                                dropOnto(v.value, afterHalf(e, e.currentTarget), listName());
                                                            }}
                                                        >
                                                            <Show when={canReorder()}>
                                                                <td class="nowrap">
                                                                    <MoveHandle
                                                                        id={`lv:${v.value}`}
                                                                        label={t('web.studio.move.named', { name: pickLabel(v.labels, props.locales, v.value) })}
                                                                        moving={moving() === v.value}
                                                                        onPick={(on) => setMoving(on ? v.value : null)}
                                                                        onMove={(dir) => moveByDirection(v.value, dir, listName())}
                                                                    />
                                                                </td>
                                                            </Show>
                                                            <td class="nowrap">
                                                                <code>{v.value}</code>
                                                            </td>
                                                            <td>
                                                                <div class="role-title">{pickLabel(v.labels, props.locales, v.value)}</div>
                                                                <Show when={props.locales.length > 1}>
                                                                    <div class="muted">
                                                                        {props.locales
                                                                            .filter((loc) => v.labels[loc])
                                                                            .map((loc) => `${loc}: ${v.labels[loc]}`)
                                                                            .join(' · ')}
                                                                    </div>
                                                                </Show>
                                                            </td>
                                                            <td class="end manage-actions-cell">
                                                                <button
                                                                    type="button"
                                                                    class="button small"
                                                                    data-ui="field-value-edit"
                                                                    onClick={() => {
                                                                        setError(null);
                                                                        setEditing(v);
                                                                    }}
                                                                >
                                                                    {t('web.studio.fields.edit')}
                                                                </button>
                                                                <button
                                                                    type="button"
                                                                    class="button danger small"
                                                                    data-ui="field-value-delete"
                                                                    onClick={() => {
                                                                        setError(null);
                                                                        setDeleting(v);
                                                                    }}
                                                                >
                                                                    {t('web.studio.fields.delete')}
                                                                </button>
                                                            </td>
                                                        </tr>
                                                    )}
                                                </For>
                                            </tbody>
                                        </table>
                                    </div>
                                </Show>
                            </Show>

                            <FormDialog
                                open={adding() || editing() !== null}
                                title={
                                    editing()
                                        ? t('web.studio.fields.edit_value', { value: editing()!.value })
                                        : t('web.studio.fields.add_value')
                                }
                                submit={editing() ? t('web.studio.fields.save') : t('web.studio.fields.add_value')}
                                busy={busy()}
                                error={error()}
                                ui="field-value-form"
                                onSubmit={(form) => void (editing() ? saveValue(form) : addValue(form))}
                                onClose={() => !busy() && closeDialogs()}
                            >
                                <Show when={!editing()}>
                                    <TextField
                                        name="value"
                                        label={t('web.studio.fields.value')}
                                        help={t('web.studio.fields.value_help')}
                                        required
                                        maxlength={64}
                                        pattern="[A-Za-z0-9_-]{1,64}"
                                        error={fieldText(error(), 'value')}
                                    />
                                </Show>
                                <For each={props.locales}>
                                    {(loc) => (
                                        <TextField
                                            name={`label:${loc}`}
                                            label={t('web.studio.fields.label_locale', { locale: loc })}
                                            value={editing()?.labels[loc] ?? ''}
                                            maxlength={200}
                                            error={fieldText(error(), `labels.${loc}`)}
                                        />
                                    )}
                                </For>
                            </FormDialog>

                            <FormDialog
                                open={deleting() !== null}
                                title={t('web.studio.fields.delete_value_title')}
                                description={
                                    deleting()
                                        ? t('web.studio.fields.delete_value_sure', { value: deleting()!.value, key: d().key })
                                        : undefined
                                }
                                submit={t('web.studio.fields.delete')}
                                busy={busy()}
                                error={error()}
                                danger
                                ui="field-value-delete-confirm"
                                onSubmit={() => void deleteValue()}
                                onClose={() => !busy() && closeDialogs()}
                            >
                                <span />
                            </FormDialog>
                        </div>
                    );
                }}
            </Show>
        </Waiting>
    );
}
