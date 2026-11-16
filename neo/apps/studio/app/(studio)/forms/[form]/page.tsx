'use client';

import Link from 'next/link';
import { useParams } from 'next/navigation';
import { useRef, useState } from 'react';
import { LoadError } from '@/components/load-error';
import { Button, Loading, Notice, PageHeader } from '@/components/ui';
import { api, fieldErrors } from '@/lib/api';
import { useConfirmed } from '@/lib/confirm';
import { DISPLAYS, FORMS, isForm, problemText, typeTitle, type AdminField } from '@/lib/fields';
import { useLoad } from '@/lib/use-load';

/**
 * A kind of profile's fields in order, as UNA's Studio → Forms → Fields:
 * drag a row, or move it with its arrows, to change the order. A row opens
 * the field's editor.
 */
export default function FieldsPage() {
    const params = useParams<{ form: string }>();
    const form = isForm(params.form) ? params.form : 'person';
    const title = FORMS.find((f) => f.id === form)?.title ?? 'Fields';
    const confirmed = useConfirmed();
    const { data, error, loading, setData, reload } = useLoad(
        () => api.GET('/api/v1/admin/fields', { params: { query: { form } } }),
        [form],
    );
    const [saveError, setSaveError] = useState<unknown>(null);
    const [busy, setBusy] = useState(false);
    const dragged = useRef<string | null>(null);
    const [over, setOver] = useState<string | null>(null);

    const fields = data?.fields ?? [];

    const order = async (ids: string[]) => {
        if (!data) return;
        // Shown at once; the server's answer replaces it.
        const byId = new Map(fields.map((f) => [f.id, f]));
        setData({ ...data, fields: ids.map((id) => byId.get(id)).filter((f): f is AdminField => !!f) });
        setBusy(true);
        setSaveError(null);
        try {
            const result = await confirmed(() => api.PUT('/api/v1/admin/fields/order', { body: { form, fields: ids } }));
            if (result.error) {
                setSaveError(result.error);
                // Another admin may have added or deleted a field: show the
                // order the server has now rather than the one refused.
                await reload();
            } else if (result.data) setData(result.data);
        } catch (e) {
            setSaveError(e);
            await reload();
        } finally {
            setBusy(false);
        }
    };

    const move = (from: number, to: number) => {
        if (to < 0 || to >= fields.length || from === to) return;
        const ids = fields.map((f) => f.id);
        const [id] = ids.splice(from, 1);
        if (id === undefined) return;
        ids.splice(to, 0, id);
        void order(ids);
    };

    return (
        <>
            <PageHeader
                title={`${title}: fields`}
                description="What profiles of this kind say beyond their name and description, in the order forms and profiles show them. Standard fields can be hidden but not deleted."
                actions={
                    <Link href={`/forms/${form}/new`} className="plate plate-primary inline-flex h-9 items-center rounded-lg px-3 text-sm font-medium focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent">
                        Add field
                    </Link>
                }
            />
            {saveError ? (
                <div className="mb-4">
                    <Notice tone="error">
                        {fieldErrors(saveError).fields
                            ? 'The fields changed while you were ordering them, perhaps in another window. This is their order now; move them again.'
                            : problemText(saveError)}
                    </Notice>
                </div>
            ) : null}
            {error ? (
                <LoadError error={error} />
            ) : loading && !data ? (
                <Loading />
            ) : (
                <div className="overflow-x-auto rounded-lg border border-line bg-panel">
                    <table className="w-full text-sm">
                        <thead>
                            <tr className="border-b border-line text-left text-xs text-muted">
                                <th scope="col" className="w-10 px-2 py-2 font-medium"><span className="sr-only">Order</span></th>
                                <th scope="col" className="px-3 py-2 font-medium">Field</th>
                                <th scope="col" className="px-3 py-2 font-medium">Type</th>
                                <th scope="col" className="px-3 py-2 font-medium">Required</th>
                                <th scope="col" className="px-3 py-2 font-medium">Shown in</th>
                                <th scope="col" className="px-3 py-2 font-medium">Searchable</th>
                                <th scope="col" className="px-2 py-2 font-medium"><span className="sr-only">Move</span></th>
                            </tr>
                        </thead>
                        <tbody className="divide-y divide-line">
                            {fields.map((field, i) => {
                                const label = field.labels[data?.locales[0] ?? 'en'] ?? Object.values(field.labels)[0];
                                const hidden = field.displays.length === 0;
                                return (
                                    <tr
                                        key={field.id}
                                        draggable={!busy}
                                        onDragStart={(e) => {
                                            dragged.current = field.id;
                                            e.dataTransfer.effectAllowed = 'move';
                                        }}
                                        onDragEnd={() => {
                                            dragged.current = null;
                                            setOver(null);
                                        }}
                                        onDragOver={(e) => {
                                            if (!dragged.current) return;
                                            e.preventDefault();
                                            setOver(field.id);
                                        }}
                                        onDrop={(e) => {
                                            e.preventDefault();
                                            const from = fields.findIndex((f) => f.id === dragged.current);
                                            dragged.current = null;
                                            setOver(null);
                                            if (from >= 0) move(from, i);
                                        }}
                                        className={over === field.id ? 'bg-black/5 dark:bg-white/5' : undefined}
                                    >
                                        <td className="cursor-grab px-2 py-2 text-center text-muted select-none" aria-hidden>⠿</td>
                                        <th scope="row" className="px-3 py-2 text-left font-normal">
                                            <Link href={`/forms/${form}/${field.id}`} className="font-medium text-link underline decoration-link/40 underline-offset-2 hover:decoration-link">
                                                {label ?? field.name}
                                            </Link>
                                            <div className="font-mono text-xs text-muted">
                                                {field.name}
                                                {field.standard ? ' · standard' : ''}
                                            </div>
                                        </th>
                                        <td className="px-3 py-2">
                                            {typeTitle(field.type)}
                                            {field.list ? <div className="font-mono text-xs text-muted">{field.list}</div> : null}
                                        </td>
                                        <td className="px-3 py-2">{field.required ? 'Yes' : <span className="text-muted">No</span>}</td>
                                        <td className="px-3 py-2">
                                            {hidden ? (
                                                <span className="text-muted">Hidden</span>
                                            ) : (
                                                DISPLAYS.filter((d) => field.displays.includes(d.id))
                                                    .map((d) => d.title)
                                                    .join(', ')
                                            )}
                                        </td>
                                        <td className="px-3 py-2">{field.searchable ? 'Yes' : <span className="text-muted">No</span>}</td>
                                        <td className="px-2 py-2">
                                            <div className="flex gap-1">
                                                <Button size="mini" disabled={busy || i === 0} onClick={() => move(i, i - 1)} aria-label={`Move ${field.name} up`}>↑</Button>
                                                <Button size="mini" disabled={busy || i === fields.length - 1} onClick={() => move(i, i + 1)} aria-label={`Move ${field.name} down`}>↓</Button>
                                            </div>
                                        </td>
                                    </tr>
                                );
                            })}
                        </tbody>
                    </table>
                </div>
            )}
        </>
    );
}
