'use client';

import Link from 'next/link';
import { useRouter } from 'next/navigation';
import { useState } from 'react';
import { LoadError } from '@/components/load-error';
import { Button, Card, Field, Input, Loading, Notice, PageHeader, Select } from '@/components/ui';
import { api, describe, fieldErrors } from '@/lib/api';
import { useConfirmed } from '@/lib/confirm';
import { LAYOUT_NAMES, type Layout } from '@/lib/layout';
import { useLoad } from '@/lib/use-load';

export default function PagesList() {
    const router = useRouter();
    const confirmed = useConfirmed();
    const { data, error, loading } = useLoad(() => api.GET('/api/v1/admin/layout/pages'));
    const [adding, setAdding] = useState(false);
    const [uri, setUri] = useState('');
    const [title, setTitle] = useState('');
    const [layout, setLayout] = useState<Layout>('single');
    const [saveError, setSaveError] = useState<unknown>(null);

    const create = async (event: React.FormEvent) => {
        event.preventDefault();
        setSaveError(null);
        const result = await confirmed(() => api.POST('/api/v1/admin/layout/pages', { body: { uri, title, layout, blocks: [] } }));
        if (result.error) setSaveError(result.error);
        else if (result.data) router.push(`/pages/${result.data.id}`);
    };

    const errors = fieldErrors(saveError);

    return (
        <>
            <PageHeader
                title="Pages"
                description="Pages NEO renders from the server: a path, a layout and blocks in its cells. Segments like {id} in a path fill block parameters of the same name."
                actions={!adding && <Button tone="primary" onClick={() => setAdding(true)}>New page</Button>}
            />
            {adding && (
                <Card className="mb-4">
                    <form onSubmit={create} className="grid gap-4 sm:grid-cols-3">
                        <Field label="Path" hint="Starts with /, for example /events/{id}" error={errors.uri}>
                            <Input value={uri} onChange={(e) => setUri(e.target.value)} required autoFocus />
                        </Field>
                        <Field label="Title" error={errors.title}>
                            <Input value={title} onChange={(e) => setTitle(e.target.value)} />
                        </Field>
                        <Field label="Layout">
                            <Select value={layout} onChange={(e) => setLayout(e.target.value as Layout)}>
                                {Object.entries(LAYOUT_NAMES).map(([value, name]) => (
                                    <option key={value} value={value}>{name}</option>
                                ))}
                            </Select>
                        </Field>
                        {saveError && !Object.keys(errors).length ? <div className="sm:col-span-3"><Notice tone="error">{describe(saveError)}</Notice></div> : null}
                        <div className="flex gap-2 sm:col-span-3">
                            <Button type="submit" tone="primary">Create</Button>
                            <Button type="button" onClick={() => setAdding(false)}>Cancel</Button>
                        </div>
                    </form>
                </Card>
            )}
            {error ? (
                <LoadError error={error} />
            ) : loading && !data ? (
                <Loading />
            ) : (
                <ul className="divide-y divide-line rounded-lg border border-line bg-panel">
                    {data?.map((page) => (
                        <li key={page.id}>
                            <Link href={`/pages/${page.id}`} className="flex flex-wrap items-center justify-between gap-3 px-4 py-3 hover:bg-bg">
                                <div className="min-w-0">
                                    <div className="font-mono text-sm">{page.uri}</div>
                                    <div className="text-xs text-muted">{page.title || page.title_key || 'Untitled'}</div>
                                </div>
                                <div className="flex gap-2 text-xs text-muted">
                                    {page.system && <span title="Every site has this page: it can be edited but not deleted or moved">System</span>}
                                    {page.visible_to && <span>{page.visible_to.length ? page.visible_to.join(', ') : 'hidden from everyone'}</span>}
                                    <span>{LAYOUT_NAMES[page.layout]}</span>
                                </div>
                            </Link>
                        </li>
                    ))}
                </ul>
            )}
        </>
    );
}
