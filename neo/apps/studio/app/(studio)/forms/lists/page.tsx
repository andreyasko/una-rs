'use client';

import { useState } from 'react';
import { LoadError } from '@/components/load-error';
import { Button, Card, Field, Input, Loading, Notice, PageHeader } from '@/components/ui';
import { api, fieldErrors, type Schema } from '@/lib/api';
import { useConfirmed } from '@/lib/confirm';
import { problemText } from '@/lib/fields';
import { useLoad } from '@/lib/use-load';

type ListDetail = Schema<'AdminListDetail'>;

/**
 * The lists choice fields draw from, as UNA's Studio → Forms → Predefined
 * lists: each with its values in order and their words in every language
 * the site has.
 */
export default function ListsPage() {
    const confirmed = useConfirmed();
    const lists = useLoad(() => api.GET('/api/v1/admin/fields/lists'));
    const [selected, setSelected] = useState<string | null>(null);
    const [newKey, setNewKey] = useState('');
    const [error, setError] = useState<unknown>(null);
    const [busy, setBusy] = useState(false);
    const locales = lists.data?.locales ?? ['en'];
    const first = locales[0] ?? 'en';
    const key = selected ?? lists.data?.lists.find((l) => !l.standard)?.key ?? lists.data?.lists[0]?.key ?? null;

    const create = async (event: React.FormEvent) => {
        event.preventDefault();
        setBusy(true);
        setError(null);
        try {
            const result = await confirmed(() => api.POST('/api/v1/admin/fields/lists', { body: { key: newKey.trim() } }));
            if (result.error) setError(result.error);
            else if (result.data) {
                setNewKey('');
                setSelected(result.data.key);
                await lists.reload();
            }
        } catch (e) {
            setError(e);
        } finally {
            setBusy(false);
        }
    };

    return (
        <>
            <PageHeader title="Lists" description="The values select boxes, radio buttons and checkboxes offer. A value someone has chosen can’t be removed, nor a list a field uses." />
            {lists.error ? (
                <LoadError error={lists.error} />
            ) : !lists.data ? (
                <Loading />
            ) : (
                <div className="grid gap-4 lg:grid-cols-[18rem_1fr]">
                    <div className="space-y-3">
                        <nav aria-label="Lists" className="overflow-hidden rounded-lg border border-line bg-panel">
                            <ul className="divide-y divide-line">
                                {lists.data.lists.map((l) => (
                                    <li key={l.key}>
                                        <button
                                            type="button"
                                            aria-current={l.key === key ? 'true' : undefined}
                                            onClick={() => setSelected(l.key)}
                                            className={`flex w-full items-baseline justify-between gap-2 px-3 py-2 text-left text-sm focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-accent ${l.key === key ? 'bg-black/10 font-semibold dark:bg-white/10' : 'hover:bg-black/5 dark:hover:bg-white/5'}`}
                                        >
                                            <span className="min-w-0 truncate">
                                                {l.labels[first] ?? l.key}
                                                <span className="block font-mono text-xs font-normal text-muted">{l.key}</span>
                                            </span>
                                            <span className="shrink-0 text-xs font-normal text-muted tabular-nums">{l.size}</span>
                                        </button>
                                    </li>
                                ))}
                            </ul>
                        </nav>
                        <form onSubmit={(e) => void create(e)} className="flex items-end gap-2">
                            <div className="min-w-0 flex-1">
                                <Field label="New list" error={fieldErrors(error).key}>
                                    <Input value={newKey} required maxLength={64} pattern="[A-Za-z][A-Za-z0-9_]*" placeholder="Key, such as Diet" className="font-mono" onChange={(e) => setNewKey(e.target.value)} />
                                </Field>
                            </div>
                            <Button type="submit" disabled={busy}>Add</Button>
                        </form>
                        {error && !fieldErrors(error).key ? (
                            <p role="alert" className="text-xs italic text-danger">
                                {problemText(error)}
                            </p>
                        ) : null}
                    </div>
                    {key ? (
                        <ListEditor
                            key={key}
                            listKey={key}
                            locales={locales}
                            onChanged={() => void lists.reload()}
                            onDeleted={() => {
                                setSelected(null);
                                void lists.reload();
                            }}
                        />
                    ) : null}
                </div>
            )}
        </>
    );
}

/** Where a change was refused, so its message shows beside what failed. */
type Scope = 'list' | 'name' | 'order' | 'add' | `value:${string}`;

function ListEditor({ listKey, locales, onChanged, onDeleted }: { listKey: string; locales: string[]; onChanged: () => void; onDeleted: () => void }) {
    const confirmed = useConfirmed();
    const { data, error: loadError, setData, reload } = useLoad(() => api.GET('/api/v1/admin/fields/lists/{key}', { params: { path: { key: listKey } } }), [listKey]);
    const [failed, setFailed] = useState<{ scope: Scope; error: unknown } | null>(null);
    const [notice, setNotice] = useState('');
    const [busy, setBusy] = useState(false);
    const [value, setValue] = useState('');
    const [valueLabels, setValueLabels] = useState<Record<string, string>>({});
    const [names, setNames] = useState<Record<string, string> | null>(null);
    const [edits, setEdits] = useState<Record<string, Record<string, string>>>({});

    const run = async (scope: Scope, change: () => Promise<{ data?: ListDetail; error?: unknown }>, done?: string) => {
        setBusy(true);
        setFailed(null);
        setNotice('');
        try {
            const result = await confirmed(change);
            if (result.error) {
                setFailed({ scope, error: result.error });
                // The list may have changed under the refused change.
                if (scope === 'order') void reload();
            } else {
                if (result.data) setData(result.data);
                if (done) setNotice(done);
                onChanged();
            }
            return !result.error;
        } catch (e) {
            setFailed({ scope, error: e });
            return false;
        } finally {
            setBusy(false);
        }
    };

    if (loadError) return <LoadError error={loadError} />;
    if (!data) return <Loading />;
    const path = { key: listKey };
    const listNames = names ?? data.labels;
    /** The refusal of a change made in `scope`, if the last one was. */
    const errorIn = (scope: Scope) => (failed?.scope === scope ? failed.error : null);
    const fieldsIn = (scope: Scope) => fieldErrors(errorIn(scope));
    const message = (scope: Scope) => {
        const error = errorIn(scope);
        if (!error) return null;
        if (fieldErrors(error).values) return 'The list’s values changed meanwhile; this is their order now. Try again.';
        return problemText(error);
    };

    const changes = (before: Record<string, string>, after: Record<string, string>) => {
        const out: Record<string, string | null> = {};
        for (const locale of locales) {
            const now = (after[locale] ?? '').trim();
            if (now !== (before[locale] ?? '')) out[locale] = now === '' ? null : now;
        }
        return out;
    };

    const move = (from: number, to: number) => {
        if (to < 0 || to >= data.values.length) return;
        const values = data.values.map((v) => v.value);
        const [moved] = values.splice(from, 1);
        if (moved === undefined) return;
        values.splice(to, 0, moved);
        void run('order', () => api.PUT('/api/v1/admin/fields/lists/{key}/order', { params: { path }, body: { values } }));
    };

    const add = async (event: React.FormEvent) => {
        event.preventDefault();
        const labels = Object.fromEntries(Object.entries(valueLabels).map(([l, t]) => [l, t.trim()]).filter(([, t]) => t !== ''));
        const ok = await run('add', () => api.POST('/api/v1/admin/fields/lists/{key}/values', { params: { path }, body: { value: value.trim(), labels } }), `“${value.trim()}” is added.`);
        if (ok) {
            setValue('');
            setValueLabels({});
        }
    };

    const remove = async () => {
        if (!window.confirm(`Delete the list “${listKey}” and its values? This can’t be undone.`)) return;
        setBusy(true);
        setFailed(null);
        try {
            const result = await confirmed(() => api.DELETE('/api/v1/admin/fields/lists/{key}', { params: { path } }));
            if (result.error) setFailed({ scope: 'list', error: result.error });
            else onDeleted();
        } catch (e) {
            setFailed({ scope: 'list', error: e });
        } finally {
            setBusy(false);
        }
    };

    const first = locales[0] ?? 'en';
    const live = data.used_by.filter((f) => !data.being_deleted.includes(f));
    const held = data.used_by.length > 0;
    const listMessage = message('list') ?? message('order');

    return (
        <Card className="min-w-0 space-y-4">
            <div className="flex flex-wrap items-start justify-between gap-3">
                <div>
                    <h2 className="text-lg font-semibold">{data.labels[first] ?? listKey}</h2>
                    <p className="text-sm text-muted">
                        <span className="font-mono">{listKey}</span>
                        {data.standard ? ' · standard' : ''}
                        {live.length ? ` · used by ${live.join(', ')}` : ''}
                        {data.being_deleted.length ? ` · held by ${data.being_deleted.join(', ')}, being deleted` : ''}
                        {!held ? ' · no field uses it' : ''}
                    </p>
                </div>
                {!data.standard && (
                    <div className="text-right">
                        <Button tone="danger" disabled={busy || held} onClick={() => void remove()} aria-describedby={held ? 'list-held' : undefined}>
                            Delete list
                        </Button>
                        {held && (
                            <p id="list-held" className="mt-1 max-w-56 text-xs text-muted">
                                {live.length ? 'Change the fields that use it first.' : 'Free once the deleted field’s values are removed, in a moment.'}
                            </p>
                        )}
                    </div>
                )}
            </div>
            {listMessage ? <Notice tone="error">{listMessage}</Notice> : null}
            {notice ? <Notice tone="ok">{notice}</Notice> : null}

            <form
                className="flex flex-wrap items-end gap-3"
                onSubmit={(e) => {
                    e.preventDefault();
                    void run('name', () => api.PATCH('/api/v1/admin/fields/lists/{key}', { params: { path }, body: { labels: changes(data.labels, listNames) } }), 'The list’s name is saved.').then((ok) => ok && setNames(null));
                }}
            >
                {locales.map((locale) => (
                    <div key={locale} className="w-64">
                        <Field label={`Name (${locale})`} error={fieldsIn('name')[`labels.${locale}`]}>
                            <Input lang={locale} value={listNames[locale] ?? ''} maxLength={200} onChange={(e) => setNames({ ...listNames, [locale]: e.target.value })} />
                        </Field>
                    </div>
                ))}
                <Button type="submit" disabled={busy || names === null}>Save name</Button>
                {errorIn('name') && !Object.keys(fieldsIn('name')).length ? <p className="w-full text-xs italic text-danger">{problemText(errorIn('name'))}</p> : null}
            </form>

            <div className="overflow-x-auto rounded-lg border border-line">
                <table className="w-full text-sm">
                    <thead>
                        <tr className="border-b border-line text-left text-xs text-muted">
                            <th scope="col" className="px-3 py-2 font-medium">Value</th>
                            {locales.map((l) => (
                                <th key={l} scope="col" className="px-3 py-2 font-medium">
                                    Label ({l})
                                </th>
                            ))}
                            <th scope="col" className="px-2 py-2 font-medium"><span className="sr-only">Actions</span></th>
                        </tr>
                    </thead>
                    <tbody className="divide-y divide-line">
                        {data.values.map((v, i) => {
                            const edit = edits[v.value];
                            const shown = edit ?? v.labels;
                            const scope: Scope = `value:${v.value}`;
                            const rowErrors = fieldsIn(scope);
                            const rowMessage = errorIn(scope) ? (Object.values(rowErrors).join(' ') || problemText(errorIn(scope))) : null;
                            return (
                                <tr key={v.value} className="align-top">
                                    <th scope="row" className="px-3 py-1.5 pt-3 text-left font-mono text-xs font-normal">{v.value}</th>
                                    {locales.map((l) => (
                                        <td key={l} className="px-3 py-1.5">
                                            <Input
                                                lang={l}
                                                aria-label={`${v.value} in ${l}`}
                                                aria-invalid={rowErrors[`labels.${l}`] ? true : undefined}
                                                className="min-w-32"
                                                value={shown[l] ?? ''}
                                                maxLength={200}
                                                onChange={(e) => setEdits({ ...edits, [v.value]: { ...shown, [l]: e.target.value } })}
                                            />
                                            {rowMessage && l === locales[0] ? <p role="alert" className="mt-1 text-xs italic text-danger">{rowMessage}</p> : null}
                                        </td>
                                    ))}
                                    <td className="px-2 py-1.5">
                                        <div className="flex gap-1">
                                            <Button
                                                size="mini"
                                                disabled={busy || !edit}
                                                onClick={() =>
                                                    void run(
                                                        scope,
                                                        () => api.PATCH('/api/v1/admin/fields/lists/{key}/values/{value}', { params: { path: { key: listKey, value: v.value } }, body: { labels: changes(v.labels, shown) } }),
                                                        `“${v.value}” is saved.`,
                                                    ).then((ok) => {
                                                        if (ok) {
                                                            const { [v.value]: _saved, ...rest } = edits;
                                                            setEdits(rest);
                                                        }
                                                    })
                                                }
                                            >
                                                Save
                                            </Button>
                                            <Button size="mini" disabled={busy || i === 0} onClick={() => move(i, i - 1)} aria-label={`Move ${v.value} up`}>↑</Button>
                                            <Button size="mini" disabled={busy || i === data.values.length - 1} onClick={() => move(i, i + 1)} aria-label={`Move ${v.value} down`}>↓</Button>
                                            <Button
                                                size="mini"
                                                tone="danger"
                                                disabled={busy}
                                                onClick={() => {
                                                    if (!window.confirm(`Remove “${v.value}” from the list?`)) return;
                                                    void run(scope, async () => {
                                                        const result = await api.DELETE('/api/v1/admin/fields/lists/{key}/values/{value}', { params: { path: { key: listKey, value: v.value } } });
                                                        if (result.error) return { error: result.error };
                                                        return api.GET('/api/v1/admin/fields/lists/{key}', { params: { path } });
                                                    }, `“${v.value}” is removed.`);
                                                }}
                                            >
                                                Remove
                                            </Button>
                                        </div>
                                    </td>
                                </tr>
                            );
                        })}
                    </tbody>
                </table>
            </div>

            <form onSubmit={(e) => void add(e)} className="flex flex-wrap items-end gap-3">
                <div className="w-40">
                    <Field label="New value" hint="What profiles store." error={fieldsIn('add').value}>
                        <Input value={value} required maxLength={64} pattern="[A-Za-z0-9_\-]+" className="font-mono" onChange={(e) => setValue(e.target.value)} />
                    </Field>
                </div>
                {locales.map((l) => (
                    <div key={l} className="w-64">
                        <Field label={`Label (${l})`} error={fieldsIn('add')[`labels.${l}`]}>
                            <Input lang={l} value={valueLabels[l] ?? ''} maxLength={200} onChange={(e) => setValueLabels({ ...valueLabels, [l]: e.target.value })} />
                        </Field>
                    </div>
                ))}
                <Button type="submit" disabled={busy}>Add value</Button>
                {errorIn('add') && !Object.keys(fieldsIn('add')).length ? <p role="alert" className="w-full text-xs italic text-danger">{problemText(errorIn('add'))}</p> : null}
            </form>
        </Card>
    );
}
