'use client';

import { useState, type FormEvent } from 'react';
import { LoadError } from '@/components/load-error';
import { Button, Card, Field, Input, Loading, Notice, PageHeader, Select, Time } from '@/components/ui';
import { api, describe, type Schema } from '@/lib/api';
import { useConfirmed } from '@/lib/confirm';
import { useSession } from '@/lib/session';
import { useLoad } from '@/lib/use-load';

type Account = Schema<'AdminAccount'>;
type Role = Schema<'RoleInfo'>;

export default function AccountsPage() {
    const [query, setQuery] = useState('');
    const [search, setSearch] = useState<{ q?: string; role?: string }>({});
    const [cursor, setCursor] = useState<string | undefined>(undefined);
    const roles = useLoad(() => api.GET('/api/v1/admin/roles'), []);
    const { data, error, loading, reload } = useLoad(
        () => api.GET('/api/v1/admin/accounts', { params: { query: { ...search, cursor, limit: 25 } } }),
        [search, cursor],
    );
    const assignable = (roles.data ?? []).filter((r) => r.assignable);

    const submit = (event: FormEvent) => {
        event.preventDefault();
        setCursor(undefined);
        setSearch({ ...search, q: query.trim() || undefined });
    };
    const changed = async () => {
        await Promise.all([reload(), roles.reload()]);
    };

    return (
        <>
            <PageHeader title="Accounts" description="Find an account and give roles, such as moderator or admin, to one of its profiles or to the whole account." />
            <form onSubmit={submit} className="mb-4 flex flex-wrap items-end gap-3">
                <div className="min-w-64 flex-1">
                    <Field label="Email or @handle">
                        <Input value={query} onChange={(e) => setQuery(e.target.value)} placeholder="name@example.com" />
                    </Field>
                </div>
                <Field label="Role">
                    <Select
                        value={search.role ?? ''}
                        onChange={(e) => {
                            setCursor(undefined);
                            setSearch({ ...search, role: e.target.value || undefined });
                        }}
                    >
                        <option value="">Any</option>
                        {assignable.map((role) => (
                            <option key={role.key} value={role.key}>{`${role.key} (${role.holders})`}</option>
                        ))}
                    </Select>
                </Field>
                <Button type="submit" tone="primary">Search</Button>
            </form>
            {search.q && search.role ? <p className="mb-3 text-xs text-muted">Searching by email or handle ignores the role.</p> : null}
            {error ? (
                <LoadError error={error} />
            ) : loading && !data ? (
                <Loading />
            ) : !data?.items.length ? (
                <p className="text-sm text-muted">No accounts match.</p>
            ) : (
                <div className="space-y-3">
                    {data.items.map((account) => (
                        <AccountCard key={account.id} account={account} roles={assignable} onChanged={changed} />
                    ))}
                    {data.next_cursor && <Button onClick={() => setCursor(data.next_cursor ?? undefined)} disabled={loading}>Older accounts</Button>}
                </div>
            )}
        </>
    );
}

function AccountCard({ account, roles, onChanged }: { account: Account; roles: Role[]; onChanged: () => Promise<void> }) {
    const { me } = useSession();
    const confirmed = useConfirmed();
    // '' is the account itself, whichever profile it acts as; else a profile's id.
    const [holder, setHolder] = useState('');
    const [role, setRole] = useState('');
    const [until, setUntil] = useState('');
    const [busy, setBusy] = useState(false);
    const [problem, setProblem] = useState<unknown>(null);
    const heldBy = holder ? (account.profiles.find((p) => p.id === holder)?.roles ?? []) : account.roles;
    const held = new Set(heldBy.map((r) => r.role));
    const choices = roles.filter((r) => !held.has(r.key));
    const path = (key: string) => ({ id: account.id, role: key });

    const run = async (change: () => Promise<{ error?: unknown }>) => {
        setBusy(true);
        setProblem(null);
        const { error } = await confirmed(change);
        setBusy(false);
        if (error) return setProblem(error);
        await onChanged();
    };
    const grant = () =>
        run(async () => {
            const result = await api.PUT('/api/v1/admin/accounts/{id}/roles/{role}', {
                params: { path: path(role) },
                body: { expires_at: until ? new Date(until).toISOString() : null, profile: holder || null },
            });
            if (!result.error) {
                setRole('');
                setUntil('');
            }
            return result;
        });
    // From one profile, or from the account's own grant alone: without
    // either the API takes the role from the account and every profile.
    const revoke = (key: string, profile?: string) =>
        run(() =>
            api.DELETE('/api/v1/admin/accounts/{id}/roles/{role}', {
                params: { path: path(key), query: profile ? { profile } : { account_only: true } },
            }),
        );
    const self = me?.account?.id === account.id;

    return (
        <Card className="space-y-3">
            <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1">
                <span className="font-medium">{account.display_name ?? 'No profile'}</span>
                {account.handle && <span className="text-sm text-muted">@{account.handle}</span>}
                <span className="text-sm">{account.email}</span>
                {!account.email_verified && <span className="rounded bg-bg px-1.5 py-0.5 text-xs">email not confirmed</span>}
                {account.status !== 'active' && <span className="rounded bg-bg px-1.5 py-0.5 text-xs">{account.status}</span>}
                <span className="ml-auto text-xs text-muted">Joined <Time iso={account.created_at} /></span>
            </div>
            <HeldRoles
                label="Whole account"
                hint="Held whichever profile it acts as."
                roles={account.roles}
                busy={busy}
                keeps={(r) => self && r === 'admin'}
                onRevoke={(r) => void revoke(r)}
            />
            {account.profiles.map((profile) => (
                <HeldRoles
                    key={profile.id}
                    label={`${profile.display_name}${profile.handle ? ` @${profile.handle}` : ''}`}
                    hint={profile.status === 'active' ? profile.kind : `${profile.kind}, ${profile.status}`}
                    roles={profile.roles}
                    busy={busy}
                    keeps={(r) => self && r === 'admin'}
                    onRevoke={(r) => void revoke(r, profile.id)}
                />
            ))}
            <form
                className="flex flex-wrap items-end gap-2"
                onSubmit={(event) => {
                    event.preventDefault();
                    if (role) void grant();
                }}
            >
                <Field label="Give to">
                    <Select
                        value={holder}
                        onChange={(e) => {
                            setHolder(e.target.value);
                            setRole('');
                        }}
                    >
                        <option value="">The whole account</option>
                        {account.profiles.map((profile) => (
                            <option key={profile.id} value={profile.id}>
                                {profile.display_name}
                            </option>
                        ))}
                    </Select>
                </Field>
                <Field label="Add a role">
                    <Select value={role} onChange={(e) => setRole(e.target.value)} disabled={!choices.length}>
                        <option value="">Choose…</option>
                        {choices.map((r) => (
                            <option key={r.key} value={r.key}>{r.key}</option>
                        ))}
                    </Select>
                </Field>
                <Field label="Until (optional)">
                    <Input type="datetime-local" value={until} onChange={(e) => setUntil(e.target.value)} />
                </Field>
                <Button type="submit" tone="primary" disabled={!role || busy}>Add</Button>
            </form>
            {problem ? <Notice tone="error">{describe(problem)}</Notice> : null}
        </Card>
    );
}

/** The roles given to the account itself, or to one of its profiles. */
function HeldRoles({
    label,
    hint,
    roles,
    busy,
    keeps,
    onRevoke,
}: {
    label: string;
    hint: string;
    roles: Account['roles'];
    busy: boolean;
    keeps: (role: string) => boolean;
    onRevoke: (role: string) => void;
}) {
    return (
        <div className="flex flex-wrap items-center gap-2">
            <span className="text-sm font-medium">{label}</span>
            <span className="text-xs text-muted">{hint}</span>
            {roles.length ? (
                roles.map((r) => (
                    <span key={r.role} className="inline-flex items-center gap-1 rounded-full border border-line px-2.5 py-0.5 text-sm">
                        {r.role}
                        {r.expires_at && <span className="text-xs text-muted">until <Time iso={r.expires_at} /></span>}
                        {!keeps(r.role) && (
                            <button
                                type="button"
                                className="ml-1 text-muted hover:text-ink disabled:opacity-50"
                                aria-label={`Remove ${r.role} from ${label}`}
                                disabled={busy}
                                onClick={() => onRevoke(r.role)}
                            >
                                ×
                            </button>
                        )}
                    </span>
                ))
            ) : (
                <span className="text-sm text-muted">No roles given.</span>
            )}
        </div>
    );
}
