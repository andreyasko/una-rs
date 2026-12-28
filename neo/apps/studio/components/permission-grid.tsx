'use client';

import { useState } from 'react';
import { LoadError } from './load-error';
import { Button, Card, Field, Input, Loading, Notice, Select } from './ui';
import { api, describe, type Schema } from '@/lib/api';
import { useConfirmed } from '@/lib/confirm';
import { useLoad } from '@/lib/use-load';

type Permission = Schema<'PermissionInfo'>;
type Quota = Schema<'Quota'>;

/**
 * Whether the role can hold the permission: a suspended account only what a
 * module declares for it, whatever the site grants. `admin` holds every
 * member permission by default and can be narrowed like any role; Studio's
 * parts are Studio roles', not in this grid.
 */
const canHold = (p: Permission, role: string) => role !== 'suspended' || p.default_roles.includes(role);

function quotaText(quota?: Quota | null): string {
    if (!quota) return 'no limit';
    const { count, period_secs: secs } = quota;
    if (secs === 0) return `${count} ever`;
    const period = secs % 86400 === 0 ? `${secs / 86400} d` : secs % 3600 === 0 ? `${secs / 3600} h` : `${secs} s`;
    return `${count} per ${period}`;
}

type Choice = 'default' | 'allow' | 'deny';

/**
 * The role-by-permission grid, with quotas for the selected permission. With
 * `module`, only that module's permissions; otherwise all, with a module picker.
 */
export function PermissionGrid({ module }: { module?: string }) {
    const confirmed = useConfirmed();
    const { data, error, loading, reload } = useLoad(() => api.GET('/api/v1/admin/permissions'));
    const roleList = useLoad(() => api.GET('/api/v1/admin/roles'));
    const [filter, setFilter] = useState('');
    const [picked, setPicked] = useState('');
    const [selected, setSelected] = useState<string | null>(null);
    const [saveError, setSaveError] = useState<unknown>(null);
    const [busy, setBusy] = useState(false);

    const roles = (roleList.data ?? []).map((r) => r.key);
    const only = module ?? picked;
    const modules = [...new Set((data ?? []).map((p) => p.module))].sort();
    const shown = (data ?? []).filter(
        (p) => (!only || p.module === only) && (!filter || p.key.includes(filter) || p.description.toLowerCase().includes(filter.toLowerCase())),
    );
    const current = data?.find((p) => p.key === selected);

    const grant = async (permission: string, role: string, choice: Choice, quota?: Quota | null) => {
        setBusy(true);
        setSaveError(null);
        const path = { role, permission };
        const result = await confirmed(() =>
            choice === 'default'
                ? api.DELETE('/api/v1/admin/roles/{role}/permissions/{permission}', { params: { path } })
                : api.PUT('/api/v1/admin/roles/{role}/permissions/{permission}', {
                    params: { path },
                    body: { allowed: choice === 'allow', quota: choice === 'allow' ? (quota ?? null) : null },
                }),
        );
        setBusy(false);
        if (result.error) setSaveError(result.error);
        await reload();
    };

    return (
        <>
            {saveError ? <div className="mb-4"><Notice tone="error">{describe(saveError)}</Notice></div> : null}
            {error ? (
                <LoadError error={error} />
            ) : loading && !data ? (
                <Loading />
            ) : (
                <div className="space-y-4">
                    <div className="flex flex-wrap gap-2">
                        <Input type="search" placeholder="Filter permissions" aria-label="Filter permissions" value={filter} onChange={(e) => setFilter(e.target.value)} className="max-w-xs" />
                        {!module && (
                            <Select aria-label="Module" value={picked} onChange={(e) => setPicked(e.target.value)} className="w-auto">
                                <option value="">Every module</option>
                                {modules.map((m) => (
                                    <option key={m} value={m}>{m}</option>
                                ))}
                            </Select>
                        )}
                    </div>
                    <p className="text-xs text-muted">Admins hold every permission unless you change it. Suspended accounts can hold only what a module allows them.</p>
                    {!shown.length && <p className="text-sm text-muted">{module ? 'This module declares no permissions.' : 'No permissions match.'}</p>}
                    <div className="overflow-x-auto rounded-lg border border-line bg-panel">
                        <table className="w-full text-sm">
                            <thead>
                                <tr className="border-b border-line text-left text-xs text-muted">
                                    <th scope="col" className="px-3 py-2 font-medium">Permission</th>
                                    {roles.map((role) => (
                                        <th key={role} scope="col" className="px-2 py-2 font-medium">{role}</th>
                                    ))}
                                </tr>
                            </thead>
                            <tbody className="divide-y divide-line">
                                {shown.map((p) => (
                                    <tr key={p.key} className={p.key === selected ? 'bg-bg' : undefined}>
                                        <th scope="row" className="px-3 py-2 text-left font-normal">
                                            <button type="button" onClick={() => setSelected(p.key === selected ? null : p.key)} className="text-left">
                                                <div className="font-mono text-xs text-ink hover:text-accent">{p.key}</div>
                                                <div className="text-xs text-muted">{p.description}</div>
                                            </button>
                                        </th>
                                        {roles.map((role) => {
                                            if (!canHold(p, role)) return <td key={role} className="px-2 py-2 text-xs text-muted">Not allowed</td>;
                                            const override = p.overrides[role];
                                            const byDefault = p.default_roles.includes(role);
                                            const choice: Choice = override ? (override.allowed ? 'allow' : 'deny') : 'default';
                                            const allowed = override ? override.allowed : byDefault;
                                            return (
                                                <td key={role} className="px-2 py-2">
                                                    <Select
                                                        aria-label={`${p.key} for ${role}`}
                                                        value={choice}
                                                        disabled={busy}
                                                        onChange={(e) => void grant(p.key, role, e.target.value as Choice, override?.quota)}
                                                        className={`min-w-32 text-xs ${allowed ? 'text-ok' : 'text-muted'} ${override ? 'font-semibold' : ''}`}
                                                    >
                                                        <option value="default">Default ({byDefault ? 'yes' : 'no'})</option>
                                                        <option value="allow">Allow</option>
                                                        <option value="deny">Deny</option>
                                                    </Select>
                                                </td>
                                            );
                                        })}
                                    </tr>
                                ))}
                            </tbody>
                        </table>
                    </div>
                    {current && <Quotas key={current.key} permission={current} roles={roles} busy={busy} onSave={(role, quota) => grant(current.key, role, 'allow', quota)} />}
                </div>
            )}
        </>
    );
}

/** Quotas for one permission, for the roles allowed it. */
function Quotas({ permission, roles, busy, onSave }: {
    permission: Permission;
    roles: string[];
    busy: boolean;
    onSave: (role: string, quota: Quota | null) => Promise<void>;
}) {
    const allowed = roles.filter((r) => canHold(permission, r) && (permission.overrides[r] ? permission.overrides[r].allowed : permission.default_roles.includes(r)));
    return (
        <Card className="space-y-4">
            <div>
                <h2 className="font-mono text-sm font-medium">{permission.key}</h2>
                <p className="text-sm text-muted">Module default: {quotaText(permission.default_quota)}. Setting a quota overrides the role’s grant.</p>
            </div>
            {allowed.length === 0 ? (
                <p className="text-sm text-muted">No role has this permission.</p>
            ) : (
                <ul className="space-y-3">
                    {allowed.map((role) => (
                        <QuotaRow key={role} role={role} quota={permission.overrides[role]?.quota ?? permission.default_quota ?? null} busy={busy} onSave={(q) => onSave(role, q)} />
                    ))}
                </ul>
            )}
        </Card>
    );
}

function QuotaRow({ role, quota, busy, onSave }: { role: string; quota: Quota | null; busy: boolean; onSave: (quota: Quota | null) => Promise<void> }) {
    const [count, setCount] = useState(quota ? String(quota.count) : '');
    const [hours, setHours] = useState(quota ? String(quota.period_secs / 3600) : '24');
    const submit = (event: React.FormEvent) => {
        event.preventDefault();
        void onSave(count === '' ? null : { count: Number(count), period_secs: Math.round(Number(hours) * 3600) });
    };
    return (
        <li>
            <form onSubmit={submit} className="flex flex-wrap items-end gap-3">
                <div className="w-28 pb-2 text-sm font-medium">{role}</div>
                <Field label="Uses">
                    <Input type="number" min={0} step={1} placeholder="No limit" value={count} onChange={(e) => setCount(e.target.value)} className="w-28" />
                </Field>
                <Field label="Per hours" hint="0: ever">
                    <Input type="number" min={0} step="any" value={hours} onChange={(e) => setHours(e.target.value)} className="w-24" disabled={count === ''} />
                </Field>
                <Button type="submit" disabled={busy}>Save</Button>
            </form>
        </li>
    );
}
