/**
 * Studio > Permissions: what each member role may do (`listPermissions`,
 * `listRoles`), as one grid: roles as columns, permissions as rows grouped
 * by their module. A cell says whether the role holds the permission and
 * whether that is the module's default or this site's choice; pressing it
 * flips the role's hold, as an override (`setGrant`) where the flip
 * differs from the default and by dropping the override (`resetGrant`)
 * where it doesn't, so overrides exist only where the site differs.
 * Delete on a cell puts it back to the default. A permission's row header
 * opens its quotas, for the roles that hold it. Suspended accounts hold
 * nothing, so they have no column. Keyboard: ui/grid.tsx.
 */
import { createMemo, createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, send, type Schemas } from '../app/api';
import { has, t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { cellProps, Grid } from '../ui/grid';
import { load, ProblemNote, Waiting } from './load';

type Permission = Schemas['PermissionInfo'];
type Role = Schemas['RoleInfo'];
type Quota = Schemas['Quota'];

/** Roles that hold nothing, whatever the grid says: no column. */
const NO_COLUMN = new Set(['suspended']);

export const permissionWords = (p: { key: string; description: string }) => (has(`permission.${p.key}`) ? t(`permission.${p.key}`) : p.description);

export function quotaText(q: Quota | null | undefined): string {
    if (!q) return t('web.studio.permissions.no_limit');
    if (q.period_secs === 0) return t('web.studio.permissions.quota_ever', { count: q.count });
    const hours = q.period_secs / 3600;
    return Number.isInteger(hours) ? t('web.studio.permissions.quota_hours', { count: q.count, hours }) : t('web.studio.permissions.quota_seconds', { count: q.count, seconds: q.period_secs });
}

const holdsByDefault = (p: Permission, role: string) => p.default_roles.includes(role);
const holdsNow = (p: Permission, role: string) => (p.overrides[role] ? p.overrides[role].allowed : holdsByDefault(p, role));

export function Permissions(): JSX.Element {
    const permissions = load(() => get<Permission[]>('/admin/permissions'));
    const roles = load(() => get<Role[]>('/admin/roles'));
    const [filter, setFilter] = createSignal('');
    const [busy, setBusy] = createSignal<string | null>(null);
    const [error, setError] = createSignal<unknown>(null);
    const [open, setOpen] = createSignal<string | null>(null);
    const columns = createMemo(() => [...(roles.data() ?? [])].filter((r) => !NO_COLUMN.has(r.key)).sort((a, b) => a.position - b.position));
    const shown = createMemo(() => {
        const q = filter().trim().toLowerCase();
        return (permissions.data() ?? []).filter((p) => !q || p.key.includes(q) || permissionWords(p).toLowerCase().includes(q));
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
            notify({ title: problemText(e), kind: 'error' });
        } finally {
            setBusy(null);
        }
    };
    /** Flips a role's hold: an override where that differs from the default, none where it doesn't. */
    const flip = (p: Permission, role: string) => {
        const next = !holdsNow(p, role);
        return write(p.key, role, next === holdsByDefault(p, role) ? 'reset' : { allowed: next, quota: next ? p.default_quota : null });
    };
    const cellName = (p: Permission, role: Role) => {
        const state = holdsNow(p, role.key) ? 'web.studio.permissions.allowed' : 'web.studio.permissions.denied';
        const source = p.overrides[role.key] ? 'web.studio.permissions.set_here' : 'web.studio.permissions.by_default';
        return t('web.studio.permissions.cell', { permission: p.key, role: role.title, state: t(state), source: t(source) });
    };
    return (
        <Waiting loaded={permissions}>
            <Waiting loaded={roles}>
                <section class="card" data-ui="permissions">
                    <div class="toolbar">
                        <label class="ui-field">
                            <span class="ui-label">{t('web.studio.permissions.filter')}</span>
                            <input class="ui-input" type="search" value={filter()} onInput={(e) => setFilter(e.currentTarget.value)} data-ui="permissions-filter" />
                        </label>
                        <ul class="legend muted" aria-label={t('web.studio.permissions.legend')}>
                            <li><span class="perm-mark on" aria-hidden="true">✓</span> {t('web.studio.permissions.allowed')}</li>
                            <li><span class="perm-mark" aria-hidden="true">–</span> {t('web.studio.permissions.denied')}</li>
                            <li><span class="perm-mark on override" aria-hidden="true">✓</span> {t('web.studio.permissions.set_here')}</li>
                        </ul>
                    </div>
                    <p class="muted">{t('web.studio.permissions.how')}</p>
                    <ProblemNote error={error()} />
                    <Show when={shown().length > 0} fallback={<p class="muted">{t('web.studio.permissions.none_match')}</p>}>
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
                                                            onClick={() => setOpen(open() === p.key ? null : p.key)}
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
                                                                    class={`perm-cell${holdsNow(p, r.key) ? ' on' : ''}${p.overrides[r.key] ? ' override' : ''}`}
                                                                    {...cellProps(rowOf().get(p.key) ?? 0, i() + 1)}
                                                                    aria-label={cellName(p, r)}
                                                                    aria-disabled={busy() ? 'true' : undefined}
                                                                    data-ui="permission-cell"
                                                                    data-role={r.key}
                                                                    data-state={holdsNow(p, r.key) ? 'allowed' : 'denied'}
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
                        {(p) => <Quotas permission={p()} roles={columns()} busy={busy() !== null} onSave={(role, change) => write(p().key, role, change)} />}
                    </Show>
                </div>
            </Waiting>
        </Waiting>
    );
}

/** One permission's quotas, for each role holding it. */
function Quotas(props: { permission: Permission; roles: Role[]; busy: boolean; onSave: (role: string, change: { allowed: boolean; quota: Quota | null } | 'reset') => Promise<void> }): JSX.Element {
    const holders = () => props.roles.filter((r) => holdsNow(props.permission, r.key));
    return (
        <section class="card" aria-labelledby="quota-title" data-ui="quotas">
            <h2 id="quota-title" class="card-title">
                <code>{props.permission.key}</code>
            </h2>
            <p class="muted">{permissionWords(props.permission)}</p>
            <p class="muted">{t('web.studio.permissions.default_quota', { quota: quotaText(props.permission.default_quota) })}</p>
            <Show when={holders().length > 0} fallback={<p class="muted">{t('web.studio.permissions.nobody')}</p>}>
                <ul class="rows">
                    <For each={holders()}>{(r) => <QuotaRow permission={props.permission} role={r} busy={props.busy} onSave={(c) => props.onSave(r.key, c)} />}</For>
                </ul>
            </Show>
        </section>
    );
}

function QuotaRow(props: { permission: Permission; role: Role; busy: boolean; onSave: (change: { allowed: boolean; quota: Quota | null } | 'reset') => Promise<void> }): JSX.Element {
    const override = () => props.permission.overrides[props.role.key];
    const quota = () => (override() ? (override()!.quota ?? null) : (props.permission.default_quota ?? null));
    const [count, setCount] = createSignal(quota() ? String(quota()!.count) : '');
    const [hours, setHours] = createSignal(quota() ? String(quota()!.period_secs / 3600) : '24');
    const id = () => `q-${props.permission.key}-${props.role.key}`.replace(/[^a-z0-9_-]+/gi, '-');
    const submit = (e: SubmitEvent) => {
        e.preventDefault();
        if (props.busy) return;
        const n = count().trim();
        const h = Number(hours());
        const q = n === '' ? null : { count: Math.max(0, Math.round(Number(n))), period_secs: Math.max(0, Math.round((Number.isFinite(h) ? h : 0) * 3600)) };
        void props.onSave({ allowed: true, quota: q });
    };
    return (
        <li class="row quota-row" data-ui="quota-row" data-role={props.role.key}>
            <form class="quota-form" onSubmit={submit}>
                <strong class="quota-role">{props.role.title}</strong>
                <span class="muted">{quotaText(quota())}{override() ? ` · ${t('web.studio.permissions.set_here')}` : ''}</span>
                <label class="ui-field">
                    <span class="ui-label" id={`${id()}-uses`}>{t('web.studio.permissions.uses')}</span>
                    <input class="ui-input narrow" inputmode="numeric" placeholder={t('web.studio.permissions.no_limit')} value={count()} onInput={(e) => setCount(e.currentTarget.value)} data-ui="quota-count" />
                </label>
                <label class="ui-field">
                    <span class="ui-label">{t('web.studio.permissions.per_hours')}</span>
                    <input class="ui-input narrow" inputmode="decimal" value={hours()} onInput={(e) => setHours(e.currentTarget.value)} aria-describedby={`${id()}-ever`} data-ui="quota-hours" />
                    <span class="ui-help" id={`${id()}-ever`}>{t('web.studio.permissions.zero_ever')}</span>
                </label>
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
