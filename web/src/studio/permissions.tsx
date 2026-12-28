/**
 * Studio > Permissions: what each member role may do (`listPermissions`,
 * `listRoles`), as one grid: roles as columns, permissions as rows grouped
 * by their module. A cell says whether the role holds the permission and
 * whether that is the module's default or this site's choice; pressing it
 * flips the role's hold, as an override (`setGrant`) where the flip
 * differs from the default and by dropping the override (`resetGrant`)
 * where it doesn't, so overrides exist only where the site differs.
 * Delete on a cell puts it back to the default. A permission's row header
 * opens its quotas, for the roles that hold it, in a panel after the grid
 * that takes the focus (and so the scroll) and gives it back. A quota's
 * numbers are checked before they go (a whole number of uses, at least
 * one; hours as typed, a decimal comma too) and una-rs's field errors show
 * at the field. A suspended account holds only what a module declares for it,
 * so its other cells can't be pressed.
 * "Only what this site changed" narrows the rows to the permissions the
 * site set for some role. Keyboard: ui/grid.tsx.
 */
import { createMemo, createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, type Schemas } from '../app/api';
import { send } from '../app/send';
import { has, t } from '../app/i18n';
import { notify } from '../app/notify';
import { fieldText, problemText } from '../app/problems';
import { cellProps, Grid } from '../ui/grid';
import { load, ProblemNote, Waiting } from './load';
import { parseNumber } from './numbers';

type Permission = Schemas['PermissionInfo'];
type Role = Schemas['RoleInfo'];
type Quota = Schemas['Quota'];

/** Whether the role can hold the permission: a suspended account only what is declared for it, whatever a site grants. */
const canHold = (p: Permission, role: string) => role !== 'suspended' || p.default_roles.includes(role);

export const permissionWords = (p: { key: string; description: string }) => (has(`permission.${p.key}`) ? t(`permission.${p.key}`) : p.description);

export function quotaText(q: Quota | null | undefined): string {
    if (!q) return t('web.studio.permissions.no_limit');
    if (q.period_secs === 0) return t('web.studio.permissions.quota_ever', { count: q.count });
    const hours = q.period_secs / 3600;
    return Number.isInteger(hours) ? t('web.studio.permissions.quota_hours', { count: q.count, hours }) : t('web.studio.permissions.quota_seconds', { count: q.count, seconds: q.period_secs });
}

const holdsByDefault = (p: Permission, role: string) => p.default_roles.includes(role);
const holdsNow = (p: Permission, role: string) => canHold(p, role) && (p.overrides[role] ? p.overrides[role].allowed : holdsByDefault(p, role));

export function Permissions(): JSX.Element {
    const permissions = load(() => get<Permission[]>('/admin/permissions'));
    const roles = load(() => get<Role[]>('/admin/roles'));
    const [filter, setFilter] = createSignal('');
    const [changedOnly, setChangedOnly] = createSignal(false);
    const [busy, setBusy] = createSignal<string | null>(null);
    const [error, setError] = createSignal<unknown>(null);
    /** Which write the error is about, as `permission/role`, so a quota's field error shows at its row. */
    const [errorAt, setErrorAt] = createSignal<string | null>(null);
    const [open, setOpen] = createSignal<string | null>(null);
    /** Opens a permission's quotas and moves focus to them; a second press closes them. */
    const toggleQuotas = (key: string) => {
        const next = open() === key ? null : key;
        setOpen(next);
        if (next) requestAnimationFrame(() => document.getElementById('quota-title')?.focus());
    };
    /** From the quotas back to the permission's name in the grid. */
    const backToGrid = (key: string) => {
        document.querySelector<HTMLElement>(`tr[data-permission="${CSS.escape(key)}"] [data-ui="permission-name"]`)?.focus();
    };
    const columns = createMemo(() => [...(roles.data() ?? [])].sort((a, b) => a.position - b.position));
    const shown = createMemo(() => {
        const q = filter().trim().toLowerCase();
        return (permissions.data() ?? []).filter((p) => (!changedOnly() || Object.keys(p.overrides).length > 0) && (!q || p.key.includes(q) || permissionWords(p).toLowerCase().includes(q)));
    });
    const modules = createMemo(() => {
        const by = new Map<string, Permission[]>();
        for (const p of shown()) by.set(p.module, [...(by.get(p.module) ?? []), p]);
        return [...by.entries()].sort(([a], [b]) => a.localeCompare(b));
    });
    /** Each permission's row among the grid's rows of cells. */
    const rowOf = createMemo(() => new Map(modules().flatMap(([, ps]) => ps).map((p, i) => [p.key, i])));

    const write = async (permission: string, role: string, change: { allowed: boolean; quota?: Quota | null } | 'reset') => {
        if (busy()) return;
        setBusy(`${permission}/${role}`);
        setError(null);
        setErrorAt(null);
        try {
            const path = `/admin/roles/${encodeURIComponent(role)}/permissions/${encodeURIComponent(permission)}`;
            if (change === 'reset') await send('DELETE', path);
            else await send('PUT', path, { allowed: change.allowed, quota: change.quota ?? null });
            // The rows are drawn again from the new answer: focus goes back to the same cell.
            const had = document.activeElement instanceof HTMLElement ? document.activeElement.dataset.ui : null;
            await permissions.reload();
            if (had === 'permission-cell') {
                setTimeout(() => document.querySelector<HTMLElement>(`tr[data-permission="${CSS.escape(permission)}"] [data-ui="permission-cell"][data-role="${CSS.escape(role)}"]`)?.focus(), 0);
            }
            notify({ title: t('web.saved'), kind: 'success' });
        } catch (e) {
            setError(e);
            setErrorAt(`${permission}/${role}`);
            notify({ title: problemText(e), kind: 'error' });
        } finally {
            setBusy(null);
        }
    };
    /** Flips a role's hold: an override where that differs from the default, none where it doesn't. */
    const flip = (p: Permission, role: string) => {
        if (!canHold(p, role)) return;
        const next = !holdsNow(p, role);
        return write(p.key, role, next === holdsByDefault(p, role) ? 'reset' : { allowed: next, quota: next ? p.default_quota : null });
    };
    const cellName = (p: Permission, role: Role) => {
        if (!canHold(p, role.key)) return t('web.studio.permissions.cell_fixed', { permission: permissionWords(p), role: role.title });
        const state = holdsNow(p, role.key) ? 'web.studio.permissions.allowed' : 'web.studio.permissions.denied';
        const source = p.overrides[role.key] ? 'web.studio.permissions.set_here' : 'web.studio.permissions.by_default';
        return t('web.studio.permissions.cell', { permission: permissionWords(p), role: role.title, state: t(state), source: t(source) });
    };
    return (
        <Waiting loaded={permissions}>
            <Waiting loaded={roles}>
                <section class="card" data-ui="permissions">
                    <div class="toolbar">
                        <label class="ui-field">
                            <span class="ui-label">{t('web.studio.permissions.filter')}</span>
                            <input class="ui-input small" type="search" value={filter()} onInput={(e) => setFilter(e.currentTarget.value)} data-ui="permissions-filter" />
                        </label>
                        <label class="ui-field inline changed-only">
                            <input type="checkbox" role="switch" class="ui-switch" checked={changedOnly()} onChange={(e) => setChangedOnly(e.currentTarget.checked)} data-ui="permissions-changed-only" />
                            <span class="ui-label">{t('web.studio.permissions.changed_only')}</span>
                        </label>
                        <ul class="legend muted" aria-label={t('web.studio.permissions.legend')}>
                            <li><span class="perm-mark on" aria-hidden="true">✓</span> {t('web.studio.permissions.allowed')}</li>
                            <li><span class="perm-mark" aria-hidden="true">–</span> {t('web.studio.permissions.denied')}</li>
                            <li><span class="perm-mark on override" aria-hidden="true">✓</span> {t('web.studio.permissions.set_here')}</li>
                        </ul>
                    </div>
                    <p class="muted">{t('web.studio.permissions.how')}</p>
                    <ProblemNote error={error()} />
                    <Show when={shown().length > 0} fallback={<p class="muted" data-ui="permissions-none">{changedOnly() && !filter().trim() ? t('web.studio.permissions.none_changed') : t('web.studio.permissions.none_match')}</p>}>
                        <Grid label={t('web.studio.area.permissions')} columns={columns().length + 1} ui="permission-grid">
                            <thead>
                                <tr>
                                    <th scope="col">{t('web.studio.permissions.permission')}</th>
                                    <For each={columns()}>{(r) => <th scope="col" data-role={r.key}>{r.title}</th>}</For>
                                </tr>
                            </thead>
                            <For each={modules()}>
                                {([module, ps]) => (
                                    <tbody data-module={module}>
                                        <tr class="grid-group">
                                            <th scope="rowgroup" colspan={columns().length + 1}>
                                                {has(`web.studio.module.${module}`) ? t(`web.studio.module.${module}`) : module}
                                            </th>
                                        </tr>
                                        <For each={ps}>
                                            {(p) => (
                                                <tr data-permission={p.key}>
                                                    <th scope="row">
                                                        <button
                                                            type="button"
                                                            class="perm-name"
                                                            {...cellProps(rowOf().get(p.key) ?? 0, 0)}
                                                            aria-expanded={open() === p.key ? 'true' : 'false'}
                                                            aria-controls="permission-detail"
                                                            data-ui="permission-name"
                                                            onClick={() => toggleQuotas(p.key)}
                                                        >
                                                            <code>{p.key}</code>
                                                            <span class="muted">{permissionWords(p)}</span>
                                                        </button>
                                                    </th>
                                                    <For each={columns()}>
                                                        {(r, i) => (
                                                            <td>
                                                                <button
                                                                    type="button"
                                                                    class={`perm-cell${holdsNow(p, r.key) ? ' on' : ''}${p.overrides[r.key] && canHold(p, r.key) ? ' override' : ''}`}
                                                                    {...cellProps(rowOf().get(p.key) ?? 0, i() + 1)}
                                                                    aria-label={cellName(p, r)}
                                                                    aria-disabled={busy() || !canHold(p, r.key) ? 'true' : undefined}
                                                                    data-ui="permission-cell"
                                                                    data-role={r.key}
                                                                    data-state={!canHold(p, r.key) ? 'fixed' : holdsNow(p, r.key) ? 'allowed' : 'denied'}
                                                                    data-source={p.overrides[r.key] ? 'override' : 'default'}
                                                                    onClick={() => void flip(p, r.key)}
                                                                    onKeyDown={(e) => {
                                                                        if ((e.key === 'Delete' || e.key === 'Backspace') && p.overrides[r.key]) {
                                                                            e.preventDefault();
                                                                            void write(p.key, r.key, 'reset');
                                                                        }
                                                                    }}
                                                                >
                                                                    <span aria-hidden="true">{holdsNow(p, r.key) ? '✓' : '–'}</span>
                                                                </button>
                                                            </td>
                                                        )}
                                                    </For>
                                                </tr>
                                            )}
                                        </For>
                                    </tbody>
                                )}
                            </For>
                        </Grid>
                    </Show>
                </section>
                <div id="permission-detail">
                    <Show when={(permissions.data() ?? []).find((p) => p.key === open())}>
                        {(p) => (
                            <Quotas
                                permission={p()}
                                roles={columns()}
                                busy={busy() !== null}
                                errorFor={(role) => (errorAt() === `${p().key}/${role}` ? error() : null)}
                                onSave={(role, change) => write(p().key, role, change)}
                                onBack={() => backToGrid(p().key)}
                            />
                        )}
                    </Show>
                </div>
            </Waiting>
        </Waiting>
    );
}

/** One permission's quotas, for each role holding it. */
function Quotas(props: {
    permission: Permission;
    roles: Role[];
    busy: boolean;
    errorFor: (role: string) => unknown;
    onSave: (role: string, change: { allowed: boolean; quota: Quota | null } | 'reset') => Promise<void>;
    onBack: () => void;
}): JSX.Element {
    const holders = () => props.roles.filter((r) => holdsNow(props.permission, r.key));
    return (
        <section class="card" aria-labelledby="quota-title" data-ui="quotas">
            <div class="toolbar">
                <h2 id="quota-title" class="card-title grow" tabindex="-1">
                    <code>{props.permission.key}</code>
                </h2>
                <button type="button" class="button small" data-ui="quotas-back" onClick={() => props.onBack()}>
                    {t('web.studio.permissions.back')}
                </button>
            </div>
            <p class="muted">{permissionWords(props.permission)}</p>
            <p class="muted">{t('web.studio.permissions.default_quota', { quota: quotaText(props.permission.default_quota) })}</p>
            <Show when={holders().length > 0} fallback={<p class="muted">{t('web.studio.permissions.nobody')}</p>}>
                <ul class="rows">
                    <For each={holders()}>{(r) => <QuotaRow permission={props.permission} role={r} busy={props.busy} error={props.errorFor(r.key)} onSave={(c) => props.onSave(r.key, c)} />}</For>
                </ul>
            </Show>
        </section>
    );
}

function QuotaRow(props: { permission: Permission; role: Role; busy: boolean; error: unknown; onSave: (change: { allowed: boolean; quota: Quota | null } | 'reset') => Promise<void> }): JSX.Element {
    const override = () => props.permission.overrides[props.role.key];
    const quota = () => (override() ? (override()!.quota ?? null) : (props.permission.default_quota ?? null));
    const [count, setCount] = createSignal(quota() ? String(quota()!.count) : '');
    const [hours, setHours] = createSignal(quota() ? String(quota()!.period_secs / 3600) : '24');
    const id = () => `q-${props.permission.key}-${props.role.key}`.replace(/[^a-z0-9_-]+/gi, '-');
    const [local, setLocal] = createSignal<{ count?: string; hours?: string }>({});
    // una-rs names the quota as a whole (`quota`, `invalid_quota`): its count is what that is about.
    const countError = () => local().count ?? fieldText(props.error, 'quota.count') ?? fieldText(props.error, 'quota');
    const hoursError = () => local().hours ?? fieldText(props.error, 'quota.period_secs');
    let form: HTMLFormElement | undefined;
    const submit = (e: SubmitEvent) => {
        e.preventDefault();
        if (props.busy) return;
        const n = count().trim();
        if (n === '') {
            setLocal({});
            return void props.onSave({ allowed: true, quota: null });
        }
        const uses = parseNumber(n, { integer: true, min: 1 });
        const per = parseNumber(hours(), { min: 0 });
        const problems = { count: uses.error ? t(uses.error === 'problem.out_of_range' ? 'problem.invalid_quota' : uses.error) : undefined, hours: per.error ? t(per.error) : undefined };
        setLocal(problems);
        if (uses.value === undefined || per.value === undefined) {
            requestAnimationFrame(() => form?.querySelector<HTMLElement>('[aria-invalid="true"]')?.focus());
            return;
        }
        void props.onSave({ allowed: true, quota: { count: uses.value, period_secs: Math.round(per.value * 3600) } });
    };
    return (
        <li class="row quota-row" data-ui="quota-row" data-role={props.role.key}>
            <form class="quota-form" onSubmit={submit} ref={(el: HTMLFormElement) => (form = el)} novalidate>
                <strong class="quota-role">{props.role.title}</strong>
                <span class="muted">{quotaText(quota())}{override() ? ` · ${t('web.studio.permissions.set_here')}` : ''}</span>
                <div class="ui-field">
                    <label class="ui-label" id={`${id()}-uses`} for={`${id()}-count`}>
                        {t('web.studio.permissions.uses')}
                    </label>
                    <input
                        id={`${id()}-count`}
                        class="ui-input narrow"
                        inputmode="numeric"
                        placeholder={t('web.studio.permissions.no_limit')}
                        value={count()}
                        onInput={(e) => setCount(e.currentTarget.value)}
                        aria-invalid={countError() ? 'true' : undefined}
                        aria-describedby={countError() ? `${id()}-count-error` : undefined}
                        data-ui="quota-count"
                    />
                    <Show when={countError()}>
                        <span class="field-error" id={`${id()}-count-error`} data-ui="field-error">
                            {countError()}
                        </span>
                    </Show>
                </div>
                <div class="ui-field">
                    <label class="ui-label" for={`${id()}-hours`}>
                        {t('web.studio.permissions.per_hours')}
                    </label>
                    <input
                        id={`${id()}-hours`}
                        class="ui-input narrow"
                        inputmode="decimal"
                        value={hours()}
                        onInput={(e) => setHours(e.currentTarget.value)}
                        aria-invalid={hoursError() ? 'true' : undefined}
                        aria-describedby={[`${id()}-ever`, hoursError() ? `${id()}-hours-error` : ''].filter(Boolean).join(' ')}
                        data-ui="quota-hours"
                    />
                    <span class="ui-help" id={`${id()}-ever`}>{t('web.studio.permissions.zero_ever')}</span>
                    <Show when={hoursError()}>
                        <span class="field-error" id={`${id()}-hours-error`} data-ui="field-error">
                            {hoursError()}
                        </span>
                    </Show>
                </div>
                <button type="submit" class="button small" aria-disabled={props.busy ? 'true' : undefined} data-ui="quota-save">
                    {t('web.save')}
                </button>
                <Show when={override()}>
                    <button type="button" class="button small" aria-disabled={props.busy ? 'true' : undefined} onClick={() => !props.busy && void props.onSave('reset')}>
                        {t('web.studio.permissions.reset')}
                    </button>
                </Show>
            </form>
        </li>
    );
}
