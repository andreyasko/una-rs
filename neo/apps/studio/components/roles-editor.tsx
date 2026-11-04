'use client';

import { useState, type FormEvent } from 'react';
import { LoadError } from './load-error';
import { Button, Card, Field, Input, Loading, Notice, Select, Switch, Textarea } from './ui';
import { api, describe, fieldErrors, type Schema } from '@/lib/api';
import { useConfirmed } from '@/lib/confirm';
import { useLoad } from '@/lib/use-load';

type Role = Schema<'RoleInfo'>;
type Storage = Schema<'StorageInput'>;

const MB = 1024 * 1024;

/** Megabytes as typed (empty is no limit) to bytes, and back. */
const toBytes = (mb: string) => (mb.trim() === '' ? null : Math.round(Number(mb) * MB));
const toMb = (bytes?: number | null) => (bytes == null ? '' : String(Math.round((bytes / MB) * 100) / 100));
const toCount = (n: string) => (n.trim() === '' ? null : Math.round(Number(n)));

function limitText(role: Role): string {
    const { bytes, files, max_file_bytes: file } = role.storage;
    if (bytes == null && files == null && file == null) return 'No storage limits';
    return [
        bytes != null && `${toMb(bytes)} MB`,
        files != null && `${files} files`,
        file != null && `${toMb(file)} MB per file`,
    ]
        .filter(Boolean)
        .join(' · ');
}

/** The site's roles (UNA's membership levels): add, edit, turn off and delete them. */
export function RolesEditor() {
    const { data, error, loading, reload } = useLoad(() => api.GET('/api/v1/admin/roles'));
    const [editing, setEditing] = useState<string | null>(null);
    const [adding, setAdding] = useState(false);

    if (error) return <LoadError error={error} />;
    if (loading && !data) return <Loading />;
    const roles = data ?? [];
    return (
        <div className="space-y-3">
            <div className="flex justify-end">
                <Button tone="primary" onClick={() => setAdding(!adding)}>{adding ? 'Cancel' : 'New role'}</Button>
            </div>
            {adding && (
                <Card>
                    <RoleForm roles={roles} onDone={async () => { setAdding(false); await reload(); }} />
                </Card>
            )}
            {roles.map((role) => (
                <Card key={role.key} className="space-y-3">
                    <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
                        <span className="font-medium">{role.title}</span>
                        <span className="font-mono text-xs text-muted">{role.key}</span>
                        {role.system && <span className="rounded bg-bg px-1.5 py-0.5 text-xs">built in</span>}
                        {!role.assignable && <span className="rounded bg-bg px-1.5 py-0.5 text-xs">from account state</span>}
                        {!role.active && <span className="rounded bg-bg px-1.5 py-0.5 text-xs">off</span>}
                        <span className="ml-auto text-xs text-muted">{role.holders} {role.holders === 1 ? 'holder' : 'holders'}</span>
                    </div>
                    {role.description && <p className="text-sm text-muted">{role.description}</p>}
                    <p className="text-xs text-muted">{limitText(role)}</p>
                    {editing === role.key ? (
                        <RoleForm role={role} roles={roles} onDone={async () => { setEditing(null); await reload(); }} />
                    ) : (
                        <Button onClick={() => setEditing(role.key)}>Edit</Button>
                    )}
                </Card>
            ))}
        </div>
    );
}

/** A new role, or one role's properties. */
function RoleForm({ role, roles, onDone }: { role?: Role; roles: Role[]; onDone: () => Promise<void> }) {
    const confirmed = useConfirmed();
    const [key, setKey] = useState('');
    const [title, setTitle] = useState(role?.title ?? '');
    const [description, setDescription] = useState(role?.description ?? '');
    const [icon, setIcon] = useState(role?.icon ?? '');
    const [active, setActive] = useState(role?.active ?? true);
    const [position, setPosition] = useState(String(role?.position ?? roles.length));
    const [copyFrom, setCopyFrom] = useState('member');
    const [bytes, setBytes] = useState(toMb(role?.storage.bytes));
    const [files, setFiles] = useState(role?.storage.files == null ? '' : String(role.storage.files));
    const [perFile, setPerFile] = useState(toMb(role?.storage.max_file_bytes));
    const [problem, setProblem] = useState<unknown>(null);
    const [busy, setBusy] = useState(false);
    const errors = fieldErrors(problem);

    const storage: Storage = { bytes: toBytes(bytes), files: toCount(files), max_file_bytes: toBytes(perFile) };
    const submit = async (event: FormEvent) => {
        event.preventDefault();
        setBusy(true);
        setProblem(null);
        const common = { title, description, icon: icon.trim() || null, active, position: Number(position) || 0, storage };
        const { error } = await confirmed(() =>
            role
                ? api.PATCH('/api/v1/admin/roles/{key}', { params: { path: { key: role.key } }, body: common })
                : api.POST('/api/v1/admin/roles', { body: { ...common, key, copy_from: copyFrom || null } }),
        );
        setBusy(false);
        if (error) return setProblem(error);
        await onDone();
    };
    const remove = async () => {
        if (!role) return;
        setBusy(true);
        const { error } = await confirmed(() => api.DELETE('/api/v1/admin/roles/{key}', { params: { path: { key: role.key } } }));
        setBusy(false);
        if (error) return setProblem(error);
        await onDone();
    };

    return (
        <form onSubmit={submit} className="space-y-4">
            <div className="grid gap-3 sm:grid-cols-2">
                {!role && (
                    <Field label="Key" hint="Lowercase letters, digits and _, such as gold." error={errors.key}>
                        <Input value={key} onChange={(e) => setKey(e.target.value)} required />
                    </Field>
                )}
                <Field label="Title" error={errors.title}>
                    <Input value={title} onChange={(e) => setTitle(e.target.value)} required />
                </Field>
                <Field label="Icon" hint="A Lucide icon name, such as crown." error={errors.icon}>
                    <Input value={icon} onChange={(e) => setIcon(e.target.value)} />
                </Field>
                <Field label="Order">
                    <Input type="number" value={position} onChange={(e) => setPosition(e.target.value)} />
                </Field>
                {!role && (
                    <Field label="Start with the permissions of">
                        <Select value={copyFrom} onChange={(e) => setCopyFrom(e.target.value)}>
                            <option value="">Nothing</option>
                            {roles.filter((r) => r.key !== 'admin').map((r) => (
                                <option key={r.key} value={r.key}>{r.title}</option>
                            ))}
                        </Select>
                    </Field>
                )}
            </div>
            <Field label="Description" error={errors.description}>
                <Textarea rows={2} value={description} onChange={(e) => setDescription(e.target.value)} className="font-sans text-sm" />
            </Field>
            <fieldset className="space-y-2">
                <legend className="text-sm font-medium">Storage for each holder</legend>
                <p className="text-xs text-muted">Empty is no limit. People with several roles get the most generous limit of each kind.</p>
                <div className="grid gap-3 sm:grid-cols-3">
                    <Field label="Total, MB"><Input type="number" min={0} step="any" value={bytes} onChange={(e) => setBytes(e.target.value)} /></Field>
                    <Field label="Files"><Input type="number" min={0} step={1} value={files} onChange={(e) => setFiles(e.target.value)} /></Field>
                    <Field label="Largest file, MB"><Input type="number" min={0} step="any" value={perFile} onChange={(e) => setPerFile(e.target.value)} /></Field>
                </div>
            </fieldset>
            {role?.assignable !== false && (
                <div className="flex items-center gap-2 text-sm">
                    <Switch checked={active} onChange={setActive} label="Can be given" />
                    <span>Can be given</span>
                    <span className="text-xs text-muted">Turning it off keeps it for people who hold it.</span>
                </div>
            )}
            {problem ? <Notice tone="error">{describe(problem)}</Notice> : null}
            <div className="flex flex-wrap gap-2">
                <Button type="submit" tone="primary" disabled={busy}>{role ? 'Save' : 'Add role'}</Button>
                {role && !role.system && (
                    <Button type="button" tone="danger" disabled={busy || role.holders > 0} title={role.holders > 0 ? 'Take it from everyone first.' : undefined} onClick={() => void remove()}>
                        Delete
                    </Button>
                )}
            </div>
        </form>
    );
}
