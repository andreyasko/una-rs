/**
 * Studio > Roles: the two kinds, and what members may buy of the first
 * (prices.tsx), side by side as tabs.
 *
 * - Member roles (`listRoles`; `createRole`, `updateRole`, `deleteRole`
 *   for `studio.configuration`): a table of the site's roles with what
 *   each is (built in, given by an account's standing, off), how many hold
 *   it and their storage; new and edit in a dialog, delete after a
 *   question, refused with the reason una-rs gives (`role_built_in`,
 *   `role_in_use`). The dialog has the role's words, its icon and order,
 *   its storage (megabytes as people type them, a decimal comma too: what
 *   isn't a number is said at its field and nothing is sent, as NaN would
 *   go out as "no limit"), and una-rs's field errors at their fields. What
 *   each may do is the Permissions area.
 * - Studio roles (`listStudioRoles`, `listStudioPermissions`;
 *   `createStudioRole`, `updateStudioRole`, `deleteStudioRole`, for
 *   `studio.roles`): the same grid as member permissions, with Studio's
 *   parts as rows and the roles as columns; a press gives or takes a part,
 *   changing the role as una-rs has it at that moment (read just before),
 *   so two admins' presses don't undo each other's. A role's words and
 *   order are edited in a dialog. `owner` holds every part, read only.
 */
import { createMemo, createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, type Schemas } from '../app/api';
import { send } from '../app/send';
import { has, t } from '../app/i18n';
import { notify } from '../app/notify';
import { fieldText, problemText } from '../app/problems';
import { me } from '../app/session';
import { cellProps, Grid } from '../ui/grid';
import { ChoiceControl } from '../ui/form-controls';
import { Tabs } from '../ui/tabs';
import { isOwner, may } from './access';
import { focusInvalid, FormDialog, TextField } from './dialogs';
import { load, ProblemNote, Waiting } from './load';
import { ManageActions, ManageThumb, type ManageAction } from './manage';
import { parseOptional } from './numbers';
import { RolePrices } from './prices';

type Role = Schemas['RoleInfo'];
type StudioRole = Schemas['StudioRoleInfo'];
type StudioPermission = Schemas['StudioPermissionInfo'];

const MB = 1024 * 1024;
const mb = (bytes: number | null | undefined) => (bytes == null ? '' : String(Math.round((bytes / MB) * 100) / 100));

/** una-rs's field errors, by the dialog's field names: `storage` is about all three of its fields. */
const serverField = (error: unknown, name: string): string | null => {
    const storage: Record<string, string> = { bytes: 'storage.bytes', files: 'storage.files', max_file_bytes: 'storage.max_file_bytes' };
    return fieldText(error, name) ?? (storage[name] ? (fieldText(error, storage[name]) ?? fieldText(error, 'storage')) : null);
};

export function Roles(): JSX.Element {
    // Made once: the tabs and their panels stay the same objects while the area is open.
    const tabs = [
        ...(may(me(), 'listRoles') ? [{ value: 'member', label: t('web.studio.roles.member'), panel: () => <MemberRoles /> }] : []),
        ...(may(me(), 'listStudioRoles') ? [{ value: 'studio', label: t('web.studio.roles.studio'), panel: () => <StudioRoles /> }] : []),
        ...(may(me(), 'listRolePrices') ? [{ value: 'prices', label: t('web.studio.prices.tab'), panel: () => <RolePrices /> }] : []),
    ];
    return (
        <Show when={tabs.length > 1} fallback={<>{tabs[0]?.panel()}</>}>
            <div class="card">
                <Tabs label={t('web.studio.area.roles')} tabs={tabs} />
            </div>
        </Show>
    );
}

function MemberRoles(): JSX.Element {
    const roles = load(() => get<Role[]>('/admin/roles'));
    const editable = () => may(me(), 'createRole');
    const [editing, setEditing] = createSignal<Role | 'new' | null>(null);
    const [deleting, setDeleting] = createSignal<Role | null>(null);
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const [local, setLocal] = createSignal<Record<string, string>>({});
    const sorted = createMemo(() => [...(roles.data() ?? [])].sort((a, b) => a.position - b.position));
    const close = () => {
        setEditing(null);
        setDeleting(null);
        setError(null);
        setLocal({});
    };
    const fieldError = (name: string) => local()[name] ?? serverField(error(), name);
    const run = async (change: () => Promise<unknown>, done: string) => {
        setBusy(true);
        setError(null);
        try {
            await change();
            await roles.reload();
            close();
            notify({ title: done, kind: 'success' });
        } catch (e) {
            setError(e);
            focusInvalid('role-form');
        } finally {
            setBusy(false);
        }
    };
    const save = (form: FormData) => {
        const role = editing();
        const text = (name: string) => String(form.get(name) ?? '').trim();
        // Each number as typed, or why it isn't one: nothing is sent until all of them are.
        const problems: Record<string, string> = {};
        const number = (name: string, rules: { integer?: boolean; min?: number; positive?: boolean }) => {
            const parsed = parseOptional(text(name), { integer: rules.integer, min: rules.min });
            if (parsed.error) problems[name] = t(parsed.error);
            else if (rules.positive && parsed.value === 0) problems[name] = t('problem.out_of_range');
            return parsed.value ?? null;
        };
        const megabytes = (name: string, positive = false) => {
            const n = number(name, { min: 0, positive });
            return n == null ? null : Math.round(n * MB);
        };
        const storage = { bytes: megabytes('bytes'), files: number('files', { integer: true, min: 0 }), max_file_bytes: megabytes('max_file_bytes', true) };
        const position = number('position', { integer: true, min: 0 });
        setLocal(problems);
        if (Object.keys(problems).length > 0) {
            setError(null);
            focusInvalid('role-form');
            return;
        }
        const icon = text('icon') || null;
        const common = { title: text('title'), description: text('description'), icon, storage, active: form.get('active') === 'on' };
        void run(
            () =>
                role === 'new'
                    ? send('POST', '/admin/roles', { ...common, key: text('key'), copy_from: text('copy_from') || null, position: position ?? sorted().length })
                    : send('PATCH', `/admin/roles/${encodeURIComponent((role as Role).key)}`, { ...common, ...(position == null ? {} : { position }) }),
            t('web.saved'),
        );
    };
    const limits = (r: Role) => {
        const { bytes, files, max_file_bytes } = r.storage;
        if (bytes == null && files == null && max_file_bytes == null) return t('web.studio.roles.no_limits');
        return [bytes != null ? t('web.studio.roles.mb', { mb: mb(bytes) }) : '', files != null ? t('web.studio.roles.files', { count: files }) : '', max_file_bytes != null ? t('web.studio.roles.per_file', { mb: mb(max_file_bytes) }) : '']
            .filter(Boolean)
            .join(' · ');
    };
    const current = () => {
        const r = editing();
        return r && r !== 'new' ? r : null;
    };
    return (
        <Waiting loaded={roles}>
            <div class="stack" data-ui="member-roles">
                <div class="toolbar">
                    <p class="muted grow">{t('web.studio.roles.member_about')}</p>
                    <Show when={editable()}>
                        <button type="button" class="button primary small" data-ui="role-new" onClick={() => setEditing('new')}>
                            {t('web.studio.roles.new')}
                        </button>
                    </Show>
                </div>
                <div class="manage-wrap">
                    <div class="table-scroll">
                        <table class="table manage-table" data-ui="roles-table">
                            <thead>
                                <tr>
                                    <th scope="col">{t('web.studio.roles.role')}</th>
                                    <th scope="col">{t('web.studio.roles.holders')}</th>
                                    <th scope="col">{t('web.studio.roles.storage')}</th>
                                    <Show when={editable()}>
                                        <th scope="col" class="end">
                                            <span class="visually-hidden">{t('web.studio.roles.actions')}</span>
                                        </th>
                                    </Show>
                                </tr>
                            </thead>
                            <tbody>
                                <For each={sorted()}>
                                    {(r) => {
                                        const actions = (): ManageAction[] => {
                                            const list: ManageAction[] = [
                                                { id: 'edit', label: t('web.studio.roles.edit_named', { role: r.title }), icon: 'edit', ui: 'role-edit', onClick: () => setEditing(r) },
                                            ];
                                            if (!r.system) list.push({ id: 'delete', label: t('web.studio.roles.delete_named', { role: r.title }), icon: 'delete', danger: true, ui: 'role-delete', onClick: () => setDeleting(r) });
                                            return list;
                                        };
                                        return (
                                            <tr data-role={r.key}>
                                                <th scope="row" class="manage-primary-cell">
                                                    <div class="manage-cell-main">
                                                        <ManageThumb name={r.title} category="actors" />
                                                        <div class="manage-copy">
                                                            <div class="manage-title">
                                                                {r.title} <code class="muted">{r.key}</code>
                                                            </div>
                                                            <div class="manage-sub">
                                                                <span class="chips">
                                                                    <Show when={r.system}><span class="u-pill">{t('web.studio.roles.built_in')}</span></Show>
                                                                    <Show when={!r.assignable}><span class="u-pill accent">{t('web.studio.roles.by_standing')}</span></Show>
                                                                    <Show when={!r.active}><span class="u-pill warn">{t('web.studio.roles.off')}</span></Show>
                                                                </span>
                                                                <Show when={r.description}><span> {r.description}</span></Show>
                                                            </div>
                                                        </div>
                                                    </div>
                                                </th>
                                                <td class="num" data-label={t('web.studio.roles.holders')}>{r.holders}</td>
                                                <td class="muted" data-label={t('web.studio.roles.storage')}>{limits(r)}</td>
                                                <Show when={editable()}>
                                                    <td class="end manage-actions-cell">
                                                        <ManageActions actions={actions()} subject={r.title} />
                                                    </td>
                                                </Show>
                                            </tr>
                                        );
                                    }}
                                </For>
                            </tbody>
                        </table>
                    </div>
                </div>
            </div>
            <FormDialog
                open={editing() !== null}
                title={editing() === 'new' ? t('web.studio.roles.new') : t('web.studio.roles.edit_named', { role: current()?.title ?? '' })}
                submit={editing() === 'new' ? t('web.studio.roles.create') : t('web.save')}
                busy={busy()}
                error={error()}
                onSubmit={save}
                onClose={close}
                ui="role-form"
            >
                <Show when={editing() === 'new'}>
                    <TextField name="key" label={t('web.studio.roles.key')} help={t('web.studio.roles.key_help')} required maxlength={32} pattern="[a-z][a-z0-9_]*" error={fieldError('key')} />
                </Show>
                <TextField name="title" label={t('web.studio.roles.title')} value={current()?.title} required maxlength={100} error={fieldError('title')} />
                <TextField name="description" label={t('web.studio.roles.description')} value={current()?.description} maxlength={500} error={fieldError('description')} />
                <div class="field-row">
                    <TextField name="icon" label={t('web.studio.roles.icon')} help={t('web.studio.roles.icon_help')} value={current()?.icon ?? ''} maxlength={64} error={fieldError('icon')} />
                    <TextField
                        name="position"
                        label={t('web.studio.roles.order')}
                        help={t('web.studio.roles.order_help')}
                        value={current() ? String(current()!.position) : ''}
                        inputmode="numeric"
                        error={fieldError('position')}
                    />
                </div>
                <Show when={editing() === 'new'}>
                    <ChoiceControl
                        id="role-copy-from"
                        name="copy_from"
                        ui="role-copy-from"
                        label={t('web.studio.roles.copy_from')}
                        none={t('web.studio.roles.copy_nothing')}
                        choices={sorted()
                            .filter((r) => r.key !== 'admin')
                            .map((r) => ({ value: r.key, label: r.title }))}
                        initial={sorted().some((r) => r.key === 'member') ? 'member' : ''}
                    />
                </Show>
                <fieldset class="setting-group">
                    <legend>{t('web.studio.roles.storage_each')}</legend>
                    <p class="ui-help">{t('web.studio.roles.storage_help')}</p>
                    <div class="field-row">
                        <TextField name="bytes" label={t('web.studio.roles.total_mb')} value={mb(current()?.storage.bytes)} inputmode="decimal" error={fieldError('bytes')} />
                        <TextField
                            name="files"
                            label={t('web.studio.roles.file_count')}
                            value={current()?.storage.files == null ? '' : String(current()!.storage.files)}
                            inputmode="numeric"
                            error={fieldError('files')}
                        />
                        <TextField name="max_file_bytes" label={t('web.studio.roles.largest_mb')} value={mb(current()?.storage.max_file_bytes)} inputmode="decimal" error={fieldError('max_file_bytes')} />
                    </div>
                </fieldset>
                <label class="ui-field inline">
                    <input type="checkbox" role="switch" class="ui-switch" name="active" checked={current()?.active ?? true} />
                    <span class="ui-label">{t('web.studio.roles.can_be_given')}</span>
                </label>
            </FormDialog>
            <FormDialog
                open={deleting() !== null}
                title={t('web.studio.roles.delete_named', { role: deleting()?.title ?? '' })}
                description={deleting() && deleting()!.holders > 0 ? t('web.studio.roles.delete_held', { count: deleting()!.holders }) : t('web.studio.roles.delete_sure')}
                submit={t('web.studio.roles.delete')}
                danger
                busy={busy()}
                error={error()}
                onSubmit={() => {
                    const r = deleting();
                    if (r) void run(() => send('DELETE', `/admin/roles/${encodeURIComponent(r.key)}`), t('web.studio.roles.deleted'));
                }}
                onClose={close}
                ui="role-delete-form"
            >
                <></>
            </FormDialog>
        </Waiting>
    );
}

export const partWords = (p: StudioPermission) => (has(`permission.${p.key}`) ? t(`permission.${p.key}`) : p.key);
export const partAbout = (p: StudioPermission) => (has(`permission.${p.key}.about`) ? t(`permission.${p.key}.about`) : p.description);

function StudioRoles(): JSX.Element {
    const roles = load(() => get<StudioRole[]>('/admin/studio/roles'));
    const parts = load(() => get<StudioPermission[]>('/admin/studio/permissions'));
    const [editing, setEditing] = createSignal<StudioRole | 'new' | null>(null);
    const [deleting, setDeleting] = createSignal<StudioRole | null>(null);
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const [local, setLocal] = createSignal<Record<string, string>>({});
    const [gridError, setGridError] = createSignal<unknown>(null);
    const sorted = createMemo(() => [...(roles.data() ?? [])].sort((a, b) => a.position - b.position));
    const close = () => {
        setEditing(null);
        setDeleting(null);
        setError(null);
        setLocal({});
    };
    const fieldError = (name: string) => local()[name] ?? fieldText(error(), name);
    const current = () => {
        const r = editing();
        return r && r !== 'new' ? r : null;
    };
    const run = async (change: () => Promise<unknown>, done: string) => {
        setBusy(true);
        setError(null);
        try {
            await change();
            await roles.reload();
            close();
            notify({ title: done, kind: 'success' });
        } catch (e) {
            setError(e);
            focusInvalid('studio-role-form');
        } finally {
            setBusy(false);
        }
    };
    const toggle = async (role: StudioRole, part: string) => {
        if (busy() || role.key === 'owner') return;
        // What the press means is what it showed: give the part, or take it. The list it changes is the one
        // una-rs has now, read just before, so a part another admin gave meanwhile stays.
        const give = !role.permissions.includes(part);
        setBusy(true);
        setGridError(null);
        try {
            const now = (await get<StudioRole[]>('/admin/studio/roles')).find((r) => r.key === role.key)?.permissions ?? role.permissions;
            const next = give ? [...new Set([...now, part])] : now.filter((p) => p !== part);
            await send('PATCH', `/admin/studio/roles/${encodeURIComponent(role.key)}`, { permissions: next });
            await roles.reload();
            setTimeout(() => document.querySelector<HTMLElement>(`[data-ui="studio-cell"][data-role="${CSS.escape(role.key)}"][data-part="${CSS.escape(part)}"]`)?.focus(), 0);
            notify({ title: t('web.saved'), kind: 'success' });
        } catch (e) {
            setGridError(e);
            notify({ title: problemText(e), kind: 'error' });
        } finally {
            setBusy(false);
        }
    };
    return (
        <Waiting loaded={roles}>
            <Waiting loaded={parts}>
                <div class="stack" data-ui="studio-roles">
                    <div class="toolbar">
                        <p class="muted grow">{t('web.studio.roles.studio_about')}</p>
                        <button type="button" class="button primary small" data-ui="studio-role-new" onClick={() => setEditing('new')}>
                            {t('web.studio.roles.new_studio')}
                        </button>
                    </div>
                    <ProblemNote error={gridError()} />
                    <Grid label={t('web.studio.roles.studio')} columns={sorted().length + 1} ui="studio-grid">
                        <thead>
                            <tr>
                                <th scope="col">{t('web.studio.roles.part')}</th>
                                <For each={sorted()}>
                                    {(r) => (
                                        <th scope="col" data-role={r.key}>
                                            <span class="block">{r.title}</span>
                                            <small class="muted">{t('web.studio.roles.holders_count', { count: r.holders })}</small>
                                            {/* How `owner` is named and placed is the owners' to change (una-rs: owners_only). */}
                                            <Show when={r.key !== 'owner' || isOwner(me())}>
                                                <button type="button" class="button small" data-ui="studio-role-edit" aria-label={t('web.studio.roles.edit_named', { role: r.title })} onClick={() => setEditing(r)}>
                                                    {t('web.studio.roles.edit')}
                                                </button>
                                            </Show>
                                            <Show when={!r.system}>
                                                <button type="button" class="button small" data-ui="studio-role-delete" aria-label={t('web.studio.roles.delete_named', { role: r.title })} onClick={() => setDeleting(r)}>
                                                    {t('web.studio.roles.delete')}
                                                </button>
                                            </Show>
                                        </th>
                                    )}
                                </For>
                            </tr>
                        </thead>
                        <tbody>
                            <For each={parts.data() ?? []}>
                                {(p, row) => (
                                    <tr data-part={p.key}>
                                        <th scope="row">
                                            <span {...cellProps(row(), 0)} class="perm-name" data-ui="part-name">
                                                <strong>{partWords(p)}</strong>
                                                <span class="muted">{partAbout(p)}</span>
                                            </span>
                                        </th>
                                        <For each={sorted()}>
                                            {(r, col) => {
                                                const on = () => r.key === 'owner' || r.permissions.includes(p.key);
                                                return (
                                                    <td>
                                                        <button
                                                            type="button"
                                                            class={`perm-cell${on() ? ' on' : ''}`}
                                                            {...cellProps(row(), col() + 1)}
                                                            aria-pressed={on() ? 'true' : 'false'}
                                                            aria-disabled={r.key === 'owner' || busy() ? 'true' : undefined}
                                                            aria-label={t(r.key === 'owner' ? 'web.studio.roles.owner_cell' : 'web.studio.roles.part_cell', { part: partWords(p), role: r.title })}
                                                            data-ui="studio-cell"
                                                            data-role={r.key}
                                                            data-part={p.key}
                                                            onClick={() => void toggle(r, p.key)}
                                                        >
                                                            <span aria-hidden="true">{on() ? '✓' : '–'}</span>
                                                        </button>
                                                    </td>
                                                );
                                            }}
                                        </For>
                                    </tr>
                                )}
                            </For>
                        </tbody>
                    </Grid>
                    <p class="muted">{t('web.studio.roles.owner_note')}</p>
                </div>
                <FormDialog
                    open={editing() !== null}
                    title={editing() === 'new' ? t('web.studio.roles.new_studio') : t('web.studio.roles.edit_named', { role: current()?.title ?? '' })}
                    submit={editing() === 'new' ? t('web.studio.roles.create') : t('web.save')}
                    busy={busy()}
                    error={error()}
                    onSubmit={(form) => {
                        const text = (name: string) => String(form.get(name) ?? '').trim();
                        const order = parseOptional(text('position'), { integer: true, min: 0 });
                        setLocal(order.error ? { position: t(order.error) } : {});
                        if (order.error) {
                            setError(null);
                            focusInvalid('studio-role-form');
                            return;
                        }
                        const words = { title: text('title'), description: text('description') };
                        const role = editing();
                        if (role === 'new') {
                            const permissions = (parts.data() ?? []).map((p) => p.key).filter((k) => form.get(`part:${k}`) === 'on');
                            void run(() => send('POST', '/admin/studio/roles', { key: text('key'), ...words, permissions, position: order.value ?? sorted().length }), t('web.saved'));
                        } else if (role) {
                            void run(() => send('PATCH', `/admin/studio/roles/${encodeURIComponent(role.key)}`, { ...words, ...(order.value == null ? {} : { position: order.value }) }), t('web.saved'));
                        }
                    }}
                    onClose={close}
                    ui="studio-role-form"
                >
                    <Show when={editing() === 'new'}>
                        <TextField name="key" label={t('web.studio.roles.key')} help={t('web.studio.roles.key_help')} required maxlength={32} pattern="[a-z][a-z0-9_]*" error={fieldError('key')} />
                    </Show>
                    <TextField name="title" label={t('web.studio.roles.title')} value={current()?.title} required maxlength={100} error={fieldError('title')} />
                    <TextField name="description" label={t('web.studio.roles.description')} value={current()?.description} maxlength={500} error={fieldError('description')} />
                    <TextField
                        name="position"
                        label={t('web.studio.roles.order')}
                        help={t('web.studio.roles.order_help')}
                        value={current() ? String(current()!.position) : ''}
                        inputmode="numeric"
                        error={fieldError('position')}
                    />
                    <Show when={editing() === 'new'}>
                        <fieldset class="setting-group">
                            <legend>{t('web.studio.roles.parts')}</legend>
                            <For each={parts.data() ?? []}>
                                {(p) => (
                                    <label class="ui-field inline">
                                        <input type="checkbox" name={`part:${p.key}`} />
                                        <span class="ui-label">{partWords(p)}</span>
                                    </label>
                                )}
                            </For>
                        </fieldset>
                    </Show>
                </FormDialog>
                <FormDialog
                    open={deleting() !== null}
                    title={t('web.studio.roles.delete_named', { role: deleting()?.title ?? '' })}
                    description={deleting() && deleting()!.holders > 0 ? t('web.studio.roles.delete_held', { count: deleting()!.holders }) : t('web.studio.roles.delete_sure')}
                    submit={t('web.studio.roles.delete')}
                    danger
                    busy={busy()}
                    error={error()}
                    onSubmit={() => {
                        const r = deleting();
                        if (r) void run(() => send('DELETE', `/admin/studio/roles/${encodeURIComponent(r.key)}`), t('web.studio.roles.deleted'));
                    }}
                    onClose={close}
                    ui="studio-role-delete-form"
                >
                    <></>
                </FormDialog>
            </Waiting>
        </Waiting>
    );
}
